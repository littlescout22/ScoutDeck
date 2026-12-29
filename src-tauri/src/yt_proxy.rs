use crate::config::build_client;
use crate::models::ProxyConfig;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;

pub(crate) const CHUNK_BYTES: u64 = 512 * 1024;
const ENTRY_TTL_SECS: u64 = 1800;

#[derive(Clone)]
struct ProxyTarget {
    url: String,
    ua: String,
    proxy_cfg: ProxyConfig,
    created_at: Instant,
}

static PORT: AtomicU16 = AtomicU16::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static TARGETS: OnceLock<RwLock<HashMap<String, ProxyTarget>>> = OnceLock::new();

fn targets_store() -> &'static RwLock<HashMap<String, ProxyTarget>> {
    TARGETS.get_or_init(|| RwLock::new(HashMap::new()))
}

pub async fn ensure_started() -> anyhow::Result<u16> {
    static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = START.lock().await;
    let existing = PORT.load(Ordering::Relaxed);
    if existing != 0 {
        return Ok(existing);
    }

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    PORT.store(port, Ordering::Relaxed);

    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(async move {
                        let _ = handle_client(stream).await;
                    });
                }
                Err(_) => break,
            }
        }
    });

    Ok(port)
}

/// Registers an upstream YouTube googlevideo URL and returns a local `http://127.0.0.1:<port>/yt/<id>`
/// URL that mpv can play & seek seamlessly using chunked `<=512KB` Range requests.
pub async fn register_stream(
    url: String,
    ua: String,
    proxy_cfg: ProxyConfig,
) -> anyhow::Result<String> {
    let port = ensure_started().await?;
    let id = format!("{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    {
        let mut store = targets_store().write().await;
        store.retain(|_, v| v.created_at.elapsed().as_secs() < ENTRY_TTL_SECS);
        if store.len() >= 64 {
            if let Some(oldest) = store.iter().min_by_key(|(_, v)| v.created_at).map(|(id, _)| id.clone()) {
                store.remove(&oldest);
            }
        }
        store.insert(
            id.clone(),
            ProxyTarget {
                url,
                ua,
                proxy_cfg,
                created_at: Instant::now(),
            },
        );
    }
    Ok(format!("http://127.0.0.1:{port}/yt/{id}"))
}

fn parse_range_header(req: &str) -> Option<(u64, Option<u64>)> {
    for line in req.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                let val = v.trim();
                let spec = val.strip_prefix("bytes=")?;
                let (s, e) = spec.split_once('-')?;
                let start = s.trim().parse::<u64>().ok()?;
                let end = if e.trim().is_empty() {
                    None
                } else {
                    e.trim().parse::<u64>().ok()
                };
                return Some((start, end));
            }
        }
    }
    None
}

fn parse_total_from_content_range(val: &str) -> Option<u64> {
    val.split('/').nth(1)?.trim().parse::<u64>().ok()
}

