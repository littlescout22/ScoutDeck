use crate::config::{build_client, build_fast_client};
use crate::models::{Playlist, ProxyConfig, Source, Track};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

pub const YT_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

const SEARCH_CACHE_TTL_SECS: u64 = 300;
const PLAYLIST_CACHE_TTL_SECS: u64 = 180;
const VISITOR_DATA_TTL_SECS: u64 = 1800;

static BLOCKED_PROFILES: OnceLock<RwLock<HashMap<String, Instant>>> = OnceLock::new();
static SEARCH_CACHE: OnceLock<RwLock<HashMap<String, (Vec<Track>, Instant)>>> = OnceLock::new();
static PLAYLIST_CACHE: OnceLock<RwLock<HashMap<String, (Vec<Track>, Instant)>>> = OnceLock::new();
static VISITOR_DATA_CACHE: OnceLock<RwLock<HashMap<String, (String, Instant)>>> = OnceLock::new();

fn visitor_data_store() -> &'static RwLock<HashMap<String, (String, Instant)>> {
    VISITOR_DATA_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn visitor_route_key(proxy: &ProxyConfig) -> String {
    format!("{:?}|{}", proxy.mode, crate::config::effective_proxy_url(proxy).unwrap_or_default())
}

async fn get_visitor_data(proxy: &ProxyConfig) -> Option<String> {
    let route_key = visitor_route_key(proxy);
    if let Some((vd, ts)) = visitor_data_store().read().await.get(&route_key).cloned() {
        if ts.elapsed().as_secs() < VISITOR_DATA_TTL_SECS && !vd.is_empty() {
            return Some(vd);
        }
    }
    let client = build_fast_client(proxy, YT_UA).ok()?;
    let html = client
        .get("https://www.youtube.com/")
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let marker = "\"VISITOR_DATA\":\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let vd = rest[..end].to_string();
    if vd.len() < 10 {
        return None;
    }
    let mut store = visitor_data_store().write().await;
    store.retain(|_, (_, at)| at.elapsed().as_secs() < VISITOR_DATA_TTL_SECS);
    if store.len() >= 16 { store.clear(); }
    store.insert(route_key, (vd.clone(), Instant::now()));
    Some(vd)
}

fn blocked_profiles_store() -> &'static RwLock<HashMap<String, Instant>> {
    BLOCKED_PROFILES.get_or_init(|| RwLock::new(HashMap::new()))
}

fn search_cache_store() -> &'static RwLock<HashMap<String, (Vec<Track>, Instant)>> {
    SEARCH_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn playlist_cache_store() -> &'static RwLock<HashMap<String, (Vec<Track>, Instant)>> {
    PLAYLIST_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn profile_block_key(video_id: &str, proxy: &ProxyConfig, profile: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut route = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", proxy.mode).hash(&mut route);
    crate::config::effective_proxy_url(proxy).hash(&mut route);
    format!("{video_id}|{:x}|{profile}", route.finish())
}

async fn mark_profile_blocked(key: &str, duration: Duration) {
    let mut store = blocked_profiles_store().write().await;
    store.retain(|_, until| *until > Instant::now());
    if store.len() >= 256 { store.clear(); }
    store.insert(key.to_string(), Instant::now() + duration);
}

pub async fn clear_account_caches() {
    playlist_cache_store().write().await.clear();
    search_cache_store().write().await.clear();
    clear_profile_failures().await;
}

pub async fn clear_profile_failures() {
    blocked_profiles_store().write().await.clear();
}

async fn is_profile_blocked(profile_name: &str) -> bool {
    let now = Instant::now();
    let expired = {
        let store = blocked_profiles_store().read().await;
        match store.get(profile_name) {
            Some(&until) if until > now => return true,
            Some(_) => true,
            None => false,
        }
    };
    if expired {
        blocked_profiles_store().write().await.remove(profile_name);
    }
    false
}

/// Pre-warms DNS and TLS connection pool to YouTube Music in the background.
pub fn warm_up_async(proxy: ProxyConfig) {
    tauri::async_runtime::spawn(async move {
        if let Ok(client) = build_fast_client(&proxy, YT_UA) {
            let _ = client
                .head("https://music.youtube.com/generate_204")
                .send()
                .await;
        }
        let _ = get_visitor_data(&proxy).await;
    });
}

/// Validate the same bounded range size used by the playback proxy.
/// A successful two-byte probe does not establish that playback-sized reads work.
pub async fn probe_stream_playable(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
) -> (i32, i64) {
    let Ok(client) = build_fast_client(proxy, user_agent) else {
        return (-1, -1);
    };
    let range_hdr = if cfg!(target_os = "android") {
        "bytes=0-1".to_string()
    } else {
        format!("bytes=1048576-{}", 1048576 + crate::yt_proxy::CHUNK_BYTES - 1)
    };
    let mut req = client
        .get(url)
        .header("Range", range_hdr)
        .header("Accept", "*/*");
    if url.contains("googlevideo.com") && user_agent.starts_with("Mozilla/") {
        req = req
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/");
    }
    let t0 = Instant::now();
    match tokio::time::timeout(Duration::from_millis(2500), req.send()).await {
        Ok(Ok(resp)) => {
            let status = resp.status().as_u16() as i32;
            let ttfb = t0.elapsed().as_millis() as i64;
            let short_file = resp.headers().get("content-range").and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next()).and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|total| total > 0 && total <= 1048576);
            if status == 416 && short_file {
                let mut fb = client
                    .get(url)
                    .header("Range", format!("bytes=0-{}", crate::yt_proxy::CHUNK_BYTES - 1))
                    .header("Accept", "*/*");
                if url.contains("googlevideo.com") && user_agent.starts_with("Mozilla/") {
                    fb = fb
                        .header("Origin", "https://music.youtube.com")
                        .header("Referer", "https://music.youtube.com/");
                }
                if let Ok(Ok(r2)) = tokio::time::timeout(Duration::from_millis(2000), fb.send()).await {
                    return (r2.status().as_u16() as i32, t0.elapsed().as_millis() as i64);
                }
            }
            (status, ttfb)
        }
        _ => (-1, -1),
    }
}

fn build_sapisid_auth(sapisid: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let input = format!("{ts} {sapisid} https://music.youtube.com");
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("SAPISIDHASH {ts}_{hex}")
}

async fn yt_browse(
    browse_id: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Value> {
    let client = build_client(proxy, YT_UA)?;
    let body = json!({
        "context": web_remix_context(),
        "browseId": browse_id
    });

    let mut req = client
        .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body);

    if let Some(c) = cookie.filter(|s| !s.is_empty()) {
        req = req.header("Cookie", c);
        req = req.header("X-Origin", "https://music.youtube.com");
        if let Some(sap) = sapisid.filter(|s| !s.is_empty()) {
            req = req.header("Authorization", build_sapisid_auth(sap));
        }
    }

    Ok(req.send().await?.json().await?)
}

async fn yt_browse_continuation(
    continuation: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Value> {
    let client = build_client(proxy, YT_UA)?;
    let body = json!({
        "context": web_remix_context(),
        "continuation": continuation
    });

    let mut req = client
        .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body);

    if let Some(c) = cookie.filter(|s| !s.is_empty()) {
        req = req.header("Cookie", c);
        req = req.header("X-Origin", "https://music.youtube.com");
        if let Some(sap) = sapisid.filter(|s| !s.is_empty()) {
            req = req.header("Authorization", build_sapisid_auth(sap));
        }
    }

    Ok(req.send().await?.json().await?)
}

fn extract_continuation_token(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(tok) = map
                .get("nextContinuationData")
                .and_then(|d| d.get("continuation"))
                .and_then(|c| c.as_str())
            {
                return Some(tok.to_string());
            }
            if let Some(tok) = map
                .get("continuationCommand")
                .and_then(|d| d.get("token"))
                .and_then(|c| c.as_str())
            {
                return Some(tok.to_string());
            }
            for v in map.values() {
                if let Some(tok) = extract_continuation_token(v) {
                    return Some(tok);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(tok) = extract_continuation_token(v) {
                    return Some(tok);
                }
            }
            None
        }
        _ => None,
    }
}

fn web_remix_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20250219.01.00",
            "hl": "ru",
            "gl": "US"
        }
    })
}

fn parse_duration_str(s: &str) -> u64 {
    let parts: Vec<&str> = s.trim().split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<u64>().unwrap_or(0);
            let sec = parts[1].parse::<u64>().unwrap_or(0);
            m * 60 + sec
        }
        3 => {
            let h = parts[0].parse::<u64>().unwrap_or(0);
            let m = parts[1].parse::<u64>().unwrap_or(0);
            let sec = parts[2].parse::<u64>().unwrap_or(0);
            h * 3600 + m * 60 + sec
        }
        _ => 0,
    }
}

