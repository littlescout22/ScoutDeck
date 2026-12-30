use crate::models::{AppConfig, Playlist, ProxyConfig, ProxyMode, RepeatMode, Track};
use reqwest::{Client, ClientBuilder, Proxy};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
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

static BASE_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_base_data_dir(dir: PathBuf) {
    let _ = BASE_DATA_DIR.set(dir);
}

fn config_base_dir() -> PathBuf {
    BASE_DATA_DIR
        .get()
        .cloned()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    config_base_dir().join("unimusic").join("config.json")
}

pub fn session_path() -> PathBuf {
    config_base_dir().join("unimusic").join("last_session.json")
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

static CONFIG_WRITE_ID: AtomicU64 = AtomicU64::new(0);

fn write_private_config(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("Нет каталога настроек"))?;
    fs::create_dir_all(parent)?;
    let id = CONFIG_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".config-{}-{id}.tmp", std::process::id()));
    let result = (|| -> anyhow::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&tmp); }
    result
}

pub fn save_config(cfg: &AppConfig) -> anyhow::Result<()> {
    write_private_config(&config_path(), &serde_json::to_vec_pretty(cfg)?)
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

pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Some(format!("socks5h://127.0.0.1:{trimmed}"));
    }
    if trimmed.to_ascii_lowercase().starts_with("vless://") {
        return crate::yt_fallback::vless_local_proxy_url();
    }
    if trimmed.contains("://") {
        Some(trimmed.to_string())
    } else {
        Some(format!("socks5h://{trimmed}"))
    }
}

pub fn effective_proxy_url(proxy_cfg: &ProxyConfig) -> Option<String> {
    match proxy_cfg.mode {
        ProxyMode::Warp => {
            crate::warp_manager::socks_url().or_else(crate::yt_fallback::tls_fragmenter_url)
        }
        ProxyMode::Custom => normalize_proxy_url(&proxy_cfg.url),
        ProxyMode::Direct | ProxyMode::System => None,
    }
}

pub fn apply_proxy_to_builder(
    mut builder: ClientBuilder,
    proxy_cfg: &ProxyConfig,
) -> anyhow::Result<ClientBuilder> {
    match proxy_cfg.mode {
        ProxyMode::Direct => {
            builder = builder.no_proxy();
        }
        ProxyMode::System => {}
        ProxyMode::Warp | ProxyMode::Custom => {
            if let Some(url) = effective_proxy_url(proxy_cfg) {
                builder = builder.proxy(Proxy::all(&url)?);
            }
        }
    }
    Ok(builder)
}

pub fn build_client(proxy_cfg: &ProxyConfig, user_agent: &str) -> anyhow::Result<Client> {
    build_client_with_timeouts(proxy_cfg, user_agent, "std", 10, 20)
}

pub fn build_fast_client(proxy_cfg: &ProxyConfig, user_agent: &str) -> anyhow::Result<Client> {
    build_client_with_timeouts(proxy_cfg, user_agent, "fast", 3200, 5200)
}

fn build_client_with_timeouts(
    proxy_cfg: &ProxyConfig,
    user_agent: &str,
    tier: &str,
    connect_ms: u64,
    total_ms: u64,
) -> anyhow::Result<Client> {
    let mode_tag = match proxy_cfg.mode {
        ProxyMode::Warp => "warp",
        ProxyMode::Direct => "direct",
        ProxyMode::Custom => "custom",
        ProxyMode::System => "system",
    };
    let resolved = effective_proxy_url(proxy_cfg).unwrap_or_default();
    let key = format!("{tier}|{mode_tag}|{resolved}|{user_agent}");
    let cache = CLIENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(existing) = guard.get(&key) {
            return Ok(existing.clone());
        }
    }

    let (conn_dur, total_dur) = if tier == "std" {
        (Duration::from_secs(connect_ms), Duration::from_secs(total_ms))
    } else {
        (
            Duration::from_millis(connect_ms),
            Duration::from_millis(total_ms),
        )
    };
    let builder = Client::builder()
        .user_agent(user_agent)
        .connect_timeout(conn_dur)
        .timeout(total_dur)
        .pool_max_idle_per_host(8)
        .pool_idle_timeout(Duration::from_secs(300))
        .cookie_store(true);
    let builder = apply_proxy_to_builder(builder, proxy_cfg)?;

    let client = builder.build()?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 24 {
            guard.clear();
        }
        guard.insert(key, client.clone());
    }
    Ok(client)
}

pub fn mpv_proxy_arg(proxy_cfg: &ProxyConfig) -> Option<String> {
    match proxy_cfg.mode {
        ProxyMode::Direct => Some(String::new()),
        ProxyMode::System => None,
        ProxyMode::Warp => crate::warp_manager::warp_http_bridge_url()
            .or_else(|| crate::warp_manager::socks_url().map(|u| u.replace("socks5h://", "socks5://")))
            .or_else(crate::yt_fallback::tls_fragmenter_url),
        ProxyMode::Custom => {
            effective_proxy_url(proxy_cfg).map(|u| u.replace("socks5h://", "socks5://"))
        }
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

#[cfg(test)]
mod persistence_tests {
    use super::*;
    fn test_dir() -> PathBuf {
        let id = CONFIG_WRITE_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("scout-config-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap(); path
    }
    #[test]
    fn replacement_is_complete_and_private() {
        let dir = test_dir(); let path = dir.join("config.json");
        fs::write(&path, b"old content").unwrap();
        write_private_config(&path, br#"{"test":true}"#).unwrap();
        assert_eq!(fs::read(&path).unwrap(), br#"{"test":true}"#);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_commit_preserves_target_and_removes_temporary_file() {
        let dir = test_dir(); let path = dir.join("config.json");
        fs::create_dir(&path).unwrap(); fs::write(path.join("keep"), b"original").unwrap();
        assert!(write_private_config(&path, b"new data").is_err());
        assert_eq!(fs::read(path.join("keep")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
