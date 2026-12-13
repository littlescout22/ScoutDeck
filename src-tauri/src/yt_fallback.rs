use crate::models::{ProxyConfig, Source, Track};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;

static TLS_FRAG_PORT: AtomicU16 = AtomicU16::new(0);
static TLS_FRAG_ACTIVE: AtomicBool = AtomicBool::new(false);
static VLESS_LOCAL_PORT: AtomicU16 = AtomicU16::new(0);

static LIVE_PIPED: OnceLock<RwLock<Vec<String>>> = OnceLock::new();
static LIVE_INVIDIOUS: OnceLock<RwLock<Vec<String>>> = OnceLock::new();

const PIPED_CANDIDATES: &[&str] = &[
    "https://pipedapi.kavin.rocks",
    "https://pipedapi.adminforge.de",
    "https://pipedapi.in.projectsegfau.lt",
    "https://api.piped.private.coffee",
    "https://pipedapi.leptons.xyz",
    "https://piped-api.lunar.icu",
];

const INVIDIOUS_CANDIDATES: &[&str] = &[
    "https://inv.nadeko.net",
    "https://invidious.nerdvpn.de",
    "https://yewtu.be",
    "https://invidious.jing.rocks",
    "https://iv.datura.network",
];

fn piped_store() -> &'static RwLock<Vec<String>> {
    LIVE_PIPED.get_or_init(|| {
        RwLock::new(
            PIPED_CANDIDATES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        )
    })
}

fn invidious_store() -> &'static RwLock<Vec<String>> {
    LIVE_INVIDIOUS.get_or_init(|| {
        RwLock::new(
            INVIDIOUS_CANDIDATES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        )
    })
}

pub fn set_tls_fallback_active(active: bool) {
    TLS_FRAG_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn tls_fragmenter_url() -> Option<String> {
    if !TLS_FRAG_ACTIVE.load(Ordering::Relaxed) {
        return None;
    }
    let port = TLS_FRAG_PORT.load(Ordering::Relaxed);
    if port == 0 {
        None
    } else {
        Some(format!("http://127.0.0.1:{port}"))
    }
}

/// Starts the local TCP TLS ClientHello fragmenting HTTP CONNECT proxy if not already running.
pub async fn ensure_tls_fragmenter() -> anyhow::Result<u16> {
    let existing = TLS_FRAG_PORT.load(Ordering::Relaxed);
    if existing != 0 {
        return Ok(existing);
    }

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    TLS_FRAG_PORT.store(port, Ordering::Relaxed);

    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(async move {
                        let _ = handle_connect_tunnel(stream).await;
                    });
                }
                Err(_) => break,
            }
        }
    });

    Ok(port)
}

async fn handle_connect_tunnel(mut client: TcpStream) -> anyhow::Result<()> {
    let _ = client.set_nodelay(true);

    // Read HTTP CONNECT request headers
    let mut header_buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 512];
    let header_end = loop {
        let n = client.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        header_buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = header_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if header_buf.len() > 8192 {
            return Ok(());
        }
    };

    let req_str = String::from_utf8_lossy(&header_buf[..header_end]);
    let first_line = req_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if !method.eq_ignore_ascii_case("CONNECT") || target.is_empty() {
        let _ = client
            .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    }

    let target_addr = if target.contains(':') {
        target.to_string()
    } else {
        format!("{target}:443")
    };

    let mut remote = match connect_with_doh_fallback(&target_addr).await {
        Ok(s) => s,
        Err(_) => {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    };
    let _ = remote.set_nodelay(true);

    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    client.flush().await?;

    // Forward any leftover bytes already read after \r\n\r\n, or read the first TLS ClientHello packet
    let mut first_pkt = if header_buf.len() > header_end {
        header_buf[header_end..].to_vec()
    } else {
        let mut buf = vec![0u8; 4096];
        let n = tokio::time::timeout(Duration::from_secs(10), client.read(&mut buf)).await??;
        if n == 0 {
            return Ok(());
        }
        buf.truncate(n);
        buf
    };

    // Fragment TLS ClientHello (0x16 = Handshake) into small TCP segments across the whole packet
    // (Chrome 131+ shuffles extensions and uses large PQ key shares, so SNI can sit well past byte 200).
    if first_pkt.first() == Some(&0x16) && first_pkt.len() > 9 {
        let split_head = first_pkt.len().min(64);
        remote.write_all(&first_pkt[..1]).await?;
        remote.flush().await?;
        tokio::time::sleep(Duration::from_micros(200)).await;

        for chunk in first_pkt[1..split_head].chunks(4) {
            remote.write_all(chunk).await?;
            remote.flush().await?;
            tokio::time::sleep(Duration::from_micros(150)).await;
        }
        if split_head < first_pkt.len() {
            let split_tail = first_pkt.len().min(2048);
            for chunk in first_pkt[split_head..split_tail].chunks(24) {
                remote.write_all(chunk).await?;
                remote.flush().await?;
                tokio::time::sleep(Duration::from_micros(100)).await;
            }
            if split_tail < first_pkt.len() {
                remote.write_all(&first_pkt[split_tail..]).await?;
                remote.flush().await?;
            }
        }
    } else {
        remote.write_all(&first_pkt).await?;
        remote.flush().await?;
    }
    first_pkt.clear();

    let _ = tokio::io::copy_bidirectional(&mut client, &mut remote).await;
    Ok(())
}