fn extract_runs_text(val: &Value) -> String {
    val.get("runs")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

fn best_thumbnail(val: &Value) -> Option<String> {
    let thumbs = val
        .get("thumbnail")
        .and_then(|t| t.get("musicThumbnailRenderer"))
        .and_then(|m| m.get("thumbnail"))
        .and_then(|t| t.get("thumbnails"))
        .and_then(|a| a.as_array())?;

    thumbs
        .last()
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string())
}

fn parse_yt_renderer(renderer: &Value) -> Option<Track> {
    let video_id = renderer
        .get("playlistItemData")
        .and_then(|p| p.get("videoId"))
        .or_else(|| {
            renderer
                .get("overlay")
                .and_then(|o| o.get("musicItemThumbnailOverlayRenderer"))
                .and_then(|m| m.get("content"))
                .and_then(|c| c.get("musicPlayButtonRenderer"))
                .and_then(|b| b.get("playNavigationEndpoint"))
                .and_then(|e| e.get("watchEndpoint"))
                .and_then(|w| w.get("videoId"))
        })
        .and_then(|v| v.as_str())?
        .to_string();

    let flex = renderer.get("flexColumns").and_then(|f| f.as_array())?;
    let title = flex
        .first()
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(extract_runs_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Без названия".to_string());

    let subtitle_raw = flex
        .get(1)
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(extract_runs_text)
        .unwrap_or_default();

    let sub_parts: Vec<&str> = subtitle_raw.split(" • ").collect();
    let artist = sub_parts
        .first()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube Music".to_string());

    let mut duration = 0;
    if let Some(last) = sub_parts.last() {
        if last.contains(':') {
            duration = parse_duration_str(last);
        }
    }
    if duration == 0 {
        if let Some(fixed) = renderer.get("fixedColumns").and_then(|f| f.as_array()) {
            let dur_str = fixed
                .first()
                .and_then(|c| c.get("musicResponsiveListItemFixedColumnRenderer"))
                .and_then(|r| r.get("text"))
                .map(extract_runs_text)
                .unwrap_or_default();
            duration = parse_duration_str(&dur_str);
        }
    }

    let cover_url = best_thumbnail(renderer);
    let set_video_id = renderer
        .get("playlistItemData")
        .and_then(|p| p.get("playlistSetVideoId"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            renderer
                .get("menu")
                .and_then(|m| m.get("menuRenderer"))
                .and_then(|mr| mr.get("items"))
                .and_then(|arr| arr.as_array())
                .and_then(|items| {
                    items.iter().find_map(|item| {
                        item.get("menuServiceItemRenderer")
                            .and_then(|s| s.get("serviceEndpoint"))
                            .and_then(|e| e.get("playlistEditEndpoint"))
                            .and_then(|pe| pe.get("actions"))
                            .and_then(|a| a.as_array())
                            .and_then(|acts| acts.first())
                            .and_then(|act| act.get("setVideoId"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                })
        });

    Some(Track {
        id: video_id,
        source: Source::Yt,
        title,
        artist,
        album: None,
        duration,
        cover_url,
        stream_url: None,
        liked: false,
        owner_id: None,
        access_key: set_video_id,
    })
}

fn collect_tracks_recursive(val: &Value, out: &mut Vec<Track>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(r) = map.get("musicResponsiveListItemRenderer") {
                if let Some(t) = parse_yt_renderer(r) {
                    if !out.iter().any(|existing| existing.id == t.id) {
                        out.push(t);
                    }
                }
            }
            for v in map.values() {
                collect_tracks_recursive(v, out, limit);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_tracks_recursive(v, out, limit);
            }
        }
        _ => {}
    }
}

fn parse_web_video_renderer(v: &Value) -> Option<Track> {
    let video_id = v.get("videoId").and_then(|s| s.as_str())?.to_string();
    let title = v
        .get("title")
        .map(extract_runs_text)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            v.get("title")
                .and_then(|t| t.get("simpleText"))
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
        })?;
    let artist = v
        .get("ownerText")
        .or_else(|| v.get("shortBylineText"))
        .map(extract_runs_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "YouTube".to_string());
    let dur_str = v
        .get("lengthText")
        .and_then(|l| l.get("simpleText"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    let duration = parse_duration_str(dur_str);
    if duration == 0 {
        // Skip livestreams without duration
        return None;
    }
    let cover_url = v
        .get("thumbnail")
        .and_then(|t| t.get("thumbnails"))
        .and_then(|a| a.as_array())
        .and_then(|a| a.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());

    Some(Track {
        id: video_id,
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
    })
}

fn collect_web_videos_recursive(val: &Value, out: &mut Vec<Track>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(vr) = map.get("videoRenderer") {
                if let Some(t) = parse_web_video_renderer(vr) {
                    if !out.iter().any(|x| x.id == t.id) {
                        out.push(t);
                    }
                }
            }
            for (_, v) in map {
                collect_web_videos_recursive(v, out, limit);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_web_videos_recursive(item, out, limit);
            }
        }
        _ => {}
    }
}

fn normalize_search_text(input: &str) -> String {
    input
        .to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn levenshtein_dist(a: &str, b: &str) -> usize {
    if a == b {
        return 0;
    }
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.is_empty() {
        return b_chars.len();
    }
    if b_chars.is_empty() {
        return a_chars.len();
    }
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];
    for (i, ca) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

pub fn search_relevance_score(query: &str, track: &Track) -> i32 {
    let q = normalize_search_text(query);
    if q.is_empty() {
        return 0;
    }
    let title = normalize_search_text(&track.title);
    let artist = normalize_search_text(&track.artist);
    let combined = format!("{artist} {title}");
    let mut score = 0i32;

    if title == q {
        score += 120;
    } else if title.starts_with(&q) {
        score += 80;
    } else if title.contains(&q) {
        score += 55;
    }

    if artist == q {
        score += 105;
    } else if artist.starts_with(&q) {
        score += 70;
    } else if artist.contains(&q) {
        score += 48;
    }

    if combined.contains(&q) {
        score += 30;
    }

    let haystack_tokens: Vec<&str> = combined.split_whitespace().collect();
    for qt in q.split_whitespace() {
        if haystack_tokens.iter().any(|ht| *ht == qt) {
            score += 24;
        } else if haystack_tokens.iter().any(|ht| ht.starts_with(qt)) {
            score += 15;
        } else {
            let qlen = qt.chars().count();
            if qlen >= 3 {
                let max_ed = if qlen <= 5 { 1 } else { 2 };
                let best_ed = haystack_tokens
                    .iter()
                    .map(|ht| levenshtein_dist(qt, ht))
                    .min()
                    .unwrap_or(max_ed + 1);
                if best_ed <= max_ed {
                    score += if best_ed == 1 { 12 } else { 7 };
                }
            }
        }
    }
    score
}

pub fn rank_tracks_by_query(query: &str, tracks: &mut [Track]) {
    if query.trim().is_empty() || tracks.len() <= 1 {
        return;
    }
    tracks.sort_by_key(|t| std::cmp::Reverse(search_relevance_score(query, t)));
}

fn extract_artist_browse_id(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(r) = map.get("musicResponsiveListItemRenderer") {
                if let Some(bid) = r
                    .get("navigationEndpoint")
                    .and_then(|n| n.get("browseEndpoint"))
                    .and_then(|b| b.get("browseId"))
                    .and_then(|id| id.as_str())
                {
                    if bid.starts_with("UC") {
                        return Some(bid.to_string());
                    }
                }
            }
            for v in map.values() {
                if let Some(bid) = extract_artist_browse_id(v) {
                    return Some(bid);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(bid) = extract_artist_browse_id(v) {
                    return Some(bid);
                }
            }
            None
        }
        _ => None,
    }
}

async fn search_ytm_with_params(
    query: &str,
    params: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let client = build_client(proxy, YT_UA)?;
    let mut body = json!({
        "context": web_remix_context(),
        "query": query
    });
    if let Some(p) = params {
        body["params"] = json!(p);
    }

    let resp: Value = client
        .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body)
        .send()
        .await?
        .json()
        .await?;

    let mut tracks = Vec::new();
    let limit = 60usize;
    collect_tracks_recursive(&resp, &mut tracks, limit);
    if tracks.len() < limit {
        if let Some(tok) = extract_continuation_token(&resp) {
            let cont_body = json!({
                "context": web_remix_context(),
                "continuation": tok
            });
            if let Ok(r) = client
                .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&cont_body)
                .send()
                .await
            {
                if let Ok(cont_json) = r.json::<Value>().await {
                    collect_tracks_recursive(&cont_json, &mut tracks, limit);
                }
            }
        }
    }
    Ok(tracks)
}

