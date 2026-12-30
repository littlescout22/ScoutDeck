#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_cache;
#[cfg(target_os = "linux")]
mod audio_focus;
mod config;
mod inhibit;
mod lyrics;
mod models;
mod mpris;
mod player;
mod smart_playlists;
mod tray;
#[cfg(not(target_os = "android"))]
mod updater;
mod vkmusic;
mod warp_manager;
mod yt_fallback;
mod yt_perf;
mod yt_proxy;
mod ytmusic;

use crate::config::{load_config, load_session, mpv_proxy_arg, save_config, save_session, LastSession};
use crate::models::{AppConfig, PlayerSnapshot, Playlist, RepeatMode, Source, Track};
use crate::mpris::{MprisCommand, MprisServer};
use crate::player::{pick_next_index, pick_prev_index, MpvCmd, MpvEngine, PlayerEvent, ShuffleState};
use crate::tray::{TrayHandle, TrayState};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(not(target_os = "android"))]
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tokio::sync::{mpsc, Mutex, RwLock};

const STREAM_CACHE_TTL_SECS: u64 = 1500;

#[derive(Clone)]
struct CachedStreamEntry {
    url: String,
    ua: String,
    proxy: Option<String>,
    profile: String,
    is_opus: bool,
    inserted_at: std::time::Instant,
}

#[derive(Default)]
struct StreamCacheMap(std::collections::HashMap<String, CachedStreamEntry>);

impl StreamCacheMap {
    fn insert(&mut self, id: String, entry: CachedStreamEntry) {
        self.0.retain(|_, v| v.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS);
        if self.0.len() >= 128 && !self.0.contains_key(&id) {
            if let Some(oldest) = self.0.iter().min_by_key(|(_, v)| v.inserted_at).map(|(k, _)| k.clone()) {
                self.0.remove(&oldest);
            }
        }
        self.0.insert(id, entry);
    }

    fn get(&self, id: &str) -> Option<&CachedStreamEntry> {
        self.0.get(id).filter(|v| v.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS)
    }

    fn remove(&mut self, id: &str) { self.0.remove(id); }
    fn clear(&mut self) { self.0.clear(); }
}

struct AppState {
    config: Arc<RwLock<AppConfig>>,
    snapshot: Arc<RwLock<PlayerSnapshot>>,
    recent_tracks: Arc<RwLock<Vec<Track>>>,
    last_playlist: Arc<RwLock<Option<Playlist>>>,
    sleep_deadline: Arc<RwLock<Option<std::time::Instant>>>,
    stream_cache: Arc<RwLock<StreamCacheMap>>,
    caching_in_progress: Arc<Mutex<std::collections::HashSet<String>>>,
    download_queue: Arc<Mutex<Vec<DownloadItem>>>,
    download_notify: Arc<tokio::sync::Notify>,
    shuffle_state: Arc<Mutex<ShuffleState>>,
    has_loaded: AtomicBool,
    focus_pause_generation: AtomicU64,
    vk_auth_generation: AtomicU64,
    yt_auth_generation: AtomicU64,
    play_generation: AtomicU64,
    resolving_generation: AtomicU64,
    mpv: MpvEngine,
    mpris: Arc<Mutex<Option<MprisServer>>>,
    tray: TrayHandle,
    inhibit: Arc<inhibit::SleepInhibitor>,
    warp: Arc<warp_manager::WarpManager>,
    app_handle: AppHandle,
}

#[derive(Clone, Serialize)]
struct PosPayload {
    position: f64,
    duration: f64,
}

