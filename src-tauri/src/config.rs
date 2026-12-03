use crate::models::{AppConfig, Playlist, ProxyConfig, ProxyMode, RepeatMode, Track};
use reqwest::{Client, Proxy};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LastSession {
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub position: f64,
    pub shuffle: bool,
    pub repeat: Option<RepeatMode>,
    pub recent_tracks: Vec<Track>,
    pub last_playlist: Option<Playlist>,
}

pub fn config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("unimusic").join("config.json")
}

pub fn session_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("unimusic").join("last_session.json")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) -> anyhow::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn load_session() -> LastSession {
    let path = session_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(sess) = serde_json::from_str::<LastSession>(&raw) {
            return sess;
        }
    }
    LastSession::default()
}

pub fn save_session(sess: &LastSession) -> anyhow::Result<()> {
    let path = session_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string(sess)?;
    fs::write(path, json)?;
    Ok(())
}

static CLIENT_CACHE: OnceLock<Mutex<HashMap<String, Client>>> = OnceLock::new();

pub fn build_client(proxy_cfg: &ProxyConfig, user_agent: &str) -> anyhow::Result<Client> {
    let mode_tag = match proxy_cfg.mode {
        ProxyMode::Direct => "direct",
        ProxyMode::Custom => "custom",
        ProxyMode::System => "system",
    };
    let key = format!("{mode_tag}|{}|{user_agent}", proxy_cfg.url.trim());
    let cache = CLIENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(existing) = guard.get(&key) {
            return Ok(existing.clone());
        }
    }

    let mut builder = Client::builder()
        .user_agent(user_agent)
        .timeout(Duration::from_secs(20))
        .cookie_store(true);

    match proxy_cfg.mode {
        ProxyMode::Direct => {
            builder = builder.no_proxy();
        }
        ProxyMode::Custom => {
            let trimmed = proxy_cfg.url.trim();
            if !trimmed.is_empty() {
                builder = builder.proxy(Proxy::all(trimmed)?);
            }
        }
        ProxyMode::System => {}
    }

    let client = builder.build()?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        guard.insert(key, client.clone());
    }
    Ok(client)
}

pub fn mpv_proxy_arg(proxy_cfg: &ProxyConfig) -> Option<String> {
    match proxy_cfg.mode {
        ProxyMode::Direct => Some(String::new()),
        ProxyMode::Custom => {
            let trimmed = proxy_cfg.url.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        ProxyMode::System => None,
    }
}

/// Resolve an external CLI tool (`mpv`, `yt-dlp`, `ffmpeg`) by checking:
/// 1. `<exe_dir>/bin/<name>[.exe]` (bundled Windows/portable resources)
/// 2. `<exe_dir>/<name>[.exe]`
/// 3. `~/.local/bin/<name>`
/// 4. System `PATH` fallback
pub fn resolve_tool_bin(name: &str) -> String {
    let exe_name = if cfg!(windows) && !name.ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            for candidate in [dir.join("bin").join(&exe_name), dir.join(&exe_name)] {
                if candidate.is_file() {
                    return candidate.to_string_lossy().into_owned();
                }
            }
        }
    }

    if let Some(home) = dirs::home_dir() {
        let local_bin = home.join(".local").join("bin").join(&exe_name);
        if local_bin.is_file() {
            return local_bin.to_string_lossy().into_owned();
        }
    }

    name.to_string()
}
