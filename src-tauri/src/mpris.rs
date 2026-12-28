use crate::models::PlayerSnapshot;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};

#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use zbus::zvariant::{ObjectPath, Value};
#[cfg(target_os = "linux")]
use zbus::{interface, Connection, SignalContext};

#[derive(Debug, Clone)]
pub enum MprisCommand {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    SeekOffset(i64),
    SetPosition(i64),
    SetVolume(f64),
    ToggleShuffle,
    CycleRepeat,
    SetEqPreset(String),
    SetSleepTimer(u64),
    Raise,
    Quit,
}

#[cfg(target_os = "linux")]
fn track_path(id: &str) -> String {
    let safe_id: String = id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("/org/mpris/MediaPlayer2/track/{safe_id}")
}

#[cfg(target_os = "linux")]
struct MediaPlayer2Root {
    cmd_tx: mpsc::UnboundedSender<MprisCommand>,
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl MediaPlayer2Root {
    fn raise(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Raise);
    }

    fn quit(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Quit);
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "ScoutDeck"
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "scoutdeck"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["https".into(), "http".into()]
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec!["audio/mpeg".into(), "audio/mp4".into(), "audio/ogg".into()]
    }
}

#[cfg(target_os = "linux")]
struct MediaPlayer2Player {
    snapshot: Arc<RwLock<PlayerSnapshot>>,
    cmd_tx: mpsc::UnboundedSender<MprisCommand>,
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl MediaPlayer2Player {
    fn next(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Next);
    }

    fn previous(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Previous);
    }

    fn pause(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Pause);
    }

    fn play_pause(&self) {
        let _ = self.cmd_tx.send(MprisCommand::PlayPause);
    }

    fn stop(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Stop);
    }

    fn play(&self) {
        let _ = self.cmd_tx.send(MprisCommand::Play);
    }

    fn seek(&self, offset: i64) {
        let _ = self.cmd_tx.send(MprisCommand::SeekOffset(offset));
    }

    async fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let snap = self.snapshot.read().await;
        let Some(track) = &snap.current_track else { return; };
        if track_id.as_str() != track_path(&track.id) || position < 0 { return; }
        let _ = self.cmd_tx.send(MprisCommand::SetPosition(position));
    }

    #[zbus(property)]
    async fn playback_status(&self) -> String {
        let snap = self.snapshot.read().await;
        if snap.current_track.is_none() {
            "Stopped".to_string()
        } else if snap.wants_playback {
            "Playing".to_string()
        } else {
            "Paused".to_string()
        }
    }

    #[zbus(property)]
    async fn metadata(&self) -> HashMap<String, Value<'static>> {
        let snap = self.snapshot.read().await;
        let mut map: HashMap<String, Value<'static>> = HashMap::new();
        if let Some(track) = &snap.current_track {
            let obj_path = track_path(&track.id);
            if let Ok(p) = ObjectPath::try_from(obj_path) {
                map.insert("mpris:trackid".into(), Value::ObjectPath(p.into_owned()));
            }
            map.insert("xesam:title".into(), Value::from(track.title.clone()));
            map.insert("xesam:artist".into(), Value::from(vec![track.artist.clone()]));
            if let Some(album) = &track.album {
                map.insert("xesam:album".into(), Value::from(album.clone()));
            }
            if let Some(art) = &track.cover_url {
                map.insert("mpris:artUrl".into(), Value::from(art.clone()));
            }
            let len_us = (track.duration as i64) * 1_000_000;
            if len_us > 0 {
                map.insert("mpris:length".into(), Value::I64(len_us));
            }
        }
        map
    }

    #[zbus(property)]
    async fn volume(&self) -> f64 {
        let snap = self.snapshot.read().await;
        (snap.volume / 100.0).clamp(0.0, 1.0)
    }

    #[zbus(property)]
    async fn set_volume(&self, volume: f64) {
        let _ = self
            .cmd_tx
            .send(MprisCommand::SetVolume((volume * 100.0).clamp(0.0, 100.0)));
    }

    #[zbus(property)]
    async fn position(&self) -> i64 {
        let snap = self.snapshot.read().await;
        (snap.position * 1_000_000.0) as i64
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

#[cfg(target_os = "linux")]
pub struct MprisServer {
    conn: Connection,
}

#[cfg(target_os = "linux")]
impl MprisServer {
    pub async fn start(
        snapshot: Arc<RwLock<PlayerSnapshot>>,
        cmd_tx: mpsc::UnboundedSender<MprisCommand>,
    ) -> anyhow::Result<Self> {
        let root = MediaPlayer2Root {
            cmd_tx: cmd_tx.clone(),
        };
        let player = MediaPlayer2Player { snapshot, cmd_tx };

        let conn = zbus::ConnectionBuilder::session()?
            .name("org.mpris.MediaPlayer2.unimusic")?
            .serve_at("/org/mpris/MediaPlayer2", root)?
            .serve_at("/org/mpris/MediaPlayer2", player)?
            .build()
            .await?;

        Ok(Self { conn })
    }

    pub async fn notify_changed(&self) {
        if let Ok(iface_ref) = self
            .conn
            .object_server()
            .interface::<_, MediaPlayer2Player>("/org/mpris/MediaPlayer2")
            .await
        {
            let iface = iface_ref.get().await;
            let ctxt = SignalContext::new(&self.conn, "/org/mpris/MediaPlayer2");
            if let Ok(ctxt) = ctxt {
                let _ = iface.playback_status_changed(&ctxt).await;
                let _ = iface.metadata_changed(&ctxt).await;
                let _ = iface.volume_changed(&ctxt).await;
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct MprisServer;

#[cfg(not(target_os = "linux"))]
impl MprisServer {
    pub async fn start(
        _snapshot: Arc<RwLock<PlayerSnapshot>>,
        _cmd_tx: mpsc::UnboundedSender<MprisCommand>,
    ) -> anyhow::Result<Self> {
        Ok(Self)
    }

    pub async fn notify_changed(&self) {}
}