static DOH_CACHE: OnceLock<RwLock<std::collections::HashMap<String, Vec<std::net::IpAddr>>>> =
    OnceLock::new();

fn doh_cache() -> &'static RwLock<std::collections::HashMap<String, Vec<std::net::IpAddr>>> {
    DOH_CACHE.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}

async fn resolve_via_doh(host: &str) -> Vec<std::net::IpAddr> {
    if let Some(cached) = doh_cache().read().await.get(host).cloned() {
        if !cached.is_empty() {
            return cached;
        }
    }

    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()
    else {
        return Vec::new();
    };

    let urls = [
        format!("https://1.1.1.1/dns-query?name={host}&type=A"),
        format!("https://8.8.8.8/resolve?name={host}&type=A"),
        format!("https://9.9.9.9:5053/dns-query?name={host}&type=A"),
    ];

    let mut ips = Vec::new();
    for url in urls {
        let Ok(resp) = client
            .get(&url)
            .header("Accept", "application/dns-json")
            .send()
            .await
        else {
            continue;
        };
        let Ok(json) = resp.json::<Value>().await else {
            continue;
        };
        ips = extract_ip_from_doh_json(&json);
        if !ips.is_empty() {
            break;
        }
    }

    if !ips.is_empty() {
        doh_cache().write().await.insert(host.to_string(), ips.clone());
    }
    ips
}

pub(crate) fn extract_ip_from_doh_json(json: &Value) -> Vec<std::net::IpAddr> {
    let mut ips = Vec::new();
    if let Some(answers) = json.get("Answer").and_then(|v| v.as_array()) {
        for ans in answers {
            if ans.get("type").and_then(|v| v.as_u64()) != Some(1) {
                continue;
            }
            if let Some(data) = ans.get("data").and_then(|v| v.as_str()) {
                if let Ok(ip) = data.parse::<std::net::IpAddr>() {
                    if !ip.is_unspecified() && !ip.is_loopback() && !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
            }
        }
    }
    ips
}

async fn connect_with_doh_fallback(target_addr: &str) -> anyhow::Result<TcpStream> {
    let (host, port) = match target_addr.rsplit_once(':') {
        Some((h, p)) => (h.trim_matches(|c| c == '[' || c == ']'), p.parse::<u16>().unwrap_or(443)),
        None => (target_addr, 443),
    };

    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Ok(tokio::time::timeout(Duration::from_secs(8), TcpStream::connect((ip, port))).await??);
    }

    // If cached DoH IPs exist for this domain, prefer them right away
    let cached = doh_cache().read().await.get(host).cloned().unwrap_or_default();
    for ip in cached {
        if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect((ip, port))).await {
            return Ok(stream);
        }
    }

    // Prefer DoH (1.1.1.1 / 8.8.8.8 / 9.9.9.9) first to avoid poisoned ISP DNS IPs
    // that accept TCP :443 only to stall or reset TLS.
    let ips = resolve_via_doh(host).await;
    for ip in ips {
        if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect((ip, port))).await {
            return Ok(stream);
        }
    }

    // Fallback to system DNS if DoH resolvers are unreachable
    if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(target_addr)).await {
        return Ok(stream);
    }

    anyhow::bail!("Failed to connect to {target_addr} via system DNS and DoH")
}

