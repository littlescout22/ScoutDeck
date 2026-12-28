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
static VISITOR_DATA_CACHE: OnceLock<RwLock<Option<(String, Instant)>>> = OnceLock::new();

fn visitor_data_store() -> &'static RwLock<Option<(String, Instant)>> {
    VISITOR_DATA_CACHE.get_or_init(|| RwLock::new(None))
}

async fn get_visitor_data(proxy: &ProxyConfig) -> Option<String> {
    if let Some((vd, ts)) = visitor_data_store().read().await.clone() {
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
    *visitor_data_store().write().await = Some((vd.clone(), Instant::now()));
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

pub async fn mark_profile_blocked(profile_name: &str, duration: Duration) {
    if profile_name.is_empty() || profile_name == "CACHE" || profile_name == "none" {
        return;
    }
    blocked_profiles_store()
        .write()
        .await
        .insert(profile_name.to_string(), Instant::now() + duration);
    eprintln!(
        "[ytmusic] blocked profile={profile_name} for {}m",
        duration.as_secs() / 60
    );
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
    tokio::spawn(async move {
        if let Ok(client) = build_fast_client(&proxy, YT_UA) {
            let _ = client
                .head("https://music.youtube.com/generate_204")
                .send()
                .await;
        }
        let _ = get_visitor_data(&proxy).await;
    });
}

/// Fast 2-byte Range preflight right past YouTube's 1 MiB wall (`bytes=1048576-1048577`).
/// Catches IOS/ANDROID/throttled streams that return 206 on 0-512KB but 403 past 1 MiB!
/// Short tracks (<1 MiB) returning 416 fall back to `bytes=0-1`.
pub async fn probe_stream_playable(
    url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
) -> (i32, i64) {
    let Ok(client) = build_fast_client(proxy, user_agent) else {
        return (-1, -1);
    };
    let range_hdr = if cfg!(target_os = "android") {
        "bytes=0-1"
    } else {
        "bytes=1048576-1048577"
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
            if status == 416 {
                let mut fb = client
                    .get(url)
                    .header("Range", "bytes=0-1")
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
    collect_tracks_recursive(&resp, &mut tracks, 25);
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
    collect_web_videos_recursive(&resp, &mut tracks, 20);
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
    if let Ok(liked_val) = liked_res {
        collect_playlists_recursive(&liked_val, &mut out);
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
    if let Some(status) = resp.get("status").and_then(|v| v.as_str()) {
        if !status.eq_ignore_ascii_case("STATUS_SUCCEEDED") {
            anyhow::bail!("YouTube edit_playlist вернул статус: {status}");
        }
    }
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
    if let Some(status) = resp.get("status").and_then(|v| v.as_str()) {
        if !status.eq_ignore_ascii_case("STATUS_SUCCEEDED") {
            anyhow::bail!("YouTube edit_playlist вернул статус: {status}");
        }
    }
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
            if let Some(l) = list_id {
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

pub async fn get_playlist_tracks(
    browse_id: &str,
    cookie: Option<&str>,
    sapisid: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let cache_key = format!("{}|{}", browse_id, cookie.is_some());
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
            collect_tracks_recursive(&resp, &mut tracks, 250);
            let mut cur_tok = extract_continuation_token(&resp);
            for _ in 0..2 {
                let Some(tok) = cur_tok else { break };
                let Ok(next_resp) = yt_browse_continuation(&tok, cookie, sapisid, proxy).await else {
                    break;
                };
                collect_tracks_recursive(&next_resp, &mut tracks, 250);
                cur_tok = extract_continuation_token(&next_resp);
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

async fn resolve_via_innertube_race(
    video_id: &str,
    proxy: &ProxyConfig,
    start_idx: usize,
    prefer_opus: bool,
) -> Option<(String, String, bool, String, bool, i64, i32)> {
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
    let mut proxy_candidates: Vec<(ProxyConfig, bool)> = Vec::with_capacity(3);
    match proxy.mode {
        crate::models::ProxyMode::Warp => {
            #[cfg(target_os = "android")]
            {
                proxy_candidates.push((direct_cfg, true));
                proxy_candidates.push((proxy.clone(), false));
            }
            #[cfg(not(target_os = "android"))]
            {
                proxy_candidates.push((proxy.clone(), false));
                proxy_candidates.push((direct_cfg, true));
            }
        }
        crate::models::ProxyMode::System => {
            proxy_candidates.push((proxy.clone(), false));
            proxy_candidates.push((direct_cfg, true));
            if warp_alive {
                proxy_candidates.push((warp_cfg, false));
            }
        }
        crate::models::ProxyMode::Direct => {
            proxy_candidates.push((direct_cfg, true));
            if warp_alive {
                proxy_candidates.push((warp_cfg, false));
            } else {
                proxy_candidates.push((system_cfg, false));
            }
        }
        crate::models::ProxyMode::Custom => {
            proxy_candidates.push((proxy.clone(), false));
            proxy_candidates.push((direct_cfg, true));
            if warp_alive {
                proxy_candidates.push((warp_cfg, false));
            }
        }
    }

    let mut active_profiles = Vec::new();
    for prof in INNERTUBE_CLIENTS.iter().skip(start_idx) {
        if !is_profile_blocked(prof.name).await {
            active_profiles.push(prof);
        }
    }
    if active_profiles.is_empty() {
        eprintln!("[ytmusic] all InnerTube profiles blocked for {video_id}");
        return None;
    }

    let visitor_data = get_visitor_data(proxy).await;

    for (cand_proxy, is_direct) in proxy_candidates {
        let mut join_set = tokio::task::JoinSet::new();
        for prof in &active_profiles {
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
                    let status = res.status().as_u16() as i32;
                    let dns_tls_ms = t0.elapsed().as_millis() as i64;
                    if !res.status().is_success() {
                        return None;
                    }
                    let val = res.json::<Value>().await.ok()?;
                    if let Some(st) = val.get("playabilityStatus") {
                        let status_str = st.get("status").and_then(|s| s.as_str()).unwrap_or("");
                        if !status_str.is_empty() && !status_str.eq_ignore_ascii_case("OK") {
                            if status_str.eq_ignore_ascii_case("LOGIN_REQUIRED") {
                                mark_profile_blocked(prof_name, Duration::from_secs(600)).await;
                            }
                            return None;
                        }
                    }
                    let (url, is_opus) = extract_best_audio_stream(&val, prefer_opus)?;
                    // Verify stream accepts reads past YouTube's 1 MiB wall (mpv rejects capped URLs with HTTP 403!)
                    let (probe_code, _) = probe_stream_playable(&url, prof_ua, &p_check).await;
                    if probe_code == 403 || probe_code == 401 || probe_code == 410 {
                        return None;
                    }
                    Some((
                        url,
                        prof_ua.to_string(),
                        is_direct,
                        prof_name.to_string(),
                        is_opus,
                        dns_tls_ms,
                        if probe_code > 0 { probe_code } else { status },
                    ))
                });
            }
        }

        while let Some(joined) = join_set.join_next().await {
            if let Ok(Some(hit)) = joined {
                join_set.abort_all();
                return Some(hit);
            }
        }
    }
    None
}

async fn resolve_via_innertube(
    video_id: &str,
    proxy: &ProxyConfig,
    start_idx: usize,
) -> Option<(String, String, bool)> {
    resolve_via_innertube_race(video_id, proxy, start_idx, true)
        .await
        .map(|(u, ua, d, _, _, _, _)| (u, ua, d))
}

#[allow(dead_code)]
pub async fn resolve_via_innertube_only(
    video_id: &str,
    proxy: &ProxyConfig,
) -> Option<(String, String, Option<String>)> {
    resolve_via_innertube(video_id, proxy, 0)
        .await
        .map(|(u, ua, is_direct)| {
            let pb_proxy = if is_direct {
                None
            } else {
                crate::config::mpv_proxy_arg(proxy)
            };
            (u, ua, pb_proxy)
        })
}

pub async fn resolve_stream_detailed(
    video_id: &str,
    proxy: &ProxyConfig,
    prefer_opus: bool,
    start_idx: usize,
) -> anyhow::Result<ResolvedYtStream> {
    // 1. Parallel InnerTube race first (fast path matching Android)
    if let Some((url, ua, is_direct, profile, is_opus, dns_tls_ms, http_status)) =
        resolve_via_innertube_race(video_id, proxy, start_idx, prefer_opus).await
    {
        let playback_proxy = if is_direct {
            Some(String::new())
        } else {
            crate::config::mpv_proxy_arg(proxy)
                .or_else(crate::warp_manager::warp_http_bridge_url)
        };
        return Ok(ResolvedYtStream {
            url,
            ua,
            playback_proxy,
            profile,
            is_opus,
            dns_tls_ms,
            http_status,
        });
    }

    // 2. Desktop reliable fallback: yt-dlp (handles visitorData / VISIONOS / n-sig cleanly when InnerTube hits 1MB 403)
    #[cfg(not(target_os = "android"))]
    {
        if let Some((url, ua, px)) = resolve_via_ytdlp(video_id, proxy).await {
            return Ok(ResolvedYtStream {
                url,
                ua,
                playback_proxy: px,
                profile: "YTDLP".to_string(),
                is_opus: false,
                dns_tls_ms: -1,
                http_status: -1,
            });
        }
    }

    // 3. Piped / Invidious fallback
    if let Ok((url, ua)) = crate::yt_fallback::resolve_stream_fallback(video_id, proxy).await {
        return Ok(ResolvedYtStream {
            url,
            ua,
            playback_proxy: crate::config::mpv_proxy_arg(proxy),
            profile: "FALLBACK".to_string(),
            is_opus: false,
            dns_tls_ms: -1,
            http_status: -1,
        });
    }

    anyhow::bail!("Не удалось получить аудиопоток YouTube Music")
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
async fn resolve_via_ytdlp(
    video_id: &str,
    proxy: &ProxyConfig,
) -> Option<(String, String, Option<String>)> {
    let yt_url = format!("https://music.youtube.com/watch?v={video_id}");
    let ytdlp_bin = crate::config::resolve_tool_bin("yt-dlp");
    let mut proxy_attempts: Vec<Option<String>> = Vec::new();
    match proxy.mode {
        crate::models::ProxyMode::Warp | crate::models::ProxyMode::Custom => {
            if let Some(p) = crate::config::mpv_proxy_arg(proxy).filter(|s| !s.is_empty()) {
                proxy_attempts.push(Some(p));
            }
            // Fallback directly via active VPN/network interface
            proxy_attempts.push(None);
        }
        _ => {
            proxy_attempts.push(crate::config::mpv_proxy_arg(proxy).filter(|s| !s.is_empty()));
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
                    return Some((stream_url.trim().to_string(), ua, p_opt));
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
        if let Some((url, ua, _)) = resolve_via_ytdlp(video_id, proxy).await {
            return Ok((url, ua));
        }
    }
    if let Ok(fb) = crate::yt_fallback::resolve_stream_fallback(video_id, proxy).await {
        return Ok(fb);
    }
    anyhow::bail!("Резервные источники не вернули аудиопоток YouTube Music")
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
