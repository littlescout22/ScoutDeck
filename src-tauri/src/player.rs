use crate::models::{PlayerSnapshot, RepeatMode, Track};
use serde_json::{json, Value};
#[cfg(all(unix, not(target_os = "android")))]
use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
#[cfg(not(target_os = "android"))]
use std::sync::Arc;
#[cfg(not(target_os = "android"))]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(all(unix, not(target_os = "android")))]
use tokio::net::UnixStream;
#[cfg(not(target_os = "android"))]
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
#[cfg(not(target_os = "android"))]
use tokio::sync::Mutex;

const EQ_FREQS: [u32; 10] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

pub fn build_mpv_af_filter(bands: &[f64], normalize: bool) -> String {
    let mut parts: Vec<String> = EQ_FREQS
        .iter()
        .enumerate()
        .filter_map(|(i, &freq)| {
            let g = bands.get(i).copied().unwrap_or(0.0).clamp(-12.0, 12.0);
            if g.abs() < 0.05 {
                None
            } else {
                Some(format!("equalizer=f={freq}:t=o:w=1.0:g={g:.1}"))
            }
        })
        .collect();
    if normalize {
        parts.push("dynaudnorm=f=150:g=15".to_string());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("lavfi=[{}]", parts.join(","))
    }
}

pub enum MpvCmd {
    Load {
        url: String,
        proxy: Option<String>,
        user_agent: Option<String>,
    },
    SetPause(bool),
    FadePause(bool),
    FadeOutForSwitch,
    Seek(f64),
    SetVolume(f64),
    SetAf {
        bands: Vec<f64>,
        normalize: bool,
    },
    SetMetadata {
        #[cfg_attr(not(target_os = "android"), allow(dead_code))]
        title: String,
        #[cfg_attr(not(target_os = "android"), allow(dead_code))]
        artist: String,
        #[cfg_attr(not(target_os = "android"), allow(dead_code))]
        cover_url: Option<String>,
    },
    Stop,
    Quit,
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    Position(f64),
    Duration(f64),
    Paused(bool),
    Buffering(bool),
    AudioStarted,
    TrackEnded,
    #[allow(dead_code)]
    AudioBitrate(Option<u32>),
    #[allow(dead_code)]
    AudioCodec(Option<String>),
    #[allow(dead_code)]
    Error(String),
}

#[cfg(not(target_os = "android"))]
pub struct MpvEngine {
    cmd_tx: mpsc::UnboundedSender<MpvCmd>,
    _child: Arc<Mutex<Option<Child>>>,
    child_pid: Option<u32>,
    #[cfg(unix)]
    socket_path: PathBuf,
}