/// Probes public Piped & Invidious instances in parallel and caches the reachable ones.
pub async fn refresh_fallback_instances() -> (Vec<String>, Vec<String>) {
    let direct_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ScoutDeck/2.0")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let probe_with_client = |client: reqwest::Client| async move {
        let piped_futs = PIPED_CANDIDATES.iter().map(|&base| {
            let c = client.clone();
            async move {
                let url = format!("{base}/healthcheck");
                match c.get(&url).send().await {
                    Ok(r) if r.status().is_success() => Some(base.to_string()),
                    _ => {
                        let t_url = format!("{base}/trending?region=US");
                        match c.get(&t_url).send().await {
                            Ok(r) if r.status().is_success() => Some(base.to_string()),
                            _ => None,
                        }
                    }
                }
            }
        });

        let inv_futs = INVIDIOUS_CANDIDATES.iter().map(|&base| {
            let c = client.clone();
            async move {
                let url = format!("{base}/api/v1/stats");
                match c.get(&url).send().await {
                    Ok(r) if r.status().is_success() => Some(base.to_string()),
                    _ => None,
                }
            }
        });

        let (piped_res, inv_res) = tokio::join!(
            futures_util_join_all(piped_futs),
            futures_util_join_all(inv_futs)
        );
        let live_piped: Vec<String> = piped_res.into_iter().flatten().collect();
        let live_inv: Vec<String> = inv_res.into_iter().flatten().collect();
        (live_piped, live_inv)
    };

    let (mut live_piped, mut live_inv) = probe_with_client(direct_client).await;

    // If direct probe found nothing and built-in TLS fragmenter is active, retry probes through TLS fragmenter
    if live_piped.is_empty() && live_inv.is_empty() {
        if let Some(frag_url) = tls_fragmenter_url() {
            if let Ok(proxy) = reqwest::Proxy::all(&frag_url) {
                if let Ok(frag_client) = reqwest::Client::builder()
                    .proxy(proxy)
                    .timeout(Duration::from_secs(5))
                    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ScoutDeck/2.0")
                    .build()
                {
                    let (fp, fi) = probe_with_client(frag_client).await;
                    live_piped = fp;
                    live_inv = fi;
                }
            }
        }
    }

    if !live_piped.is_empty() {
        *piped_store().write().await = live_piped.clone();
    }
    if !live_inv.is_empty() {
        *invidious_store().write().await = live_inv.clone();
    }

    (live_piped, live_inv)
}

async fn futures_util_join_all<F, T>(futs: impl IntoIterator<Item = F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let handles: Vec<_> = futs.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(v) = h.await {
            out.push(v);
        }
    }
    out
}

pub async fn search_fallback(query: &str, proxy: &ProxyConfig) -> anyhow::Result<Vec<Track>> {
    let client = crate::config::build_client(
        proxy,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ScoutDeck/2.0",
    )?;
    let encoded_q = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();

    let piped_list = piped_store().read().await.clone();
    for base in &piped_list {
        for filter in ["music_songs", "videos"] {
            let url = format!("{base}/search?q={encoded_q}&filter={filter}");
            let Ok(resp) = client.get(&url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(val) = resp.json::<Value>().await else {
                continue;
            };
            if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
                let mut tracks = Vec::new();
                for item in items {
                    let item_url = item.get("url").and_then(|u| u.as_str()).unwrap_or("");
                    let id = item_url
                        .split("v=")
                        .nth(1)
                        .and_then(|s| s.split('&').next())
                        .unwrap_or("")
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    let title = item
                        .get("title")
                        .and_then(|t| t.as_str())
                        .unwrap_or("Unknown")
                        .to_string();
                    let artist = item
                        .get("uploaderName")
                        .and_then(|a| a.as_str())
                        .unwrap_or("YouTube")
                        .to_string();
                    let duration = item.get("duration").and_then(|d| d.as_u64()).unwrap_or(0);
                    let cover_url = item
                        .get("thumbnail")
                        .and_then(|t| t.as_str())
                        .map(|s| s.to_string());
                    tracks.push(Track {
                        id,
                        source: Source::Yt,
                        title,
                        artist,
                        album: None,
                        duration,
                        cover_url,
                        stream_url: None,
                        liked: false,
                        owner_id: None,
                        access_key: None,
                    });
                }
                if !tracks.is_empty() {
                    return Ok(tracks);
                }
            }
        }
    }

    let inv_list = invidious_store().read().await.clone();
    for base in &inv_list {
        let url = format!("{base}/api/v1/search?q={encoded_q}&type=video");
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(items) = resp.json::<Vec<Value>>().await else {
            continue;
        };
        let mut tracks = Vec::new();
        for item in items.into_iter().take(25) {
            let Some(id) = item.get("videoId").and_then(|v| v.as_str()) else {
                continue;
            };
            let title = item
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("Unknown")
                .to_string();
            let artist = item
                .get("author")
                .and_then(|a| a.as_str())
                .unwrap_or("YouTube")
                .to_string();
            let duration = item
                .get("lengthSeconds")
                .and_then(|d| d.as_u64())
                .unwrap_or(0);
            let cover_url = item
                .get("videoThumbnails")
                .and_then(|t| t.as_array())
                .and_then(|arr| arr.first())
                .and_then(|x| x.get("url"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string());
            tracks.push(Track {
                id: id.to_string(),
                source: Source::Yt,
                title,
                artist,
                album: None,
                duration,
                cover_url,
                stream_url: None,
                liked: false,
                owner_id: None,
                access_key: None,
            });
        }
        if !tracks.is_empty() {
            return Ok(tracks);
        }
    }

    anyhow::bail!("Ни один из резервных инстансов Piped/Invidious не ответил")
}

pub async fn resolve_stream_fallback(
    video_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, String)> {
    let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ScoutDeck/2.0";
    let client = crate::config::build_client(proxy, ua)?;

    let piped_list = piped_store().read().await.clone();
    for base in &piped_list {
        let url = format!("{base}/streams/{video_id}");
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = resp.json::<Value>().await else {
            continue;
        };
        if let Some(streams) = val.get("audioStreams").and_then(|s| s.as_array()) {
            let mut best: Option<(u64, String)> = None;
            for st in streams {
                let Some(s_url) = st.get("url").and_then(|u| u.as_str()) else {
                    continue;
                };
                let bitrate = st.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                if best.as_ref().map(|(b, _)| bitrate > *b).unwrap_or(true) {
                    best = Some((bitrate, s_url.to_string()));
                }
            }
            if let Some((_, best_url)) = best {
                return Ok((best_url, ua.to_string()));
            }
        }
    }

    let inv_list = invidious_store().read().await.clone();
    for base in &inv_list {
        let url = format!("{base}/api/v1/videos/{video_id}");
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = resp.json::<Value>().await else {
            continue;
        };
        if let Some(formats) = val.get("adaptiveFormats").and_then(|f| f.as_array()) {
            let mut best: Option<(u64, String)> = None;
            for fmt in formats {
                let mime = fmt.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if !mime.starts_with("audio/") {
                    continue;
                }
                let Some(s_url) = fmt.get("url").and_then(|u| u.as_str()) else {
                    continue;
                };
                let bitrate = fmt
                    .get("bitrate")
                    .and_then(|b| b.as_str().and_then(|s| s.parse::<u64>().ok()).or_else(|| b.as_u64()))
                    .unwrap_or(0);
                if best.as_ref().map(|(b, _)| bitrate > *b).unwrap_or(true) {
                    best = Some((bitrate, s_url.to_string()));
                }
            }
            if let Some((_, best_url)) = best {
                return Ok((best_url, ua.to_string()));
            }
        }
    }

    anyhow::bail!("Резервные инстансы Piped/Invidious не вернули аудиопоток для {video_id}")
}

/// Probes common local VPN/proxy ports when a user pastes a `vless://` link without a local xray binary.
pub async fn probe_local_vpn_port() -> Option<u16> {
    for port in [10808u16, 2080, 10809, 1080, 7890] {
        let addr = format!("127.0.0.1:{port}");
        if tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(&addr))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            return Some(port);
        }
    }
    None
}

