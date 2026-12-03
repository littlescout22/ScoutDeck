use crate::config::build_client;
use crate::models::{ProxyConfig, Source, Track};
use crate::vkmusic;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_sec: Option<f64>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsResult {
    pub synced: bool,
    pub source: String,
    pub lines: Vec<LyricLine>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibItem {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

fn lyrics_cache_dir() -> PathBuf {
    let base = dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("unimusic").join("lyrics")
}

fn lyrics_cache_path(track: &Track) -> PathBuf {
    let src = match track.source {
        Source::Vk => "vk",
        Source::Yt => "yt",
    };
    let mut hasher = Sha1::new();
    hasher.update(src.as_bytes());
    hasher.update(b":");
    hasher.update(track.id.as_bytes());
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    lyrics_cache_dir().join(format!("v2_{src}_{}.json", &hex[..20]))
}

fn has_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn lyrics_has_cyrillic(res: &LyricsResult) -> bool {
    res.lines.iter().any(|l| has_cyrillic(&l.text))
}

fn clean_query_text(s: &str) -> String {
    static BRACKETS_RE: OnceLock<Regex> = OnceLock::new();
    let re = BRACKETS_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[][^\)\]]*(official|video|audio|lyrics|remaster|live|feat\.?|ft\.?|explicit|hd|4k|rus|кавер|cover|full|slowed|reverb|nightcore|remix|edit)[^\)\]]*[\)\]]").unwrap()
    });
    let step1 = re.replace_all(s, " ");
    // Take primary segment before '|' if title has multiple parts
    let primary = step1.split('|').next().unwrap_or(&step1);
    primary.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_title_candidates(raw_title: &str) -> Vec<String> {
    let mut out = Vec::new();
    let primary = clean_query_text(raw_title);
    if !primary.is_empty() {
        out.push(primary.clone());
    }
    for part in raw_title.split('|') {
        let cleaned = clean_query_text(part);
        if cleaned.len() >= 3 && !out.iter().any(|x| x.eq_ignore_ascii_case(&cleaned)) {
            out.push(cleaned);
        }
        for sub in part.split(" - ") {
            let sub_c = clean_query_text(sub);
            if sub_c.len() >= 3 && !out.iter().any(|x| x.eq_ignore_ascii_case(&sub_c)) {
                out.push(sub_c);
            }
        }
    }
    out.truncate(4);
    out
}