async fn search_youtube_web(query: &str, proxy: &ProxyConfig) -> anyhow::Result<Vec<Track>> {
    let client = build_client(proxy, YT_UA)?;
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00",
                "hl": "ru",
                "gl": "RU"
            }
        },
        "query": query
    });
    let resp: Value = client
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&body)
        .send()
        .await?
        .json()
        .await?;
    let mut tracks = Vec::new();
    collect_web_videos_recursive(&resp, &mut tracks, 35);
    Ok(tracks)
}

pub async fn get_artist_tracks(
    artist_name: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let clean = artist_name.trim();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let client = build_client(proxy, YT_UA)?;
    let search_body = json!({
        "context": web_remix_context(),
        "query": clean,
        "params": "EgWKAQIgAWoKEAMQBBAJEAoQBQ%3D%3D"
    });
    let mut tracks = Vec::new();
    if let Ok(r) = client
        .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&search_body)
        .send()
        .await
    {
        if let Ok(val) = r.json::<Value>().await {
            if let Some(bid) = extract_artist_browse_id(&val) {
                if let Ok(br) = yt_browse(&bid, cookie, sapisid, proxy).await {
                    collect_tracks_recursive(&br, &mut tracks, 50);
                }
            }
        }
    }
    if tracks.len() < 12 {
        if let Ok(found) = search_ytm_with_params(clean, Some("EgWKAQIIAWoMEAMQBBAJEAoQBRAV"), proxy).await {
            for t in found {
                if !tracks.iter().any(|x| x.id == t.id) {
                    tracks.push(t);
                }
            }
        }
    }
    rank_tracks_by_query(clean, &mut tracks);
    Ok(tracks)
}

pub async fn get_related_tracks(
    video_id: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
    limit: usize,
) -> anyhow::Result<Vec<Track>> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Ok(Vec::new());
    }
    let client = build_client(proxy, YT_UA)?;
    let body = json!({
        "context": web_remix_context(),
        "videoId": vid,
        "playlistId": format!("RDAMVM{vid}"),
        "isAudioOnly": true
    });
    let mut req = client
        .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body);
    if let Some(c) = cookie.filter(|s| !s.is_empty()) {
        req = req.header("Cookie", c);
        req = req.header("X-Origin", "https://music.youtube.com");
        if let Some(sap) = sapisid.filter(|s| !s.is_empty()) {
            req = req.header("Authorization", build_sapisid_auth(sap));
        }
    }
    let resp: Value = req.send().await?.json().await?;
    let mut tracks = Vec::new();
    collect_next_tracks_recursive(&resp, &mut tracks, limit.max(10) + 1);
    tracks.retain(|t| t.id != vid);
    tracks.truncate(limit.max(1));
    Ok(tracks)
}

pub async fn search(query: &str, proxy: &ProxyConfig) -> anyhow::Result<Vec<Track>> {
    let t0 = Instant::now();
    let cache_key = query.trim().to_lowercase();
    if !cache_key.is_empty() {
        if let Some((cached, ts)) = search_cache_store().read().await.get(&cache_key).cloned() {
            if ts.elapsed().as_secs() < SEARCH_CACHE_TTL_SECS {
                crate::yt_perf::record_search_ms(0);
                return Ok(cached);
            }
        }
    }

    let (songs_res, web_res) = tokio::join!(
        search_ytm_with_params(query, Some("EgWKAQIIAWoMEAMQBBAJEAoQBRAV"), proxy),
        tokio::time::timeout(Duration::from_millis(3500), search_youtube_web(query, proxy))
    );

    let mut merged = Vec::new();
    if let Ok(songs) = songs_res {
        for t in songs {
            if !merged.iter().any(|x: &Track| x.id == t.id) {
                merged.push(t);
            }
        }
    }
    if let Ok(Ok(videos)) = web_res {
        for t in videos {
            if !merged.iter().any(|x: &Track| x.id == t.id) {
                merged.push(t);
            }
        }
    }
    if merged.is_empty() {
        // Fallback to unfiltered YT Music search
        if let Ok(all) = search_ytm_with_params(query, None, proxy).await {
            merged.extend(all);
        }
    }
    if merged.is_empty() {
        if let Ok(fb) = crate::yt_fallback::search_fallback(query, proxy).await {
            merged.extend(fb);
        }
    }
    rank_tracks_by_query(query, &mut merged);

    crate::yt_perf::record_search_ms(t0.elapsed().as_millis() as i64);
    if !merged.is_empty() && !cache_key.is_empty() {
        let mut store = search_cache_store().write().await;
        if store.len() > 64 {
            store.clear();
        }
        store.insert(cache_key, (merged.clone(), Instant::now()));
    }
    Ok(merged)
}

pub async fn get_charts(proxy: &ProxyConfig) -> anyhow::Result<Vec<Track>> {
    let resp = yt_browse("FEmusic_charts", None, None, proxy).await?;
    let mut tracks = Vec::new();
    collect_tracks_recursive(&resp, &mut tracks, 30);
    Ok(tracks)
}

pub async fn get_liked_songs(
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let mut resp = yt_browse("FEmusic_liked_videos", Some(cookie), Some(sapisid), proxy).await?;
    let mut tracks = Vec::new();
    let limit = 250;
    collect_tracks_recursive(&resp, &mut tracks, limit);

    for _ in 0..2 {
        if tracks.len() >= limit {
            break;
        }
        let Some(token) = extract_continuation_token(&resp) else {
            break;
        };
        let Ok(next_resp) = yt_browse_continuation(&token, Some(cookie), Some(sapisid), proxy).await
        else {
            break;
        };
        let prev_len = tracks.len();
        collect_tracks_recursive(&next_resp, &mut tracks, limit);
        if tracks.len() == prev_len {
            break;
        }
        resp = next_resp;
    }

    for t in &mut tracks {
        t.liked = true;
    }
    Ok(tracks)
}