pub fn vless_local_proxy_url() -> Option<String> {
    let port = VLESS_LOCAL_PORT.load(Ordering::Relaxed);
    if port == 0 {
        None
    } else {
        Some(format!("socks5h://127.0.0.1:{port}"))
    }
}

pub async fn configure_vless_proxy(raw: &str) -> Result<String, String> {
    if !raw.trim().to_ascii_lowercase().starts_with("vless://") {
        VLESS_LOCAL_PORT.store(0, Ordering::Relaxed);
        return Ok(String::new());
    }
    if let Some(port) = probe_local_vpn_port().await {
        VLESS_LOCAL_PORT.store(port, Ordering::Relaxed);
        return Ok(format!(
            "Обнаружен локальный VPN-прокси на 127.0.0.1:{port} — трафик YouTube направлен в него"
        ));
    }
    VLESS_LOCAL_PORT.store(0, Ordering::Relaxed);
    Err("Для ссылки vless:// нужен запущенный локальный VPN-клиент (v2rayN/NekoBox/Hiddify на порту 10808 или 2080). Вставьте порт, например 127.0.0.1:10808".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ProxyConfig, ProxyMode};

    #[test]
    fn doh_json_filters_invalid_ips() {
        let val = serde_json::json!({
            "Answer": [
                { "type": 5, "data": "142.250.1.1" },
                { "type": 1, "data": "0.0.0.0" },
                { "type": 1, "data": "127.0.0.1" },
                { "type": 1, "data": "142.250.74.46" },
                { "type": 1, "data": "142.250.74.46" }
            ]
        });
        let ips = extract_ip_from_doh_json(&val);
        assert_eq!(ips, vec!["142.250.74.46".parse::<std::net::IpAddr>().unwrap()]);
    }

    #[test]
    fn direct_mode_returns_no_proxy_urls() {
        set_tls_fallback_active(true);
        let cfg = ProxyConfig {
            mode: ProxyMode::Direct,
            url: String::new(),
        };
        assert_eq!(crate::config::effective_proxy_url(&cfg), None);
        assert_eq!(crate::config::mpv_proxy_arg(&cfg), Some(String::new()));
        set_tls_fallback_active(false);
    }
}