async fn fetch_chunk_with_retry(
    client: &reqwest::Client,
    target: &ProxyTarget,
    start: u64,
    end: u64,
) -> anyhow::Result<reqwest::Response> {
    let mut last_err = None;
    for attempt in 0..3 {
        let mut req = client
            .get(&target.url)
            .header("Range", format!("bytes={start}-{end}"))
            .header("Accept", "*/*");
        if target.ua.starts_with("Mozilla/") {
            req = req
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/");
        }
        match tokio::time::timeout(Duration::from_secs(8), req.send()).await {
            Ok(Ok(resp)) if resp.status().is_success() => {
                if start > 0 && resp.status().as_u16() != 206 {
                    anyhow::bail!("upstream ignored byte range");
                }
                return Ok(resp);
            }
            Ok(Ok(resp)) => {
                let st = resp.status();
                if st.as_u16() == 416 {
                    return Ok(resp);
                }
                last_err = Some(anyhow::anyhow!("upstream HTTP {st}"));
                if st.as_u16() == 403 || st.as_u16() == 404 || st.as_u16() == 410 {
                    // Brief pause for transient edge 403
                    tokio::time::sleep(Duration::from_millis(80 * (attempt + 1))).await;
                }
            }
            Ok(Err(e)) => {
                last_err = Some(e.into());
            }
            Err(_) => {
                last_err = Some(anyhow::anyhow!("upstream chunk timeout"));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("upstream chunk failed")))
}

async fn handle_client(mut sock: TcpStream) -> anyhow::Result<()> {
    let _ = sock.set_nodelay(true);
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 512];
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut tmp)).await??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 8192 {
            return Ok(());
        }
    };

    let req_str = String::from_utf8_lossy(&buf[..header_end]);
    let first_line = req_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let Some(id) = path.strip_prefix("/yt/").map(|s| s.split('?').next().unwrap_or("")) else {
        let _ = sock
            .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    let Some(target) = targets_store().read().await.get(id).cloned() else {
        let _ = sock
            .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    };

    let client = build_client(&target.proxy_cfg, &target.ua)?;
    let req_range = parse_range_header(&req_str);
    let start_pos = req_range.map(|(s, _)| s).unwrap_or(0);
    let first_end = match req_range.and_then(|(_, e)| e) {
        Some(e) => e.min(start_pos.saturating_add(CHUNK_BYTES - 1)),
        None => start_pos.saturating_add(CHUNK_BYTES - 1),
    };

    let mut disconnect = [0u8; 1];
    let first_result = tokio::select! {
        result = fetch_chunk_with_retry(&client, &target, start_pos, first_end) => result,
        _ = sock.read(&mut disconnect) => return Ok(()),
    };
    let first_resp = match first_result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[yt_proxy] first chunk failed start={start_pos}: {e}");
            let _ = sock
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    };

    if first_resp.status().as_u16() == 416 {
        let _ = sock
            .write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nConnection: close\r\n\r\n")
            .await;
        return Ok(());
    }

    let content_type = first_resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("audio/webm")
        .to_string();
    let total_len = first_resp
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_total_from_content_range)
        .or_else(|| first_resp.content_length().map(|l| start_pos + l));

    let resp_end = match (req_range.and_then(|(_, e)| e), total_len) {
        (Some(e), Some(tot)) => e.min(tot.saturating_sub(1)),
        (Some(e), None) => e,
        (None, Some(tot)) => tot.saturating_sub(1),
        (None, None) => first_end,
    };

    let resp_header = if req_range.is_some() {
        let content_len = resp_end.saturating_sub(start_pos).saturating_add(1);
        let total_str = total_len
            .map(|t| t.to_string())
            .unwrap_or_else(|| "*".to_string());
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start_pos}-{resp_end}/{total_str}\r\nContent-Length: {content_len}\r\nConnection: close\r\n\r\n"
        )
    } else if let Some(tot) = total_len {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {tot}\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
        )
    };

    sock.write_all(resp_header.as_bytes()).await?;
    if method.eq_ignore_ascii_case("HEAD") {
        let _ = sock.flush().await;
        return Ok(());
    }

    let mut cur_pos = start_pos;
    let mut resp = first_resp;
    loop {
        let before = cur_pos;
        loop {
            let chunk = tokio::select! {
                result = resp.chunk() => result?,
                _ = sock.read(&mut disconnect) => return Ok(()),
            };
            let Some(chunk) = chunk else { break; };
            if chunk.is_empty() {
                continue;
            }
            let remaining = resp_end.saturating_sub(cur_pos).saturating_add(1);
            let chunk = &chunk[..chunk.len().min(remaining as usize)];
            if sock.write_all(chunk).await.is_err() {
                return Ok(());
            }
            cur_pos = cur_pos.saturating_add(chunk.len() as u64);
            if cur_pos > resp_end { break; }
        }
        if cur_pos == before { break; }
        if let Some(tot) = total_len {
            if cur_pos >= tot || cur_pos > resp_end {
                break;
            }
        } else if cur_pos > resp_end {
            break;
        }
        let next_end = match total_len {
            Some(tot) => (cur_pos.saturating_add(CHUNK_BYTES - 1)).min(tot.saturating_sub(1)).min(resp_end),
            None => (cur_pos.saturating_add(CHUNK_BYTES - 1)).min(resp_end),
        };
        if next_end < cur_pos {
            break;
        }
        let next_result = tokio::select! {
            result = fetch_chunk_with_retry(&client, &target, cur_pos, next_end) => result,
            _ = sock.read(&mut disconnect) => return Ok(()),
        };
        match next_result {
            Ok(r) if r.status().as_u16() == 416 => break,
            Ok(r) => resp = r,
            Err(e) => {
                eprintln!("[yt_proxy] chunk failed start={cur_pos}: {e}");
                break;
            }
        }
    }
    let _ = sock.flush().await;
    Ok(())
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn far_seek_preserves_bytes_and_abandoned_seek_stops_retrying() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let proxy = ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() };
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = upstream.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = upstream.accept().await.unwrap();
            let mut request = [0; 4096];
            let n = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).to_ascii_lowercase().contains("range: bytes=2000000-2000255"));
            socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 2000000-2000255/3000000\r\nContent-Length: 256\r\nConnection: close\r\n\r\n").await.unwrap();
            socket.write_all(&[90; 256]).await.unwrap();
        });
        let url = register_stream(format!("http://{addr}/data"), "UnitTest".into(), proxy.clone()).await.unwrap();
        let response = reqwest::Client::builder().no_proxy().build().unwrap().get(url)
            .header("Range", "bytes=2000000-2000255").send().await.unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.headers()["content-range"], "bytes 2000000-2000255/3000000");
        assert_eq!(response.bytes().await.unwrap().as_ref(), &[90; 256]);
        server.await.unwrap();

        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = upstream.local_addr().unwrap();
        let total = 2 * 1024 * 1024 + 123;
        let server = tokio::spawn(async move {
            let mut received = 0;
            while received < total {
                let (mut socket, _) = upstream.accept().await.unwrap();
                let mut request = [0; 4096];
                let n = socket.read(&mut request).await.unwrap();
                let (start, end) = parse_range_header(&String::from_utf8_lossy(&request[..n])).unwrap();
                let end = end.unwrap().min(total - 1);
                let size = (end - start + 1) as usize;
                socket.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                socket.write_all(&vec![90; size]).await.unwrap();
                received += size as u64;
            }
        });
        let file = std::env::temp_dir().join(format!("scout-full-download-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        crate::audio_cache::download_via_reqwest(&format!("http://{addr}/data"), "UnitTest", &proxy, &file, true).await.unwrap();
        let downloaded = std::fs::read(&file).unwrap();
        assert_eq!(downloaded.len() as u64, total);
        assert!(downloaded.iter().all(|&b| b == 90));
        std::fs::remove_file(file).unwrap();
        server.await.unwrap();

        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = upstream.local_addr().unwrap();
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let (started, ready) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let mut started = Some(started);
            while let Ok(Ok((mut socket, _))) = tokio::time::timeout(Duration::from_millis(500), upstream.accept()).await {
                counted.fetch_add(1, Ordering::SeqCst);
                let mut request = [0; 4096];
                let _ = socket.read(&mut request).await;
                if let Some(started) = started.take() { let _ = started.send(()); }
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            }
        });
        let url = register_stream(format!("http://{addr}/data"), "UnitTest".into(), proxy).await.unwrap();
        let url = reqwest::Url::parse(&url).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", url.port().unwrap())).await.unwrap();
        client.write_all(format!("GET {} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=2000000-\r\n\r\n", url.path()).as_bytes()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), ready).await.unwrap().unwrap();
        drop(client);
        server.await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1, "abandoned seek retried upstream");
    }
    use super::*;

    #[test]
    fn parses_http_range_headers() {
        let r1 = "GET /yt/1 HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=524288-1048575\r\n\r\n";
        assert_eq!(parse_range_header(r1), Some((524288, Some(1048575))));

        let r2 = "GET /yt/1 HTTP/1.1\r\nrange: bytes=1024-\r\n\r\n";
        assert_eq!(parse_range_header(r2), Some((1024, None)));

        let r3 = "GET /yt/1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(parse_range_header(r3), None);
    }

    #[test]
    fn parses_content_range_total() {
        assert_eq!(
            parse_total_from_content_range("bytes 0-524287/1865368"),
            Some(1865368)
        );
        assert_eq!(parse_total_from_content_range("bytes 0-1/*"), None);
    }
}