/// Sets native YouTube Music like status (`like/like` or `like/removelike`) so the track
/// appears in or is removed from the user's YouTube Music "Liked Music" library.
pub async fn set_like_status(
    video_id: &str,
    liked: bool,
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<()> {
    let endpoint = if liked {
        "like/like"
    } else {
        "like/removelike"
    };
    let body = json!({
        "context": web_remix_context(),
        "target": {
            "videoId": video_id
        }
    });
    yt_authed_post(endpoint, body, cookie, sapisid, proxy).await?;
    Ok(())
}

fn collect_playlists_recursive(val: &Value, out: &mut Vec<Playlist>) {
    match val {
        Value::Object(map) => {
            if let Some(r) = map.get("musicTwoRowItemRenderer") {
                let nav = r.get("navigationEndpoint");
                let browse_id = nav
                    .and_then(|n| n.get("browseEndpoint"))
                    .and_then(|b| b.get("browseId"))
                    .and_then(|id| id.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        nav.and_then(|n| n.get("watchPlaylistEndpoint"))
                            .and_then(|w| w.get("playlistId"))
                            .and_then(|id| id.as_str())
                            .map(|s| {
                                if s.starts_with("VL") || s.starts_with("RD") {
                                    s.to_string()
                                } else {
                                    format!("VL{s}")
                                }
                            })
                    })
                    .or_else(|| {
                        nav.and_then(|n| n.get("watchEndpoint"))
                            .and_then(|w| w.get("playlistId"))
                            .and_then(|id| id.as_str())
                            .map(|s| {
                                if s.starts_with("VL") || s.starts_with("RD") {
                                    s.to_string()
                                } else {
                                    format!("VL{s}")
                                }
                            })
                    });

                if let Some(bid) = browse_id {
                    if bid.starts_with("VL")
                        || bid.starts_with("FEmusic_liked")
                        || bid.starts_with("RD")
                    {
                        let title = r
                            .get("title")
                            .map(extract_runs_text)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Плейлист".to_string());
                        let subtitle = r
                            .get("subtitle")
                            .map(extract_runs_text)
                            .unwrap_or_else(|| "YouTube Music".to_string());
                        let cover_url = r
                            .get("thumbnailRenderer")
                            .and_then(|t| t.get("musicThumbnailRenderer"))
                            .and_then(|m| m.get("thumbnail"))
                            .and_then(|t| t.get("thumbnails"))
                            .and_then(|a| a.as_array())
                            .and_then(|a| a.last())
                            .and_then(|t| t.get("url"))
                            .and_then(|u| u.as_str())
                            .map(|s| s.to_string());

                        if !out.iter().any(|p| p.id == bid) {
                            out.push(Playlist {
                                id: bid,
                                source: Source::Yt,
                                title,
                                subtitle: format!("YouTube Music • {subtitle}"),
                                cover_url,
                                track_count: None,
                                owner_id: None,
                                access_key: None,
                            });
                        }
                    }
                }
            }
            for v in map.values() {
                collect_playlists_recursive(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_playlists_recursive(v, out);
            }
        }
        _ => {}
    }
}

pub async fn get_home_jams(
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Playlist>> {
    let home_val = yt_browse("FEmusic_home", cookie, sapisid, proxy).await?;
    let mut out = Vec::new();
    collect_playlists_recursive(&home_val, &mut out);

    if out.len() < 8 {
        if let Some(tok) = extract_continuation_token(&home_val) {
            if let Ok(next_val) = yt_browse_continuation(&tok, cookie, sapisid, proxy).await {
                collect_playlists_recursive(&next_val, &mut out);
            }
        }
    }

    // Prioritize generated mixes / jams (RD... / VLRD...) first
    out.sort_by_key(|p| {
        let is_jam = p.id.starts_with("RD") || p.id.starts_with("VLRD");
        if is_jam { 0 } else { 1 }
    });

    Ok(out)
}

pub async fn get_library_playlists(
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Playlist>> {
    let (home_res, liked_res) = tokio::join!(
        yt_browse("FEmusic_home", Some(cookie), Some(sapisid), proxy),
        yt_browse("FEmusic_liked_playlists", Some(cookie), Some(sapisid), proxy)
    );
    let mut out = Vec::new();
    if let Ok(mut page) = liked_res {
        let mut seen = std::collections::HashSet::new();
        loop {
            collect_playlists_recursive(&page, &mut out);
            let Some(token) = extract_continuation_token(&page) else { break; };
            if seen.len() >= 100 || !seen.insert(token.clone()) { break; }
            let Ok(next) = yt_browse_continuation(&token, Some(cookie), Some(sapisid), proxy).await else { break; };
            page = next;
        }
    }
    if let Ok(home_val) = home_res {
        collect_playlists_recursive(&home_val, &mut out);
    }
    Ok(out)
}

pub async fn get_explore_playlists(
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Playlist>> {
    let (home_res, explore_res, charts_res) = tokio::join!(
        yt_browse("FEmusic_home", cookie, sapisid, proxy),
        yt_browse("FEmusic_explore", cookie, sapisid, proxy),
        yt_browse("FEmusic_charts", cookie, sapisid, proxy)
    );
    let mut raw = Vec::new();
    if let Ok(home) = home_res {
        collect_playlists_recursive(&home, &mut raw);
        if let Some(tok) = extract_continuation_token(&home) {
            if let Ok(next_val) = yt_browse_continuation(&tok, cookie, sapisid, proxy).await {
                collect_playlists_recursive(&next_val, &mut raw);
            }
        }
    }
    if let Ok(exp) = explore_res {
        collect_playlists_recursive(&exp, &mut raw);
    }
    if let Ok(ch) = charts_res {
        collect_playlists_recursive(&ch, &mut raw);
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for p in raw {
        let key = p.id.strip_prefix("VL").unwrap_or(&p.id).to_string();
        if seen.insert(key) {
            out.push(p);
        }
    }
    Ok(out)
}

async fn yt_authed_post(
    endpoint: &str,
    body: Value,
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<Value> {
    if cookie.trim().is_empty() || sapisid.trim().is_empty() {
        anyhow::bail!("Требуется вход в YouTube Music (cookie + SAPISID)");
    }
    let client = build_client(proxy, YT_UA)?;
    let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let resp = client
        .post(&url)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-Origin", "https://music.youtube.com")
        .header("Cookie", cookie)
        .header("Authorization", build_sapisid_auth(sapisid))
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        let st = resp.status();
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("YouTube Music API HTTP {st}: {}", text.chars().take(180).collect::<String>());
    }
    Ok(resp.json().await?)
}

pub async fn create_playlist(
    title: &str,
    description: &str,
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<String> {
    let body = json!({
        "context": web_remix_context(),
        "title": title,
        "description": description,
        "privacyStatus": "PRIVATE"
    });
    let resp = yt_authed_post("playlist/create", body, cookie, sapisid, proxy).await?;
    resp.get("playlistId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow::anyhow!("YouTube не вернул playlistId при создании плейлиста"))
}

fn ensure_playlist_edit_succeeded(response: &Value) -> anyhow::Result<()> {
    anyhow::ensure!(response.get("status").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("STATUS_SUCCEEDED")),
        "YouTube не подтвердил изменение плейлиста");
    Ok(())
}

#[cfg(test)] mod playlist_edit_tests {
    #[test] fn missing_or_failed_status_is_not_success() {
        for value in [serde_json::json!({}), serde_json::json!({"error":{}}), serde_json::json!({"status":"STATUS_FAILED"})] {
            assert!(super::ensure_playlist_edit_succeeded(&value).is_err());
        }
        assert!(super::ensure_playlist_edit_succeeded(&serde_json::json!({"status":"STATUS_SUCCEEDED"})).is_ok());
    }
}

pub async fn add_to_playlist(
    playlist_id: &str,
    video_id: &str,
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<()> {
    let clean_pl = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
    let body = json!({
        "context": web_remix_context(),
        "playlistId": clean_pl,
        "actions": [
            {
                "action": "ACTION_ADD_VIDEO",
                "addedVideoId": video_id
            }
        ]
    });
    let resp = yt_authed_post("browse/edit_playlist", body, cookie, sapisid, proxy).await?;
    ensure_playlist_edit_succeeded(&resp)?;
    playlist_cache_store().write().await.clear();
    Ok(())
}

pub async fn remove_from_playlist(
    playlist_id: &str,
    video_id: &str,
    set_video_id: Option<&str>,
    cookie: &str,
    sapisid: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<()> {
    let clean_pl = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
    let mut resolved_set_id = set_video_id.map(|s| s.to_string());
    if resolved_set_id.is_none() {
        let browse_id = format!("VL{clean_pl}");
        if let Ok(tracks) = get_playlist_tracks(&browse_id, Some(cookie), Some(sapisid), proxy).await {
            if let Some(found) = tracks.into_iter().find(|t| t.id == video_id) {
                resolved_set_id = found.access_key;
            }
        }
    }

    let mut action = json!({
        "action": "ACTION_REMOVE_VIDEO",
        "removedVideoId": video_id
    });
    if let Some(svid) = resolved_set_id {
        if let Some(obj) = action.as_object_mut() {
            obj.insert("setVideoId".to_string(), json!(svid));
        }
    }

    let body = json!({
        "context": web_remix_context(),
        "playlistId": clean_pl,
        "actions": [action]
    });
    let resp = yt_authed_post("browse/edit_playlist", body, cookie, sapisid, proxy).await?;
    ensure_playlist_edit_succeeded(&resp)?;
    playlist_cache_store().write().await.clear();
    Ok(())
}

fn collect_next_tracks_recursive(val: &Value, out: &mut Vec<Track>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(r) = map.get("playlistPanelVideoRenderer") {
                if let Some(vid) = r.get("videoId").and_then(|v| v.as_str()) {
                    let title = r
                        .get("title")
                        .map(extract_runs_text)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Без названия".to_string());
                    let artist = r
                        .get("shortBylineText")
                        .or_else(|| r.get("longBylineText"))
                        .map(extract_runs_text)
                        .unwrap_or_else(|| "YouTube Music".to_string());
                    let dur_str = r
                        .get("lengthText")
                        .map(extract_runs_text)
                        .unwrap_or_default();
                    let duration = parse_duration_str(&dur_str);
                    let cover_url = r
                        .get("thumbnail")
                        .and_then(|t| t.get("thumbnails"))
                        .and_then(|a| a.as_array())
                        .and_then(|a| a.last())
                        .and_then(|t| t.get("url"))
                        .and_then(|u| u.as_str())
                        .map(|s| s.to_string());
                    if !out.iter().any(|t| t.id == vid) {
                        out.push(Track {
                            id: vid.to_string(),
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
                }
            }
            for v in map.values() {
                collect_next_tracks_recursive(v, out, limit);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_next_tracks_recursive(v, out, limit);
            }
        }
        _ => {}
    }
}

pub fn parse_yt_playlist_input(input: &str) -> Option<(String, Option<String>)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") || trimmed.contains("list=") {
        let with_scheme = if trimmed.starts_with("http") {
            trimmed.to_string()
        } else {
            format!("https://{trimmed}")
        };
        if let Ok(parsed) = url::Url::parse(&with_scheme) {
            let mut list_id = None;
            let mut vid_id = None;
            for (k, v) in parsed.query_pairs() {
                if k == "list" && !v.is_empty() {
                    list_id = Some(v.into_owned());
                } else if k == "v" && !v.is_empty() {
                    vid_id = Some(v.into_owned());
                }
            }
            if let Some(l) = list_id.filter(|v| v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))) {
                return Some((l, vid_id));
            }
        }
    }
    if trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && trimmed.len() >= 10 {
        return Some((trimmed.to_string(), None));
    }
    None
}

pub async fn import_custom_playlist(
    input: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Playlist> {
    let (list_id, _video_id) = parse_yt_playlist_input(input)
        .ok_or_else(|| anyhow::anyhow!("Некорректная ссылка или ID плейлиста YouTube"))?;
    let browse_id = if list_id.starts_with("VL") || list_id.starts_with("RD") {
        list_id.clone()
    } else {
        format!("VL{list_id}")
    };

    let tracks = get_playlist_tracks(&browse_id, cookie, sapisid, proxy).await?;
    if tracks.is_empty() {
        anyhow::bail!("Плейлист пуст или недоступен");
    }

    let cover_url = tracks.first().and_then(|t| t.cover_url.clone());
    let title = if list_id.starts_with("RD") {
        format!("Джем: {}", tracks.first().map(|t| t.title.as_str()).unwrap_or("YouTube Mix"))
    } else {
        format!("YouTube · {}", &list_id[..list_id.len().min(14)])
    };

    Ok(Playlist {
        id: browse_id,
        source: Source::Yt,
        title,
        subtitle: format!("Импортирован ({} треков)", tracks.len()),
        cover_url,
        track_count: Some(tracks.len() as u32),
        owner_id: None,
        access_key: Some("custom".to_string()),
    })
}

// A playlist page may also contain recommendations and their own continuation.
fn playlist_section(val: &Value) -> Option<&Value> {
    match val {
        Value::Object(map) => map.get("musicPlaylistShelfRenderer")
            .or_else(|| map.get("musicPlaylistShelfContinuation"))
            .or_else(|| map.get("appendContinuationItemsAction"))
            .or_else(|| map.values().find_map(playlist_section)),
        Value::Array(items) => items.iter().find_map(playlist_section),
        _ => None,
    }
}

fn append_playlist_page(val: &Value, out: &mut Vec<Track>) -> Option<String> {
    let section = playlist_section(val).unwrap_or(val);
    if let Some(items) = section.get("contents").or_else(|| section.get("continuationItems"))
        .and_then(Value::as_array).filter(|items| items.iter().any(|i| i.get("musicResponsiveListItemRenderer").is_some()))
    {
        // Repeated songs are distinct playlist entries with their own setVideoId.
        out.extend(items.iter().filter_map(|item| parse_yt_renderer(item.get("musicResponsiveListItemRenderer")?)));
    } else {
        collect_tracks_recursive(section, out, usize::MAX);
    }
    extract_continuation_token(section)
}

pub async fn get_playlist_tracks(
    browse_id: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    use std::hash::{Hash, Hasher};
    let mut account = std::collections::hash_map::DefaultHasher::new();
    cookie.hash(&mut account);
    let cache_key = format!("{}|{}", browse_id, account.finish());
    if !browse_id.starts_with("RD") {
        if let Some((cached, ts)) = playlist_cache_store().read().await.get(&cache_key).cloned() {
            if ts.elapsed().as_secs() < PLAYLIST_CACHE_TTL_SECS {
                return Ok(cached);
            }
        }
    }

    let mut tracks = Vec::new();
    if !browse_id.starts_with("RD") {
        let normalized_id = if browse_id.starts_with("PL") || browse_id.starts_with("OLAK") {
            format!("VL{browse_id}")
        } else {
            browse_id.to_string()
        };
        if let Ok(resp) = yt_browse(&normalized_id, cookie, sapisid, proxy).await {
            let mut next = append_playlist_page(&resp, &mut tracks);
            let mut seen = std::collections::HashSet::new();
            while let Some(token) = next {
                anyhow::ensure!(seen.len() < 500 && seen.insert(token.clone()),
                    "YouTube вернул некорректную пагинацию плейлиста");
                let page = yt_browse_continuation(&token, cookie, sapisid, proxy).await
                    .map_err(|_| anyhow::anyhow!("YouTube не загрузил продолжение плейлиста. Повторите попытку"))?;
                anyhow::ensure!(page.get("error").is_none(), "Ошибка загрузки продолжения плейлиста YouTube");
                next = append_playlist_page(&page, &mut tracks);
            }
            if !tracks.is_empty() {
                let mut store = playlist_cache_store().write().await;
                if store.len() > 48 {
                    store.clear();
                }
                store.insert(cache_key, (tracks.clone(), Instant::now()));
                return Ok(tracks);
            }
        }
    }

    // Fallback to youtubei/v1/next for generated mixes (RD... / RDTMAK...)
    let playlist_id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
    let client = build_client(proxy, YT_UA)?;
    let body = json!({
        "context": web_remix_context(),
        "playlistId": playlist_id
    });
    let mut req = client
        .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body);
    if let Some(c) = cookie.filter(|s| !s.is_empty()) {
        req = req.header("Cookie", c).header("X-Origin", "https://music.youtube.com");
        if let Some(sap) = sapisid.filter(|s| !s.is_empty()) {
            req = req.header("Authorization", build_sapisid_auth(sap));
        }
    }
    let next_resp: Value = req.send().await?.json().await?;
    collect_next_tracks_recursive(&next_resp, &mut tracks, 100);
    Ok(tracks)
}

pub(crate) struct InnerTubeProfile {
    pub name: &'static str,
    pub version: &'static str,
    pub ua: &'static str,
    pub os_name: &'static str,
    pub os_version: &'static str,
    pub android_sdk: Option<u32>,
}

pub(crate) const INNERTUBE_CLIENTS: &[InnerTubeProfile] = &[
    InnerTubeProfile {
        name: "VISIONOS",
        version: "1.02",
        ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        os_name: "visionOS",
        os_version: "26.5",
        android_sdk: None,
    },
    InnerTubeProfile {
        name: "IOS",
        version: "20.10.4",
        ua: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        os_name: "iOS",
        os_version: "18.3.2.22D82",
        android_sdk: None,
    },
    InnerTubeProfile {
        name: "ANDROID",
        version: "20.10.38",
        ua: "com.google.android.youtube/20.10.38 (Linux; U; Android 14; en_US; Pixel 8) gzip",
        os_name: "Android",
        os_version: "14",
        android_sdk: Some(34),
    },
    InnerTubeProfile {
        name: "ANDROID_VR",
        version: "1.60.19",
        ua: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        os_name: "Android",
        os_version: "12L",
        android_sdk: Some(32),
    },
];

#[derive(Debug, Clone)]
pub struct ResolvedYtStream {
    pub url: String,
    pub ua: String,
    pub playback_proxy: Option<String>,
    pub profile: String,
    pub is_opus: bool,
    pub probe_ms: i64,
    pub dns_tls_ms: i64,
    pub http_status: i32,
}

pub(crate) fn extract_best_audio_stream(val: &Value, prefer_opus: bool) -> Option<(String, bool)> {
    let mut best_opus: Option<(u64, String)> = None;
    let mut best_any: Option<(u64, String, bool)> = None;

    if let Some(formats) = val
        .get("streamingData")
        .and_then(|s| s.get("adaptiveFormats"))
        .and_then(|f| f.as_array())
    {
        for fmt in formats {
            let mime = fmt
                .get("mimeType")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !mime.starts_with("audio/") {
                continue;
            }
            if let Some(url) = fmt.get("url").and_then(|u| u.as_str()) {
                let bitrate = fmt.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                let is_opus = mime.contains("opus") || mime.contains("audio/webm");
                if is_opus && best_opus.as_ref().map(|(b, _)| bitrate > *b).unwrap_or(true) {
                    best_opus = Some((bitrate, url.to_string()));
                }
                if best_any.as_ref().map(|(b, _, _)| bitrate > *b).unwrap_or(true) {
                    best_any = Some((bitrate, url.to_string(), is_opus));
                }
            }
        }
    }
    if prefer_opus {
        if let Some((_, u)) = best_opus {
            return Some((u, true));
        }
    }
    if let Some((_, u, is_opus)) = best_any {
        return Some((u, is_opus));
    }
    if let Some(hls) = val
        .get("streamingData")
        .and_then(|s| s.get("hlsManifestUrl"))
        .and_then(|u| u.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some((hls.to_string(), false));
    }
    if let Some(formats) = val
        .get("streamingData")
        .and_then(|s| s.get("formats"))
        .and_then(|f| f.as_array())
    {
        let mut best_fmt: Option<(u64, String)> = None;
        for fmt in formats {
            if let Some(url) = fmt.get("url").and_then(|u| u.as_str()) {
                let bitrate = fmt.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                if best_fmt.as_ref().map(|(b, _)| bitrate > *b).unwrap_or(true) {
                    best_fmt = Some((bitrate, url.to_string()));
                }
            }
        }
        if let Some((_, u)) = best_fmt {
            return Some((u, false));
        }
    }
    None
}

#[allow(dead_code)]
pub(crate) fn extract_best_audio_url(val: &Value) -> Option<String> {
    extract_best_audio_stream(val, true).map(|(u, _)| u)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolveFailure { Unavailable, LoginRequired, Forbidden, Other }

fn playability_failure_tag(status: &str, reason: &str) -> String {
    let reason = reason.trim().trim_end_matches('.').to_lowercase();
    if status == "UNPLAYABLE" && matches!(reason.as_str(),
        "this video is not available" | "video unavailable" | "видео недоступно" | "это видео недоступно") {
        "UNAVAILABLE_VIDEO".into()
    } else { status.to_string() }
}

fn classify_route_failure(statuses: &[String], attempts: usize) -> ResolveFailure {
    if attempts == 0 || statuses.len() != attempts { return ResolveFailure::Other; }
    if statuses.iter().all(|s| s == "UNAVAILABLE_VIDEO") { ResolveFailure::Unavailable }
    else if statuses.iter().all(|s| s == "LOGIN_REQUIRED") { ResolveFailure::LoginRequired }
    else if statuses.iter().all(|s| s == "HTTP_403") { ResolveFailure::Forbidden }
    else { ResolveFailure::Other }
}

async fn resolve_via_innertube_race(
    video_id: &str,
    proxy: &ProxyConfig,
    start_idx: usize,
    prefer_opus: bool,
) -> Result<ResolvedYtStream, ResolveFailure> {
    let endpoints = [
        "https://music.youtube.com/youtubei/v1/player?prettyPrint=false",
        "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
    ];
    let direct_cfg = ProxyConfig {
        mode: crate::models::ProxyMode::Direct,
        url: String::new(),
    };
    let system_cfg = ProxyConfig {
        mode: crate::models::ProxyMode::System,
        url: String::new(),
    };
    let warp_cfg = ProxyConfig {
        mode: crate::models::ProxyMode::Warp,
        url: String::new(),
    };
    let warp_alive = crate::warp_manager::socks_url().is_some();
    let mut proxy_candidates: Vec<ProxyConfig> = Vec::with_capacity(3);
    match proxy.mode {
        crate::models::ProxyMode::Warp => {
            #[cfg(target_os = "android")]
            {
                proxy_candidates.push(direct_cfg);
                proxy_candidates.push(proxy.clone());
            }
            #[cfg(not(target_os = "android"))]
            {
                proxy_candidates.push(proxy.clone());
                proxy_candidates.push(direct_cfg);
            }
        }
        crate::models::ProxyMode::System => {
            proxy_candidates.push(proxy.clone());
            proxy_candidates.push(direct_cfg);
            if warp_alive {
                proxy_candidates.push(warp_cfg);
            }
        }
        crate::models::ProxyMode::Direct => {
            proxy_candidates.push(direct_cfg);
            if warp_alive {
                proxy_candidates.push(warp_cfg);
            } else {
                proxy_candidates.push(system_cfg);
            }
        }
        crate::models::ProxyMode::Custom => {
            proxy_candidates.push(proxy.clone());
            proxy_candidates.push(direct_cfg);
            if warp_alive {
                proxy_candidates.push(warp_cfg);
            }
        }
    }

    let active_profiles: Vec<_> = INNERTUBE_CLIENTS.iter().skip(start_idx).collect();

    let mut last_failure = ResolveFailure::Other;
    for cand_proxy in proxy_candidates {
        let visitor_data = get_visitor_data(&cand_proxy).await;
        let mut join_set = tokio::task::JoinSet::new();
        let statuses = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let mut attempts = 0;
        for prof in &active_profiles {
            let block_key = profile_block_key(video_id, &cand_proxy, prof.name);
            if is_profile_blocked(&block_key).await { continue; }
            let Ok(client) = build_fast_client(&cand_proxy, prof.ua) else {
                continue;
            };
            let mut client_obj = json!({
                "clientName": prof.name,
                "clientVersion": prof.version,
                "osName": prof.os_name,
                "osVersion": prof.os_version,
                "hl": "ru",
                "gl": "US"
            });
            if prof.name == "VISIONOS" {
                client_obj["deviceMake"] = json!("Apple");
                client_obj["deviceModel"] = json!("RealityDevice17,1");
            }
            if let Some(ref vd) = visitor_data {
                client_obj["visitorData"] = json!(vd);
            }
            if let Some(sdk) = prof.android_sdk {
                client_obj["androidSdkVersion"] = json!(sdk);
            }
            let context = json!({ "client": client_obj });
            let body = json!({
                "context": context,
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            });
            let prof_name = prof.name;
            let prof_ua = prof.ua;
            let vd_hdr = visitor_data.clone();
            let cand_proxy_inner = cand_proxy.clone();
            for endpoint in endpoints {
                let c = client.clone();
                let b = body.clone();
                let vd_c = vd_hdr.clone();
                let p_check = cand_proxy_inner.clone();
                let block_key = block_key.clone();
                let statuses = statuses.clone();
                attempts += 1;
                join_set.spawn(async move {
                    let t0 = Instant::now();
                    let mut req = c.post(endpoint).json(&b);
                    if prof_name == "VISIONOS" {
                        req = req
                            .header("X-YouTube-Client-Name", "101")
                            .header("X-YouTube-Client-Version", "1.02");
                    }
                    if let Some(vd) = vd_c {
                        req = req.header("X-Goog-Visitor-Id", vd);
                    }
                    let res = req.send().await.ok()?;
                    let dns_tls_ms = t0.elapsed().as_millis() as i64;
                    if !res.status().is_success() {
                        statuses.lock().unwrap().push(format!("HTTP_{}", res.status().as_u16()));
                        eprintln!("YT_PERF profile={prof_name} route={:?} player_http_status={} action=try_next", p_check.mode, res.status().as_u16());
                        return None;
                    }
                    let val = res.json::<Value>().await.ok()?;
                    if let Some(st) = val.get("playabilityStatus") {
                        let status_str = st.get("status").and_then(|s| s.as_str()).unwrap_or("");
                        if !status_str.is_empty() && !status_str.eq_ignore_ascii_case("OK") {
                            statuses.lock().unwrap().push(playability_failure_tag(status_str, st.get("reason").and_then(Value::as_str).unwrap_or("")));
                            eprintln!("YT_PERF profile={prof_name} route={:?} playability={status_str} action=try_next", p_check.mode);
                            if status_str.eq_ignore_ascii_case("LOGIN_REQUIRED") {
                                // LOGIN_REQUIRED may concern one video or network route.
                                // Never disable this client for the whole library.
                                mark_profile_blocked(&block_key, Duration::from_secs(15)).await;
                            }
                            return None;
                        }
                    }
                    let Some((url, is_opus)) = extract_best_audio_stream(&val, prefer_opus) else {
                        statuses.lock().unwrap().push("NO_STREAM".into());
                        return None;
                    };
                    // Verify stream accepts reads past YouTube's 1 MiB wall (mpv rejects capped URLs with HTTP 403!)
                    let (probe_code, probe_ms) = probe_stream_playable(&url, prof_ua, &p_check).await;
                    if !(200..300).contains(&probe_code) {
                        statuses.lock().unwrap().push(format!("HTTP_{probe_code}"));
                        eprintln!("YT_PERF profile={prof_name} route={:?} http_status={probe_code} probe_ms={probe_ms} action=try_next", p_check.mode);
                        return None;
                    }
                    Some(ResolvedYtStream {
                        url,
                        ua: prof_ua.to_string(),
                        playback_proxy: crate::config::mpv_proxy_arg(&p_check),
                        profile: prof_name.to_string(),
                        is_opus,
                        dns_tls_ms,
                        probe_ms,
                        http_status: probe_code,
                    })
                });
            }
        }

        while let Some(joined) = join_set.join_next().await {
            if let Ok(Some(hit)) = joined {
                join_set.abort_all();
                return Ok(hit);
            }
        }
        let failure = classify_route_failure(&statuses.lock().unwrap(), attempts);
        if failure == ResolveFailure::Unavailable {
            // Every attempted client agrees: do not repeat unavailable videos via tools
            // and turn a track-specific failure into a generic 10-20 second timeout.
            return Err(failure);
        }
        if failure != ResolveFailure::Other { last_failure = failure; }
    }
    Err(last_failure)
}

async fn resolve_via_innertube(
    video_id: &str,
    proxy: &ProxyConfig,
    start_idx: usize,
) -> Option<(String, String, Option<String>)> {
    resolve_via_innertube_race(video_id, proxy, start_idx, true)
        .await
        .ok()
        .map(|r| (r.url, r.ua, r.playback_proxy))
}

#[allow(dead_code)]
pub async fn resolve_via_innertube_only(
    video_id: &str,
    proxy: &ProxyConfig,
) -> Option<(String, String, Option<String>)> {
    resolve_via_innertube(video_id, proxy, 0)
        .await
}

pub async fn resolve_stream_detailed(
    video_id: &str,
    proxy: &ProxyConfig,
    prefer_opus: bool,
    start_idx: usize,
) -> anyhow::Result<ResolvedYtStream> {
    // 1. Parallel InnerTube race first (fast path matching Android)
    let failure = match resolve_via_innertube_race(video_id, proxy, start_idx, prefer_opus).await {
        Ok(resolved) => return Ok(resolved),
        Err(ResolveFailure::Unavailable) => anyhow::bail!("YT_UNAVAILABLE: Этот трек недоступен на YouTube через выбранное подключение. Найдите другую версию."),
        Err(failure) => failure,
    };

    // Validate before returning so playback, retries and prefetch share the same checks.
    #[cfg(not(target_os = "android"))]
    if let Some(stream) = resolve_via_ytdlp(video_id, proxy).await {
        return Ok(stream);
    }

    // 3. Piped / Invidious fallback
    if let Ok((url, ua)) = crate::yt_fallback::resolve_stream_fallback(video_id, proxy).await {
        return Ok(ResolvedYtStream {
            url,
            ua,
            playback_proxy: crate::config::mpv_proxy_arg(proxy),
            profile: "FALLBACK".to_string(),
            is_opus: false,
            probe_ms: -1,
            dns_tls_ms: -1,
            http_status: -1,
        });
    }

    match failure {
        ResolveFailure::LoginRequired => anyhow::bail!("YT_LOGIN_REQUIRED: YouTube требует вход или проверку подключения. Проверьте авторизацию и маршрут YouTube в настройках."),
        ResolveFailure::Forbidden => anyhow::bail!("YouTube отклонил аудиопоток (HTTP 403). Проверьте VPN и авторизацию YouTube."),
        _ => anyhow::bail!("Не удалось получить аудиопоток YouTube Music"),
    }
}

#[allow(dead_code)]
pub async fn resolve_stream_with_route(
    video_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, String, Option<String>)> {
    let res = resolve_stream_detailed(video_id, proxy, true, 0).await?;
    Ok((res.url, res.ua, res.playback_proxy))
}

#[cfg(not(target_os = "android"))]
async fn checked_ytdlp_stream(
    url: &str,
    ua: String,
    playback_proxy: Option<String>,
    proxy: &ProxyConfig,
) -> Option<ResolvedYtStream> {
    let route = crate::proxy_cfg_for_playback(playback_proxy.as_deref(), proxy);
    let (http_status, probe_ms) = probe_stream_playable(url, &ua, &route).await;
    if !(200..300).contains(&http_status) {
        eprintln!(
            "YT_PERF profile=YTDLP route={:?} http_status={http_status} probe_ms={probe_ms} action=try_next",
            route.mode
        );
        return None;
    }
    Some(ResolvedYtStream {
        url: url.to_owned(),
        ua,
        playback_proxy,
        profile: "YTDLP".into(),
        is_opus: false,
        probe_ms,
        dns_tls_ms: -1,
        http_status,
    })
}

#[cfg(not(target_os = "android"))]
async fn resolve_via_ytdlp(
    video_id: &str,
    proxy: &ProxyConfig,
) -> Option<ResolvedYtStream> {
    let yt_url = format!("https://music.youtube.com/watch?v={video_id}");
    let ytdlp_bin = crate::config::resolve_tool_bin("yt-dlp");
    let mut proxy_attempts: Vec<Option<String>> = Vec::new();
    match proxy.mode {
        crate::models::ProxyMode::Warp | crate::models::ProxyMode::Custom => {
            if let Some(p) = crate::config::mpv_proxy_arg(proxy).filter(|s| !s.is_empty()) {
                proxy_attempts.push(Some(p));
            }
            // Fallback directly via active VPN/network interface
            proxy_attempts.push(Some(String::new()));
        }
        _ => {
            proxy_attempts.push(crate::config::mpv_proxy_arg(proxy));
        }
    }

    for p_opt in proxy_attempts {
        let mut cmd = tokio::process::Command::new(&ytdlp_bin);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("-f")
            .arg("bestaudio[protocol^=http]/bestaudio/best")
            .arg("--force-ipv4")
            .arg("--socket-timeout")
            .arg("10")
            .arg("--print")
            .arg("%(url)s")
            .arg("--print")
            .arg("%(http_headers.User-Agent)s")
            .arg("--no-warnings")
            .arg("--no-playlist")
            .kill_on_drop(true);

        if std::path::Path::new("/usr/bin/node").exists() {
            cmd.arg("--js-runtimes").arg("node:/usr/bin/node");
        }
        if let Some(ref p) = p_opt {
            cmd.arg("--proxy").arg(p);
        }
        cmd.arg(&yt_url);

        if let Ok(Ok(out)) =
            tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output()).await
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let mut lines = stdout.lines();
                if let Some(stream_url) = lines.find(|l| l.starts_with("http")) {
                    let ua = lines
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "NA")
                        .unwrap_or(YT_UA)
                        .to_string();
                    if let Some(stream) =
                        checked_ytdlp_stream(stream_url.trim(), ua, p_opt, proxy).await
                    {
                        return Some(stream);
                    }
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
pub async fn resolve_stream_url(
    video_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, String)> {
    // 1. Multi-client InnerTube resolution (works natively on both Android & Desktop)
    if let Some((url, ua, _)) = resolve_via_innertube(video_id, proxy, 0).await {
        return Ok((url, ua));
    }

    // 2. Desktop fallback: yt-dlp with node runtime for ciphered streams
    #[cfg(not(target_os = "android"))]
    {
        let yt_url = format!("https://music.youtube.com/watch?v={video_id}");
        let ytdlp_bin = crate::config::resolve_tool_bin("yt-dlp");

        let mut cmd = tokio::process::Command::new(&ytdlp_bin);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("-f")
            .arg("bestaudio/best")
            .arg("--print")
            .arg("%(url)s")
            .arg("--print")
            .arg("%(http_headers.User-Agent)s")
            .arg("--no-warnings")
            .arg("--no-playlist")
            .kill_on_drop(true);

        if std::path::Path::new("/usr/bin/node").exists() {
            cmd.arg("--js-runtimes").arg("node:/usr/bin/node");
        }

        if let Some(p) = crate::config::mpv_proxy_arg(proxy) {
            if !p.is_empty() {
                cmd.arg("--proxy").arg(p);
            }
        }

        cmd.arg(&yt_url);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);

        if let Ok(Ok(out)) =
            tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output()).await
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let mut lines = stdout.lines();
                if let Some(stream_url) = lines.find(|l| l.starts_with("http")) {
                    let ua = lines
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "NA")
                        .unwrap_or(YT_UA)
                        .to_string();
                    return Ok((stream_url.trim().to_string(), ua));
                }
            }
        }
    }

    if let Ok(fb) = crate::yt_fallback::resolve_stream_fallback(video_id, proxy).await {
        return Ok(fb);
    }

    anyhow::bail!("Не удалось получить аудиопоток YouTube Music (проверьте прокси)")
}