fn clean_artist_name(s: &str) -> String {
    let lower = s.trim();
    for sep in [" feat.", " ft.", " & ", ", ", " - Topic"] {
        if let Some(pos) = lower.to_lowercase().find(&sep.to_lowercase()) {
            if pos > 1 {
                return lower[..pos].trim().to_string();
            }
        }
    }
    lower.to_string()
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    static TS_RE: OnceLock<Regex> = OnceLock::new();
    static OFFSET_RE: OnceLock<Regex> = OnceLock::new();
    let ts_re = TS_RE.get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap());
    let offset_re = OFFSET_RE.get_or_init(|| Regex::new(r"(?i)\[offset:\s*([+-]?\d+)\s*\]").unwrap());

    let mut offset_sec = 0.0_f64;
    for raw_line in raw.lines() {
        if let Some(cap) = offset_re.captures(raw_line.trim()) {
            if let Ok(ms) = cap.get(1).map(|m| m.as_str()).unwrap_or("0").parse::<f64>() {
                // Standard LRC: positive offset means lyrics appear earlier (-ms), negative means later (+ms)
                offset_sec = -ms / 1000.0;
            }
        }
    }

    let mut lines: Vec<LyricLine> = Vec::new();
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let caps: Vec<_> = ts_re.captures_iter(trimmed).collect();
        if caps.is_empty() {
            continue;
        }
        let text = ts_re.replace_all(trimmed, "").trim().to_string();
        for cap in caps {
            let mins: f64 = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
            let secs: f64 = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
            let frac_str = cap.get(3).map(|m| m.as_str()).unwrap_or("0");
            let frac: f64 = match frac_str.len() {
                1 => frac_str.parse::<f64>().unwrap_or(0.0) / 10.0,
                2 => frac_str.parse::<f64>().unwrap_or(0.0) / 100.0,
                _ => frac_str.parse::<f64>().unwrap_or(0.0) / 1000.0,
            };
            let t = (mins * 60.0 + secs + frac + offset_sec).max(0.0);
            lines.push(LyricLine {
                time_sec: Some(t),
                text: if text.is_empty() { "♪".to_string() } else { text.clone() },
            });
        }
    }
    lines.sort_by(|a, b| {
        a.time_sec
            .unwrap_or(0.0)
            .partial_cmp(&b.time_sec.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn plain_to_lines(raw: &str) -> Vec<LyricLine> {
    raw.lines()
        .map(|l| LyricLine {
            time_sec: None,
            text: l.trim_end().to_string(),
        })
        .collect()
}

fn pick_best_lrclib_item(items: Vec<LrcLibItem>, target_dur: f64) -> Option<LyricsResult> {
    let best_synced = items
        .iter()
        .filter(|i| i.synced_lyrics.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false))
        .min_by(|a, b| {
            let da = a.duration.map(|d| (d - target_dur).abs()).unwrap_or(999.0);
            let db = b.duration.map(|d| (d - target_dur).abs()).unwrap_or(999.0);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
    if let Some(item) = best_synced {
        if let Some(synced) = &item.synced_lyrics {
            let parsed = parse_lrc(synced);
            if !parsed.is_empty() {
                return Some(LyricsResult {
                    synced: true,
                    source: "LRCLIB (Синхронный)".to_string(),
                    lines: parsed,
                });
            }
        }
    }
    if let Some(item) = items
        .into_iter()
        .find(|i| i.plain_lyrics.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false))
    {
        if let Some(plain) = item.plain_lyrics {
            return Some(LyricsResult {
                synced: false,
                source: "LRCLIB".to_string(),
                lines: plain_to_lines(&plain),
            });
        }
    }
    None
}

async fn search_lrclib_query(
    client: &reqwest::Client,
    q: &str,
    target_dur: f64,
) -> Option<LyricsResult> {
    let resp = client
        .get("https://lrclib.net/api/search")
        .query(&[("q", q)])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let items = resp.json::<Vec<LrcLibItem>>().await.ok()?;
    pick_best_lrclib_item(items, target_dur)
}

async fn fetch_lrclib(track: &Track, proxy: &ProxyConfig) -> Option<LyricsResult> {
    let client = build_client(proxy, "ScoutDeck/2.0 (https://github.com/littlescout)").ok()?;
    let candidates = extract_title_candidates(&track.title);
    let artist = clean_artist_name(&track.artist);
    let target_dur = track.duration as f64;
    let expect_cyrillic = has_cyrillic(&track.title) || has_cyrillic(&track.artist);

    // 1. Exact /api/get with primary cleaned title + artist
    if let Some(title) = candidates.first() {
        let mut params = vec![
            ("track_name", title.clone()),
            ("artist_name", artist.clone()),
        ];
        if track.duration > 0 {
            params.push(("duration", track.duration.to_string()));
        }
        if let Ok(resp) = client.get("https://lrclib.net/api/get").query(&params).send().await {
            if resp.status().is_success() {
                if let Ok(item) = resp.json::<LrcLibItem>().await {
                    if let Some(res) = pick_best_lrclib_item(vec![item], target_dur) {
                        if !expect_cyrillic || lyrics_has_cyrillic(&res) {
                            return Some(res);
                        }
                    }
                }
            }
        }
    }

    // 2. Search artist + primary title
    if let Some(title) = candidates.first() {
        let q = format!("{artist} {title}");
        if let Some(res) = search_lrclib_query(&client, &q, target_dur).await {
            if !expect_cyrillic || lyrics_has_cyrillic(&res) {
                return Some(res);
            }
        }
    }

    // 3. Search by title candidates alone (only accept Cyrillic if track expects Cyrillic)
    for cand in candidates {
        if let Some(res) = search_lrclib_query(&client, &cand, target_dur).await {
            if !expect_cyrillic || lyrics_has_cyrillic(&res) {
                return Some(res);
            }
        }
    }

    None
}

/// Fetches timed YouTube subtitles (captionTracks json3) for YouTube tracks/covers.
async fn fetch_youtube_captions(video_id: &str, proxy: &ProxyConfig) -> Option<LyricsResult> {
    let ua_vr = "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
    let ua_web = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

    let endpoints = [
        (
            "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
            ua_vr,
            json!({
                "context": {
                    "client": {
                        "clientName": "ANDROID_VR",
                        "clientVersion": "1.60.19",
                        "hl": "ru",
                        "gl": "RU"
                    }
                },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
        ),
        (
            "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
            ua_web,
            json!({
                "context": {
                    "client": {
                        "clientName": "WEB",
                        "clientVersion": "2.20250101.00.00",
                        "hl": "ru",
                        "gl": "RU"
                    }
                },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
        ),
    ];

    for (url, ua, body) in endpoints {
        let Ok(client) = build_client(proxy, ua) else { continue };
        let Ok(resp) = client.post(url).json(&body).send().await else { continue };
        let Ok(val) = resp.json::<Value>().await else { continue };

        let Some(tracks) = val
            .get("captions")
            .and_then(|c| c.get("playerCaptionsTracklistRenderer"))
            .and_then(|r| r.get("captionTracks"))
            .and_then(|a| a.as_array())
        else {
            continue;
        };

        if tracks.is_empty() {
            continue;
        }

        let chosen = tracks
            .iter()
            .find(|t| {
                t.get("languageCode").and_then(|l| l.as_str()) == Some("ru")
                    && t.get("kind").and_then(|k| k.as_str()) != Some("asr")
            })
            .or_else(|| {
                tracks
                    .iter()
                    .find(|t| t.get("kind").and_then(|k| k.as_str()) != Some("asr"))
            })
            .or_else(|| {
                tracks
                    .iter()
                    .find(|t| t.get("languageCode").and_then(|l| l.as_str()) == Some("ru"))
            })
            .or_else(|| tracks.first());

        let Some(base_url) = chosen.and_then(|c| c.get("baseUrl")).and_then(|u| u.as_str()) else {
            continue;
        };
        let json3_url = if base_url.contains("fmt=") {
            base_url.to_string()
        } else {
            format!("{base_url}&fmt=json3")
        };

        let Ok(cap_resp) = client.get(&json3_url).send().await else { continue };
        let Ok(cap_json) = cap_resp.json::<Value>().await else { continue };
        let Some(events) = cap_json.get("events").and_then(|e| e.as_array()) else {
            continue;
        };

        let mut lines = Vec::new();
        for ev in events {
            let start_ms = ev.get("tStartMs").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let text = ev
                .get("segs")
                .and_then(|s| s.as_array())
                .map(|segs| {
                    segs.iter()
                        .filter_map(|sg| sg.get("utf8").and_then(|u| u.as_str()))
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default()
                .replace('\n', " ")
                .trim()
                .to_string();
            if text.is_empty() {
                continue;
            }
            lines.push(LyricLine {
                time_sec: Some(start_ms / 1000.0),
                text,
            });
        }

        if !lines.is_empty() {
            return Some(LyricsResult {
                synced: true,
                source: "YouTube Субтитры".to_string(),
                lines,
            });
        }
    }

    None
}

pub async fn search_lyrics_manual(
    query: &str,
    duration_sec: u64,
    proxy: &ProxyConfig,
) -> Result<LyricsResult, String> {
    let client = build_client(proxy, "ScoutDeck/2.0 (https://github.com/littlescout)")
        .map_err(|e| e.to_string())?;
    search_lrclib_query(&client, query.trim(), duration_sec as f64)
        .await
        .ok_or_else(|| format!("По запросу «{query}» текст не найден"))
}

pub async fn get_smart_lyrics(
    track: &Track,
    vk_token: Option<&str>,
    vk_proxy: &ProxyConfig,
    yt_proxy: &ProxyConfig,
) -> Result<LyricsResult, String> {
    let cache_path = lyrics_cache_path(track);
    if let Ok(raw) = fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<LyricsResult>(&raw) {
            if !cached.lines.is_empty() {
                return Ok(cached);
            }
        }
    }

    let lrc_proxy = if matches!(track.source, Source::Yt) {
        yt_proxy
    } else {
        vk_proxy
    };

    // For YouTube tracks, check YouTube captions first if title looks like a cover/video, or try LRCLIB + YT captions
    if track.source == Source::Yt {
        let lower = track.title.to_lowercase();
        let looks_like_cover = lower.contains("кавер")
            || lower.contains("cover")
            || lower.contains("rus")
            || lower.contains("remix");
        if looks_like_cover {
            if let Some(yt_caps) = fetch_youtube_captions(&track.id, yt_proxy).await {
                if let Some(parent) = cache_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(json) = serde_json::to_string(&yt_caps) {
                    let _ = fs::write(&cache_path, json);
                }
                return Ok(yt_caps);
            }
        }
    }

    if let Some(res) = fetch_lrclib(track, lrc_proxy).await {
        if res.synced {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string(&res) {
                let _ = fs::write(&cache_path, json);
            }
            return Ok(res);
        }
        if track.source == Source::Vk {
            if let Some(token) = vk_token {
                if let Ok(vk_text) = vkmusic::get_lyrics(token, &track.id, vk_proxy).await {
                    if !vk_text.trim().is_empty() {
                        let vk_res = LyricsResult {
                            synced: false,
                            source: "VK Музыка".to_string(),
                            lines: plain_to_lines(&vk_text),
                        };
                        if let Some(parent) = cache_path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        if let Ok(json) = serde_json::to_string(&vk_res) {
                            let _ = fs::write(&cache_path, json);
                        }
                        return Ok(vk_res);
                    }
                }
            }
        }
        if let Some(parent) = cache_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&res) {
            let _ = fs::write(&cache_path, json);
        }
        return Ok(res);
    }

    if track.source == Source::Yt {
        if let Some(yt_caps) = fetch_youtube_captions(&track.id, yt_proxy).await {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string(&yt_caps) {
                let _ = fs::write(&cache_path, json);
            }
            return Ok(yt_caps);
        }
    }

    if track.source == Source::Vk {
        if let Some(token) = vk_token {
            let vk_text = vkmusic::get_lyrics(token, &track.id, vk_proxy)
                .await
                .map_err(|e| e.to_string())?;
            let vk_res = LyricsResult {
                synced: false,
                source: "VK Музыка".to_string(),
                lines: plain_to_lines(&vk_text),
            };
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string(&vk_res) {
                let _ = fs::write(&cache_path, json);
            }
            return Ok(vk_res);
        }
    }

    Err("Текст не найден автоматически".to_string())
}