#[derive(Debug, Clone, Serialize)]
struct DownloadItem {
    key: String,
    track: Track,
    status: String,
    stage: String,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DownloadQueueSnapshot {
    active: bool,
    total: usize,
    completed: usize,
    failed: usize,
    items: Vec<DownloadItem>,
}

fn build_download_snapshot(items: &[DownloadItem]) -> DownloadQueueSnapshot {
    let total = items.len();
    let completed = items.iter().filter(|i| i.status == "done").count();
    let failed = items.iter().filter(|i| i.status == "error").count();
    let active = items
        .iter()
        .any(|i| i.status == "queued" || i.status == "downloading");
    DownloadQueueSnapshot {
        active,
        total,
        completed,
        failed,
        items: items.to_vec(),
    }
}

async fn emit_download_state(state: &AppState) {
    let snap = {
        let q = state.download_queue.lock().await;
        build_download_snapshot(&q)
    };
    let _ = state.app_handle.emit("download-queue-state", snap);
}

async fn upsert_download_status(
    queue: &Arc<Mutex<Vec<DownloadItem>>>,
    app: &AppHandle,
    key: &str,
    track: &Track,
    status: &str,
    stage: &str,
    error: Option<String>,
) {
    let snap = {
        let mut q = queue.lock().await;
        if let Some(existing) = q.iter_mut().find(|i| i.key == key) {
            existing.status = status.to_string();
            existing.stage = stage.to_string();
            existing.error = error;
        } else {
            q.push(DownloadItem {
                key: key.to_string(),
                track: track.clone(),
                status: status.to_string(),
                stage: stage.to_string(),
                error,
            });
        }
        build_download_snapshot(&q)
    };
    let _ = app.emit("download-queue-state", snap);
}

async fn persist_session_now(state: &AppState) {
    let snap = state.snapshot.read().await;
    let recent = state.recent_tracks.read().await;
    let last_pl = state.last_playlist.read().await;
    let mut sess = LastSession {
        queue: snap.queue.clone(),
        queue_index: snap.queue_index,
        position: snap.position,
        shuffle: snap.shuffle,
        repeat: Some(snap.repeat),
        recent_tracks: recent.clone(),
        last_playlist: last_pl.clone(),
    };
    for t in sess.queue.iter_mut().chain(sess.recent_tracks.iter_mut()) {
        // Signed URLs and loopback ports don't survive a new session.
        t.stream_url = None;
    }
    drop(last_pl);
    drop(recent);
    drop(snap);
    let _ = save_session(&sess);
}

#[derive(Serialize)]
struct HomeData {
    vk_my: Vec<Track>,
    vk_recs: Vec<Track>,
    yt_liked: Vec<Track>,
    yt_charts: Vec<Track>,
    yt_jams: Vec<Playlist>,
    vk_logged_in: bool,
    yt_logged_in: bool,
    vk_error: Option<String>,
}

fn eq_preset_bands(id: &str) -> Vec<f64> {
    match id {
        "spotify-bass" => vec![6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0],
        "spotify-loud" => vec![4.0, 3.0, 1.0, 0.0, -1.0, 0.0, 1.0, 3.0, 4.0, 4.0],
        "apple-vocal" => vec![-2.0, -1.0, 0.0, 2.0, 4.0, 5.0, 4.0, 3.0, 1.0, 0.0],
        "apple-acoustic" => vec![2.0, 2.0, 1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0, 1.0],
        "apple-night" => vec![3.0, 2.0, 1.0, 0.0, -1.0, -1.0, 0.0, 1.0, 2.0, 2.0],
        "yandex-rock" => vec![4.0, 3.0, 1.0, -1.0, -2.0, 0.0, 2.0, 4.0, 5.0, 5.0],
        "yandex-rap" => vec![5.0, 5.0, 3.0, 1.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0],
        "yt-club" => vec![5.0, 4.0, 2.0, 0.0, -1.0, 1.0, 3.0, 4.0, 4.0, 3.0],
        "sc-lofi" => vec![3.0, 4.0, 2.0, 1.0, 0.0, -1.0, -2.0, -3.0, -4.0, -5.0],
        "vk-dance" => vec![4.0, 4.0, 2.0, 0.0, 0.0, 1.0, 3.0, 4.0, 4.0, 2.0],
        "tidal-hifi" => vec![1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 3.0, 3.0],
        "deep-bass" => vec![8.0, 7.0, 5.0, 2.0, 0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
        "pop" => vec![-1.0, 1.0, 3.0, 4.0, 3.0, 0.0, -1.0, 1.0, 2.0, 3.0],
        "jazz" => vec![3.0, 2.0, 1.0, 2.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0],
        "classic" => vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -2.0, -2.0, -2.0, -3.0],
        "metal" => vec![4.0, 3.0, 0.0, -2.0, -3.0, -1.0, 2.0, 4.0, 5.0, 4.0],
        "speech" => vec![-4.0, -3.0, -1.0, 2.0, 4.0, 5.0, 4.0, 2.0, 0.0, -2.0],
        _ => vec![0.0; 10],
    }
}

async fn emit_snapshot(state: &AppState) {
    let cfg = state.config.read().await.clone();
    let snap = state.snapshot.read().await.clone();
    let _ = state.app_handle.emit("player-state", &snap);

    let title = snap
        .current_track
        .as_ref()
        .map(|t| format!("{} — {}", t.artist, t.title))
        .unwrap_or_default();
    let source_label = snap
        .current_track
        .as_ref()
        .map(|t| match t.source {
            Source::Vk => "VK".to_string(),
            Source::Yt => "YouTube".to_string(),
        })
        .unwrap_or_default();
    let repeat_label = match snap.repeat {
        RepeatMode::Off => "Выкл",
        RepeatMode::All => "Все",
        RepeatMode::One => "Один трек",
    }
    .to_string();

    state.tray.update(TrayState {
        title,
        source_label,
        is_playing: snap.wants_playback,
        shuffle: snap.shuffle,
        repeat_label,
        volume: snap.volume,
        sleep_minutes: snap.sleep_remaining_sec.map(|s| s.div_ceil(60)).unwrap_or(0),
        eq_preset: cfg.eq_preset,
    });

    let latest = state.snapshot.clone();
    let inhib = state.inhibit.clone();
    tauri::async_runtime::spawn(async move {
        let playing = latest.read().await.is_playing;
        inhib.set_inhibited(playing).await;
    });

    if let Some(m) = state.mpris.lock().await.as_ref() {
        m.notify_changed().await;
    }
}

fn proxy_cfg_for_playback(
    playback_proxy: Option<&str>,
    fallback: &crate::models::ProxyConfig,
) -> crate::models::ProxyConfig {
    match playback_proxy {
        Some("") => crate::models::ProxyConfig {
            mode: crate::models::ProxyMode::Direct,
            url: String::new(),
        },
        Some(url) => crate::models::ProxyConfig {
            mode: crate::models::ProxyMode::Custom,
            url: url.to_string(),
        },
        None => fallback.clone(),
    }
}

async fn play_track_at_index(state: &AppState, index: usize) -> Result<(), String> {
    play_track_at_index_if_generation(state, index, None).await
}

async fn play_track_at_index_if_generation(state: &AppState, index: usize, expected: Option<u64>) -> Result<(), String> {
    if !state.mpv.available() {
        return Err("Нет соединения с mpv. Перезапустите ScoutDeck".into());
    }
    let my_gen;
    let mut track = {
        let mut snap = state.snapshot.write().await;
        if expected.is_some_and(|generation| state.play_generation.load(Ordering::SeqCst) != generation) { return Ok(()); }
        if index >= snap.queue.len() {
            return Err("Индекс вне очереди".into());
        }
        my_gen = state.play_generation.fetch_add(1, Ordering::SeqCst) + 1;
        state.resolving_generation.store(my_gen, Ordering::SeqCst);
        snap.wants_playback = true;
        snap.audio_codec = None;
        snap.audio_bitrate_kbps = None;
        if state.has_loaded.swap(false, Ordering::SeqCst) {
            state.mpv.send(MpvCmd::Stop);
        }
        snap.queue_index = Some(index);
        snap.position = 0.0;
        snap.duration = snap.queue[index].duration as f64;
        snap.is_playing = false;
        snap.is_buffering = true;
        snap.current_track = Some(snap.queue[index].clone());
        snap.queue[index].clone()
    };
    {
        let mut sh = state.shuffle_state.lock().await;
        sh.record_played(&track.id);
    }
    if track.source == Source::Yt {
        yt_perf::start(&track.id, my_gen);
    }
    emit_snapshot(state).await;

    let cfg = state.config.read().await.clone();

    let local_cached = audio_cache::get_cached_track_path(&track);

    let resolve_res: Result<(String, Option<String>, Option<String>, bool), String> =
        if let Some(path) = local_cached {
            if track.source == Source::Yt {
                yt_perf::mark_stream_resolved(my_gen, 0, true, "CACHE", "offline");
            }
            Ok((path.to_string_lossy().into_owned(), None, None, true))
        } else {
            let res: Result<(String, Option<String>, Option<String>), String> = match track.source
            {
                Source::Vk => async {
                    let url = if let Some(u) = track.stream_url.clone().filter(|s| !s.is_empty()) {
                        u
                    } else {
                        let token = cfg
                            .vk_token
                            .as_deref()
                            .ok_or_else(|| "Войдите в VK Музыку".to_string())?;
                        vkmusic::resolve_track_url(token, &track, &cfg.proxies.vk)
                            .await
                            .map_err(|e| e.to_string())?
                    };
                    Ok((
                        url,
                        mpv_proxy_arg(&cfg.proxies.vk),
                        Some(vkmusic::user_agent(&ensure_vk_token(state).await?).to_string()),
                    ))
                }
                .await,
                Source::Yt => async {
                    let t_resolve = std::time::Instant::now();
                    let cached = {
                        let cache = state.stream_cache.read().await;
                        cache.get(&track.id).and_then(|e| {
                            if e.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS {
                                Some(e.clone())
                            } else {
                                None
                            }
                        })
                    };

                    let mut chosen: Option<(String, String, Option<String>, String, bool)> = None;
                    if let Some(hit) = cached {
                        let elapsed = t_resolve.elapsed().as_millis() as i64;
                        let mode = if hit.is_opus { "opus" } else { "direct" };
                        yt_perf::mark_stream_resolved(my_gen, elapsed, true, "CACHE", mode);
                        let probe_proxy = proxy_cfg_for_playback(hit.proxy.as_deref(), &cfg.proxies.yt);
                        let (probe_status, probe_ttfb) = if hit.inserted_at.elapsed().as_secs() < 90 {
                            // The resolver already tested this route. mpv errors invalidate it.
                            (0, -1)
                        } else {
                            ytmusic::probe_stream_playable(&hit.url, &hit.ua, &probe_proxy).await
                        };
                        yt_perf::record_network(my_gen, -1, probe_ttfb, probe_status);
                        if probe_status != 0 && !(200..300).contains(&probe_status) {
                            state.stream_cache.write().await.remove(&track.id);
                            yt_perf::bump_retry(my_gen, &format!("cached_http_{probe_status}"));
                        } else {
                            chosen = Some((hit.url, hit.ua, hit.proxy, hit.profile, hit.is_opus));
                        }
                    }

                    if chosen.is_none() {
                        let t_net = std::time::Instant::now();
                        let final_res = match resolve_yt_stream_smart_detailed(
                            &state.app_handle,
                            &track.id,
                            &cfg.proxies.yt,
                            true,
                        )
                        .await
                        {
                            Ok(r) => r,
                            Err(e) => {
                                let msg = e.to_string();
                                yt_perf::finish_with_error(my_gen, &msg);
                                return Err(msg);
                            }
                        };
                        let elapsed = t_net.elapsed().as_millis() as i64;
                        let mode = if final_res.is_opus { "opus" } else { "direct" };
                        yt_perf::mark_stream_resolved(
                            my_gen,
                            elapsed,
                            false,
                            &final_res.profile,
                            mode,
                        );
                        yt_perf::record_network(
                            my_gen,
                            final_res.dns_tls_ms,
                            final_res.probe_ms,
                            final_res.http_status,
                        );

                        if state.play_generation.load(Ordering::SeqCst) != my_gen {
                            return Err("Запуск отменён".into());
                        }
                        state.stream_cache.write().await.insert(
                            track.id.clone(),
                            CachedStreamEntry {
                                url: final_res.url.clone(),
                                ua: final_res.ua.clone(),
                                proxy: final_res.playback_proxy.clone(),
                                profile: final_res.profile.clone(),
                                is_opus: final_res.is_opus,
                                inserted_at: std::time::Instant::now(),
                            },
                        );
                        chosen = Some((
                            final_res.url,
                            final_res.ua,
                            final_res.playback_proxy,
                            final_res.profile,
                            final_res.is_opus,
                        ));
                    }

                    let (url, ua, playback_proxy, _, _) =
                        chosen.ok_or_else(|| "Не удалось получить поток YouTube Music".to_string())?;
                    #[cfg(not(target_os = "android"))]
                    let (final_url, final_proxy) = if url.contains("googlevideo.com") {
                        let up_cfg = proxy_cfg_for_playback(playback_proxy.as_deref(), &cfg.proxies.yt);
                        match yt_proxy::register_stream(url.clone(), ua.clone(), up_cfg).await {
                            Ok(local_url) => (local_url, Some(String::new())),
                            Err(_) => (url, playback_proxy),
                        }
                    } else {
                        (url, playback_proxy)
                    };
                    #[cfg(target_os = "android")]
                    let (final_url, final_proxy) = (url, playback_proxy);
                    Ok((final_url, final_proxy, Some(ua)))
                }
                .await,
            };
            res.map(|(u, p, a)| (u, p, a, false))
        };

    if state.play_generation.load(Ordering::SeqCst) != my_gen {
        return Ok(());
    }

    let (stream_url, proxy, ua, is_local_file) = match resolve_res {
        Ok(v) => v,
        Err(e) => {
            let _ = state.resolving_generation.compare_exchange(
                my_gen,
                0,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            {
                let mut snap = state.snapshot.write().await;
                if state.play_generation.load(Ordering::SeqCst) != my_gen {
                    return Ok(());
                }
                snap.wants_playback = false;
                snap.is_buffering = false;
                snap.is_playing = false;
            }
            emit_snapshot(state).await;
            return Err(e);
        }
    };

    if !is_local_file {
        track.stream_url = Some(stream_url.clone());
    }
    let track_for_cache = track.clone();
    let current_track_id = track.id.clone();
    let url_for_cache = stream_url.clone();
    let ua_for_cache = ua.clone().unwrap_or_else(|| "Mozilla/5.0".to_string());
    {
        let mut rec = state.recent_tracks.write().await;
        if state.play_generation.load(Ordering::SeqCst) != my_gen { return Ok(()); }
        rec.retain(|t| t.id != track.id);
        rec.insert(0, track.clone());
        rec.truncate(16);
    }
    {
        let mut snap = state.snapshot.write().await;
        if state.play_generation.load(Ordering::SeqCst) != my_gen {
            return Ok(());
        }
        snap.current_track = Some(track);
        snap.is_playing = false;
        snap.is_buffering = true;
        if let Some(i) = snap.queue_index {
            if i == index {
                if let Some(q) = snap.queue.get_mut(i) {
                    if !is_local_file {
                        q.stream_url = Some(stream_url.clone());
                    }
                }
            }
        }
        state.has_loaded.store(true, Ordering::SeqCst);
        state.resolving_generation.store(0, Ordering::SeqCst);
        state.mpv.send(MpvCmd::SetMetadata {
            title: track_for_cache.title.clone(),
            artist: track_for_cache.artist.clone(),
            cover_url: track_for_cache.cover_url.clone(),
        });
        yt_perf::mark_load(my_gen);
        state.mpv.send(MpvCmd::Load {
            start_position: 0.0,
            generation: my_gen,
            paused: !snap.wants_playback,
            url: stream_url,
            proxy,
            user_agent: ua,
        });
    }
    emit_snapshot(state).await;
    persist_session_now(state).await;

    if !is_local_file && cfg.cache_tracks {
        let key = audio_cache::track_cache_key(&track_for_cache);
        let in_prog = state.caching_in_progress.clone();
        let dl_queue = state.download_queue.clone();
        let proxy_cfg = match track_for_cache.source {
            Source::Vk => cfg.proxies.vk.clone(),
            Source::Yt => cfg.proxies.yt.clone(),
        };
        let max_mb = cfg.cache_max_mb;
        let app_for_cache = state.app_handle.clone();
        tauri::async_runtime::spawn(async move {
            let current = app_for_cache.state::<Arc<AppState>>();
            for _ in 0..40 {
                if current.play_generation.load(Ordering::SeqCst) != my_gen { return; }
                if current.snapshot.read().await.is_playing { break; }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            if !current.snapshot.read().await.is_playing { return; }
            {
                let mut guard = in_prog.lock().await;
                if !guard.insert(key.clone()) {
                    return;
                }
            }
            upsert_download_status(
                &dl_queue,
                &app_for_cache,
                &key,
                &track_for_cache,
                "downloading",
                "Авто-кэш (Opus)...",
                None,
            )
            .await;
            match audio_cache::cache_track_opus(
                &track_for_cache,
                &url_for_cache,
                &ua_for_cache,
                &proxy_cfg,
                max_mb,
            )
            .await
            {
                Ok(_) => {
                    upsert_download_status(
                        &dl_queue,
                        &app_for_cache,
                        &key,
                        &track_for_cache,
                        "done",
                        "Готово",
                        None,
                    )
                    .await;
                    let _ = app_for_cache.emit(
                        "track-cached",
                        serde_json::json!({ "id": track_for_cache.id, "cached": true }),
                    );
                }
                Err(e) => {
                    let err_msg = e.to_string();
                    eprintln!("[audio_cache] Ошибка кэширования {}: {err_msg}", track_for_cache.title);
                    upsert_download_status(
                        &dl_queue,
                        &app_for_cache,
                        &key,
                        &track_for_cache,
                        "error",
                        "Ошибка",
                        Some(err_msg),
                    )
                    .await;
                }
            }
            in_prog.lock().await.remove(&key);
        });
    }

    // Pre-fetch next 2 YouTube tracks in background for instant transitions
    let next_yt_ids: Vec<String> = {
        let snap = state.snapshot.read().await;
        let sh = state.shuffle_state.lock().await;
        let first_opt = if snap.shuffle {
            sh.peek_next(&snap.queue, snap.queue_index.unwrap_or(0), snap.repeat)
        } else {
            pick_next_index(&snap)
        };
        let mut ids = Vec::new();
        if let Some(first) = first_opt {
            for offset in 0..if snap.shuffle { 1 } else { 2 } {
                if offset == 0 && cfg.cache_tracks { continue; }
                if first + offset >= snap.queue.len() && snap.repeat != RepeatMode::All { break; }
                let idx = (first + offset) % snap.queue.len().max(1);
                if let Some(t) = snap.queue.get(idx) {
                    if t.source == Source::Yt && t.id != current_track_id && !audio_cache::is_track_cached(t) && !ids.contains(&t.id) {
                        ids.push(t.id.clone());
                    }
                }
            }
        }
        ids
    };
    let app_for_prefetch = state.app_handle.clone();
    for nid in next_yt_ids {
        let cache_arc = state.stream_cache.clone();
        let yt_proxy = cfg.proxies.yt.clone();
        let app_ref = app_for_prefetch.clone();
        tauri::async_runtime::spawn(async move {
            // Wait 1.5s so current track gets full startup bandwidth (Android parity)
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            if app_ref.state::<Arc<AppState>>().play_generation.load(Ordering::SeqCst) != my_gen {
                return;
            }
            let already = cache_arc
                .read()
                .await
                .get(&nid)
                .map(|e| e.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS)
                .unwrap_or(false);
            if !already {
                if let Ok(res) = ytmusic::resolve_stream_detailed(&nid, &yt_proxy, true, 0).await {
                    if app_ref.state::<Arc<AppState>>().play_generation.load(Ordering::SeqCst) != my_gen {
                        return;
                    }
                    cache_arc.write().await.insert(
                        nid,
                        CachedStreamEntry {
                            url: res.url,
                            ua: res.ua,
                            proxy: res.playback_proxy,
                            profile: res.profile,
                            is_opus: res.is_opus,
                            inserted_at: std::time::Instant::now(),
                        },
                    );
                }
            }
        });
    }

    // Pre-download the immediate next YouTube track to Opus only when auto-caching is enabled
    let next_yt_track: Option<Track> = if cfg.cache_tracks {
        let snap = state.snapshot.read().await;
        let sh = state.shuffle_state.lock().await;
        let next_idx = if snap.shuffle {
            sh.peek_next(&snap.queue, snap.queue_index.unwrap_or(0), snap.repeat)
        } else {
            pick_next_index(&snap)
        };
        next_idx
            .and_then(|idx| snap.queue.get(idx).cloned())
            .filter(|t| {
                t.source == Source::Yt
                    && t.id != current_track_id
                    && !audio_cache::is_track_cached(t)
            })
    } else {
        None
    };
    if let Some(next_t) = next_yt_track {
        let snap_arc = state.snapshot.clone();
        let gen_arc = my_gen;
        let cache_arc = state.stream_cache.clone();
        let in_prog = state.caching_in_progress.clone();
        let dl_queue = state.download_queue.clone();
        let app_for_pre = state.app_handle.clone();
        let yt_proxy = cfg.proxies.yt.clone();
        let max_mb = cfg.cache_max_mb;
        let pre_key = audio_cache::track_cache_key(&next_t);
        let state_gen_ref = state.app_handle.state::<Arc<AppState>>().inner().clone();

        tauri::async_runtime::spawn(async move {
            // Wait until current track finishes initial buffering (or max 2.5s) so we don't steal bandwidth at startup
            for _ in 0..10 {
                if state_gen_ref.play_generation.load(Ordering::SeqCst) != gen_arc {
                    return;
                }
                let buffering = snap_arc.read().await.is_buffering;
                if !buffering {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            if state_gen_ref.play_generation.load(Ordering::SeqCst) != gen_arc {
                return;
            }
            {
                let mut guard = in_prog.lock().await;
                if !guard.insert(pre_key.clone()) {
                    return;
                }
            }
            let cached_url = {
                let cache = cache_arc.read().await;
                cache.get(&next_t.id).and_then(|e| {
                    if e.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS {
                        Some((e.url.clone(), e.ua.clone(), e.proxy.clone()))
                    } else {
                        None
                    }
                })
            };
            let resolved = if let Some(hit) = cached_url {
                Ok(hit)
            } else {
                match ytmusic::resolve_stream_detailed(&next_t.id, &yt_proxy, true, 0).await {
                    Ok(r) => {
                        if state_gen_ref.play_generation.load(Ordering::SeqCst) != gen_arc {
                            in_prog.lock().await.remove(&pre_key);
                            return;
                        }
                        cache_arc.write().await.insert(
                            next_t.id.clone(),
                            CachedStreamEntry {
                                url: r.url.clone(),
                                ua: r.ua.clone(),
                                proxy: r.playback_proxy.clone(),
                                profile: r.profile,
                                is_opus: r.is_opus,
                                inserted_at: std::time::Instant::now(),
                            },
                        );
                        Ok((r.url, r.ua, r.playback_proxy))
                    }
                    Err(e) => Err(e),
                }
            };
            if let Ok((u, ua, route)) = resolved {
                let yt_proxy = proxy_cfg_for_playback(route.as_deref(), &yt_proxy);
                upsert_download_status(
                    &dl_queue,
                    &app_for_pre,
                    &pre_key,
                    &next_t,
                    "downloading",
                    "Предзагрузка (Opus)...",
                    None,
                )
                .await;
                match audio_cache::cache_track_opus(&next_t, &u, &ua, &yt_proxy, max_mb).await {
                    Ok(_) => {
                        upsert_download_status(
                            &dl_queue,
                            &app_for_pre,
                            &pre_key,
                            &next_t,
                            "done",
                            "Готово",
                            None,
                        )
                        .await;
                        let _ = app_for_pre.emit(
                            "track-cached",
                            serde_json::json!({ "id": next_t.id, "cached": true }),
                        );
                    }
                    Err(e) => {
                        upsert_download_status(
                            &dl_queue,
                            &app_for_pre,
                            &pre_key,
                            &next_t,
                            "error",
                            "Ошибка",
                            Some(e.to_string()),
                        )
                        .await;
                    }
                }
            }
            in_prog.lock().await.remove(&pre_key);
        });
    }

    Ok(())
}

#[tauri::command]
async fn get_config(state: State<'_, Arc<AppState>>) -> Result<AppConfig, String> {
    Ok(state.config.read().await.clone())
}

#[tauri::command]
async fn get_warp_status(
    state: State<'_, Arc<AppState>>,
) -> Result<warp_manager::WarpStatus, String> {
    Ok(state.warp.get_status().await)
}

#[tauri::command]
async fn get_warp_logs(state: State<'_, Arc<AppState>>) -> Result<Vec<String>, String> {
    Ok(state.warp.get_logs())
}

#[tauri::command]
async fn reset_warp_config(
    state: State<'_, Arc<AppState>>,
) -> Result<warp_manager::WarpStatus, String> {
    state.warp.reset_config(Some(&state.app_handle)).await?;
    {
        let mut cfg = state.config.write().await;
        cfg.warp_profile = None;
        let _ = save_config(&cfg);
    }
    Ok(state.warp.get_status().await)
}

#[tauri::command]
async fn reconnect_warp(
    state: State<'_, Arc<AppState>>,
) -> Result<warp_manager::WarpStatus, String> {
    state.warp.stop(Some(&state.app_handle)).await;
    let fallback_proxy = {
        let mut cfg = state.config.write().await;
        cfg.warp_profile = None;
        let _ = save_config(&cfg);
        let url = cfg.proxies.yt.url.trim().to_string();
        if url.is_empty() { None } else { Some(url) }
    };
    state.stream_cache.write().await.clear();
    if let Ok(Some(new_prof)) = state
        .warp
        .ensure_running(
            Some(&state.app_handle),
            fallback_proxy.as_deref(),
            None,
        )
        .await
    {
        let mut cfg = state.config.write().await;
        cfg.warp_profile = Some(new_prof);
        let _ = save_config(&cfg);
    }
    Ok(state.warp.get_status().await)
}

#[tauri::command]
async fn save_app_config(
    mut new_cfg: AppConfig,
    state: State<'_, Arc<AppState>>,
) -> Result<warp_manager::WarpStatus, String> {
    state.mpv.send(MpvCmd::SetAf {
        bands: new_cfg.eq_bands.clone(),
        normalize: new_cfg.normalize_audio,
    });
    if !new_cfg.pause_on_external_audio {
        state.focus_pause_generation.store(0, Ordering::SeqCst);
    }
    audio_cache::set_offline_dir_override(new_cfg.offline_dir.as_deref());
    let saved_prof = new_cfg.warp_profile.clone();
    let route_changed = {
        let mut cfg = state.config.write().await;
        // Playlist commands may have updated these after the settings screen opened.
        new_cfg.custom_yt_playlists.clone_from(&cfg.custom_yt_playlists);
        new_cfg.saved_yt_playlist_id.clone_from(&cfg.saved_yt_playlist_id);
        new_cfg.vk_token.clone_from(&cfg.vk_token);
        new_cfg.vk_cookie.clone_from(&cfg.vk_cookie);
        new_cfg.vk_user_id = cfg.vk_user_id;
        new_cfg.yt_cookie.clone_from(&cfg.yt_cookie);
        new_cfg.yt_sapisid.clone_from(&cfg.yt_sapisid);
        let changed = cfg.proxies.yt.mode != new_cfg.proxies.yt.mode
            || cfg.proxies.yt.url != new_cfg.proxies.yt.url;
        save_config(&new_cfg).map_err(|e| e.to_string())?;
        *cfg = new_cfg.clone();
        changed
    };
    if !route_changed {
        return Ok(state.warp.get_status().await);
    }
    state.stream_cache.write().await.clear();

    if new_cfg.proxies.yt.mode == crate::models::ProxyMode::Warp {
        let fb = crate::config::normalize_proxy_url(&new_cfg.proxies.yt.url);
        if let Some(working_prof) = state
            .warp
            .ensure_running(Some(&state.app_handle), fb.as_deref(), saved_prof.as_ref())
            .await?
        {
            let mut cfg = state.config.write().await;
            cfg.warp_profile = Some(working_prof);
            let _ = save_config(&cfg);
        }
    } else {
        state.warp.stop(Some(&state.app_handle)).await;
        if new_cfg.proxies.yt.mode == crate::models::ProxyMode::Custom
            && new_cfg
                .proxies
                .yt
                .url
                .trim()
                .to_ascii_lowercase()
                .starts_with("vless://")
        {
            let msg = crate::yt_fallback::configure_vless_proxy(&new_cfg.proxies.yt.url).await?;
            return Ok(warp_manager::WarpStatus {
                state: "connected".to_string(),
                message: msg,
            });
        }
    }

    Ok(state.warp.get_status().await)
}

#[tauri::command]
async fn setup_kde_hotkeys(enable: bool, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let apps_dir = dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("applications");
    if !cfg!(target_os = "linux") { return Err("Нужна KDE Plasma".into()); }
    if enable && std::process::Command::new("qdbus6").arg("--version").output().is_err() {
        return Err("Для горячих клавиш нужен qdbus6".into());
    }
    std::fs::create_dir_all(&apps_dir).map_err(|e| e.to_string())?;

    let shortcuts = [
        (
            "unimusic-playpause.desktop",
            "ScoutDeck: Play/Pause",
            "qdbus6 org.mpris.MediaPlayer2.unimusic /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player.PlayPause",
            "Ctrl+Alt+Space",
        ),
        (
            "unimusic-next.desktop",
            "ScoutDeck: Next Track",
            "qdbus6 org.mpris.MediaPlayer2.unimusic /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player.Next",
            "Ctrl+Alt+Right",
        ),
        (
            "unimusic-prev.desktop",
            "ScoutDeck: Previous Track",
            "qdbus6 org.mpris.MediaPlayer2.unimusic /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player.Previous",
            "Ctrl+Alt+Left",
        ),
    ];

    for (file, name, exec_cmd, key) in shortcuts {
        let desktop_path = apps_dir.join(file);
        if enable {
            let content = format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={exec_cmd}\nNoDisplay=true\n"
            );
            std::fs::write(&desktop_path, content).map_err(|e| e.to_string())?;
            let status = std::process::Command::new("kwriteconfig6")
                .args([
                    "--file",
                    "kglobalshortcutsrc",
                    "--group",
                    "services",
                    "--group",
                    file,
                    "--key",
                    "_launch",
                    &format!("{key},none,{name}"),
                ])
                .status().map_err(|e| e.to_string())?;
            if !status.success() { return Err("Ошибка записи настроек KDE".into()); }
        } else {
            let _ = std::fs::remove_file(&desktop_path);
            let status = std::process::Command::new("kwriteconfig6")
                .args([
                    "--file",
                    "kglobalshortcutsrc",
                    "--group",
                    "services",
                    "--group",
                    file,
                    "--key",
                    "_launch",
                    "--delete",
                ])
                .status().map_err(|e| e.to_string())?;
            if !status.success() { return Err("Ошибка записи настроек KDE".into()); }
        }
    }

    let status = std::process::Command::new("kbuildsycoca6").status().map_err(|e| e.to_string())?;
    if !status.success() { return Err("Ошибка записи настроек KDE".into()); }

    {
        let mut cfg = state.config.write().await;
        cfg.global_hotkeys = enable;
        let _ = save_config(&cfg);
    }
    Ok(())
}

#[tauri::command]
async fn clear_stream_cache(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.stream_cache.write().await.clear();
    ytmusic::clear_profile_failures().await;
    Ok(())
}

#[tauri::command]
async fn enqueue_track(track: Track, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut snap = state.snapshot.write().await;
        snap.queue.push(track);
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn enqueue_next(track: Track, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut snap = state.snapshot.write().await;
        if let Some(cur_idx) = snap.queue_index {
            let insert_at = (cur_idx + 1).min(snap.queue.len());
            if snap.shuffle {
                state.shuffle_state.lock().await.prioritize(&track.id);
            }
            snap.queue.insert(insert_at, track);
        } else {
            snap.queue.push(track);
        }
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn reorder_queue(
    from: usize,
    to: usize,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    {
        let mut snap = state.snapshot.write().await;
        let len = snap.queue.len();
        if from >= len || to >= len || from == to {
            return Ok(());
        }
        let item = snap.queue.remove(from);
        snap.queue.insert(to, item);
        if let Some(cur) = snap.queue_index {
            snap.queue_index = Some(if cur == from {
                to
            } else if from < cur && cur <= to {
                cur - 1
            } else if to <= cur && cur < from {
                cur + 1
            } else {
                cur
            });
        }
    }
    emit_snapshot(&state).await;
    persist_session_now(&state).await;
    Ok(())
}

#[tauri::command]
async fn remove_from_queue(index: usize, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut snap = state.snapshot.write().await;
        if snap.queue_index == Some(index) {
            return Err("Сначала переключите текущий трек".into());
        }
        if index < snap.queue.len() {
            snap.queue.remove(index);
            if snap.queue.is_empty() {
                snap.queue_index = None;
            } else if let Some(cur_idx) = snap.queue_index {
                if index < cur_idx {
                    snap.queue_index = Some(cur_idx - 1);
                }
            }
        }
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn clear_queue(keep_current: bool, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let (new_queue, cur_id) = {
        let mut snap = state.snapshot.write().await;
        if keep_current {
            if let Some(cur_idx) = snap.queue_index {
                if let Some(cur_track) = snap.queue.get(cur_idx).cloned() {
                    snap.queue = vec![cur_track];
                    snap.queue_index = Some(0);
                } else {
                    snap.queue.clear();
                    snap.queue_index = None;
                }
            } else {
                snap.queue.clear();
                snap.queue_index = None;
            }
        } else {
            snap.queue.clear();
            snap.queue_index = None;
        }
        (
            snap.queue.clone(),
            snap.current_track.as_ref().map(|t| t.id.clone()),
        )
    };
    state
        .shuffle_state
        .lock()
        .await
        .reset_with_current(&new_queue, cur_id.as_deref());
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn get_recent(state: State<'_, Arc<AppState>>) -> Result<Vec<Track>, String> {
    Ok(state.recent_tracks.read().await.clone())
}

#[tauri::command]
async fn get_last_playlist(state: State<'_, Arc<AppState>>) -> Result<Option<Playlist>, String> {
    let mut last = state.last_playlist.read().await.clone();
    if let Some(pl) = last.as_mut().filter(|p| p.access_key.as_deref() == Some("local")) {
        let Some(local) = get_local_playlists().await?.into_iter().find(|p| p.id == pl.id) else {
            return Ok(None);
        };
        pl.title = local.title;
        pl.cover_url = local.cover_url;
        pl.track_count = Some(local.tracks.len() as u32);
    }
    Ok(last)
}

#[tauri::command]
async fn set_sleep_timer(minutes: u64, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut dl = state.sleep_deadline.write().await;
        if minutes == 0 {
            *dl = None;
        } else {
            *dl = Some(std::time::Instant::now() + std::time::Duration::from_secs(minutes * 60));
        }
    }
    {
        let mut snap = state.snapshot.write().await;
        snap.sleep_remaining_sec = if minutes == 0 { None } else { Some(minutes * 60) };
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[derive(Serialize)]
struct AudioCacheStats {
    count: usize,
    total_bytes: u64,
}

#[tauri::command]
async fn get_audio_cache_stats() -> Result<AudioCacheStats, String> {
    let (count, total_bytes) = audio_cache::get_cache_stats();
    Ok(AudioCacheStats { count, total_bytes })
}

#[tauri::command]
async fn get_offline_tracks() -> Result<Vec<Track>, String> {
    Ok(audio_cache::get_offline_tracks())
}

#[tauri::command]
async fn get_offline_dir() -> Result<String, String> {
    let dir = audio_cache::tracks_cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir.to_string_lossy().into_owned())
}

#[tauri::command]
async fn open_offline_folder() -> Result<(), String> {
    let dir = audio_cache::tracks_cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    let res = std::process::Command::new("explorer").arg(&dir).spawn();
    #[cfg(target_os = "macos")]
    let res = std::process::Command::new("open").arg(&dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let res = std::process::Command::new("xdg-open").arg(&dir).spawn();
    res.map_err(|e| format!("Не удалось открыть папку: {e}"))?;
    Ok(())
}

#[tauri::command]
async fn get_offline_playlists() -> Result<Vec<audio_cache::OfflinePlaylist>, String> {
    audio_cache::get_offline_playlists().map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_offline_playlist(playlist: Playlist) -> Result<bool, String> {
    audio_cache::remove_offline_playlist(&playlist).map_err(|e| e.to_string())
}

async fn resolve_and_cache_track(state: &AppState, track: &Track) -> Result<bool, String> {
    if audio_cache::is_track_cached(track) {
        let _ = state.app_handle.emit(
            "track-cached",
            serde_json::json!({ "id": track.id, "cached": true }),
        );
        return Ok(true);
    }

    let key = audio_cache::track_cache_key(track);
    let wait_started = std::time::Instant::now();
    loop {
        let acquired = state.caching_in_progress.lock().await.insert(key.clone());
        if acquired { break; }
        if audio_cache::is_track_cached(track) { return Ok(true); }
        if wait_started.elapsed().as_secs() >= 600 { return Err("Трек ещё загружается. Повторите позже".into()); }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    let cfg = state.config.read().await.clone();
    let res: Result<(), String> = async {
        let (url, ua, proxy_cfg) = match track.source {
            Source::Vk => {
                let u = if let Some(u) = track.stream_url.clone().filter(|s| !s.is_empty()) {
                    u
                } else {
                    let token = ensure_vk_token(state).await?;
                    vkmusic::resolve_track_url(&token, track, &cfg.proxies.vk)
                        .await
                        .map_err(|e| e.to_string())?
                };
                (u, vkmusic::user_agent(&ensure_vk_token(state).await?).to_string(), cfg.proxies.vk.clone())
            }
            Source::Yt => {
                let cached = {
                    let cache = state.stream_cache.read().await;
                    cache.get(&track.id).and_then(|e| {
                        if e.inserted_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS {
                            Some((e.url.clone(), e.ua.clone(), e.proxy.clone()))
                        } else {
                            None
                        }
                    })
                };
                let cached = if let Some(hit) = cached {
                    let route = proxy_cfg_for_playback(hit.2.as_deref(), &cfg.proxies.yt);
                    let (status, _) = ytmusic::probe_stream_playable(&hit.0, &hit.1, &route).await;
                    if (200..300).contains(&status) { Some(hit) }
                    else { state.stream_cache.write().await.remove(&track.id); None }
                } else { None };
                let (u, ua, route) = if let Some(hit) = cached {
                    hit
                } else {
                    let r = ytmusic::resolve_stream_detailed(&track.id, &cfg.proxies.yt, true, 0)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.stream_cache.write().await.insert(
                        track.id.clone(),
                        CachedStreamEntry {
                            url: r.url.clone(),
                            ua: r.ua.clone(),
                            proxy: r.playback_proxy.clone(),
                            profile: r.profile,
                            is_opus: r.is_opus,
                            inserted_at: std::time::Instant::now(),
                        },
                    );
                    (r.url, r.ua, r.playback_proxy)
                };
                (u, ua, proxy_cfg_for_playback(route.as_deref(), &cfg.proxies.yt))
            }
        };

        audio_cache::cache_track_opus(track, &url, &ua, &proxy_cfg, cfg.cache_max_mb)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    .await;

    state.caching_in_progress.lock().await.remove(&key);
    if res.is_err() && track.source == Source::Yt { state.stream_cache.write().await.remove(&track.id); }
    res?;
    let _ = state.app_handle.emit(
        "track-cached",
        serde_json::json!({ "id": track.id, "cached": true }),
    );
    Ok(true)
}

async fn enqueue_tracks_internal(state: &AppState, tracks: Vec<Track>) -> usize {
    let mut added = 0usize;
    {
        let mut q = state.download_queue.lock().await;
        for track in tracks {
            if audio_cache::is_track_cached(&track) {
                continue;
            }
            let key = audio_cache::track_cache_key(&track);
            if let Some(existing) = q.iter_mut().find(|i| i.key == key) {
                if existing.status == "error" || existing.status == "done" {
                    existing.status = "queued".to_string();
                    existing.stage = "В очереди".to_string();
                    existing.error = None;
                    added += 1;
                }
                continue;
            }
            q.push(DownloadItem {
                key,
                track,
                status: "queued".to_string(),
                stage: "В очереди".to_string(),
                error: None,
            });
            added += 1;
        }
    }
    if added > 0 {
        emit_download_state(state).await;
        state.download_notify.notify_one();
    }
    added
}

#[tauri::command]
async fn save_playlist_offline(
    playlist: Playlist,
    tracks: Vec<Track>,
    state: State<'_, Arc<AppState>>,
) -> Result<usize, String> {
    audio_cache::save_offline_playlist(playlist, tracks.clone()).map_err(|e| e.to_string())?;
    Ok(enqueue_tracks_internal(&state, tracks).await)
}

#[tauri::command]
async fn get_download_queue(
    state: State<'_, Arc<AppState>>,
) -> Result<DownloadQueueSnapshot, String> {
    let q = state.download_queue.lock().await;
    Ok(build_download_snapshot(&q))
}

#[tauri::command]
async fn enqueue_downloads(
    tracks: Vec<Track>,
    state: State<'_, Arc<AppState>>,
) -> Result<usize, String> {
    Ok(enqueue_tracks_internal(&state, tracks).await)
}

#[tauri::command]
async fn cancel_pending_downloads(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut q = state.download_queue.lock().await;
        q.retain(|i| i.status != "queued");
    }
    emit_download_state(&state).await;
    Ok(())
}

#[tauri::command]
async fn clear_finished_downloads(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut q = state.download_queue.lock().await;
        q.retain(|i| i.status == "queued" || i.status == "downloading");
    }
    emit_download_state(&state).await;
    Ok(())
}

#[tauri::command]
async fn retry_failed_downloads(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let mut changed = false;
    {
        let mut q = state.download_queue.lock().await;
        for item in q.iter_mut() {
            if item.status == "error" {
                item.status = "queued".to_string();
                item.stage = "В очереди".to_string();
                item.error = None;
                changed = true;
            }
        }
    }
    if changed {
        emit_download_state(&state).await;
        state.download_notify.notify_one();
    }
    Ok(())
}

#[tauri::command]
async fn clear_audio_cache() -> Result<usize, String> {
    audio_cache::clear_cache().map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_cached_tracks(tracks: Vec<Track>) -> Result<Vec<String>, String> {
    let ids = tracks
        .into_iter()
        .filter(audio_cache::is_track_cached)
        .map(|t| t.id)
        .collect();
    Ok(ids)
}

#[tauri::command]
async fn cache_track_now(track: Track, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let key = audio_cache::track_cache_key(&track);
    upsert_download_status(
        &state.download_queue,
        &state.app_handle,
        &key,
        &track,
        "downloading",
        "Скачивание и Opus...",
        None,
    )
    .await;
    match resolve_and_cache_track(&state, &track).await {
        Ok(ok) => {
            upsert_download_status(
                &state.download_queue,
                &state.app_handle,
                &key,
                &track,
                "done",
                "Готово",
                None,
            )
            .await;
            Ok(ok)
        }
        Err(e) => {
            upsert_download_status(
                &state.download_queue,
                &state.app_handle,
                &key,
                &track,
                "error",
                "Ошибка",
                Some(e.clone()),
            )
            .await;
            Err(e)
        }
    }
}

#[tauri::command]
async fn uncache_track(track: Track, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let removed = audio_cache::remove_cached_track(&track).map_err(|e| e.to_string())?;
    let _ = state.app_handle.emit(
        "track-cached",
        serde_json::json!({ "id": track.id, "cached": false }),
    );
    Ok(removed)
}

#[tauri::command]
async fn get_smart_lyrics(
    track: Track,
    state: State<'_, Arc<AppState>>,
) -> Result<lyrics::LyricsResult, String> {
    let cfg = state.config.read().await.clone();
    let vk_token = if track.source == Source::Vk {
        ensure_vk_token(&state).await.ok()
    } else {
        cfg.vk_token.clone()
    };
    lyrics::get_smart_lyrics(&track, vk_token.as_deref(), &cfg.proxies.vk, &cfg.proxies.yt).await
}

#[tauri::command]
async fn search_lyrics_manual(
    query: String,
    duration: u64,
    state: State<'_, Arc<AppState>>,
) -> Result<lyrics::LyricsResult, String> {
    let cfg = state.config.read().await.clone();
    lyrics::search_lyrics_manual(&query, duration, &cfg.proxies.yt).await
}

#[tauri::command]
async fn get_vk_lyrics(track_id: String, state: State<'_, Arc<AppState>>) -> Result<String, String> {
    let token = ensure_vk_token(&state).await?;
    let proxy = state.config.read().await.proxies.vk.clone();
    vkmusic::get_lyrics(&token, &track_id, &proxy)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_snapshot(state: State<'_, Arc<AppState>>) -> Result<PlayerSnapshot, String> {
    Ok(state.snapshot.read().await.clone())
}

#[tauri::command]
async fn play_queue(
    tracks: Vec<Track>,
    start_index: usize,
    playlist: Option<Playlist>,
    shuffle: Option<bool>,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    if tracks.is_empty() || start_index >= tracks.len() {
        return Err("Индекс вне очереди".into());
    }
    let start_id = tracks.get(start_index).map(|t| t.id.clone());
    {
        let mut sh = state.shuffle_state.lock().await;
        sh.reset_with_current(&tracks, start_id.as_deref());
    }
    {
        let mut snap = state.snapshot.write().await;
        if let Some(enabled) = shuffle {
            snap.shuffle = enabled;
            if snap.repeat == RepeatMode::One {
                snap.repeat = RepeatMode::Off;
            }
        }
        snap.queue = tracks;
    }
    if playlist.is_some() {
        *state.last_playlist.write().await = playlist;
    }
    play_track_at_index(&state, start_index).await
}

#[tauri::command]
async fn toggle_play(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    set_playback(&state, None).await
}

async fn set_playback(state: &AppState, desired: Option<bool>) -> Result<(), String> {
    state.focus_pause_generation.store(0, Ordering::SeqCst);
    let mut s = state.snapshot.write().await;
    let play = desired.unwrap_or(!s.wants_playback);
    if !state.has_loaded.load(Ordering::SeqCst)
        && state.resolving_generation.load(Ordering::SeqCst) == 0 && play
    {
        let idx = s.queue_index;
        drop(s);
        if let Some(i) = idx {
            return play_track_at_index(state, i).await;
        }
        return Ok(());
    }
    s.wants_playback = play;
    if !play {
        s.is_playing = false;
    }
    if state.has_loaded.load(Ordering::SeqCst) {
        state.mpv.send(MpvCmd::SetPause(!play));
    }
    drop(s);
    emit_snapshot(state).await;
    Ok(())
}

async fn stop_playback(state: &AppState) {
    stop_playback_if_generation(state, None).await;
}

async fn stop_playback_if_generation(state: &AppState, expected: Option<u64>) {
    let mut s = state.snapshot.write().await;
    if expected.is_some_and(|generation| state.play_generation.load(Ordering::SeqCst) != generation) { return; }
    state.play_generation.fetch_add(1, Ordering::SeqCst);
    state.resolving_generation.store(0, Ordering::SeqCst);
    state.has_loaded.store(false, Ordering::SeqCst);
    state.mpv.send(MpvCmd::Stop);
    s.is_playing = false;
    s.wants_playback = false;
    s.is_buffering = false;
    s.position = 0.0;
    drop(s);
    emit_snapshot(state).await;
}

async fn advance_or_auto_wave(state: &Arc<AppState>) -> Result<(), String> {
    advance_or_auto_wave_for_generation(state, state.play_generation.load(Ordering::SeqCst)).await
}

async fn advance_or_auto_wave_for_generation(state: &Arc<AppState>, generation: u64) -> Result<(), String> {
    let (next_idx, cur_track, existing_ids) = {
        let snap = state.snapshot.read().await;
        if state.play_generation.load(Ordering::SeqCst) != generation { return Ok(()); }
        let ids: std::collections::HashSet<String> =
            snap.queue.iter().map(|t| t.id.clone()).collect();
        let next = if snap.shuffle {
            let mut sh = state.shuffle_state.lock().await;
            sh.pick_next(&snap.queue, snap.queue_index.unwrap_or(0), snap.repeat)
        } else {
            pick_next_index(&snap)
        };
        (next, snap.current_track.clone(), ids)
    };
    if let Some(idx) = next_idx {
        return play_track_at_index_if_generation(state, idx, Some(generation)).await;
    }

    let cfg = state.config.read().await.clone();
    if cfg.auto_wave {
        if let Some(cur) = cur_track {
            let mut candidates: Vec<Track> = Vec::new();
            match cur.source {
                Source::Yt => {
                    let radio_id = format!("RD{}", cur.id);
                    if let Ok(list) = ytmusic::get_playlist_tracks(
                        &radio_id,
                        cfg.yt_cookie.as_deref(),
                        cfg.yt_sapisid.as_deref(),
                        &cfg.proxies.yt,
                    )
                    .await
                    {
                        candidates = list;
                    }
                    if candidates.is_empty() {
                        if let Some(tok) = cfg.vk_token.as_deref() {
                            if let Ok(list) = vkmusic::get_recommendations(tok, 15, &cfg.proxies.vk).await {
                                candidates = list;
                            }
                        }
                    }
                }
                Source::Vk => {
                    if let Some(tok) = cfg.vk_token.as_deref() {
                        if let Ok(list) = vkmusic::get_recommendations(tok, 15, &cfg.proxies.vk).await {
                            candidates = list;
                        }
                    }
                    if candidates.is_empty() {
                        if let Ok(list) = ytmusic::get_charts(&cfg.proxies.yt).await {
                            candidates = list;
                        }
                    }
                }
            }

            let fresh: Vec<Track> = candidates
                .into_iter()
                .filter(|t| !existing_ids.contains(&t.id))
                .take(10)
                .collect();

            if state.play_generation.load(Ordering::SeqCst) != generation { return Ok(()); }
            if !fresh.is_empty() {
                let start_idx = {
                    let mut snap = state.snapshot.write().await;
                    if state.play_generation.load(Ordering::SeqCst) != generation { return Ok(()); }
                    let idx = snap.queue.len();
                    snap.queue.extend(fresh);
                    idx
                };
                return play_track_at_index_if_generation(state, start_idx, Some(generation)).await;
            }
        }
    }

    if state.play_generation.load(Ordering::SeqCst) == generation {
        stop_playback_if_generation(state, Some(generation)).await;
    }
    Ok(())
}

#[tauri::command]
async fn next_track(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    eprintln!("[player] next source=interface");
    advance_or_auto_wave(&state).await
}

#[tauri::command]
async fn prev_track(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    previous_track(&state).await
}

async fn previous_track(state: &AppState) -> Result<(), String> {
    let pos = state.snapshot.read().await.position;
    if pos > 4.0 {
        state.mpv.send(MpvCmd::Seek(0.0));
        {
            let mut snap = state.snapshot.write().await;
            snap.position = 0.0;
        }
        emit_snapshot(&state).await;
        return Ok(());
    }
    let prev_idx = {
        let snap = state.snapshot.read().await;
        if snap.shuffle {
            let mut sh = state.shuffle_state.lock().await;
            sh.pick_prev(&snap.queue, snap.queue_index.unwrap_or(0))
                .or_else(|| pick_prev_index(&snap))
        } else {
            pick_prev_index(&snap)
        }
    };
    if let Some(idx) = prev_idx {
        play_track_at_index(&state, idx).await?;
    }
    Ok(())
}

#[tauri::command]
async fn seek_to(position: f64, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    seek_playback(&state, position).await;
    Ok(())
}

async fn seek_playback(state: &AppState, position: f64) {
    let mut snap = state.snapshot.write().await;
    let position = crate::player::clamp_seek_position(position, snap.duration);
    eprintln!("[player] seek generation={} position={position:.2}", state.play_generation.load(Ordering::SeqCst));
    snap.position = position;
    state.mpv.send(MpvCmd::Seek(position));
    drop(snap);
    emit_snapshot(state).await;
}

#[tauri::command]
async fn set_equalizer(
    preset: String,
    bands: Vec<f64>,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let clean: Vec<f64> = (0..10)
        .map(|i| bands.get(i).copied().unwrap_or(0.0).clamp(-12.0, 12.0))
        .collect();
    let normalize = state.config.read().await.normalize_audio;
    state.mpv.send(MpvCmd::SetAf {
        bands: clean.clone(),
        normalize,
    });
    {
        let mut cfg = state.config.write().await;
        cfg.eq_preset = preset;
        cfg.eq_bands = clean;
        save_config(&cfg).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn set_volume(volume: f64, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let clamped = volume.clamp(0.0, 100.0);
    state.mpv.send(MpvCmd::SetVolume(clamped));
    {
        let mut snap = state.snapshot.write().await;
        snap.volume = clamped;
    }
    {
        let mut cfg = state.config.write().await;
        cfg.volume = clamped;
        let _ = save_config(&cfg);
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn toggle_shuffle(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    toggle_shuffle_state(&state).await
}

async fn toggle_shuffle_state(state: &AppState) -> Result<(), String> {
    let (enabled, queue, cur_id) = {
        let mut snap = state.snapshot.write().await;
        snap.shuffle = !snap.shuffle;
        (
            snap.shuffle,
            snap.queue.clone(),
            snap.current_track.as_ref().map(|t| t.id.clone()),
        )
    };
    if enabled {
        let mut sh = state.shuffle_state.lock().await;
        if let Some(cid) = cur_id.as_deref() {
            sh.record_played(cid);
        }
        sh.rebuild_upcoming(&queue, cur_id.as_deref());
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[tauri::command]
async fn cycle_repeat(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        let mut snap = state.snapshot.write().await;
        snap.repeat = match snap.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
    }
    emit_snapshot(&state).await;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn create_auth_directory(service: &str, generation: u64) -> Result<std::path::PathBuf, String> {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
    let path = std::env::temp_dir().join(format!("scoutdeck-{service}-auth-{}-{generation}-{nonce}", std::process::id()));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)] {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&path).map_err(|e| format!("Не удалось создать окно входа: {e}"))?;
    Ok(path)
}

#[cfg(not(target_os = "android"))]
struct AuthDirectory(std::path::PathBuf);
#[cfg(not(target_os = "android"))]
impl Drop for AuthDirectory {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn commit_auth_config(cfg: &mut AppConfig, update: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
    let mut next = cfg.clone();
    update(&mut next);
    save_config(&next).map_err(|e| format!("Не удалось сохранить аккаунт: {e}"))?;
    *cfg = next;
    Ok(())
}

async fn ensure_vk_token(state: &AppState) -> Result<String, String> {
    let auth_gen = state.vk_auth_generation.load(Ordering::SeqCst);
    let cfg = state.config.read().await.clone();
    if let Some(tok) = cfg.vk_token.as_deref() {
        return Ok(vkmusic::current_token(tok).await);
    }
    let cookie_opt = cfg.vk_cookie;
    if let Some(cookie) = cookie_opt {
        let (tok, uid) = vkmusic::fetch_web_token(&cookie, &cfg.proxies.vk)
            .await
            .map_err(|e| e.to_string())?;
        let mut w = state.config.write().await;
        if state.vk_auth_generation.load(Ordering::SeqCst) != auth_gen { return Err("Вход VK отменён".into()); }
        commit_auth_config(&mut w, |next| {
            next.vk_cookie = Some(cookie); next.vk_token = Some(tok.clone());
            if uid.is_some() { next.vk_user_id = uid; }
        })?;
        return Ok(tok);
    }
    Err("Не выполнен вход в VK".to_string())
}

#[tauri::command]
async fn get_home(state: State<'_, Arc<AppState>>) -> Result<HomeData, String> {
    let cfg = state.config.read().await.clone();
    let yt_logged_in = cfg.yt_cookie.is_some() && cfg.yt_sapisid.is_some();

    let yt_charts_fut = ytmusic::get_charts(&cfg.proxies.yt);
    let yt_jams_fut = async {
        let mut jams = ytmusic::get_home_jams(
            cfg.yt_cookie.as_deref(),
            cfg.yt_sapisid.as_deref(),
            &cfg.proxies.yt,
        )
        .await
        .unwrap_or_default();
        for cp in &cfg.custom_yt_playlists {
            if !jams.iter().any(|p| p.id == cp.id) {
                jams.insert(0, cp.clone());
            }
        }
        jams
    };
    let yt_liked_fut = async {
        let mut tracks = if let (Some(c), Some(s)) = (cfg.yt_cookie.as_deref(), cfg.yt_sapisid.as_deref()) {
            ytmusic::get_liked_songs(c, s, &cfg.proxies.yt).await.unwrap_or_default()
        } else { Vec::new() };
        if let Ok(playlists) = smart_playlists::load_local_playlists() {
            if let Some(local) = playlists.into_iter().find(|p| p.id == smart_playlists::LOCAL_YT_LIKED_ID) {
                for track in local.tracks {
                    if !tracks.iter().any(|t| t.id == track.id) { tracks.push(track); }
                }
            }
        }
        tracks
    };

    let vk_token = ensure_vk_token(&state).await.ok();
    if let Some(token) = vk_token.as_deref() {
        let my_fut = vkmusic::get_my_audio(token, 0, &cfg.proxies.vk);
        let rec_fut = vkmusic::get_recommendations(token, 40, &cfg.proxies.vk);
        let (my_res, rec_res, yt_liked, yt_charts_res, yt_jams) =
            tokio::join!(my_fut, rec_fut, yt_liked_fut, yt_charts_fut, yt_jams_fut);

        let vk_error = my_res.as_ref().err().map(ToString::to_string);

        let local_yt_liked = smart_playlists::local_yt_liked_ids();
        let mut yt_liked = yt_liked;
        let mut yt_charts = yt_charts_res.unwrap_or_default();
        for t in &mut yt_liked {
            t.liked = true;
        }
        for t in &mut yt_charts {
            if local_yt_liked.contains(&t.id) || yt_liked.iter().any(|l| l.id == t.id) {
                t.liked = true;
            }
        }
        Ok(HomeData {
            vk_my: my_res.unwrap_or_default(),
            vk_recs: rec_res.unwrap_or_default(),
            yt_liked,
            yt_charts,
            yt_jams,
            vk_logged_in: true,
            yt_logged_in,
            vk_error,
        })
    } else if let (Some(cookie), Some(uid)) = (cfg.vk_cookie.as_deref(), cfg.vk_user_id) {
        let my_fut = vkmusic::get_my_audio_web(cookie, uid, &cfg.proxies.vk);
        let (my_res, yt_liked, yt_charts_res, yt_jams) =
            tokio::join!(my_fut, yt_liked_fut, yt_charts_fut, yt_jams_fut);
        let vk_error = my_res.as_ref().err().map(|e| e.to_string());
        let local_yt_liked = smart_playlists::local_yt_liked_ids();
        let mut yt_liked = yt_liked;
        let mut yt_charts = yt_charts_res.unwrap_or_default();
        for t in &mut yt_liked {
            t.liked = true;
        }
        for t in &mut yt_charts {
            if local_yt_liked.contains(&t.id) || yt_liked.iter().any(|l| l.id == t.id) {
                t.liked = true;
            }
        }
        Ok(HomeData {
            vk_my: my_res.unwrap_or_default(),
            vk_recs: Vec::new(),
            yt_liked,
            yt_charts,
            yt_jams,
            vk_logged_in: true,
            yt_logged_in,
            vk_error,
        })
    } else {
        let (yt_liked, yt_charts_res, yt_jams) =
            tokio::join!(yt_liked_fut, yt_charts_fut, yt_jams_fut);
        let local_yt_liked = smart_playlists::local_yt_liked_ids();
        let mut yt_liked = yt_liked;
        let mut yt_charts = yt_charts_res.unwrap_or_default();
        for t in &mut yt_liked {
            t.liked = true;
        }
        for t in &mut yt_charts {
            if local_yt_liked.contains(&t.id) || yt_liked.iter().any(|l| l.id == t.id) {
                t.liked = true;
            }
        }
        Ok(HomeData {
            vk_my: Vec::new(),
            vk_recs: Vec::new(),
            yt_liked,
            yt_charts,
            yt_jams,
            vk_logged_in: false,
            yt_logged_in,
            vk_error: None,
        })
    }
}

#[derive(serde::Serialize)]
struct SearchDetailedResult {
    tracks: Vec<Track>,
    vk_count: usize,
    yt_count: usize,
    vk_error: Option<String>,
    yt_error: Option<String>,
}

async fn run_search_detailed(
    query: &str,
    source: &str,
    state: &Arc<AppState>,
) -> SearchDetailedResult {
    let q = query.trim();
    if q.is_empty() {
        return SearchDetailedResult {
            tracks: Vec::new(),
            vk_count: 0,
            yt_count: 0,
            vk_error: None,
            yt_error: None,
        };
    }

    let cfg = state.config.read().await.clone();
    let want_vk = source == "all" || source == "vk";
    let want_yt = source == "all" || source == "yt";

    let vk_fut = async {
        if !want_vk {
            return (Vec::new(), None);
        }
        let token = match ensure_vk_token(state).await {
            Ok(tok) => tok,
            Err(err) => return (Vec::new(), Some(err)),
        };
        match vkmusic::search(&token, q, 60, &cfg.proxies.vk).await {
            Ok(list) => (list, None),
            Err(err1) => {
                // Retry once after refreshing token via vk_cookie
                if let Some(cookie) = cfg.vk_cookie.as_deref() {
                    if let Ok((new_tok, uid)) =
                        vkmusic::fetch_web_token(cookie, &cfg.proxies.vk).await
                    {
                        {
                            let mut w = state.config.write().await;
                            w.vk_token = Some(new_tok.clone());
                            if uid.is_some() {
                                w.vk_user_id = uid;
                            }
                            let _ = save_config(&w);
                        }
                        if let Ok(list) = vkmusic::search(&new_tok, q, 60, &cfg.proxies.vk).await {
                            return (list, None);
                        }
                    }
                }
                (Vec::new(), Some(err1.to_string()))
            }
        }
    };

    let yt_fut = async {
        if !want_yt {
            return (Vec::new(), None);
        }
        match ytmusic::search(q, &cfg.proxies.yt).await {
            Ok(mut list) => {
                let local_yt_liked = smart_playlists::local_yt_liked_ids();
                for t in &mut list {
                    if local_yt_liked.contains(&t.id) {
                        t.liked = true;
                    }
                }
                (list, None)
            }
            Err(err) => (Vec::new(), Some(err.to_string())),
        }
    };

    let ((vk_res, vk_error), (yt_res, yt_error)) = tokio::join!(vk_fut, yt_fut);
    let vk_count = vk_res.len();
    let yt_count = yt_res.len();

    let mut tracks = if source == "vk" {
        vk_res
    } else if source == "yt" {
        yt_res
    } else {
        let mut merged = Vec::with_capacity(vk_count + yt_count);
        let max_len = vk_count.max(yt_count);
        for i in 0..max_len {
            if let Some(t) = vk_res.get(i) {
                merged.push(t.clone());
            }
            if let Some(t) = yt_res.get(i) {
                merged.push(t.clone());
            }
        }
        merged
    };
    ytmusic::rank_tracks_by_query(q, &mut tracks);

    SearchDetailedResult {
        tracks,
        vk_count,
        yt_count,
        vk_error,
        yt_error,
    }
}

#[tauri::command]
async fn search_all(
    query: String,
    source: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Track>, String> {
    let mode = source.unwrap_or_else(|| "all".to_string());
    Ok(run_search_detailed(&query, &mode, state.inner()).await.tracks)
}

#[tauri::command]
async fn get_related_tracks(
    track: Track,
    limit: Option<usize>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Track>, String> {
    let cfg = state.config.read().await.clone();
    let max_items = limit.unwrap_or(30).clamp(5, 60);
    let seed_id = if track.source == Source::Yt {
        track.id.clone()
    } else {
        let q = format!("{} {}", track.artist, track.title);
        ytmusic::search(&q, &cfg.proxies.yt)
            .await
            .ok()
            .and_then(|list| list.into_iter().next().map(|t| t.id))
            .unwrap_or_default()
    };
    let mut out = if !seed_id.is_empty() {
        ytmusic::get_related_tracks(
            &seed_id,
            cfg.yt_cookie.as_deref(),
            cfg.yt_sapisid.as_deref(),
            &cfg.proxies.yt,
            max_items,
        )
        .await
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    if out.is_empty() {
        out = ytmusic::search(&format!("{} radio", track.artist), &cfg.proxies.yt)
            .await
            .unwrap_or_default();
        out.retain(|t| t.id != track.id);
    }
    let local_yt_liked = smart_playlists::local_yt_liked_ids();
    for t in &mut out {
        if local_yt_liked.contains(&t.id) {
            t.liked = true;
        }
    }
    Ok(out)
}

#[tauri::command]
async fn get_artist_tracks(
    artist_name: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Track>, String> {
    let cfg = state.config.read().await.clone();
    let clean = artist_name.trim();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let yt_fut = ytmusic::get_artist_tracks(
        clean,
        cfg.yt_cookie.as_deref(),
        cfg.yt_sapisid.as_deref(),
        &cfg.proxies.yt,
    );
    let vk_fut = async {
        let token = ensure_vk_token(&state).await.ok()?;
        vkmusic::search(&token, clean, 35, &cfg.proxies.vk).await.ok()
    };
    let (yt_res, vk_res) = tokio::join!(yt_fut, vk_fut);
    let mut merged = Vec::new();
    let local_yt_liked = smart_playlists::local_yt_liked_ids();
    for mut t in yt_res.unwrap_or_default() {
        if local_yt_liked.contains(&t.id) {
            t.liked = true;
        }
        if !merged.iter().any(|x: &Track| x.id == t.id && x.source == t.source) {
            merged.push(t);
        }
    }
    for t in vk_res.unwrap_or_default() {
        if !merged.iter().any(|x: &Track| x.id == t.id && x.source == t.source) {
            merged.push(t);
        }
    }
    ytmusic::rank_tracks_by_query(clean, &mut merged);
    Ok(merged)
}

#[tauri::command]
async fn search_all_detailed(
    query: String,
    source: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<SearchDetailedResult, String> {
    let mode = source.unwrap_or_else(|| "all".to_string());
    Ok(run_search_detailed(&query, &mode, state.inner()).await)
}

#[tauri::command]
async fn get_all_playlists(state: State<'_, Arc<AppState>>) -> Result<Vec<Playlist>, String> {
    let cfg = state.config.read().await.clone();
    let vk = async {
        let token = ensure_vk_token(&state).await.ok()?;
        let user_id = state.config.read().await.vk_user_id.unwrap_or(0);
        vkmusic::get_playlists(&token, user_id, &cfg.proxies.vk).await.ok()
    };
    let yt = async {
        ytmusic::get_library_playlists(
            cfg.yt_cookie.as_deref()?, cfg.yt_sapisid.as_deref()?, &cfg.proxies.yt,
        ).await.ok()
    };
    let (vk, yt) = tokio::join!(vk, yt);
    let mut out = vk.unwrap_or_default();
    out.extend(yt.unwrap_or_default());
    if let Some(id) = cfg.saved_yt_playlist_id.filter(|id| !id.is_empty() && cfg.yt_cookie.is_some()) {
        let clean = id.strip_prefix("VL").unwrap_or(&id);
        if !out.iter().any(|p| p.source == Source::Yt && p.id.strip_prefix("VL").unwrap_or(&p.id) == clean) {
            out.insert(0, Playlist {
                id, source: Source::Yt, title: "ScoutDeck Saved".into(),
                subtitle: "Сохранённые в YouTube".into(), cover_url: None,
                track_count: None, owner_id: None, access_key: None,
            });
        }
    }
    for cp in cfg.custom_yt_playlists {
        if !out.iter().any(|p| p.source == cp.source && p.id == cp.id) {
            out.push(cp);
        }
    }

    Ok(out)
}

#[tauri::command]
async fn add_custom_yt_playlist(
    url_or_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Playlist, String> {
    let cfg = state.config.read().await.clone();
    let pl = ytmusic::import_custom_playlist(
        &url_or_id,
        cfg.yt_cookie.as_deref(),
        cfg.yt_sapisid.as_deref(),
        &cfg.proxies.yt,
    )
    .await
    .map_err(|e| e.to_string())?;

    {
        let mut cfg_w = state.config.write().await;
        if !cfg_w.custom_yt_playlists.iter().any(|p| p.id == pl.id) {
            cfg_w.custom_yt_playlists.push(pl.clone());
            save_config(&cfg_w).map_err(|e| e.to_string())?;
        }
    }
    Ok(pl)
}

#[tauri::command]
async fn remove_custom_yt_playlist(
    playlist_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let mut cfg_w = state.config.write().await;
    cfg_w.custom_yt_playlists.retain(|p| p.id != playlist_id);
    save_config(&cfg_w).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn get_playlist_tracks_unified(
    playlist: Playlist,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Track>, String> {
    if playlist.access_key.as_deref() == Some("local") {
        return get_local_playlists().await?.into_iter()
            .find(|p| p.id == playlist.id)
            .map(|p| p.tracks)
            .ok_or_else(|| "Локальный плейлист больше не существует".to_string());
    }
    let cfg = state.config.read().await.clone();
    match playlist.source {
        Source::Vk => {
            let token = ensure_vk_token(&state).await?;
            let owner_id = playlist.owner_id.unwrap_or(0);
            vkmusic::get_playlist_tracks(
                &token,
                owner_id,
                &playlist.id,
                playlist.access_key.as_deref(),
                &cfg.proxies.vk,
            )
            .await
            .map_err(|e| e.to_string())
        }
        Source::Yt => {
            let mut list = ytmusic::get_playlist_tracks(
                &playlist.id,
                cfg.yt_cookie.as_deref(),
                cfg.yt_sapisid.as_deref(),
                &cfg.proxies.yt,
            )
            .await
            .map_err(|e| e.to_string())?;
            let local_yt_liked = smart_playlists::local_yt_liked_ids();
            for t in &mut list {
                if local_yt_liked.contains(&t.id) {
                    t.liked = true;
                }
            }
            Ok(list)
        }
    }
}

#[tauri::command]
async fn toggle_like(track: Track, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let cfg = state.config.read().await.clone();
    let new_liked = match track.source {
        Source::Vk => {
            let token = cfg
                .vk_token
                .as_deref()
                .ok_or_else(|| "Не выполнен вход в VK".to_string())?;
            vkmusic::toggle_like(token, &track.id, track.liked, &cfg.proxies.vk)
                .await
                .map_err(|e| e.to_string())?
        }
        Source::Yt => {
            let liked_now = smart_playlists::toggle_local_yt_liked(track.clone())
                .map_err(|e| e.to_string())?;
            let (cookie_opt, sapisid_opt) = (
                cfg.yt_cookie.clone().filter(|s| !s.trim().is_empty()),
                cfg.yt_sapisid.clone().filter(|s| !s.trim().is_empty()),
            );
            if let (Some(cookie), Some(sapisid)) = (cookie_opt, sapisid_opt) {
                let st_sync = state.inner().clone();
                let vid = track.id.clone();
                let proxy = cfg.proxies.yt.clone();
                let saved_id_opt = cfg.saved_yt_playlist_id.clone();
                tauri::async_runtime::spawn(async move {
                    // 1. Sync native YouTube Music Like ("Понравившиеся" / FEmusic_liked_videos)
                    let like_res = ytmusic::set_like_status(&vid, liked_now, &cookie, &sapisid, &proxy).await;

                    // 2. Sync "ScoutDeck Saved" playlist (add on like, remove on unlike)
                    let pl_id = if let Some(id) = saved_id_opt.filter(|s| !s.trim().is_empty()) {
                        Some(id)
                    } else if liked_now {
                        if let Ok(pls) = ytmusic::get_library_playlists(&cookie, &sapisid, &proxy).await {
                            if let Some(found) = pls.iter().find(|p| p.title.eq_ignore_ascii_case("ScoutDeck Saved")) {
                                let id = found.id.clone();
                                let mut w = st_sync.config.write().await;
                                w.saved_yt_playlist_id = Some(id.clone());
                                let _ = save_config(&w);
                                Some(id)
                            } else if let Ok(id) = ytmusic::create_playlist(
                                "ScoutDeck Saved",
                                "Треки, сохранённые из ScoutDeck (VK & YouTube)",
                                &cookie,
                                &sapisid,
                                &proxy,
                            )
                            .await
                            {
                                let mut w = st_sync.config.write().await;
                                w.saved_yt_playlist_id = Some(id.clone());
                                let _ = save_config(&w);
                                Some(id)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    let pl_res = if let Some(id) = pl_id {
                        if liked_now {
                            ytmusic::add_to_playlist(&id, &vid, &cookie, &sapisid, &proxy).await
                        } else {
                            ytmusic::remove_from_playlist(&id, &vid, None, &cookie, &sapisid, &proxy).await
                        }
                    } else if liked_now {
                        Err(anyhow::anyhow!("Не удалось найти или создать плейлист ScoutDeck Saved"))
                    } else {
                        Ok(())
                    };

                    let (ok, message) = match (like_res, pl_res) {
                        (Ok(()), Ok(())) => (
                            true,
                            if liked_now {
                                "Сохранено в «Понравившиеся» YouTube Music".to_string()
                            } else {
                                "Удалено из «Понравившихся» YouTube Music".to_string()
                            },
                        ),
                        (Err(e), _) | (_, Err(e)) => (
                            false,
                            format!("Сохранено локально, но YouTube не ответил: {e}"),
                        ),
                    };
                    let _ = st_sync.app_handle.emit("library-changed", ());
                    let _ = st_sync.app_handle.emit(
                        "like-sync-status",
                        serde_json::json!({
                            "source": "yt",
                            "trackId": vid,
                            "liked": liked_now,
                            "ok": ok,
                            "message": message
                        }),
                    );
                });
            } else {
                let _ = state.app_handle.emit(
                    "like-sync-status",
                    serde_json::json!({
                        "source": "yt",
                        "trackId": track.id,
                        "liked": liked_now,
                        "ok": false,
                        "message": "Сохранено локально (войдите в YouTube Music для облачной синхронизации)"
                    }),
                );
            }
            liked_now
        }
    };

    {
        let mut snap = state.snapshot.write().await;
        if let Some(cur) = &mut snap.current_track {
            if cur.id == track.id {
                cur.liked = new_liked;
            }
        }
        for q in &mut snap.queue {
            if q.id == track.id {
                q.liked = new_liked;
            }
        }
    }
    emit_snapshot(&state).await;
    let _ = state.app_handle.emit("library-changed", ());
    Ok(new_liked)
}

#[tauri::command]
async fn get_local_playlists() -> Result<Vec<smart_playlists::LocalPlaylist>, String> {
    smart_playlists::load_local_playlists().map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_local_playlist(
    title: String,
    description: Option<String>,
    cover_url: Option<String>,
    mood: Option<String>,
    tracks: Option<Vec<Track>>,
) -> Result<smart_playlists::LocalPlaylist, String> {
    if title.trim().is_empty() {
        return Err("Введите название плейлиста".into());
    }
    smart_playlists::create_local_playlist(
        title,
        description.unwrap_or_default(),
        cover_url,
        mood,
        tracks.unwrap_or_default(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_local_playlist_meta(
    id: String,
    title: Option<String>,
    description: Option<String>,
    cover_url: Option<String>,
) -> Result<Option<smart_playlists::LocalPlaylist>, String> {
    smart_playlists::update_local_playlist_meta(&id, title, description, cover_url)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_local_playlist(id: String) -> Result<bool, String> {
    smart_playlists::delete_local_playlist(&id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn add_track_to_local_playlist(
    id: String,
    track: Track,
) -> Result<Option<smart_playlists::LocalPlaylist>, String> {
    smart_playlists::add_track_to_local_playlist(&id, track).map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_track_from_local_playlist(
    id: String,
    track_id: String,
    source: Source,
) -> Result<Option<smart_playlists::LocalPlaylist>, String> {
    smart_playlists::remove_track_from_local_playlist(&id, &track_id, source).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_playlist_cover_overrides() -> Result<std::collections::HashMap<String, String>, String> {
    Ok(smart_playlists::cover_override_map())
}

#[tauri::command]
async fn set_playlist_cover_override(playlist_id: String, cover_url: String) -> Result<(), String> {
    smart_playlists::set_cover_override(&playlist_id, &cover_url).map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_covers(
    query: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<smart_playlists::CoverResult>, String> {
    let proxy = state.config.read().await.proxies.yt.clone();
    smart_playlists::search_covers(&query, &proxy)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn generate_smart_playlist(
    pool: Vec<Track>,
    mood: String,
    limit: Option<usize>,
    source: Option<String>,
    novelty: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Track>, String> {
    let recent = state.recent_tracks.read().await.clone();
    let liked_ids = smart_playlists::local_yt_liked_ids();
    let limit = limit.unwrap_or(30).clamp(5, 100);
    let source_filter = source.as_deref().unwrap_or("all");
    let novelty_mode = novelty.as_deref().unwrap_or("mix");

    let known_ids: std::collections::HashSet<String> = pool
        .iter()
        .map(|t| t.id.clone())
        .chain(recent.iter().map(|t| t.id.clone()))
        .chain(liked_ids.iter().cloned())
        .collect();

    let local_tracks = smart_playlists::build_smart_playlist(
        pool.clone(),
        &recent,
        &liked_ids,
        mood.as_str(),
        limit,
        source_filter,
        novelty_mode,
    );

    let want_yt_discovery = novelty_mode != "familiar" && source_filter != "vk";
    if !want_yt_discovery {
        return Ok(local_tracks);
    }

    // Build seed artists from recent tracks and liked pool tracks
    let mut seed_artists: Vec<String> = Vec::new();
    let mut seen_artists: std::collections::HashSet<String> = std::collections::HashSet::new();
    for t in recent.iter().chain(pool.iter().filter(|t| t.liked)) {
        let a = t.artist.trim().to_string();
        if !a.is_empty() && seen_artists.insert(a.to_lowercase()) {
            seed_artists.push(a);
            if seed_artists.len() >= 4 {
                break;
            }
        }
    }

    let cfg = state.config.read().await.clone();

    let mut discovered: Vec<Track> = Vec::new();
    let mut seen_new: std::collections::HashSet<String> = std::collections::HashSet::new();

    // 1. Prefer real contextual recommendations via YT Music RDAMVM radio from liked/recent seeds
    let mut yt_seeds: Vec<String> = Vec::new();
    for t in recent.iter().chain(pool.iter().filter(|t| t.liked)) {
        if t.source == Source::Yt && !yt_seeds.contains(&t.id) {
            yt_seeds.push(t.id.clone());
            if yt_seeds.len() >= 3 {
                break;
            }
        }
    }
    for seed_id in yt_seeds {
        if let Ok(rel) = ytmusic::get_related_tracks(
            &seed_id,
            cfg.yt_cookie.as_deref(),
            cfg.yt_sapisid.as_deref(),
            &cfg.proxies.yt,
            20,
        )
        .await
        {
            for t in rel {
                if seen_new.insert(t.id.clone()) && !known_ids.contains(&t.id) {
                    discovered.push(t);
                }
            }
        }
        if discovered.len() >= limit {
            break;
        }
    }

    // 2. Supplement with seed-based mood queries only if related radio didn't fill the limit
    if discovered.len() < limit {
        let queries = smart_playlists::mood_search_queries(mood.as_str(), &seed_artists);
        for q in queries {
            if let Ok(found) = ytmusic::search(&q, &cfg.proxies.yt).await {
                for t in found {
                    if seen_new.insert(t.id.clone()) && !known_ids.contains(&t.id) {
                        discovered.push(t);
                    }
                }
            }
            if discovered.len() >= limit {
                break;
            }
        }
    }

    use rand::seq::SliceRandom;
    {
        let mut rng = rand::thread_rng();
        discovered.shuffle(&mut rng);
    }

    if novelty_mode == "new" {
        let mut out = discovered;
        if out.len() < limit {
            for t in local_tracks {
                if !out.iter().any(|x| x.id == t.id) {
                    out.push(t);
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out.truncate(limit);
        return Ok(out);
    }

    // Balanced "mix": interleave familiar local tracks (60%) and discovered YouTube tracks (40%)
    let mut out = Vec::with_capacity(limit);
    let mut li = 0usize;
    let mut di = 0usize;
    while out.len() < limit && (li < local_tracks.len() || di < discovered.len()) {
        for _ in 0..2 {
            if out.len() < limit && li < local_tracks.len() {
                let t = local_tracks[li].clone();
                li += 1;
                if !out.iter().any(|x: &Track| x.id == t.id) {
                    out.push(t);
                }
            }
        }
        if out.len() < limit && di < discovered.len() {
            let t = discovered[di].clone();
            di += 1;
            if !out.iter().any(|x: &Track| x.id == t.id) {
                out.push(t);
            }
        }
    }
    Ok(out)
}

#[derive(serde::Serialize)]
struct SavedYtResult {
    playlist_id: String,
    playlist_title: String,
    matched_title: String,
}

#[tauri::command]
async fn save_track_to_yt_playlist(
    track: Track,
    state: State<'_, Arc<AppState>>,
) -> Result<SavedYtResult, String> {
    let cfg = state.config.read().await.clone();
    let cookie = cfg
        .yt_cookie
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Войдите в YouTube Music, чтобы сохранять треки в свой плейлист".to_string())?;
    let sapisid = cfg
        .yt_sapisid
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Войдите в YouTube Music заново (нет SAPISID)".to_string())?;

    let (video_id, matched_title) = match track.source {
        Source::Yt => (track.id.clone(), track.title.clone()),
        Source::Vk => {
            let query = format!("{} {}", track.artist, track.title);
            let hits = ytmusic::search(&query, &cfg.proxies.yt)
                .await
                .map_err(|e| format!("Не удалось найти трек в YouTube: {e}"))?;
            let best = hits
                .into_iter()
                .next()
                .ok_or_else(|| format!("Трек «{}» не найден в YouTube Music", track.title))?;
            (best.id, best.title)
        }
    };

    let saved_title = "ScoutDeck Saved";
    let mut playlist_id = cfg.saved_yt_playlist_id.clone();

    if playlist_id.is_none() {
        if let Ok(pls) = ytmusic::get_library_playlists(cookie, sapisid, &cfg.proxies.yt).await {
            if let Some(existing) = pls
                .into_iter()
                .find(|p| p.title.eq_ignore_ascii_case(saved_title))
            {
                playlist_id = Some(existing.id);
            }
        }
    }

    let final_pl_id = match playlist_id {
        Some(id) => id,
        None => ytmusic::create_playlist(
            saved_title,
            "Сохранённые треки из ScoutDeck",
            cookie,
            sapisid,
            &cfg.proxies.yt,
        )
        .await
        .map_err(|e| format!("Не удалось создать плейлист YouTube: {e}"))?,
    };

    if cfg.saved_yt_playlist_id.as_deref() != Some(final_pl_id.as_str()) {
        let mut cfg_mut = state.config.write().await;
        cfg_mut.saved_yt_playlist_id = Some(final_pl_id.clone());
        let _ = save_config(&cfg_mut);
    }

    ytmusic::add_to_playlist(&final_pl_id, &video_id, cookie, sapisid, &cfg.proxies.yt)
        .await
        .map_err(|e| format!("Не удалось добавить в плейлист YouTube: {e}"))?;

    let _ = state.app_handle.emit("library-changed", ());
    Ok(SavedYtResult {
        playlist_id: final_pl_id,
        playlist_title: saved_title.to_string(),
        matched_title,
    })
}

#[tauri::command]
async fn remove_track_from_yt_playlist(
    playlist_id: String,
    track: Track,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let cfg = state.config.read().await.clone();
    let cookie = cfg
        .yt_cookie
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Войдите в YouTube Music".to_string())?;
    let sapisid = cfg
        .yt_sapisid
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Войдите в YouTube Music заново (нет SAPISID)".to_string())?;

    ytmusic::remove_from_playlist(
        &playlist_id,
        &track.id,
        track.access_key.as_deref(),
        cookie,
        sapisid,
        &cfg.proxies.yt,
    )
    .await
    .map_err(|e| format!("Не удалось удалить трек из плейлиста YouTube: {e}"))
}

#[tauri::command]
async fn get_saved_yt_playlist(
    state: State<'_, Arc<AppState>>,
) -> Result<Option<Playlist>, String> {
    let cfg = state.config.read().await.clone();
    let (Some(cookie), Some(sapisid)) = (
        cfg.yt_cookie.as_deref().filter(|s| !s.trim().is_empty()),
        cfg.yt_sapisid.as_deref().filter(|s| !s.trim().is_empty()),
    ) else {
        return Ok(None);
    };

    if let Ok(pls) = ytmusic::get_library_playlists(cookie, sapisid, &cfg.proxies.yt).await {
        if let Some(saved_id) = cfg.saved_yt_playlist_id.as_deref() {
            if let Some(found) = pls.iter().find(|p| {
                p.id.strip_prefix("VL").unwrap_or(&p.id) == saved_id.strip_prefix("VL").unwrap_or(saved_id)
            }) {
                return Ok(Some(found.clone()));
            }
        }
        if let Some(found) = pls
            .into_iter()
            .find(|p| p.title.eq_ignore_ascii_case("ScoutDeck Saved"))
        {
            return Ok(Some(found));
        }
    }

    if let Some(saved_id) = cfg.saved_yt_playlist_id {
        return Ok(Some(Playlist {
            id: saved_id,
            source: Source::Yt,
            title: "ScoutDeck Saved".to_string(),
            subtitle: "Сохранённый плейлист YouTube".to_string(),
            cover_url: None,
            track_count: None,
            owner_id: None,
            access_key: None,
        }));
    }

    Ok(None)
}

#[tauri::command]
async fn save_track_to_vk(
    track: Track,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let cfg = state.config.read().await.clone();
    let token = ensure_vk_token(&state).await?;

    match track.source {
        Source::Vk => {
            let owner_id = track
                .owner_id
                .ok_or_else(|| "У трека VK отсутствует owner_id".to_string())?;
            let audio_id = track.id.split('_').nth(1).unwrap_or(&track.id);
            vkmusic::add_track_to_vk(&token, owner_id, audio_id, &cfg.proxies.vk)
                .await
                .map_err(|e| format!("Ошибка добавления в VK: {e}"))?;
            let _ = state.app_handle.emit("library-changed", ());
            Ok(track.title)
        }
        Source::Yt => {
            let query = format!("{} {}", track.artist, track.title);
            let hits = vkmusic::search(&token, &query, 3, &cfg.proxies.vk)
                .await
                .map_err(|e| format!("Поиск в VK не удался: {e}"))?;
            let best = hits
                .into_iter()
                .next()
                .ok_or_else(|| format!("Трек «{}» не найден в VK Музыке", track.title))?;
            let owner_id = best
                .owner_id
                .ok_or_else(|| "У найденного трека VK нет owner_id".to_string())?;
            let audio_id = best.id.split('_').nth(1).unwrap_or(&best.id);
            vkmusic::add_track_to_vk(&token, owner_id, audio_id, &cfg.proxies.vk)
                .await
                .map_err(|e| format!("Ошибка добавления в VK: {e}"))?;
            let _ = state.app_handle.emit("library-changed", ());
            Ok(best.title)
        }
    }
}

#[tauri::command]
async fn get_vk_selections(state: State<'_, Arc<AppState>>) -> Result<Vec<Playlist>, String> {
    let cfg = state.config.read().await.clone();
    let token = ensure_vk_token(&state).await?;
    vkmusic::get_selections_playlists(&token, &cfg.proxies.vk)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_yt_selections(state: State<'_, Arc<AppState>>) -> Result<Vec<Playlist>, String> {
    let cfg = state.config.read().await.clone();
    ytmusic::get_explore_playlists(
        cfg.yt_cookie.as_deref(),
        cfg.yt_sapisid.as_deref(),
        &cfg.proxies.yt,
    )
    .await
    .map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn check_for_update() -> Result<updater::UpdateInfo, String> {
    updater::check_github_update()
        .await
        .map_err(|e| format!("{e:#}"))
}

#[cfg(target_os = "android")]
#[derive(serde::Serialize)]
struct AndroidUpdateInfo {
    has_update: bool,
    current_version: String,
    latest_version: String,
    release_notes: String,
    download_url: Option<String>,
    asset_name: Option<String>,
    html_url: String,
    can_auto_install: bool,
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn check_for_update() -> Result<AndroidUpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Android-Updater/2.0")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get("https://api.github.com/repos/littlescout22/ScoutDeck/releases/latest")
        .send()
        .await
        .map_err(|e| format!("Ошибка сети: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status()));
    }

    let rel: serde_json::Value = resp.json().await.map_err(|e| format!("JSON: {e}"))?;
    let tag = rel.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    let latest_clean = tag.trim_start_matches('v').to_string();
    let parse_ver = |raw: &str| -> (u64, u64, u64) {
        let mut parts = raw.trim_start_matches('v').split(['.', '-', '+']);
        let maj = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let min = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let pat = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        (maj, min, pat)
    };
    let has_update = parse_ver(&latest_clean) > parse_ver(&current);

    let apk_asset = rel
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find(|a| {
                a.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.to_ascii_lowercase().ends_with(".apk"))
                    .unwrap_or(false)
            })
        });

    let download_url = apk_asset
        .and_then(|a| a.get("browser_download_url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());
    let asset_name = apk_asset
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .map(|s| s.to_string());
    let release_html = rel
        .get("html_url")
        .and_then(|u| u.as_str())
        .unwrap_or("https://github.com/littlescout22/ScoutDeck/releases")
        .to_string();

    Ok(AndroidUpdateInfo {
        has_update,
        current_version: current,
        latest_version: if latest_clean.is_empty() {
            tag.to_string()
        } else {
            latest_clean
        },
        release_notes: rel
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        download_url: download_url.clone(),
        asset_name,
        html_url: download_url.unwrap_or(release_html),
        can_auto_install: false,
    })
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn install_update(download_url: String, app: AppHandle) -> Result<(), String> {
    app.state::<Arc<AppState>>().mpv.force_kill();
    app.state::<Arc<AppState>>().warp.kill_child();
    updater::download_and_install_update(app, download_url)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn install_update(download_url: String, app: AppHandle) -> Result<(), String> {
    open_external_url(download_url, app).await
}

#[tauri::command]
async fn open_external_url(url: String, app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        let _ = app;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "android")]
    {
        if let Some(ah) = app.try_state::<AndroidPlayerHandle>() {
            let _ = ah
                .0
                .run_mobile_plugin::<serde_json::Value>("openUrl", serde_json::json!({ "url": url }));
        }
    }
    Ok(())
}

#[tauri::command]
async fn set_mini_mode(
    mini: bool,
    compact: Option<bool>,
    always_on_top: Option<bool>,
    window: tauri::WebviewWindow,
) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        if mini {
            let _ = window.unmaximize();
            if compact.unwrap_or(false) {
                window
                    .set_min_size(Some(tauri::LogicalSize::new(360.0, 96.0)))
                    .map_err(|e| e.to_string())?;
                window
                    .set_size(tauri::LogicalSize::new(440.0, 124.0))
                    .map_err(|e| e.to_string())?;
            } else {
                window
                    .set_min_size(Some(tauri::LogicalSize::new(360.0, 620.0)))
                    .map_err(|e| e.to_string())?;
                window
                    .set_size(tauri::LogicalSize::new(380.0, 740.0))
                    .map_err(|e| e.to_string())?;
            }
            if let Some(on_top) = always_on_top {
                let _ = window.set_always_on_top(on_top);
            }
        } else {
            let _ = window.set_always_on_top(false);
            window
                .set_min_size(Some(tauri::LogicalSize::new(1080.0, 640.0)))
                .map_err(|e| e.to_string())?;
            window
                .set_size(tauri::LogicalSize::new(1240.0, 820.0))
                .map_err(|e| e.to_string())?;
        }
    }
    #[cfg(target_os = "android")]
    let _ = (mini, compact, always_on_top, window);
    Ok(())
}

#[tauri::command]
async fn set_autostart(enable: bool, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let autostart_dir = dirs::config_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("~/.config"))
            .join("autostart");
        let desktop_file = autostart_dir.join("scoutdeck.desktop");
        if enable {
            std::fs::create_dir_all(&autostart_dir).map_err(|e| e.to_string())?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=ScoutDeck\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            std::fs::write(&desktop_file, content).map_err(|e| e.to_string())?;
        } else {
            let _ = std::fs::remove_file(&desktop_file);
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let run_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let exe_raw = exe.to_string_lossy();
            let exe_clean = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);
            let val = format!("\"{exe_clean}\"");
            let status = std::process::Command::new("reg")
                .args(["add", run_key, "/v", "ScoutDeck", "/t", "REG_SZ", "/d", &val, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("Не удалось добавить запись в автозагрузку Windows".into());
            }
        } else {
            let _ = std::process::Command::new("reg")
                .args(["delete", run_key, "/v", "ScoutDeck", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }

    {
        let mut cfg = state.config.write().await;
        cfg.autostart = enable;
        let _ = save_config(&cfg);
    }
    Ok(())
}

#[cfg(target_os = "android")]
async fn resolve_yt_via_android_webview(
    app: &AppHandle,
    video_id: &str,
) -> anyhow::Result<(String, String)> {
    let ah = app
        .try_state::<AndroidPlayerHandle>()
        .ok_or_else(|| anyhow::anyhow!("Android-плагин не инициализирован"))?;
    let handle = ah.0.clone();

    handle
        .run_mobile_plugin::<serde_json::Value>(
            "startYtStreamResolve",
            serde_json::json!({ "videoId": video_id }),
        )
        .map_err(|e| anyhow::anyhow!("startYtStreamResolve failed: {e}"))?;

    for _ in 0..45 {
        tokio::time::sleep(std::time::Duration::from_millis(320)).await;
        let Ok(val) = handle.run_mobile_plugin::<serde_json::Value>(
            "pollYtStreamResolve",
            serde_json::json!({}),
        ) else {
            continue;
        };
        if val
            .get("inProgress")
            .and_then(|b| b.as_bool())
            .unwrap_or(true)
        {
            continue;
        }
        let url = val.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
        let ua = val
            .get("userAgent")
            .and_then(|v| v.as_str())
            .unwrap_or("Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36")
            .trim();
        if !url.is_empty() {
            eprintln!("[ytmusic] resolved via Android WebView stream interceptor");
            return Ok((url.to_string(), ua.to_string()));
        }
        let err = val.get("error").and_then(|v| v.as_str()).unwrap_or("WebView error");
        anyhow::bail!("{err}");
    }
    anyhow::bail!("Android WebView stream resolve timeout")
}

async fn resolve_yt_stream_smart_detailed(
    app: &AppHandle,
    video_id: &str,
    yt_proxy: &crate::models::ProxyConfig,
    prefer_opus: bool,
) -> anyhow::Result<ytmusic::ResolvedYtStream> {
    #[cfg(target_os = "android")]
    {
        let _ = app;
        if let Some((u, ua, px)) = ytmusic::resolve_via_innertube_only(video_id, yt_proxy).await {
            return Ok(ytmusic::ResolvedYtStream {
                url: u,
                ua,
                playback_proxy: px,
                profile: "INNERTUBE".to_string(),
                is_opus: prefer_opus,
                probe_ms: -1,
                dns_tls_ms: -1,
                http_status: -1,
            });
        }
        return Ok(ytmusic::ResolvedYtStream {
            url: format!("webview-yt://{video_id}"),
            ua: "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36".to_string(),
            playback_proxy: None,
            profile: "WEBVIEW".to_string(),
            is_opus: false,
            probe_ms: -1,
            dns_tls_ms: -1,
            http_status: -1,
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        ytmusic::resolve_stream_detailed(video_id, yt_proxy, prefer_opus, 0).await
    }
}

#[allow(dead_code)]
async fn resolve_yt_stream_smart(
    app: &AppHandle,
    video_id: &str,
    yt_proxy: &crate::models::ProxyConfig,
) -> anyhow::Result<(String, String, Option<String>)> {
    let r = resolve_yt_stream_smart_detailed(app, video_id, yt_proxy, true).await?;
    Ok((r.url, r.ua, r.playback_proxy))
}

#[cfg(target_os = "android")]
async fn run_android_auth_flow(
    mode: &'static str,
    app: AppHandle,
    state: Arc<AppState>,
) -> Result<(), String> {
    let ah = app
        .try_state::<AndroidPlayerHandle>()
        .ok_or_else(|| "Android-плагин не инициализирован".to_string())?;
    let handle = ah.0.clone();

    let proxy_port = if mode == "yt"
        && state.config.read().await.proxies.yt.mode == crate::models::ProxyMode::Warp
    {
        crate::yt_fallback::ensure_tls_fragmenter()
            .await
            .unwrap_or(0)
    } else {
        0
    };

    handle
        .run_mobile_plugin::<serde_json::Value>(
            "startAuthWebView",
            serde_json::json!({ "mode": mode, "proxyPort": proxy_port }),
        )
        .map_err(|e| format!("Не удалось открыть окно авторизации: {e}"))?;

    tauri::async_runtime::spawn(async move {
        for _ in 0..450 {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            let poll_res = handle.run_mobile_plugin::<serde_json::Value>(
                "pollAuthResult",
                serde_json::json!({}),
            );
            let Ok(val) = poll_res else {
                continue;
            };
            if val
                .get("inProgress")
                .and_then(|b| b.as_bool())
                .unwrap_or(true)
            {
                continue;
            }

            if mode == "vk" {
                if let Some(cookie_str) = val
                    .get("cookie")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    let proxy = state.config.read().await.proxies.vk.clone();
                    match vkmusic::fetch_web_token(cookie_str, &proxy).await {
                        Ok((tok, uid)) => {
                            let mut cfg = state.config.write().await;
                            cfg.vk_cookie = Some(cookie_str.to_string());
                            cfg.vk_token = Some(tok);
                            if uid.is_some() {
                                cfg.vk_user_id = uid;
                            }
                            let _ = save_config(&cfg);
                            drop(cfg);
                            let _ = state.app_handle.emit("vk-auth-changed", true);
                        }
                        Err(e) => {
                            eprintln!("[android-vk-auth] fetch_web_token error: {e:#}");
                            let _ = state.app_handle.emit("vk-auth-changed", false);
                        }
                    }
                } else if let Some(tok) = val
                    .get("token")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    let mut cfg = state.config.write().await;
                    cfg.vk_token = Some(tok.to_string());
                    let _ = save_config(&cfg);
                    drop(cfg);
                    let _ = state.app_handle.emit("vk-auth-changed", true);
                }
            } else if mode == "yt" {
                let cookie = val
                    .get("cookie")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                let sapisid = val
                    .get("sapisid")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                if let (Some(c), Some(s)) = (cookie, sapisid) {
                    let mut cfg = state.config.write().await;
                    cfg.yt_cookie = Some(c.to_string());
                    cfg.yt_sapisid = Some(s.to_string());
                    let _ = save_config(&cfg);
                    drop(cfg);
                    let _ = state.app_handle.emit("yt-auth-changed", true);
                }
            }
            break;
        }
    });

    Ok(())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn open_vk_login(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    run_android_auth_flow("vk", app, state.inner().clone()).await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn open_vk_login(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("vk-auth") {
        let _ = existing.set_focus();
        return Ok(());
    }

    let auth_gen = state.vk_auth_generation.fetch_add(1, Ordering::SeqCst) + 1;

    let parsed_url: url::Url = "https://vk.ru/"
        .parse()
        .map_err(|e: url::ParseError| e.to_string())?;

    let auth_data_dir = create_auth_directory("vk", auth_gen)?;

    let _win = WebviewWindowBuilder::new(&app, "vk-auth", WebviewUrl::External(parsed_url))
        .title("Вход в VK по QR-коду")
        .inner_size(860.0, 680.0)
        .resizable(true)
        .data_directory(auth_data_dir.clone())
        .build()
        .map_err(|e| { let _ = std::fs::remove_dir_all(&auth_data_dir); e.to_string() })?;

    let st_poll = state.inner().clone();
    let app_poll = app.clone();
    let vk_urls: Vec<url::Url> = [
        "https://vk.ru",
        "https://login.vk.ru",
        "https://id.vk.ru",
        "https://m.vk.ru",
        "https://vk.com",
        "https://login.vk.com",
    ]
    .iter()
    .filter_map(|u| u.parse().ok())
    .collect();

    tauri::async_runtime::spawn(async move {
        let _auth_directory = AuthDirectory(auth_data_dir.clone());
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            if st_poll.vk_auth_generation.load(Ordering::SeqCst) != auth_gen {
                let _ = std::fs::remove_dir_all(&auth_data_dir); break;
            }
            let Some(w) = app_poll.get_webview_window("vk-auth") else {
                let _ = std::fs::remove_dir_all(&auth_data_dir);
                break;
            };

            let mut map = std::collections::BTreeMap::<String, String>::new();
            if let Ok(all_cookies) = w.cookies() {
                for c in all_cookies {
                    let dom = c.domain().unwrap_or("");
                    if (dom.contains("vk.ru") || dom.contains("vk.com")) && !c.value().is_empty() {
                        map.insert(c.name().to_string(), c.value().to_string());
                    }
                }
            }
            for u in &vk_urls {
                if let Ok(cookies) = w.cookies_for_url(u.clone()) {
                    for c in cookies {
                        if !c.value().is_empty() {
                            map.insert(c.name().to_string(), c.value().to_string());
                        }
                    }
                }
            }

            if map.contains_key("remixsid") || map.contains_key("remixnsid") {
                let cookie_str = map
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                let proxy = st_poll.config.read().await.proxies.vk.clone();
                match vkmusic::fetch_web_token(&cookie_str, &proxy).await {
                    Ok((tok, uid)) => {
                        {
                            let mut cfg = st_poll.config.write().await;
                            if st_poll.vk_auth_generation.load(Ordering::SeqCst) != auth_gen { break; }
                            if let Err(error) = commit_auth_config(&mut cfg, |next| {
                                next.vk_cookie = Some(cookie_str); next.vk_token = Some(tok); next.vk_user_id = uid;
                            }) {
                                let _ = app_poll.emit("auth-error", error);
                                let _ = w.close(); let _ = std::fs::remove_dir_all(&auth_data_dir); break;
                            }
                        }
                        let _ = w.close();
                        let _ = std::fs::remove_dir_all(&auth_data_dir);
                        let _ = app_poll.emit("vk-auth-changed", true);
                        break;
                    }
                    Err(e) => {
                        eprintln!("[vk-auth] fetch_web_token error: {e:#}");
                    }
                }
            }
        }
    });

    Ok(())
}

#[tauri::command]
async fn vk_login_password(
    login: String,
    password: String,
    code_2fa: Option<String>,
    captcha_sid: Option<String>,
    captcha_key: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<vkmusic::VkAuthResult, String> {
    let auth_gen = state.vk_auth_generation.fetch_add(1, Ordering::SeqCst) + 1;
    #[cfg(not(target_os = "android"))]
    if let Some(window) = state.app_handle.get_webview_window("vk-auth") { let _ = window.close(); }
    let proxy = state.config.read().await.proxies.vk.clone();
    let res = vkmusic::auth_password(
        login.trim(),
        &password,
        code_2fa.as_deref(),
        captcha_sid.as_deref(),
        captcha_key.as_deref(),
        &proxy,
    )
    .await
    .map_err(|e| e.to_string())?;

    if let vkmusic::VkAuthResult::Ok { ref token, user_id } = res {
        {
            let mut cfg = state.config.write().await;
            if state.vk_auth_generation.load(Ordering::SeqCst) != auth_gen { return Err("Вход VK отменён".into()); }
            commit_auth_config(&mut cfg, |next| {
                next.vk_token = Some(token.clone()); next.vk_user_id = Some(user_id); next.vk_cookie = None;
            })?;
        }
        let _ = state.app_handle.emit("vk-auth-changed", true);
    }

    Ok(res)
}

#[tauri::command]
async fn vk_login_token(token: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let auth_gen = state.vk_auth_generation.fetch_add(1, Ordering::SeqCst) + 1;
    #[cfg(not(target_os = "android"))]
    if let Some(window) = state.app_handle.get_webview_window("vk-auth") { let _ = window.close(); }
    let raw = token.trim();
    let extracted = if let Some(pos) = raw.find("access_token=") {
        let after = &raw[pos + "access_token=".len()..];
        after.split(&['&', '#', ' ', '\n', '\r'][..]).next().unwrap_or("")
    } else {
        raw
    };
    let clean = extracted.trim().to_string();
    if clean.is_empty() {
        return Err("Пустой токен".into());
    }
    let proxy = state.config.read().await.proxies.vk.clone();
    // Verify token works by fetching 1 track
    vkmusic::get_my_audio(&clean, 1, &proxy)
        .await
        .map_err(|e| format!("Токен не подошёл: {e}"))?;
    let account_id = vkmusic::get_account_id(&clean, &proxy).await.map_err(|e| e.to_string())?;

    {
        let mut cfg = state.config.write().await;
        if state.vk_auth_generation.load(Ordering::SeqCst) != auth_gen { return Err("Вход VK отменён".into()); }
        commit_auth_config(&mut cfg, |next| { next.vk_token = Some(clean); next.vk_cookie = None; next.vk_user_id = Some(account_id); })?;
    }
    let _ = state.app_handle.emit("vk-auth-changed", true);
    Ok(())
}

#[tauri::command]
async fn logout_vk(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.vk_auth_generation.fetch_add(1, Ordering::SeqCst);
    #[cfg(not(target_os = "android"))]
    if let Some(window) = state.app_handle.get_webview_window("vk-auth") { let _ = window.close(); }
    {
        let mut cfg = state.config.write().await;
        commit_auth_config(&mut cfg, |next| {
            next.vk_token = None; next.vk_cookie = None; next.vk_user_id = None;
        })?;
    }
    let _ = state.app_handle.emit("vk-auth-changed", false);
    Ok(())
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn open_yt_login(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    run_android_auth_flow("yt", app, state.inner().clone()).await
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn open_yt_login(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("yt-auth") {
        let _ = existing.set_focus();
        return Ok(());
    }

    let auth_gen = state.yt_auth_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let auth_data_dir = create_auth_directory("yt", auth_gen)?;
    let route = state.config.read().await.proxies.yt.clone();

    let parsed_url: url::Url =
        "https://accounts.google.com/ServiceLogin?continue=https://music.youtube.com/"
            .parse()
            .map_err(|e: url::ParseError| e.to_string())?;

    let mut builder = WebviewWindowBuilder::new(&app, "yt-auth", WebviewUrl::External(parsed_url))
        .title("Вход в YouTube Music")
        .inner_size(540.0, 680.0)
        .resizable(true)
        .user_agent(ytmusic::YT_UA)
        .data_directory(auth_data_dir.clone());
    if let Some(proxy) = crate::config::effective_proxy_url(&route) {
        let proxy = proxy.replace("socks5h://", "socks5://").parse().map_err(|e| format!("Прокси окна входа: {e}"))?;
        builder = builder.proxy_url(proxy);
    }
    let _win = builder.build()
        .map_err(|e| { let _ = std::fs::remove_dir_all(&auth_data_dir); e.to_string() })?;

    let st_poll = state.inner().clone();
    let app_poll = app.clone();
    let yt_base: url::Url = "https://music.youtube.com".parse().unwrap();

    tauri::async_runtime::spawn(async move {
        let _auth_directory = AuthDirectory(auth_data_dir.clone());
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            if st_poll.yt_auth_generation.load(Ordering::SeqCst) != auth_gen {
                let _ = std::fs::remove_dir_all(&auth_data_dir); break;
            }
            let Some(w) = app_poll.get_webview_window("yt-auth") else {
                let _ = std::fs::remove_dir_all(&auth_data_dir); break;
            };
            let on_ytm = w
                .url()
                .map(|u| u.host_str() == Some("music.youtube.com"))
                .unwrap_or(false);
            if !on_ytm {
                continue;
            }
            if let Ok(cookies) = w.cookies_for_url(yt_base.clone()) {
                let sapisid = cookies
                    .iter()
                    .find(|c| c.name() == "SAPISID" || c.name() == "__Secure-3PAPISID" || c.name() == "__Secure-1PAPISID")
                    .map(|c| c.value().to_string())
                    .filter(|v| !v.is_empty());
                if let Some(sap) = sapisid {
                    let cookie_str = cookies
                        .iter()
                        .map(|c| format!("{}={}", c.name(), c.value()))
                        .collect::<Vec<_>>()
                        .join("; ");
                    {
                        let mut cfg = st_poll.config.write().await;
                        if st_poll.yt_auth_generation.load(Ordering::SeqCst) != auth_gen { break; }
                        if let Err(error) = commit_auth_config(&mut cfg, |next| {
                            next.saved_yt_playlist_id = None;
                            next.yt_cookie = Some(cookie_str); next.yt_sapisid = Some(sap);
                        }) {
                            let _ = app_poll.emit("auth-error", error);
                            let _ = w.close(); let _ = std::fs::remove_dir_all(&auth_data_dir); break;
                        }
                    }
                    st_poll.stream_cache.write().await.clear();
                    ytmusic::clear_account_caches().await;
                    let _ = w.close();
                    let _ = std::fs::remove_dir_all(&auth_data_dir);
                    let _ = app_poll.emit("yt-auth-changed", true);
                    break;
                }
            }
        }
    });

    Ok(())
}

#[tauri::command]
async fn yt_login_cookie(
    cookie: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let auth_gen = state.yt_auth_generation.fetch_add(1, Ordering::SeqCst) + 1;
    #[cfg(not(target_os = "android"))]
    if let Some(window) = state.app_handle.get_webview_window("yt-auth") { let _ = window.close(); }
    let clean = cookie.trim().to_string();
    if clean.is_empty() {
        return Err("Вставьте строку Cookie от music.youtube.com".into());
    }

    let extract_cookie_val = |name: &str| -> Option<String> {
        clean.split(';').find_map(|part| {
            let trimmed = part.trim();
            let (k, v) = trimmed.split_once('=')?;
            if k.trim() == name && !v.trim().is_empty() {
                Some(v.trim().to_string())
            } else {
                None
            }
        })
    };

    let sapisid = extract_cookie_val("SAPISID")
        .or_else(|| extract_cookie_val("__Secure-3PAPISID"))
        .or_else(|| extract_cookie_val("__Secure-1PAPISID"))
        .ok_or_else(|| "В Cookie не найден SAPISID / __Secure-3PAPISID".to_string())?;

    let proxy = state.config.read().await.proxies.yt.clone();
    ytmusic::get_library_playlists(&clean, &sapisid, &proxy)
        .await
        .map_err(|e| format!("Не удалось войти с этими Cookie: {e}"))?;

    {
        let mut cfg = state.config.write().await;
        if state.yt_auth_generation.load(Ordering::SeqCst) != auth_gen { return Err("Вход YouTube отменён".into()); }
        commit_auth_config(&mut cfg, |next| {
            next.saved_yt_playlist_id = None; next.yt_cookie = Some(clean); next.yt_sapisid = Some(sapisid);
        })?;
    }
    state.stream_cache.write().await.clear();
    ytmusic::clear_account_caches().await;
    let _ = state.app_handle.emit("yt-auth-changed", true);
    Ok(())
}

#[tauri::command]
async fn logout_yt(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.yt_auth_generation.fetch_add(1, Ordering::SeqCst);
    #[cfg(not(target_os = "android"))]
    if let Some(window) = state.app_handle.get_webview_window("yt-auth") { let _ = window.close(); }
    {
        let mut cfg = state.config.write().await;
        commit_auth_config(&mut cfg, |next| {
            next.saved_yt_playlist_id = None; next.yt_cookie = None; next.yt_sapisid = None;
        })?;
    }
    state.stream_cache.write().await.clear();
    ytmusic::clear_account_caches().await;
    let _ = state.app_handle.emit("yt-auth-changed", false);
    Ok(())
}

#[cfg(target_os = "android")]
struct AndroidPlayerHandle(tauri::plugin::PluginHandle<tauri::Wry>);

#[cfg(target_os = "android")]
fn android_player_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("android-player")
        .setup(|app, api| {
            let handle = api.register_android_plugin("ru.littlescout.unimusic", "AudioPlugin")?;
            app.manage(AndroidPlayerHandle(handle));
            Ok(())
        })
        .build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    {
        builder = builder.plugin(android_player_plugin());
    }

    builder
        .setup(move |app| {
            let app_handle = app.handle().clone();
            if let Ok(data_dir) = app.path().app_data_dir() {
                config::set_base_data_dir(data_dir);
            }
            if let Ok(cache_dir) = app.path().app_cache_dir() {
                audio_cache::set_base_cache_dir(cache_dir);
            }

            let cfg = load_config();
            audio_cache::set_offline_dir_override(cfg.offline_dir.as_deref());
            let initial_vol = cfg.volume;
            let initial_eq = cfg.eq_bands.clone();
            let initial_norm = cfg.normalize_audio;

            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<(u64, PlayerEvent)>();
            let (mpris_tx, mut mpris_rx) = mpsc::unbounded_channel::<MprisCommand>();

            #[cfg(not(target_os = "android"))]
            let mpv = tauri::async_runtime::block_on(async { MpvEngine::start(ev_tx) })?;
            #[cfg(target_os = "android")]
            let mpv = {
                let handle = app.state::<AndroidPlayerHandle>().0.clone();
                MpvEngine::start_android(handle, ev_tx, mpris_tx.clone())
            };
            mpv.send(MpvCmd::SetVolume(initial_vol));
            if !initial_eq.is_empty() || initial_norm {
                mpv.send(MpvCmd::SetAf {
                    bands: initial_eq,
                    normalize: initial_norm,
                });
            }

            let mut last_sess = load_session();
            for track in last_sess.queue.iter_mut().chain(last_sess.recent_tracks.iter_mut()) {
                if track.source == Source::Yt || cfg.vk_token.is_some() {
                    track.stream_url = None;
                }
            }
            let mut snap_init = PlayerSnapshot {
                volume: initial_vol,
                ..Default::default()
            };
            if !last_sess.queue.is_empty() {
                let idx = last_sess.queue_index.filter(|&i| i < last_sess.queue.len()).unwrap_or(0);
                snap_init.current_track = Some(last_sess.queue[idx].clone());
                snap_init.queue = last_sess.queue;
                snap_init.queue_index = Some(idx);
                snap_init.position = last_sess.position;
                snap_init.shuffle = last_sess.shuffle;
                snap_init.repeat = last_sess.repeat.unwrap_or(RepeatMode::Off);
            }

            let snapshot = Arc::new(RwLock::new(snap_init));
            let config_arc = Arc::new(RwLock::new(cfg));
            let mpris_holder = Arc::new(Mutex::new(None));
            let tray = TrayHandle::spawn(mpris_tx.clone());
            let warp = warp_manager::WarpManager::new();

            let state = Arc::new(AppState {
                config: config_arc,
                snapshot: snapshot.clone(),
                recent_tracks: Arc::new(RwLock::new(last_sess.recent_tracks)),
                last_playlist: Arc::new(RwLock::new(last_sess.last_playlist)),
                sleep_deadline: Arc::new(RwLock::new(None)),
                stream_cache: Arc::new(RwLock::new(StreamCacheMap::default())),
                caching_in_progress: Arc::new(Mutex::new(std::collections::HashSet::new())),
                download_queue: Arc::new(Mutex::new(Vec::new())),
                download_notify: Arc::new(tokio::sync::Notify::new()),
                shuffle_state: Arc::new(Mutex::new(ShuffleState::default())),
                has_loaded: AtomicBool::new(false),
                focus_pause_generation: AtomicU64::new(0),
                vk_auth_generation: AtomicU64::new(0),
                yt_auth_generation: AtomicU64::new(0),
                play_generation: AtomicU64::new(0),
                resolving_generation: AtomicU64::new(0),
                mpv,
                mpris: mpris_holder.clone(),
                tray,
                inhibit: Arc::new(inhibit::SleepInhibitor::new()),
                warp: warp.clone(),
                app_handle: app_handle.clone(),
            });

            vkmusic::set_auth_config(state.config.clone());
            app.manage(state.clone());
            #[cfg(target_os = "linux")]
            audio_focus::start(state.clone());

            // Pre-warm DNS + TLS connection pool to YouTube Music in background
            {
                let yt_cfg_warm = state.config.try_read().ok().map(|g| g.proxies.yt.clone());
                if let Some(p) = yt_cfg_warm {
                    ytmusic::warm_up_async(p);
                }
            }

            // Start built-in Cloudflare WARP (usque) in background if enabled
            let st_warp = state.clone();
            tauri::async_runtime::spawn(async move {
                let (yt_cfg, saved_prof) = {
                    let g = st_warp.config.read().await;
                    (g.proxies.yt.clone(), g.warp_profile.clone())
                };
                if yt_cfg.mode == crate::models::ProxyMode::Warp {
                    #[cfg(target_os = "android")]
                    {
                        if crate::yt_fallback::ensure_tls_fragmenter().await.is_ok() {
                            crate::yt_fallback::set_tls_fallback_active(true);
                        }
                    }
                    let fb = crate::config::normalize_proxy_url(&yt_cfg.url);
                    match st_warp
                        .warp
                        .ensure_running(
                            Some(&st_warp.app_handle),
                            fb.as_deref(),
                            saved_prof.as_ref(),
                        )
                        .await
                    {
                        Ok(Some(working_prof)) => {
                            let mut cfg = st_warp.config.write().await;
                            cfg.warp_profile = Some(working_prof);
                            let _ = save_config(&cfg);
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("[warp_manager] failed to start: {e}"),
                    }
                }
            });

            // Background offline download queue worker
            let st_dl = state.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let next_item: Option<(String, Track)> = {
                        let mut q = st_dl.download_queue.lock().await;
                        if let Some(item) = q.iter_mut().find(|i| i.status == "queued") {
                            item.status = "downloading".to_string();
                            item.stage = "Скачивание и Opus...".to_string();
                            item.error = None;
                            Some((item.key.clone(), item.track.clone()))
                        } else {
                            None
                        }
                    };
                    let Some((key, track)) = next_item else {
                        st_dl.download_notify.notified().await;
                        continue;
                    };
                    emit_download_state(&st_dl).await;
                    let res = resolve_and_cache_track(&st_dl, &track).await;
                    {
                        let mut q = st_dl.download_queue.lock().await;
                        if let Some(item) = q.iter_mut().find(|i| i.key == key) {
                            match &res {
                                Ok(_) => {
                                    item.status = "done".to_string();
                                    item.stage = "Готово".to_string();
                                    item.error = None;
                                }
                                Err(e) => {
                                    item.status = "error".to_string();
                                    item.stage = "Ошибка".to_string();
                                    item.error = Some(e.clone());
                                }
                            }
                        }
                    }
                    emit_download_state(&st_dl).await;
                }
            });

            // Sleep timer background ticker
            let st_sleep = state.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    let dl = *st_sleep.sleep_deadline.read().await;
                    if let Some(target) = dl {
                        let now = std::time::Instant::now();
                        if now >= target {
                            *st_sleep.sleep_deadline.write().await = None;
                            let _ = set_playback(&st_sleep, Some(false)).await;
                            {
                                let mut s = st_sleep.snapshot.write().await;
                                s.is_playing = false;
                                s.sleep_remaining_sec = None;
                            }
                            emit_snapshot(&st_sleep).await;
                        } else {
                            let rem = target.duration_since(now).as_secs();
                            let mut s = st_sleep.snapshot.write().await;
                            s.sleep_remaining_sec = Some(rem);
                        }
                    }
                }
            });

            // Start MPRIS2 server
            let mpris_snap = snapshot.clone();
            let mpris_h = mpris_holder.clone();
            tauri::async_runtime::spawn(async move {
                match MprisServer::start(mpris_snap, mpris_tx).await {
                    Ok(srv) => *mpris_h.lock().await = Some(srv),
                    Err(err) => eprintln!("[mpris] {err}"),
                }
            });

            // Handle mpv events
            let st_ev = state.clone();
            tauri::async_runtime::spawn(async move {
                let mut last_pos_emit = std::time::Instant::now();
                let mut retried_gen: Option<u64> = None;
                #[cfg(target_os = "linux")]
                let mut notified_gen = 0;
                while let Some((generation, ev)) = ev_rx.recv().await {
                    if let PlayerEvent::EffectError(ref message) = ev {
                        let _ = st_ev.app_handle.emit("audio-effect-error", message);
                        continue;
                    }
                    if generation == 0 || generation != st_ev.play_generation.load(Ordering::SeqCst) {
                        continue;
                    }
                    let ev = if matches!(ev, PlayerEvent::TrackEnded) {
                        let snap = st_ev.snapshot.read().await;
                        if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                        let expected = snap.current_track.as_ref().map(|t| t.duration as f64).unwrap_or(0.0);
                        let premature = crate::player::eof_is_premature(snap.position, snap.duration, expected);
                        eprintln!("[player] eof generation={generation} position={:.2} duration={:.2} expected={expected:.2} premature={premature}", snap.position, snap.duration);
                        if premature {
                            PlayerEvent::Error("Поток оборвался до конца трека".into())
                        } else { ev }
                    } else { ev };
                    match ev {
                        PlayerEvent::Position(pos) => {
                            if st_ev.resolving_generation.load(Ordering::SeqCst) != 0 {
                                continue;
                            }
                            let dur = {
                                let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                                s.position = pos;
                                s.duration
                            };
                            if last_pos_emit.elapsed().as_millis() >= 500 {
                                last_pos_emit = std::time::Instant::now();
                                let _ = st_ev.app_handle.emit(
                                    "player-pos",
                                    PosPayload {
                                        position: pos,
                                        duration: dur,
                                    },
                                );
                            }
                        }
                        PlayerEvent::Duration(dur) => {
                            if st_ev.resolving_generation.load(Ordering::SeqCst) != 0 {
                                continue;
                            }
                            let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                            s.duration = dur;
                        }
                        PlayerEvent::Paused(paused) => {
                            if st_ev.resolving_generation.load(Ordering::SeqCst) != 0 {
                                continue;
                            }
                            {
                                let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                                s.is_playing = s.wants_playback && !paused && !s.is_buffering;
                            }
                            emit_snapshot(&st_ev).await;
                        }
                        PlayerEvent::Buffering(buf) => {
                            let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                            s.is_buffering = buf;
                            s.is_playing = !buf && s.wants_playback;
                            drop(s);
                            emit_snapshot(&st_ev).await;
                        }
                        PlayerEvent::AudioStarted => {
                            yt_perf::finish_audio_started(generation);
                            #[cfg(target_os = "linux")]
                            if notified_gen != generation && st_ev.config.read().await.track_notifications {
                                notified_gen = generation;
                                if let Some(t) = st_ev.snapshot.read().await.current_track.clone() {
                                    tauri::async_runtime::spawn(async move {
                                        let _ = tokio::process::Command::new("notify-send")
                                            .args(["-a", "ScoutDeck", "-i", "scoutdeck", "-t", "3000", "--", &t.title, &t.artist])
                                            .status().await;
                                    });
                                }
                            }
                            let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                            s.is_buffering = false;
                            s.is_playing = s.wants_playback;
                            drop(s);
                            emit_snapshot(&st_ev).await;
                        }
                        PlayerEvent::TrackEnded => {
                            if st_ev.resolving_generation.load(Ordering::SeqCst) != 0 {
                                continue;
                            }
                            let snapshot = st_ev.snapshot.read().await;
                            if st_ev.play_generation.load(Ordering::SeqCst) != generation
                                || !st_ev.has_loaded.swap(false, Ordering::SeqCst) {
                                continue;
                            }
                            drop(snapshot);
                            if let Err(message) = advance_or_auto_wave_for_generation(&st_ev, generation).await {
                                let _ = st_ev.app_handle.emit("player-error", message);
                            }
                        }
                        PlayerEvent::AudioBitrate(kbps) => {
                            let changed = {
                                let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                                if s.audio_bitrate_kbps != kbps {
                                    s.audio_bitrate_kbps = kbps;
                                    true
                                } else {
                                    false
                                }
                            };
                            if changed {
                                emit_snapshot(&st_ev).await;
                            }
                        }
                        PlayerEvent::AudioCodec(codec) => {
                            let changed = {
                                let mut s = st_ev.snapshot.write().await;
                                if st_ev.play_generation.load(Ordering::SeqCst) != generation { continue; }
                                if s.audio_codec != codec {
                                    s.audio_codec = codec;
                                    true
                                } else {
                                    false
                                }
                            };
                            if changed {
                                emit_snapshot(&st_ev).await;
                            }
                        }
                        PlayerEvent::EffectError(message) => {
                            let _ = st_ev.app_handle.emit("audio-effect-error", message);
                        }
                        PlayerEvent::Error(err_msg) => {
                            if crate::player::should_ignore_player_error(
                                st_ev.resolving_generation.load(Ordering::SeqCst),
                            ) {
                                continue;
                            }
                            let gen_now = generation;
                            let cur_track = st_ev.snapshot.read().await.current_track.clone();
                            if let Some(track) = cur_track {
                                if track.source == Source::Yt {
                                    st_ev.stream_cache.write().await.remove(&track.id);
                                }
                                if track.source == Source::Vk && st_ev.mpv.available() && retried_gen != Some(gen_now)
                                    && track.stream_url.is_some() && !audio_cache::is_track_cached(&track)
                                {
                                    let cfg = st_ev.config.read().await.clone();
                                    if let Some(token) = cfg.vk_token {
                                        retried_gen = Some(gen_now);
                                        {
                                            let mut s = st_ev.snapshot.write().await;
                                            if st_ev.play_generation.load(Ordering::SeqCst) != gen_now { continue; }
                                            s.is_playing = false;
                                            s.is_buffering = true;
                                        }
                                        emit_snapshot(&st_ev).await;
                                        let refreshed = vkmusic::resolve_track_url(&token, &track, &cfg.proxies.vk).await;
                                        let mut s = st_ev.snapshot.write().await;
                                        if st_ev.play_generation.load(Ordering::SeqCst) != gen_now { continue; }
                                        if let Some(i) = s.queue_index {
                                            if let Some(t) = s.queue.get_mut(i) {
                                                t.stream_url = refreshed.as_ref().ok().cloned();
                                            }
                                        }
                                        if let Ok(url) = refreshed {
                                            st_ev.mpv.send(MpvCmd::Load {
                                                start_position: s.position.max(0.0),
                                                generation: gen_now,
                                                paused: !s.wants_playback,
                                                url,
                                                proxy: mpv_proxy_arg(&cfg.proxies.vk),
                                                user_agent: Some(vkmusic::user_agent(&vkmusic::current_token(&token).await).to_owned()),
                                            });
                                            continue;
                                        }
                                    }
                                }
                                if track.source == Source::Yt && st_ev.mpv.available() && retried_gen != Some(gen_now) {
                                    retried_gen = Some(gen_now);
                                    {
                                        let s = st_ev.snapshot.read().await;
                                        if st_ev.play_generation.load(Ordering::SeqCst) != gen_now { continue; }
                                        st_ev.resolving_generation.store(gen_now, Ordering::SeqCst);
                                        drop(s);
                                    }
                                    st_ev.stream_cache.write().await.remove(&track.id);
                                    yt_perf::bump_retry(gen_now, &err_msg);
                                    {
                                        let mut s = st_ev.snapshot.write().await;
                                        s.is_buffering = true;
                                        s.is_playing = false;
                                    }
                                    emit_snapshot(&st_ev).await;
                                    let st_retry = st_ev.clone();
                                    let tid = track.id.clone();
                                    let first_err = err_msg.clone();
                                    tauri::async_runtime::spawn(async move {
                                        let yt_proxy = st_retry.config.read().await.proxies.yt.clone();
                                        let fb_res: anyhow::Result<ytmusic::ResolvedYtStream> = {
                                            #[cfg(target_os = "android")]
                                            {
                                                match resolve_yt_via_android_webview(&st_retry.app_handle, &tid).await {
                                                    Ok((u, ua)) => Ok(ytmusic::ResolvedYtStream {
                                                        url: u,
                                                        ua,
                                                        playback_proxy: None,
                                                        profile: "WEBVIEW".to_string(),
                                                        is_opus: false,
                                                        probe_ms: -1,
                                                        dns_tls_ms: -1,
                                                        http_status: -1,
                                                    }),
                                                    Err(_) => ytmusic::resolve_stream_detailed(&tid, &yt_proxy, false, 1).await,
                                                }
                                            }
                                            #[cfg(not(target_os = "android"))]
                                            {
                                                ytmusic::resolve_stream_detailed(&tid, &yt_proxy, false, 0).await
                                            }
                                        };
                                        let _ = st_retry.resolving_generation.compare_exchange(
                                            gen_now,
                                            0,
                                            Ordering::SeqCst,
                                            Ordering::SeqCst,
                                        );
                                        match fb_res {
                                            Ok(r) => {
                                                if st_retry.play_generation.load(Ordering::SeqCst) != gen_now {
                                                    return;
                                                }
                                                let load_url_proxy = if r.url.contains("googlevideo.com") {
                                                    let up_cfg = proxy_cfg_for_playback(r.playback_proxy.as_deref(), &yt_proxy);
                                                    match yt_proxy::register_stream(r.url.clone(), r.ua.clone(), up_cfg).await {
                                                        Ok(lu) => (lu, Some(String::new())),
                                                        Err(_) => (r.url.clone(), r.playback_proxy.clone()),
                                                    }
                                                } else {
                                                    (r.url.clone(), r.playback_proxy.clone())
                                                };
                                                st_retry.stream_cache.write().await.insert(
                                                    tid,
                                                    CachedStreamEntry {
                                                        url: r.url.clone(),
                                                        ua: r.ua.clone(),
                                                        proxy: r.playback_proxy.clone(),
                                                        profile: r.profile,
                                                        is_opus: r.is_opus,
                                                        inserted_at: std::time::Instant::now(),
                                                    },
                                                );
                                                let snap = st_retry.snapshot.read().await;
                                                if st_retry.play_generation.load(Ordering::SeqCst) != gen_now {
                                                    return;
                                                }
                                                yt_perf::mark_load(gen_now);
                                                st_retry.mpv.send(MpvCmd::Load {
                                                    start_position: snap.position.max(0.0),
                                                    generation: gen_now,
                                                    paused: !snap.wants_playback,
                                                    url: load_url_proxy.0,
                                                    proxy: load_url_proxy.1,
                                                    user_agent: Some(r.ua),
                                                });
                                            }
                                            Err(fb_err) => {
                                                if st_retry.play_generation.load(Ordering::SeqCst) != gen_now {
                                                    return;
                                                }
                                                yt_perf::finish_with_error(gen_now, &format!("{first_err} | {fb_err}"));
                                                {
                                                    let mut s = st_retry.snapshot.write().await;
                                                    if st_retry.play_generation.load(Ordering::SeqCst) != gen_now { return; }
                                                    st_retry.has_loaded.store(false, Ordering::SeqCst);
                                                    s.wants_playback = false;
                                                    s.is_buffering = false;
                                                    s.is_playing = false;
                                                }
                                                emit_snapshot(&st_retry).await;
                                                let _ = st_retry.app_handle.emit(
                                                    "player-error",
                                                    serde_json::json!({
                                                        "trackId": tid,
                                                        "message": format!("{first_err} | {fb_err}")
                                                    }),
                                                );
                                            }
                                        }
                                    });
                                    continue;
                                }
                                if track.source == Source::Yt {
                                    yt_perf::finish_with_error(gen_now, &err_msg);
                                }
                                {
                                    let mut s = st_ev.snapshot.write().await;
                                    if st_ev.play_generation.load(Ordering::SeqCst) != gen_now { continue; }
                                    st_ev.has_loaded.store(false, Ordering::SeqCst);
                                    s.wants_playback = false;
                                    s.is_buffering = false;
                                    s.is_playing = false;
                                }
                                emit_snapshot(&st_ev).await;
                                let _ = st_ev.app_handle.emit(
                                    "player-error",
                                    serde_json::json!({
                                        "trackId": track.id,
                                        "message": err_msg
                                    }),
                                );
                            }
                        }
                    }
                }
            });

            // Handle MPRIS2 / Tray commands
            let st_cmd = state.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(cmd) = mpris_rx.recv().await {
                    match cmd {
                        MprisCommand::Play | MprisCommand::Pause | MprisCommand::PlayPause => {
                            let desired = match cmd {
                                MprisCommand::Play => Some(true),
                                MprisCommand::Pause => Some(false),
                                _ => None,
                            };
                            let st = st_cmd.clone();
                            tauri::async_runtime::spawn(async move {
                                if let Err(message) = set_playback(&st, desired).await {
                                    let _ = st.app_handle.emit("player-error", message);
                                }
                            });
                        }
                        MprisCommand::Stop => stop_playback(&st_cmd).await,
                        MprisCommand::Next => {
                            eprintln!("[player] next source=mpris_or_tray");
                            let st = st_cmd.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = advance_or_auto_wave(&st).await;
                            });
                        }
                        MprisCommand::Previous => {
                            let st = st_cmd.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = previous_track(&st).await;
                            });
                        }
                        MprisCommand::SeekOffset(offset_us) => {
                            let new_pos = {
                                let s = st_cmd.snapshot.read().await;
                                (s.position + (offset_us as f64 / 1_000_000.0)).max(0.0)
                            };
                            seek_playback(&st_cmd, new_pos).await;
                        }
                        MprisCommand::SetPosition(pos_us) => {
                            let new_pos = (pos_us as f64 / 1_000_000.0).max(0.0);
                            seek_playback(&st_cmd, new_pos).await;
                        }
                        MprisCommand::SetVolume(vol) => {
                            st_cmd.mpv.send(MpvCmd::SetVolume(vol));
                            {
                                let mut s = st_cmd.snapshot.write().await;
                                s.volume = vol;
                            }
                            emit_snapshot(&st_cmd).await;
                        }
                        MprisCommand::ToggleShuffle => {
                            let _ = toggle_shuffle_state(&st_cmd).await;
                        }
                        MprisCommand::CycleRepeat => {
                            {
                                let mut s = st_cmd.snapshot.write().await;
                                s.repeat = match s.repeat {
                                    RepeatMode::Off => RepeatMode::All,
                                    RepeatMode::All => RepeatMode::One,
                                    RepeatMode::One => RepeatMode::Off,
                                };
                            }
                            emit_snapshot(&st_cmd).await;
                        }
                        MprisCommand::SetEqPreset(preset_id) => {
                            let bands = eq_preset_bands(&preset_id);
                            let norm = st_cmd.config.read().await.normalize_audio;
                            st_cmd.mpv.send(MpvCmd::SetAf {
                                bands: bands.clone(),
                                normalize: norm,
                            });
                            {
                                let mut c = st_cmd.config.write().await;
                                c.eq_preset = preset_id;
                                c.eq_bands = bands;
                                let _ = save_config(&c);
                            }
                            emit_snapshot(&st_cmd).await;
                        }
                        MprisCommand::SetSleepTimer(mins) => {
                            {
                                let mut dl = st_cmd.sleep_deadline.write().await;
                                *dl = if mins == 0 {
                                    None
                                } else {
                                    Some(
                                        std::time::Instant::now()
                                            + std::time::Duration::from_secs(mins * 60),
                                    )
                                };
                            }
                            {
                                let mut s = st_cmd.snapshot.write().await;
                                s.sleep_remaining_sec =
                                    if mins == 0 { None } else { Some(mins * 60) };
                            }
                            emit_snapshot(&st_cmd).await;
                        }
                        MprisCommand::Raise => {
                            if let Some(w) = st_cmd.app_handle.get_webview_window("main") {
                                if w.is_visible().unwrap_or(false) {
                                    let _ = w.set_focus();
                                } else {
                                    let _ = w.show();
                                    let _ = w.set_focus();
                                }
                            }
                        }
                        MprisCommand::Quit => {
                            persist_session_now(&st_cmd).await;
                            st_cmd.warp.kill_child();
                            st_cmd.mpv.force_kill();
                            st_cmd.app_handle.exit(0);
                        }
                    }
                }
            });

            // Minimize to tray or quit cleanly on close (desktop only)
            #[cfg(not(target_os = "android"))]
            {
                let st_win = state.clone();
                if let Some(main_win) = app.get_webview_window("main") {
                    let win_clone = main_win.clone();
                    main_win.on_window_event(move |event| {
                        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                            let min_tray = tauri::async_runtime::block_on(async {
                                persist_session_now(&st_win).await;
                                st_win.config.read().await.minimize_to_tray
                            });
                            if st_win.tray.is_available() && min_tray {
                                api.prevent_close();
                                let _ = win_clone.hide();
                            } else {
                                st_win.warp.kill_child();
                                st_win.mpv.force_kill();
                                std::process::exit(0);
                            }
                        }
                    });
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_app_config,
            setup_kde_hotkeys,
            clear_stream_cache,
            get_audio_cache_stats,
            get_offline_tracks,
            get_offline_dir,
            open_offline_folder,
            get_offline_playlists,
            save_playlist_offline,
            remove_offline_playlist,
            get_download_queue,
            enqueue_downloads,
            cancel_pending_downloads,
            clear_finished_downloads,
            retry_failed_downloads,
            clear_audio_cache,
            check_cached_tracks,
            cache_track_now,
            uncache_track,
            get_smart_lyrics,
            search_lyrics_manual,
            get_snapshot,
            play_queue,
            enqueue_track,
            enqueue_next,
            reorder_queue,
            remove_from_queue,
            clear_queue,
            get_recent,
            get_last_playlist,
            set_sleep_timer,
            get_vk_lyrics,
            toggle_play,
            next_track,
            prev_track,
            seek_to,
            set_volume,
            set_equalizer,
            toggle_shuffle,
            cycle_repeat,
            get_home,
            search_all,
            search_all_detailed,
            get_related_tracks,
            get_artist_tracks,
            get_all_playlists,
            add_custom_yt_playlist,
            remove_custom_yt_playlist,
            get_playlist_tracks_unified,
            toggle_like,
            open_vk_login,
            vk_login_password,
            vk_login_token,
            logout_vk,
            open_yt_login,
            yt_login_cookie,
            logout_yt,
            check_for_update,
            install_update,
            open_external_url,
            set_mini_mode,
            set_autostart,
            get_warp_status,
            get_warp_logs,
            reset_warp_config,
            reconnect_warp,
            save_track_to_yt_playlist,
            remove_track_from_yt_playlist,
            get_saved_yt_playlist,
            save_track_to_vk,
            get_vk_selections,
            get_yt_selections,
            get_local_playlists,
            create_local_playlist,
            update_local_playlist_meta,
            delete_local_playlist,
            add_track_to_local_playlist,
            remove_track_from_local_playlist,
            get_playlist_cover_overrides,
            set_playlist_cover_override,
            search_covers,
            generate_smart_playlist
        ])
        .build(tauri::generate_context!())
        .expect("error while building ScoutDeck")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(st) = app_handle.try_state::<Arc<AppState>>() {
                    st.warp.kill_child();
                    st.mpv.force_kill();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "android"))]
    #[test]
    fn auth_profiles_are_isolated_private_and_removed_on_drop() {
        let first = super::create_auth_directory("test", 1).unwrap();
        let second = super::create_auth_directory("test", 1).unwrap();
        assert_ne!(first, second);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&first).unwrap().permissions().mode() & 0o777, 0o700);
        }
        std::fs::write(first.join("test-cookie"), "synthetic").unwrap();
        drop(super::AuthDirectory(first.clone()));
        drop(super::AuthDirectory(second.clone()));
        assert!(!first.exists() && !second.exists());
    }

    use super::*;
    use crate::models::{ProxyConfig, ProxyMode};

    #[test]
    fn stream_cache_expires_and_stays_bounded() {
        let mut cache = StreamCacheMap::default();
        let entry = CachedStreamEntry {
            url: String::new(), ua: String::new(), proxy: None, profile: String::new(),
            is_opus: false, inserted_at: std::time::Instant::now(),
        };
        for i in 0..150 { cache.insert(i.to_string(), entry.clone()); }
        assert_eq!(cache.0.len(), 128);
        cache.insert("expired".into(), CachedStreamEntry {
            inserted_at: entry.inserted_at - std::time::Duration::from_secs(STREAM_CACHE_TTL_SECS),
            ..entry
        });
        assert!(cache.get("expired").is_none());
    }

    #[test]
    fn proxy_cfg_for_playback_matches_resolved_route() {
        let warp_cfg = ProxyConfig {
            mode: ProxyMode::Warp,
            url: String::new(),
        };
        let direct = proxy_cfg_for_playback(Some(""), &warp_cfg);
        assert_eq!(direct.mode, ProxyMode::Direct);
        assert_eq!(direct.url, "");

        let custom = proxy_cfg_for_playback(Some("socks5://127.0.0.1:10808"), &warp_cfg);
        assert_eq!(custom.mode, ProxyMode::Custom);
        assert_eq!(custom.url, "socks5://127.0.0.1:10808");

        let fallback = proxy_cfg_for_playback(None, &warp_cfg);
        assert_eq!(fallback.mode, ProxyMode::Warp);
    }
}