#[allow(dead_code)]
pub async fn resolve_stream_with_route_fallback(
    video_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, String, Option<String>)> {
    let res = resolve_stream_detailed(video_id, proxy, false, 1).await?;
    Ok((res.url, res.ua, res.playback_proxy))
}

#[allow(dead_code)]
pub async fn resolve_stream_url_fallback(
    video_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, String)> {
    if let Some((url, ua, _)) = resolve_via_innertube(video_id, proxy, 1).await {
        return Ok((url, ua));
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(stream) = resolve_via_ytdlp(video_id, proxy).await {
            return Ok((stream.url, stream.ua));
        }
    }
    if let Ok(fb) = crate::yt_fallback::resolve_stream_fallback(video_id, proxy).await {
        return Ok(fb);
    }
    anyhow::bail!("Резервные источники не вернули аудиопоток YouTube Music")
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn probe_uses_playback_sized_range() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let n = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).to_ascii_lowercase().contains("range: bytes=1048576-1572863"));
            socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        });
        let proxy = crate::models::ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() };
        let (status, _) = super::probe_stream_playable(&format!("http://{addr}/test"), "UnitTest", &proxy).await;
        assert_eq!(status, 403);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn login_failure_is_scoped_to_video_and_route() {
        let direct = ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() };
        let custom = ProxyConfig { mode: crate::models::ProxyMode::Custom, url: "socks5h://127.0.0.1:9".into() };
        let failed = super::profile_block_key("test_video_a", &direct, "ANDROID");
        super::mark_profile_blocked(&failed, std::time::Duration::from_secs(15)).await;
        assert!(super::is_profile_blocked(&failed).await);
        assert!(!super::is_profile_blocked(&super::profile_block_key("test_video_b", &direct, "ANDROID")).await);
        assert!(!super::is_profile_blocked(&super::profile_block_key("test_video_a", &custom, "ANDROID")).await);
        super::clear_profile_failures().await;
        assert!(!super::is_profile_blocked(&failed).await);
    }
    use super::*;

    #[test]
    fn playlist_pages_preserve_order_and_duplicates_without_recommendations() {
        let item = |n: usize| json!({"musicResponsiveListItemRenderer": {
            "playlistItemData":{"videoId":format!("v{}", n % 250), "playlistSetVideoId": n.to_string()},
            "flexColumns":[]
        }});
        let mut tracks = Vec::new();
        let first = json!({"musicPlaylistShelfRenderer": {
            "contents": (0..200).map(item).collect::<Vec<_>>(),
            "continuations": [{"nextContinuationData":{"continuation":"page2"}}]
        }, "other":item(555)});
        assert_eq!(append_playlist_page(&first, &mut tracks).as_deref(), Some("page2"));
        let second = json!({"appendContinuationItemsAction":{
            "continuationItems":(200..300).map(item).collect::<Vec<_>>()
        }});
        assert!(append_playlist_page(&second, &mut tracks).is_none());
        assert_eq!(tracks.len(), 300);
        assert_eq!(tracks[250].id, tracks[0].id);
        assert_eq!(tracks[299].access_key.as_deref(), Some("299"));
    }

    #[cfg(not(target_os = "android"))]
    #[tokio::test]
    async fn ytdlp_skips_forbidden_url_and_accepts_next_candidate() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for status in ["403 Forbidden", "206 Partial Content"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let proxy = ProxyConfig::default();
        for path in ["denied", "valid"] {
            let url = format!("{base}/{path}");
            let candidate = checked_ytdlp_stream(&url, YT_UA.into(), Some(String::new()), &proxy).await;
            if path == "denied" {
                assert!(candidate.is_none());
            } else {
                let stream = candidate.unwrap();
                assert_eq!(stream.url, url);
                assert_eq!(stream.http_status, 206);
            }
        }
        server.await.unwrap();
    }

    #[test]
    fn extract_best_audio_url_prefers_highest_bitrate() {
        let val = serde_json::json!({
            "streamingData": {
                "adaptiveFormats": [
                    { "mimeType": "video/mp4; codecs=\"avc1\"", "bitrate": 1200000, "url": "https://example.com/v.mp4" },
                    { "mimeType": "audio/mp4; codecs=\"mp4a\"", "bitrate": 128000, "url": "https://example.com/a128.m4a" },
                    { "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "url": "https://example.com/a160.webm" }
                ]
            }
        });
        assert_eq!(
            extract_best_audio_url(&val).as_deref(),
            Some("https://example.com/a160.webm")
        );
    }

    #[test]
    fn extract_best_audio_stream_respects_prefer_opus() {
        let val = serde_json::json!({
            "streamingData": {
                "adaptiveFormats": [
                    { "mimeType": "audio/mp4; codecs=\"mp4a\"", "bitrate": 192000, "url": "https://example.com/a192.m4a" },
                    { "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 128000, "url": "https://example.com/a128.webm" }
                ]
            }
        });
        assert_eq!(
            extract_best_audio_stream(&val, true),
            Some(("https://example.com/a128.webm".to_string(), true))
        );
        assert_eq!(
            extract_best_audio_stream(&val, false),
            Some(("https://example.com/a192.m4a".to_string(), false))
        );
    }

    #[test]
    fn unanimous_unavailability_is_distinct_from_login_network_and_http_errors() {
        let statuses = |s: &str| vec![s.to_string(); 8];
        assert_eq!(classify_route_failure(&statuses("UNAVAILABLE_VIDEO"), 8), ResolveFailure::Unavailable);
        assert_eq!(classify_route_failure(&statuses("LOGIN_REQUIRED"), 8), ResolveFailure::LoginRequired);
        assert_eq!(classify_route_failure(&statuses("HTTP_403"), 8), ResolveFailure::Forbidden);
        assert_eq!(classify_route_failure(&statuses("UNAVAILABLE_VIDEO"), 9), ResolveFailure::Other);
        assert_eq!(classify_route_failure(&[], 0), ResolveFailure::Other);
        assert_eq!(classify_route_failure(&statuses("UNPLAYABLE"), 8), ResolveFailure::Other);
        assert_eq!(playability_failure_tag("UNPLAYABLE", "Видео недоступно."), "UNAVAILABLE_VIDEO");
        assert_eq!(playability_failure_tag("UNPLAYABLE", "This video is not available"), "UNAVAILABLE_VIDEO");
        assert_eq!(playability_failure_tag("UNPLAYABLE", "This content is not available on this app"), "UNPLAYABLE");
        let mut mixed = statuses("UNAVAILABLE_VIDEO"); mixed[0] = "LOGIN_REQUIRED".into();
        assert_eq!(classify_route_failure(&mixed, 8), ResolveFailure::Other);
    }

    #[test]
    fn visitor_sessions_are_scoped_to_route_and_proxy_endpoint() {
        let a = ProxyConfig { mode: crate::models::ProxyMode::Custom, url: "http://127.0.0.1:10809".into() };
        let b = ProxyConfig { mode: crate::models::ProxyMode::Custom, url: "http://127.0.0.1:2080".into() };
        let direct = ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() };
        assert_eq!(visitor_route_key(&a), visitor_route_key(&a.clone()));
        assert_ne!(visitor_route_key(&a), visitor_route_key(&b));
        assert_ne!(visitor_route_key(&a), visitor_route_key(&direct));
    }

    #[test]
    fn innertube_clients_order_and_fallback_skip() {
        assert_eq!(INNERTUBE_CLIENTS[0].name, "VISIONOS");
        let names: Vec<&str> = INNERTUBE_CLIENTS.iter().map(|c| c.name).collect();
        assert!(names.contains(&"IOS"));
        assert!(names.contains(&"ANDROID"));
        assert!(names.contains(&"ANDROID_VR"));
        assert!(!names.contains(&"TVHTML5_SIMPLY_EMBEDDED_PLAYER"));
        let android = INNERTUBE_CLIENTS.iter().find(|c| c.name == "ANDROID").unwrap();
        assert_eq!(android.version, "20.10.38");
        assert!(INNERTUBE_CLIENTS[1..].len() >= 3);
    }

    #[test]
    fn fuzzy_search_ranking_handles_typos_and_yo() {
        let mk = |id: &str, title: &str, artist: &str| Track {
            id: id.into(),
            source: Source::Yt,
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration: 180,
            cover_url: None,
            stream_url: None,
            liked: false,
            owner_id: None,
            access_key: None,
        };
        let mut tracks = vec![
            mk("1", "Random Mix", "DJ Unknown"),
            mk("2", "Blinding Lights", "The Weeknd"),
            mk("3", "Все идет по плану", "Гражданская оборона"),
        ];
        rank_tracks_by_query("blinding lites weeknd", &mut tracks);
        assert_eq!(tracks[0].id, "2");
        assert!(search_relevance_score("всё идёт", &tracks.iter().find(|t| t.id == "3").unwrap()) > 20);
    }
}
