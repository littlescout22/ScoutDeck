use crate::mpris::MprisCommand;
#[cfg(target_os = "linux")]
use ksni::{
    menu::{CheckmarkItem, StandardItem, SubMenu},
    MenuItem, Tray, TrayService,
};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use tokio::sync::mpsc;

#[derive(Clone, Default)]
pub struct TrayState {
    pub title: String,
    pub source_label: String,
    pub is_playing: bool,
    pub shuffle: bool,
    pub repeat_label: String,
    pub volume: f64,
    pub sleep_minutes: u64,
    pub eq_preset: String,
}

#[cfg(target_os = "linux")]
struct ScoutDeckTray {
    online: Arc<AtomicBool>,
    state: Arc<Mutex<TrayState>>,
    cmd_tx: mpsc::UnboundedSender<MprisCommand>,
}

#[cfg(target_os = "linux")]
impl Tray for ScoutDeckTray {
    fn watcher_online(&self) {
        self.online.store(true, Ordering::Release);
    }

    fn watcher_offine(&self) -> bool {
        self.online.store(false, Ordering::Release);
        true
    }

    fn id(&self) -> String {
        "scoutdeck".into()
    }

    fn icon_name(&self) -> String {
        "scoutdeck".into()
    }

    fn title(&self) -> String {
        let st = self.state.lock().unwrap();
        if st.title.is_empty() {
            "ScoutDeck".into()
        } else {
            format!("ScoutDeck — {}", st.title)
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.cmd_tx.send(MprisCommand::Raise);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let st = self.state.lock().unwrap().clone();
        let now_playing = if st.title.is_empty() {
            "Ничего не играет".to_string()
        } else if st.source_label.is_empty() {
            st.title.clone()
        } else {
            format!("{}  [{}]", st.title, st.source_label)
        };
        let play_label = if st.is_playing { "Пауза" } else { "Воспроизвести" };
        let play_icon = if st.is_playing {
            "media-playback-pause"
        } else {
            "media-playback-start"
        };

        let vol_items = [100.0, 75.0, 50.0, 25.0, 0.0]
            .into_iter()
            .map(|v| {
                let label = if v == 0.0 {
                    "Без звука (0%)".to_string()
                } else {
                    format!("{}%", v as u32)
                };
                MenuItem::Checkmark(CheckmarkItem {
                    label,
                    checked: (st.volume - v).abs() < 4.0,
                    activate: Box::new(move |this: &mut Self| {
                        let _ = this.cmd_tx.send(MprisCommand::SetVolume(v));
                    }),
                    ..Default::default()
                })
            })
            .collect();

        let eq_items = [
            ("flat", "Flat (Чистый)"),
            ("spotify-bass", "Spotify · Bass Boost"),
            ("spotify-loud", "Spotify · Loudness"),
            ("apple-vocal", "Apple Music · Vocal"),
            ("apple-acoustic", "Apple Music · Acoustic"),
            ("yandex-rock", "Яндекс · Rock"),
            ("yandex-rap", "Яндекс · Хип-хоп"),
            ("yt-club", "YouTube · Club"),
            ("sc-lofi", "SoundCloud · Lo-Fi"),
            ("vk-dance", "VK · Dance"),
            ("tidal-hifi", "Tidal · Hi-Fi Clarity"),
            ("deep-bass", "Deep Bass"),
            ("metal", "Metal"),
            ("jazz", "Jazz"),
        ]
        .into_iter()
        .map(|(id, name)| {
            let id_str = id.to_string();
            MenuItem::Checkmark(CheckmarkItem {
                label: name.into(),
                checked: st.eq_preset == id,
                activate: Box::new(move |this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::SetEqPreset(id_str.clone()));
                }),
                ..Default::default()
            })
        })
        .collect();

        let sleep_items = [
            (0u64, "Выключен"),
            (15, "Через 15 минут"),
            (30, "Через 30 минут"),
            (45, "Через 45 минут"),
            (60, "Через 1 час"),
        ]
        .into_iter()
        .map(|(mins, label)| {
            MenuItem::Checkmark(CheckmarkItem {
                label: label.into(),
                checked: (mins == 0 && st.sleep_minutes == 0)
                    || (mins > 0 && st.sleep_minutes > 0 && st.sleep_minutes <= mins && st.sleep_minutes > mins.saturating_sub(15)),
                activate: Box::new(move |this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::SetSleepTimer(mins));
                }),
                ..Default::default()
            })
        })
        .collect();

        vec![
            MenuItem::Standard(StandardItem {
                label: "Открыть ScoutDeck".into(),
                icon_name: "view-restore".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::Raise);
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: now_playing,
                icon_name: "audio-x-generic".into(),
                enabled: false,
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: play_label.into(),
                icon_name: play_icon.into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::PlayPause);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Следующий трек".into(),
                icon_name: "media-skip-forward".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::Next);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: "Предыдущий трек".into(),
                icon_name: "media-skip-backward".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::Previous);
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Checkmark(CheckmarkItem {
                label: "Перемешать".into(),
                checked: st.shuffle,
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::ToggleShuffle);
                }),
                ..Default::default()
            }),
            MenuItem::Standard(StandardItem {
                label: format!("Повтор: {}", st.repeat_label),
                icon_name: "media-playlist-repeat".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::CycleRepeat);
                }),
                ..Default::default()
            }),
            MenuItem::SubMenu(SubMenu {
                label: format!("Громкость ({}%)", st.volume as u32),
                icon_name: "audio-volume-high".into(),
                submenu: vol_items,
                ..Default::default()
            }),
            MenuItem::SubMenu(SubMenu {
                label: "Эквалайзер".into(),
                icon_name: "view-media-equalizer".into(),
                submenu: eq_items,
                ..Default::default()
            }),
            MenuItem::SubMenu(SubMenu {
                label: if st.sleep_minutes > 0 {
                    format!("Таймер сна ({} мин)", st.sleep_minutes)
                } else {
                    "Таймер сна".into()
                },
                icon_name: "chronometer".into(),
                submenu: sleep_items,
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Выход".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.send(MprisCommand::Quit);
                }),
                ..Default::default()
            }),
        ]
    }
}

#[cfg(target_os = "linux")]
pub struct TrayHandle {
    online: Arc<AtomicBool>,
    state: Arc<Mutex<TrayState>>,
    handle: ksni::Handle<ScoutDeckTray>,
}

#[cfg(target_os = "linux")]
impl TrayHandle {
    pub fn spawn(cmd_tx: mpsc::UnboundedSender<MprisCommand>) -> Self {
        let state = Arc::new(Mutex::new(TrayState::default()));
        let online = Arc::new(AtomicBool::new(false));
        let service = TrayService::new(ScoutDeckTray {
            online: online.clone(),
            state: state.clone(),
            cmd_tx,
        });
        let handle = service.handle();
        service.spawn();
        Self { state, handle, online }
    }

    pub fn update(&self, new_state: TrayState) {
        {
            let mut st = self.state.lock().unwrap();
            *st = new_state;
        }
        self.handle.update(|_| {});
    }

    pub fn is_available(&self) -> bool {
        self.online.load(Ordering::Acquire)
    }
}

#[cfg(not(target_os = "linux"))]
pub struct TrayHandle;

#[cfg(not(target_os = "linux"))]
impl TrayHandle {
    pub fn spawn(_cmd_tx: mpsc::UnboundedSender<MprisCommand>) -> Self {
        Self
    }

    pub fn update(&self, _new_state: TrayState) {}

    pub fn is_available(&self) -> bool {
        false
    }
}