#[cfg(not(target_os = "android"))]
impl MpvEngine {
    pub fn start(event_tx: mpsc::UnboundedSender<PlayerEvent>) -> anyhow::Result<Self> {
        let pid = std::process::id();
        #[cfg(unix)]
        let socket_path = std::env::temp_dir().join(format!("unimusic-mpv-{pid}.sock"));
        #[cfg(unix)]
        let _ = std::fs::remove_file(&socket_path);
        #[cfg(unix)]
        let ipc_target = socket_path.to_string_lossy().into_owned();
        #[cfg(windows)]
        let ipc_target = format!(r"\\.\pipe\unimusic-mpv-{pid}");

        let mpv_bin = crate::config::resolve_tool_bin("mpv");
        let mut cmd = Command::new(&mpv_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.arg("--idle=yes")
            .arg("--no-video")
            .arg("--no-terminal")
            .arg("--audio-display=no")
            .arg("--ytdl=no")
            .arg("--cache=yes")
            .arg("--cache-secs=30")
            .arg("--demuxer-readahead-secs=15")
            .arg("--demuxer-max-bytes=64M")
            .arg("--network-timeout=30")
            .arg("--stream-lavf-o=reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=3")
            .arg(format!("--input-ipc-server={ipc_target}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let child = cmd.spawn()?;
        let child_pid = child.id();

        let child_arc = Arc::new(Mutex::new(Some(child)));
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<MpvCmd>();
        let ipc_clone = ipc_target.clone();

        tokio::spawn(async move {
            #[cfg(unix)]
            let stream_opt = {
                let mut found = None;
                for _ in 0..40 {
                    if let Ok(s) = UnixStream::connect(&ipc_clone).await {
                        found = Some(s);
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                found
            };
            #[cfg(windows)]
            let stream_opt = {
                let mut found = None;
                for _ in 0..40 {
                    if let Ok(s) = tokio::net::windows::named_pipe::ClientOptions::new().open(&ipc_clone) {
                        found = Some(s);
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                found
            };

            let Some(stream) = stream_opt else {
                eprintln!("Failed to connect to mpv IPC socket/pipe");
                return;
            };

            let (reader, mut writer) = tokio::io::split(stream);
            let mut lines = BufReader::new(reader).lines();

            let init_cmds = [
                json!({"command": ["observe_property", 1, "time-pos"]}),
                json!({"command": ["observe_property", 2, "duration"]}),
                json!({"command": ["observe_property", 3, "pause"]}),
                json!({"command": ["observe_property", 4, "core-idle"]}),
                json!({"command": ["observe_property", 5, "paused-for-cache"]}),
                json!({"command": ["observe_property", 6, "audio-bitrate"]}),
                json!({"command": ["observe_property", 7, "audio-codec-name"]}),
            ];
            for cmd in init_cmds {
                let mut line = cmd.to_string();
                line.push('\n');
                let _ = writer.write_all(line.as_bytes()).await;
            }

            let mut last_pos_sent = -1.0_f64;
            let mut target_volume = 85.0_f64;
            let mut is_paused_now = true;
            let mut audio_started_sent = false;
            loop {
                tokio::select! {
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            MpvCmd::Load { url, proxy, user_agent } => {
                                audio_started_sent = false;
                                let p_val = proxy.unwrap_or_default();
                                eprintln!("[mpv] load host={} proxy={:?}", url.split('/').nth(2).unwrap_or("local"), p_val);
                                let c = json!({"command": ["set_property", "http-proxy", p_val]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                                let ua_val = user_agent.unwrap_or_else(|| "mpv".to_string());
                                let c_ua = json!({"command": ["set_property", "user-agent", ua_val]}).to_string() + "\n";
                                let _ = writer.write_all(c_ua.as_bytes()).await;
                                let headers = if url.contains("googlevideo.com") && ua_val.starts_with("Mozilla/") {
                                    vec!["Origin: https://music.youtube.com", "Referer: https://music.youtube.com/"]
                                } else {
                                    vec![]
                                };
                                let c_hdr = json!({"command": ["set_property", "http-header-fields", headers]}).to_string() + "\n";
                                let _ = writer.write_all(c_hdr.as_bytes()).await;
                                // Start at gentle fade-in floor
                                let c_v0 = json!({"command": ["set_property", "volume", 0.0]}).to_string() + "\n";
                                let _ = writer.write_all(c_v0.as_bytes()).await;
                                let _ = event_tx.send(PlayerEvent::AudioBitrate(None));
                                let _ = event_tx.send(PlayerEvent::AudioCodec(None));
                                let load = json!({"command": ["loadfile", url, "replace"]}).to_string() + "\n";
                                let _ = writer.write_all(load.as_bytes()).await;
                                let unpause = json!({"command": ["set_property", "pause", false]}).to_string() + "\n";
                                let _ = writer.write_all(unpause.as_bytes()).await;
                                is_paused_now = false;
                                // Smooth fade-in to target volume (~160ms)
                                for step in 1..=5 {
                                    let v = target_volume * (step as f64 / 5.0);
                                    let cv = json!({"command": ["set_property", "volume", v]}).to_string() + "\n";
                                    let _ = writer.write_all(cv.as_bytes()).await;
                                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                                }
                            }
                            MpvCmd::SetPause(p) => {
                                is_paused_now = p;
                                let cv = json!({"command": ["set_property", "volume", target_volume]}).to_string() + "\n";
                                let _ = writer.write_all(cv.as_bytes()).await;
                                let c = json!({"command": ["set_property", "pause", p]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                            }
                            MpvCmd::FadePause(p) => {
                                if p {
                                    for step in (0..5).rev() {
                                        let v = target_volume * (step as f64 / 5.0);
                                        let cv = json!({"command": ["set_property", "volume", v]}).to_string() + "\n";
                                        let _ = writer.write_all(cv.as_bytes()).await;
                                        tokio::time::sleep(std::time::Duration::from_millis(28)).await;
                                    }
                                    let c = json!({"command": ["set_property", "pause", true]}).to_string() + "\n";
                                    let _ = writer.write_all(c.as_bytes()).await;
                                    let cv = json!({"command": ["set_property", "volume", target_volume]}).to_string() + "\n";
                                    let _ = writer.write_all(cv.as_bytes()).await;
                                    is_paused_now = true;
                                } else {
                                    let cv0 = json!({"command": ["set_property", "volume", 0.0]}).to_string() + "\n";
                                    let _ = writer.write_all(cv0.as_bytes()).await;
                                    let c = json!({"command": ["set_property", "pause", false]}).to_string() + "\n";
                                    let _ = writer.write_all(c.as_bytes()).await;
                                    is_paused_now = false;
                                    for step in 1..=5 {
                                        let v = target_volume * (step as f64 / 5.0);
                                        let cv = json!({"command": ["set_property", "volume", v]}).to_string() + "\n";
                                        let _ = writer.write_all(cv.as_bytes()).await;
                                        tokio::time::sleep(std::time::Duration::from_millis(28)).await;
                                    }
                                }
                            }
                            MpvCmd::FadeOutForSwitch => {
                                if !is_paused_now {
                                    for step in (0..4).rev() {
                                        let v = target_volume * (step as f64 / 4.0);
                                        let cv = json!({"command": ["set_property", "volume", v]}).to_string() + "\n";
                                        let _ = writer.write_all(cv.as_bytes()).await;
                                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                                    }
                                }
                            }
                            MpvCmd::Seek(pos) => {
                                let c = json!({"command": ["seek", pos, "absolute"]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                            }
                            MpvCmd::SetVolume(vol) => {
                                target_volume = vol.clamp(0.0, 100.0);
                                let c = json!({"command": ["set_property", "volume", target_volume]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                            }
                            MpvCmd::SetAf { bands, normalize } => {
                                let af = build_mpv_af_filter(&bands, normalize);
                                let c = json!({"command": ["set_property", "af", af]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                            }
                            MpvCmd::SetMetadata { .. } => {}
                            MpvCmd::Stop => {
                                audio_started_sent = false;
                                is_paused_now = true;
                                let c = json!({"command": ["stop"]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                            }
                            MpvCmd::Quit => {
                                let c = json!({"command": ["quit"]}).to_string() + "\n";
                                let _ = writer.write_all(c.as_bytes()).await;
                                break;
                            }
                        }
                    }
                    Ok(Some(line)) = lines.next_line() => {
                        if let Ok(val) = serde_json::from_str::<Value>(&line) {
                            if let Some(ev) = val.get("event").and_then(|v| v.as_str()) {
                                match ev {
                                    "playback-restart" => {
                                        if !audio_started_sent {
                                            audio_started_sent = true;
                                            let _ = event_tx.send(PlayerEvent::AudioStarted);
                                        }
                                    }
                                    "property-change" => {
                                        let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                        match name {
                                            "time-pos" => {
                                                if let Some(t) = val.get("data").and_then(|v| v.as_f64()) {
                                                    if !audio_started_sent && t > 0.02 {
                                                        audio_started_sent = true;
                                                        let _ = event_tx.send(PlayerEvent::AudioStarted);
                                                    }
                                                    if (t - last_pos_sent).abs() >= 0.45 {
                                                        last_pos_sent = t;
                                                        let _ = event_tx.send(PlayerEvent::Position(t));
                                                    }
                                                }
                                            }
                                            "duration" => {
                                                if let Some(d) = val.get("data").and_then(|v| v.as_f64()) {
                                                    let _ = event_tx.send(PlayerEvent::Duration(d));
                                                }
                                            }
                                            "pause" => {
                                                if let Some(p) = val.get("data").and_then(|v| v.as_bool()) {
                                                    is_paused_now = p;
                                                    let _ = event_tx.send(PlayerEvent::Paused(p));
                                                }
                                            }
                                            "paused-for-cache" => {
                                                if let Some(b) = val.get("data").and_then(|v| v.as_bool()) {
                                                    let _ = event_tx.send(PlayerEvent::Buffering(b));
                                                }
                                            }
                                            "audio-bitrate" => {
                                                let kbps = val
                                                    .get("data")
                                                    .and_then(|v| v.as_f64())
                                                    .map(|bps| (bps / 1000.0).round() as u32)
                                                    .filter(|&k| k > 0);
                                                let _ = event_tx.send(PlayerEvent::AudioBitrate(kbps));
                                            }
                                            "audio-codec-name" => {
                                                let codec = val
                                                    .get("data")
                                                    .and_then(|v| v.as_str())
                                                    .map(|s| s.trim().to_uppercase())
                                                    .filter(|s| !s.is_empty());
                                                let _ = event_tx.send(PlayerEvent::AudioCodec(codec));
                                            }
                                            _ => {}
                                        }
                                    }
                                    "end-file" => {
                                        let reason = val.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                                        if reason != "eof" && reason != "stop" && reason != "redirect" {
                                            eprintln!("[mpv] end-file: {line}");
                                        }
                                        if reason == "eof" {
                                            let _ = event_tx.send(PlayerEvent::TrackEnded);
                                        } else if reason == "error" {
                                            let f_err = val
                                                .get("file_error")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("Ошибка воспроизведения потока");
                                            let _ = event_tx.send(PlayerEvent::Error(format!("mpv: {f_err}")));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    else => break,
                }
            }
        });

        Ok(Self {
            cmd_tx,
            _child: child_arc,
            child_pid,
            #[cfg(unix)]
            socket_path,
        })
    }

    pub fn send(&self, cmd: MpvCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn force_kill(&self) {
        let _ = self.cmd_tx.send(MpvCmd::Quit);
        if let Ok(mut guard) = self._child.try_lock() {
            if let Some(mut ch) = guard.take() {
                let _ = ch.start_kill();
            }
        }
        if let Some(pid) = self.child_pid {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("taskkill")
                    .args(["/F", "/PID", &pid.to_string()])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            #[cfg(unix)]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-KILL", &pid.to_string()])
                    .spawn();
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
impl Drop for MpvEngine {
    fn drop(&mut self) {
        self.force_kill();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct AndroidPlayerState {
    position: f64,
    duration: f64,
    paused: bool,
    buffering: bool,
    ended: bool,
    #[serde(rename = "pendingAction")]
    pending_action: Option<String>,
    error: Option<String>,
}

#[cfg(target_os = "android")]
pub struct MpvEngine {
    cmd_tx: mpsc::UnboundedSender<MpvCmd>,
}

#[cfg(target_os = "android")]
impl MpvEngine {
    pub fn start_android(
        handle: tauri::plugin::PluginHandle<tauri::Wry>,
        event_tx: mpsc::UnboundedSender<PlayerEvent>,
        mpris_tx: mpsc::UnboundedSender<crate::mpris::MprisCommand>,
    ) -> Self {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<MpvCmd>();

        tauri::async_runtime::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_millis(350));
            let mut last_pos = -1.0_f64;
            let mut last_dur = -1.0_f64;
            let mut last_paused: Option<bool> = None;
            let mut last_buf: Option<bool> = None;
            let mut was_ended = false;

            loop {
                tokio::select! {
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            MpvCmd::Load { url, proxy, user_agent } => {
                                was_ended = false;
                                let _ = handle.run_mobile_plugin::<Value>(
                                    "load",
                                    json!({ "url": url, "proxy": proxy, "userAgent": user_agent }),
                                );
                            }
                            MpvCmd::SetPause(p) | MpvCmd::FadePause(p) => {
                                let _ = handle.run_mobile_plugin::<Value>("setPause", json!({ "paused": p }));
                            }
                            MpvCmd::FadeOutForSwitch => {}
                            MpvCmd::Seek(pos) => {
                                let _ = handle.run_mobile_plugin::<Value>("seek", json!({ "position": pos }));
                            }
                            MpvCmd::SetVolume(vol) => {
                                let _ = handle.run_mobile_plugin::<Value>("setVolume", json!({ "volume": vol }));
                            }
                            MpvCmd::SetAf { bands, normalize } => {
                                let _ = handle.run_mobile_plugin::<Value>(
                                    "setEq",
                                    json!({ "bands": bands, "normalize": normalize }),
                                );
                            }
                            MpvCmd::SetMetadata { title, artist, cover_url } => {
                                let _ = handle.run_mobile_plugin::<Value>(
                                    "setMetadata",
                                    json!({ "title": title, "artist": artist, "coverUrl": cover_url }),
                                );
                            }
                            MpvCmd::Stop | MpvCmd::Quit => {
                                let _ = handle.run_mobile_plugin::<Value>("stop", json!({}));
                            }
                        }
                    }
                    _ = ticker.tick() => {
                        if let Ok(st) = handle.run_mobile_plugin::<AndroidPlayerState>("getState", json!({})) {
                            if (st.position - last_pos).abs() >= 0.35 {
                                last_pos = st.position;
                                let _ = event_tx.send(PlayerEvent::Position(st.position));
                            }
                            if st.duration > 0.0 && (st.duration - last_dur).abs() >= 0.5 {
                                last_dur = st.duration;
                                let _ = event_tx.send(PlayerEvent::Duration(st.duration));
                            }
                            if last_paused != Some(st.paused) {
                                last_paused = Some(st.paused);
                                let _ = event_tx.send(PlayerEvent::Paused(st.paused));
                            }
                            if last_buf != Some(st.buffering) {
                                last_buf = Some(st.buffering);
                                let _ = event_tx.send(PlayerEvent::Buffering(st.buffering));
                            }
                            if st.ended && !was_ended {
                                was_ended = true;
                                let _ = event_tx.send(PlayerEvent::TrackEnded);
                            } else if !st.ended {
                                was_ended = false;
                            }
                            if let Some(err) = st.error.filter(|s| !s.is_empty()) {
                                let _ = event_tx.send(PlayerEvent::Error(err));
                            }
                            if let Some(act) = st.pending_action.as_deref() {
                                use crate::mpris::MprisCommand;
                                match act {
                                    "next" => { let _ = mpris_tx.send(MprisCommand::Next); }
                                    "prev" => { let _ = mpris_tx.send(MprisCommand::Previous); }
                                    "play" => { let _ = mpris_tx.send(MprisCommand::Play); }
                                    "pause" => { let _ = mpris_tx.send(MprisCommand::Pause); }
                                    "toggle" => { let _ = mpris_tx.send(MprisCommand::PlayPause); }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        });

        Self { cmd_tx }
    }

    pub fn send(&self, cmd: MpvCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn force_kill(&self) {
        let _ = self.cmd_tx.send(MpvCmd::Stop);
    }
}

#[derive(Debug, Default)]
pub struct ShuffleState {
    played_history: Vec<String>,
    upcoming_ids: Vec<String>,
}

impl ShuffleState {
    pub fn reset_with_current(&mut self, queue: &[Track], current_id: Option<&str>) {
        self.played_history.clear();
        self.upcoming_ids.clear();
        if let Some(cid) = current_id {
            self.played_history.push(cid.to_string());
        }
        self.rebuild_upcoming(queue, current_id);
    }

    pub fn record_played(&mut self, track_id: &str) {
        self.upcoming_ids.retain(|id| id != track_id);
        if self.played_history.last().map(|s| s.as_str()) != Some(track_id) {
            self.played_history.push(track_id.to_string());
        }
    }

    pub fn rebuild_upcoming(&mut self, queue: &[Track], current_id: Option<&str>) {
        use rand::seq::SliceRandom;
        let played: std::collections::HashSet<&str> =
            self.played_history.iter().map(|s| s.as_str()).collect();
        let mut seen = std::collections::HashSet::new();
        let mut pool: Vec<String> = queue
            .iter()
            .filter_map(|t| {
                if current_id == Some(t.id.as_str()) || played.contains(t.id.as_str()) {
                    None
                } else if seen.insert(t.id.as_str()) {
                    Some(t.id.clone())
                } else {
                    None
                }
            })
            .collect();
        let mut rng = rand::thread_rng();
        pool.shuffle(&mut rng);
        self.upcoming_ids = pool;
    }

    pub fn peek_next(&self, queue: &[Track], current: usize, repeat: RepeatMode) -> Option<usize> {
        if queue.is_empty() {
            return None;
        }
        if repeat == RepeatMode::One {
            return Some(current);
        }
        let current_id = queue.get(current).map(|t| t.id.as_str());
        for uid in &self.upcoming_ids {
            if Some(uid.as_str()) == current_id {
                continue;
            }
            if let Some(idx) = queue.iter().position(|t| &t.id == uid) {
                return Some(idx);
            }
        }
        let played: std::collections::HashSet<&str> =
            self.played_history.iter().map(|s| s.as_str()).collect();
        queue
            .iter()
            .position(|t| Some(t.id.as_str()) != current_id && !played.contains(t.id.as_str()))
    }

    pub fn pick_next(&mut self, queue: &[Track], current: usize, repeat: RepeatMode) -> Option<usize> {
        if queue.is_empty() {
            return None;
        }
        if repeat == RepeatMode::One {
            return Some(current);
        }
        let current_id = queue.get(current).map(|t| t.id.as_str());
        if let Some(cid) = current_id {
            self.record_played(cid);
        }

        // Drop stale IDs that were removed from queue
        let present: std::collections::HashSet<&str> = queue.iter().map(|t| t.id.as_str()).collect();
        self.upcoming_ids.retain(|id| present.contains(id.as_str()) && Some(id.as_str()) != current_id);

        if self.upcoming_ids.is_empty() {
            // Check if any newly added unplayed tracks exist
            self.rebuild_upcoming(queue, current_id);
        }

        if let Some(next_id) = self.upcoming_ids.first().cloned() {
            self.upcoming_ids.remove(0);
            if let Some(idx) = queue.iter().position(|t| t.id == next_id) {
                return Some(idx);
            }
        }

        if repeat == RepeatMode::All && queue.len() > 1 {
            // Start a fresh cycle excluding only the current track
            self.reset_with_current(queue, current_id);
            if let Some(next_id) = self.upcoming_ids.first().cloned() {
                self.upcoming_ids.remove(0);
                return queue.iter().position(|t| t.id == next_id);
            }
        }

        None
    }

    pub fn pick_prev(&mut self, queue: &[Track], current: usize) -> Option<usize> {
        if queue.is_empty() {
            return None;
        }
        let current_id = queue.get(current).map(|t| t.id.as_str());
        if let Some(cid) = current_id {
            if self.played_history.last().map(|s| s.as_str()) == Some(cid) {
                self.played_history.pop();
            }
            if !self.upcoming_ids.iter().any(|id| id == cid) {
                self.upcoming_ids.insert(0, cid.to_string());
            }
        }
        while let Some(prev_id) = self.played_history.pop() {
            if Some(prev_id.as_str()) == current_id {
                continue;
            }
            if let Some(idx) = queue.iter().position(|t| t.id == prev_id) {
                return Some(idx);
            }
        }
        None
    }
}

pub fn pick_next_index(snapshot: &PlayerSnapshot) -> Option<usize> {
    if snapshot.queue.is_empty() {
        return None;
    }
    let current = snapshot.queue_index.unwrap_or(0);
    if snapshot.repeat == RepeatMode::One {
        return Some(current);
    }
    if current + 1 < snapshot.queue.len() {
        Some(current + 1)
    } else if snapshot.repeat == RepeatMode::All {
        Some(0)
    } else {
        None
    }
}

pub fn pick_prev_index(snapshot: &PlayerSnapshot) -> Option<usize> {
    if snapshot.queue.is_empty() {
        return None;
    }
    let current = snapshot.queue_index.unwrap_or(0);
    if current > 0 {
        Some(current - 1)
    } else if snapshot.repeat == RepeatMode::All {
        Some(snapshot.queue.len() - 1)
    } else {
        Some(0)
    }
}

pub(crate) fn should_ignore_player_error(resolving_generation: u64) -> bool {
    resolving_generation != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_player_state_deserializes_error_field() {
        let with_err: AndroidPlayerState = serde_json::from_value(serde_json::json!({
            "position": 1.5,
            "duration": 180.0,
            "paused": false,
            "buffering": false,
            "ended": false,
            "error": "ERROR_CODE_IO_BAD_HTTP_STATUS: 403"
        }))
        .unwrap();
        assert_eq!(
            with_err.error.as_deref(),
            Some("ERROR_CODE_IO_BAD_HTTP_STATUS: 403")
        );

        let no_err: AndroidPlayerState = serde_json::from_value(serde_json::json!({
            "position": 2.0
        }))
        .unwrap();
        assert_eq!(no_err.error, None);
    }

    #[test]
    fn resolving_generation_blocks_stale_error_events() {
        assert!(should_ignore_player_error(42));
        assert!(!should_ignore_player_error(0));
    }

    fn dummy_track(id: &str) -> Track {
        Track {
            id: id.to_string(),
            source: crate::models::Source::Vk,
            title: id.to_string(),
            artist: "artist".to_string(),
            album: None,
            duration: 180,
            cover_url: None,
            stream_url: None,
            liked: false,
            owner_id: None,
            access_key: None,
        }
    }

    #[test]
    fn shuffle_never_repeats_until_cycle_completes() {
        let queue: Vec<Track> = (0..10).map(|i| dummy_track(&format!("t{i}"))).collect();
        let mut sh = ShuffleState::default();
        let mut cur = 0usize;
        sh.reset_with_current(&queue, Some(&queue[cur].id));

        let mut seen = vec![queue[cur].id.clone()];
        for _ in 0..9 {
            let next = sh.pick_next(&queue, cur, RepeatMode::Off).expect("should have next");
            let nid = queue[next].id.clone();
            assert!(!seen.contains(&nid), "repeated track {nid} before cycle finished");
            seen.push(nid);
            sh.record_played(&queue[next].id);
            cur = next;
        }
        assert_eq!(seen.len(), 10);
        // RepeatMode::Off stops after all tracks played
        assert_eq!(sh.pick_next(&queue, cur, RepeatMode::Off), None);
        // RepeatMode::All starts a new cycle without immediately repeating current
        let wrapped = sh.pick_next(&queue, cur, RepeatMode::All).expect("should wrap");
        assert_ne!(wrapped, cur);
    }

    #[test]
    fn shuffle_prev_returns_to_history_track() {
        let queue: Vec<Track> = (0..5).map(|i| dummy_track(&format!("t{i}"))).collect();
        let mut sh = ShuffleState::default();
        let start = 0usize;
        sh.reset_with_current(&queue, Some(&queue[start].id));

        let second = sh.pick_next(&queue, start, RepeatMode::Off).unwrap();
        sh.record_played(&queue[second].id);
        let third = sh.pick_next(&queue, second, RepeatMode::Off).unwrap();
        sh.record_played(&queue[third].id);

        assert_eq!(sh.pick_prev(&queue, third), Some(second));
        assert_eq!(sh.pick_prev(&queue, second), Some(start));
    }
}
