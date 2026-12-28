#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use tokio::sync::Mutex;

#[cfg(target_os = "linux")]
pub struct SleepInhibitor {
    state: Arc<Mutex<LinuxInhibitState>>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LinuxInhibitState {
    conn: Option<zbus::Connection>,
    cookie: Option<u32>,
    active: bool,
}

#[cfg(target_os = "linux")]
impl SleepInhibitor {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(LinuxInhibitState::default())),
        }
    }

    pub async fn set_inhibited(&self, inhibit: bool) {
        let mut st = self.state.lock().await;
        if st.active == inhibit {
            return;
        }

        if st.conn.is_none() {
            if let Ok(conn) = zbus::Connection::session().await {
                st.conn = Some(conn);
            } else {
                return;
            }
        }
        let Some(conn) = st.conn.clone() else {
            return;
        };

        if inhibit {
            let res = conn
                .call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "Inhibit",
                    &("ScoutDeck", "Воспроизведение музыки"),
                )
                .await;
            if let Ok(msg) = res {
                if let Ok(cookie) = msg.body().deserialize::<u32>() {
                    st.cookie = Some(cookie);
                    st.active = true;
                }
            } else {
                st.active = false;
            }
        } else {
            if let Some(cookie) = st.cookie.take() {
                let _ = conn
                    .call_method(
                        Some("org.freedesktop.ScreenSaver"),
                        "/org/freedesktop/ScreenSaver",
                        Some("org.freedesktop.ScreenSaver"),
                        "UnInhibit",
                        &(cookie,),
                    )
                    .await;
            }
            st.active = false;
        }
    }
}

#[cfg(windows)]
pub struct SleepInhibitor {
    active: std::sync::atomic::AtomicBool,
}

#[cfg(windows)]
const ES_CONTINUOUS: u32 = 0x80000000;
#[cfg(windows)]
const ES_SYSTEM_REQUIRED: u32 = 0x00000001;

#[cfg(windows)]
extern "system" {
    fn SetThreadExecutionState(es_flags: u32) -> u32;
}

#[cfg(windows)]
impl SleepInhibitor {
    pub fn new() -> Self {
        Self {
            active: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub async fn set_inhibited(&self, inhibit: bool) {
        let prev = self
            .active
            .swap(inhibit, std::sync::atomic::Ordering::Relaxed);
        if prev == inhibit {
            return;
        }
        unsafe {
            let flags = if inhibit {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            SetThreadExecutionState(flags);
        }
    }
}

#[cfg(all(not(target_os = "linux"), not(windows)))]
pub struct SleepInhibitor;

#[cfg(all(not(target_os = "linux"), not(windows)))]
impl SleepInhibitor {
    pub fn new() -> Self {
        Self
    }

    pub async fn set_inhibited(&self, _inhibit: bool) {}
}
