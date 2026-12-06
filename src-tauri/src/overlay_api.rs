use crate::player::{pick_next_index, pick_prev_index, MpvCmd};
use crate::{emit_snapshot, play_track_at_index, save_config, AppState};
use serde::Serialize;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const OVERLAY_ADDR: &str = "127.0.0.1:17942";

#[derive(Serialize)]
struct OverlayStatus<'a> {
    is_playing: bool,
    is_buffering: bool,
    position: f64,
    duration: f64,
    volume: f64,
    shuffle: bool,
    track: Option<OverlayTrack<'a>>,
}

#[derive(Serialize)]
struct OverlayTrack<'a> {
    id: &'a str,
    title: &'a str,
    artist: &'a str,
    cover_url: Option<&'a str>,
    source: &'a str,
}

pub fn spawn(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::bind(OVERLAY_ADDR).await else {
            eprintln!("[overlay_api] Failed to bind {OVERLAY_ADDR}");
            return;
        };
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                continue;
            };
            let st = state.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("/");

                if method == "OPTIONS" {
                    let resp = "HTTP/1.1 204 No Content\r\n\
                        Access-Control-Allow-Origin: *\r\n\
                        Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
                        Access-Control-Allow-Headers: Content-Type\r\n\
                        Content-Length: 0\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }

                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                let body = match (method, path) {
                    ("GET", "/status") => {
                        let snap = st.snapshot.read().await;
                        let payload = OverlayStatus {
                            is_playing: snap.is_playing,
                            is_buffering: snap.is_buffering,
                            position: snap.position,
                            duration: snap.duration,
                            volume: snap.volume,
                            shuffle: snap.shuffle,
                            track: snap.current_track.as_ref().map(|t| OverlayTrack {
                                id: &t.id,
                                title: &t.title,
                                artist: &t.artist,
                                cover_url: t.cover_url.as_deref(),
                                source: match t.source {
                                    crate::models::Source::Vk => "vk",
                                    crate::models::Source::Yt => "yt",
                                },
                            }),
                        };
                        serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string())
                    }
                    ("POST", "/toggle") => {
                        let is_playing = {
                            let mut snap = st.snapshot.write().await;
                            snap.is_playing = !snap.is_playing;
                            snap.is_playing
                        };
                        st.mpv.send(MpvCmd::SetPause(!is_playing));
                        emit_snapshot(&st).await;
                        r#"{"ok":true}"#.to_string()
                    }
                    ("POST", "/next") => {
                        let next_idx = {
                            let snap = st.snapshot.read().await;
                            pick_next_index(&snap)
                        };
                        if let Some(idx) = next_idx {
                            let _ = play_track_at_index(&st, idx).await;
                        }
                        r#"{"ok":true}"#.to_string()
                    }
                    ("POST", "/prev") => {
                        let pos = st.snapshot.read().await.position;
                        if pos > 4.0 {
                            st.mpv.send(MpvCmd::Seek(0.0));
                        } else {
                            let prev_idx = {
                                let snap = st.snapshot.read().await;
                                pick_prev_index(&snap)
                            };
                            if let Some(idx) = prev_idx {
                                let _ = play_track_at_index(&st, idx).await;
                            }
                        }
                        r#"{"ok":true}"#.to_string()
                    }
                    ("POST", "/seek") => {
                        if let Some(pos) = query_param(query, "pos").and_then(|v| v.parse::<f64>().ok()) {
                            st.mpv.send(MpvCmd::Seek(pos));
                            {
                                let mut snap = st.snapshot.write().await;
                                snap.position = pos;
                            }
                            emit_snapshot(&st).await;
                        }
                        r#"{"ok":true}"#.to_string()
                    }
                    ("POST", "/volume") => {
                        if let Some(val) = query_param(query, "val").and_then(|v| v.parse::<f64>().ok()) {
                            let clamped = val.clamp(0.0, 100.0);
                            st.mpv.send(MpvCmd::SetVolume(clamped));
                            {
                                let mut snap = st.snapshot.write().await;
                                snap.volume = clamped;
                            }
                            {
                                let mut cfg = st.config.write().await;
                                cfg.volume = clamped;
                                let _ = save_config(&cfg);
                            }
                            emit_snapshot(&st).await;
                        }
                        r#"{"ok":true}"#.to_string()
                    }
                    _ => r#"{"error":"not_found"}"#.to_string(),
                };

                let status_line = if body.contains("not_found") {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\n\
                     Content-Type: application/json; charset=utf-8\r\n\
                     Access-Control-Allow-Origin: *\r\n\
                     Content-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v);
            }
        }
    }
    None
}
