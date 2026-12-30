use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Vk,
    Yt,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: u64,
    pub cover_url: Option<String>,
    pub stream_url: Option<String>,
    pub liked: bool,
    pub owner_id: Option<i64>,
    pub access_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub source: Source,
    pub title: String,
    pub subtitle: String,
    pub cover_url: Option<String>,
    pub track_count: Option<u32>,
    pub owner_id: Option<i64>,
    pub access_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub current_track: Option<Track>,
    #[serde(default)]
    pub wants_playback: bool,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub sleep_remaining_sec: Option<u64>,
    #[serde(default)]
    pub audio_bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub audio_codec: Option<String>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            current_track: None,
            wants_playback: false,
            is_playing: false,
            is_buffering: false,
            position: 0.0,
            duration: 0.0,
            volume: 85.0,
            shuffle: false,
            repeat: RepeatMode::Off,
            queue: Vec::new(),
            queue_index: None,
            sleep_remaining_sec: None,
            audio_bitrate_kbps: None,
            audio_codec: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    System,
    Warp,
    Custom,
    #[serde(other)]
    Direct,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub url: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Direct,
            url: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxiesConfig {
    pub vk: ProxyConfig,
    pub yt: ProxyConfig,
}

impl Default for ProxiesConfig {
    fn default() -> Self {
        Self {
            vk: ProxyConfig {
                mode: ProxyMode::Direct,
                url: String::new(),
            },
            yt: ProxyConfig {
                mode: if cfg!(target_os = "android") {
                    ProxyMode::Warp
                } else {
                    ProxyMode::Direct
                },
                url: String::new(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpSavedProfile {
    pub http2: bool,
    pub sni: Option<String>,
    pub endpoint: Option<String>,
    #[serde(default)]
    pub insecure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub vk_token: Option<String>,
    pub vk_cookie: Option<String>,
    pub vk_user_id: Option<i64>,
    pub yt_cookie: Option<String>,
    pub yt_sapisid: Option<String>,
    pub proxies: ProxiesConfig,
    pub minimize_to_tray: bool,
    pub volume: f64,
    pub theme: String,
    pub accent_color: String,
    pub deck_visual: String,
    pub spin_vinyl: bool,
    pub game_mode: bool,
    pub global_hotkeys: bool,
    pub track_notifications: bool,
    pub pause_on_external_audio: bool,
    pub normalize_audio: bool,
    pub eq_preset: String,
    pub eq_bands: Vec<f64>,
    pub cache_tracks: bool,
    pub cache_max_mb: u64,
    pub offline_dir: Option<String>,
    pub custom_yt_playlists: Vec<Playlist>,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_bg_effect")]
    pub bg_effect: String,
    #[serde(default)]
    pub warp_profile: Option<WarpSavedProfile>,
    #[serde(default)]
    pub saved_yt_playlist_id: Option<String>,
    #[serde(default = "default_true")]
    pub auto_wave: bool,
}

fn default_true() -> bool {
    true
}

fn default_bg_effect() -> String {
    "orbs".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            vk_token: None,
            vk_cookie: None,
            vk_user_id: None,
            yt_cookie: None,
            yt_sapisid: None,
            proxies: ProxiesConfig::default(),
            minimize_to_tray: false,
            volume: 85.0,
            theme: "obsidian".to_string(),
            accent_color: if cfg!(target_os = "android") {
                "#ffcc26".to_string()
            } else {
                "#e5a95c".to_string()
            },
            deck_visual: if cfg!(target_os = "android") {
                "cover".to_string()
            } else {
                "vinyl".to_string()
            },
            spin_vinyl: true,
            game_mode: false,
            global_hotkeys: false,
            pause_on_external_audio: true,
            track_notifications: false,
            normalize_audio: false,
            eq_preset: "flat".to_string(),
            eq_bands: vec![0.0; 10],
            cache_tracks: false,
            cache_max_mb: 1024,
            offline_dir: None,
            custom_yt_playlists: Vec::new(),
            autostart: false,
            bg_effect: default_bg_effect(),
            warp_profile: None,
            saved_yt_playlist_id: None,
            auto_wave: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_yt_proxy_mode_matches_platform() {
        let p = ProxiesConfig::default();
        assert_eq!(p.vk.mode, ProxyMode::Direct);
        if cfg!(target_os = "android") {
            assert_eq!(p.yt.mode, ProxyMode::Warp);
        } else {
            assert_eq!(p.yt.mode, ProxyMode::Direct);
        }
    }
}
