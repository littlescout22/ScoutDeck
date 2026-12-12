use crate::models::WarpSavedProfile;
use serde::Serialize;
use std::collections::VecDeque;
use std::io::Read;
use std::net::TcpListener as StdTcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::RwLock;

const USQUE_RELEASES_API: &str = "https://api.github.com/repos/Diniboy1123/usque/releases/latest";

static WARP_SOCKS_PORT: AtomicU16 = AtomicU16::new(0);
static MP_BRIDGE_PORT: AtomicU16 = AtomicU16::new(0);

/// Returns the dynamic SOCKS5h URL of the running `usque` instance.
pub fn socks_url() -> Option<String> {
    let port = WARP_SOCKS_PORT.load(Ordering::Relaxed);
    if port == 0 {
        None
    } else {
        Some(format!("socks5h://127.0.0.1:{port}"))
    }
}

/// Returns the dynamic `127.0.0.1:<port>` address of `usque`.
pub fn socks_addr() -> Option<String> {
    let port = WARP_SOCKS_PORT.load(Ordering::Relaxed);
    if port == 0 {
        None
    } else {
        Some(format!("127.0.0.1:{port}"))
    }
}

/// Returns an HTTP CONNECT proxy URL that tunnels through WARP SOCKS5 (for mpv/ffmpeg).
pub fn warp_http_bridge_url() -> Option<String> {
    if WARP_SOCKS_PORT.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let port = MP_BRIDGE_PORT.load(Ordering::Relaxed);
    if port == 0 {
        None
    } else {
        Some(format!("http://127.0.0.1:{port}"))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WarpStatus {
    pub state: String,
    pub message: String,
}

impl Default for WarpStatus {
    fn default() -> Self {
        Self {
            state: "disconnected".to_string(),
            message: "Отключен".to_string(),
        }
    }
}

pub struct WarpManager {
    child: Mutex<Option<Child>>,
    status: RwLock<WarpStatus>,
    logs: Mutex<VecDeque<String>>,
    op_lock: tokio::sync::Mutex<()>,
}

impl WarpManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            child: Mutex::new(None),
            status: RwLock::new(WarpStatus::default()),
            logs: Mutex::new(VecDeque::with_capacity(100)),
            op_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub fn data_dir() -> PathBuf {
        let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("unimusic").join("warp")
    }

    pub fn binary_name() -> &'static str {
        if cfg!(windows) {
            "usque.exe"
        } else {
            "usque"
        }
    }

    pub fn binary_path() -> PathBuf {
        Self::data_dir().join(Self::binary_name())
    }

    pub fn config_path() -> PathBuf {
        Self::data_dir().join("config.json")
    }

    pub async fn get_status(&self) -> WarpStatus {
        self.status.read().await.clone()
    }

    pub fn get_logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn push_log(&self, app: Option<&AppHandle>, line: impl Into<String>) {
        let msg = line.into();
        if let Ok(mut g) = self.logs.lock() {
            if g.len() >= 100 {
                g.pop_front();
            }
            g.push_back(msg.clone());
        }
        if let Some(handle) = app {
            let _ = handle.emit("warp-log", msg);
        }
    }

    async fn set_status(&self, app: Option<&AppHandle>, state: &str, message: impl Into<String>) {
        let st = WarpStatus {
            state: state.to_string(),
            message: message.into(),
        };
        *self.status.write().await = st.clone();
        if let Some(handle) = app {
            let _ = handle.emit("warp-status", st);
        }
    }

    pub fn is_process_alive(&self) -> bool {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                return matches!(child.try_wait(), Ok(None));
            }
        }
        false
    }

    pub async fn stop(&self, app: Option<&AppHandle>) {
        self.kill_child();
        crate::yt_fallback::set_tls_fallback_active(false);
        self.set_status(app, "disconnected", "Отключен").await;
    }

    pub fn kill_child(&self) {
        WARP_SOCKS_PORT.store(0, Ordering::Relaxed);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let pid = child.id();
                let _ = child.start_kill();
                #[cfg(windows)]
                if let Some(p) = pid {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/PID", &p.to_string(), "/T"])
                        .creation_flags(0x08000000)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                #[cfg(not(windows))]
                let _ = pid;
                for _ in 0..20 {
                    if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
    }

    pub async fn reset_config(&self, app: Option<&AppHandle>) -> Result<(), String> {
        self.stop(app).await;
        let cfg = Self::config_path();
        if cfg.is_file() {
            let _ = tokio::fs::remove_file(&cfg).await;
        }
        self.push_log(app, "[warp] config.json удалён; при следующем запуске будет выполнена перерегистрация.");
        Ok(())
    }

    async fn run_register_once(
        &self,
        bin_path: &Path,
        warp_dir: &Path,
        cfg_path: &Path,
        proxy_env: Option<&str>,
        app: Option<&AppHandle>,
    ) -> Result<std::process::Output, Result<std::io::Error, tokio::time::error::Elapsed>> {
        self.push_log(
            app,
            format!(
                "[warp] Запуск: {} -c {} register -a{}",
                bin_path.display(),
                cfg_path.display(),
                proxy_env
                    .map(|p| format!(" (через прокси {p})"))
                    .unwrap_or_default()
            ),
        );

        let mut reg_cmd = Command::new(bin_path);
        #[cfg(windows)]
        reg_cmd.creation_flags(0x08000000);
        reg_cmd
            .current_dir(warp_dir)
            .arg("-c")
            .arg(cfg_path)
            .args(["register", "-a"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(p) = proxy_env {
            reg_cmd.env("HTTPS_PROXY", p).env("HTTP_PROXY", p);
        }

        match tokio::time::timeout(std::time::Duration::from_secs(30), reg_cmd.output()).await {
            Ok(Ok(o)) => Ok(o),
            Ok(Err(e)) => Err(Ok(e)),
            Err(elapsed) => Err(Err(elapsed)),
        }
    }

    async fn run_register(
        &self,
        bin_path: &Path,
        warp_dir: &Path,
        cfg_path: &Path,
        fallback_proxy: Option<&str>,
        app: Option<&AppHandle>,
    ) -> Result<(), String> {
        self.set_status(app, "registering", "Регистрация аккаунта...")
            .await;

        let mut out = match self
            .run_register_once(bin_path, warp_dir, cfg_path, None, app)
            .await
        {
            Ok(o) => o,
            Err(Ok(e)) => {
                let msg = format!("Не удалось запустить usque register: {e}");
                self.push_log(app, format!("[warp] {msg}"));
                self.set_status(app, "error", &msg).await;
                return Err(msg);
            }
            Err(Err(_)) => {
                if let Some(p) = fallback_proxy.filter(|s| !s.trim().is_empty()) {
                    self.push_log(app, "[warp] Прямая регистрация не удалась (таймаут), пробую через резервный прокси...");
                    match self
                        .run_register_once(bin_path, warp_dir, cfg_path, Some(p.trim()), app)
                        .await
                    {
                        Ok(o) => o,
                        Err(Ok(e)) => {
                            let msg = format!("Ошибка запуска usque register через прокси: {e}");
                            self.push_log(app, format!("[warp] {msg}"));
                            self.set_status(app, "error", &msg).await;
                            return Err(msg);
                        }
                        Err(Err(_)) => {
                            let msg = "Таймаут регистрации аккаунта WARP (30с)".to_string();
                            self.push_log(app, format!("[warp] {msg}"));
                            self.set_status(app, "error", &msg).await;
                            return Err(msg);
                        }
                    }
                } else {
                    let msg = "Таймаут регистрации аккаунта WARP (api.cloudflareclient.com не отвечает)".to_string();
                    self.push_log(app, format!("[warp] {msg}"));
                    self.set_status(app, "error", &msg).await;
                    return Err(msg);
                }
            }
        };

        if !out.status.success() {
            if let Some(p) = fallback_proxy.filter(|s| !s.trim().is_empty()) {
                self.push_log(app, "[warp] Регистрация напрямую завершилась ошибкой, пробую через резервный прокси...");
                if let Ok(retry_out) = self
                    .run_register_once(bin_path, warp_dir, cfg_path, Some(p.trim()), app)
                    .await
                {
                    out = retry_out;
                }
            }
        }

        let stdout_str = String::from_utf8_lossy(&out.stdout);
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            for line in stdout_str.lines().chain(stderr_str.lines()) {
                if !line.trim().is_empty() {
                    self.push_log(app, line.to_string());
                }
            }
            let detail = if !stderr_str.trim().is_empty() {
                stderr_str.trim()
            } else {
                stdout_str.trim()
            };
            let msg = format!(
                "Ошибка регистрации WARP (код {}): {}",
                out.status,
                if detail.is_empty() {
                    "api.cloudflareclient.com недоступен или заблокирован"
                } else {
                    detail
                }
            );
            self.set_status(app, "error", &msg).await;
            return Err(msg);
        }

        let valid_cfg = cfg_path.exists()
            && std::fs::metadata(cfg_path)
                .map(|m| m.len() > 10)
                .unwrap_or(false);
        if !valid_cfg {
            for line in stdout_str.lines().chain(stderr_str.lines()) {
                if !line.trim().is_empty() {
                    self.push_log(app, line.to_string());
                }
            }
            let msg = format!(
                "usque register завершился, но {} не создан или пуст (проверьте доступ к api.cloudflareclient.com)",
                cfg_path.display()
            );
            self.push_log(app, format!("[warp] {msg}"));
            self.set_status(app, "error", &msg).await;
            return Err(msg);
        }

        self.push_log(app, format!("[warp] Ключи WARP успешно сохранены в {}", cfg_path.display()));
        Ok(())
    }

    async fn activate_no_warp_fallback(
        &self,
        app: Option<&AppHandle>,
        reason: &str,
    ) -> Result<Option<WarpSavedProfile>, String> {
        self.kill_child();
        self.push_log(
            app,
            format!("[warp] Переключение на запасной канал БЕЗ WARP. Причина: {reason}"),
        );
        let frag_port = crate::yt_fallback::ensure_tls_fragmenter()
            .await
            .map_err(|e| format!("WARP не подключился ({reason}), и TLS-фрагментер не запустился: {e}"))?;
        crate::yt_fallback::set_tls_fallback_active(true);

        self.set_status(
            app,
            "connecting",
            format!("Проверка резервных серверов Piped/Invidious (TLS-фрагментер :{frag_port})..."),
        )
        .await;
        let (live_piped, live_inv) = crate::yt_fallback::refresh_fallback_instances().await;
        let msg = format!(
            "Резервный канал: TLS-фрагментер (127.0.0.1:{frag_port}) + Piped({})/Invidious({}) | WARP: {reason}",
            live_piped.len(),
            live_inv.len()
        );
        self.push_log(app, format!("[fallback] Активен {msg}"));
        self.set_status(app, "fallback", msg).await;
        Ok(None)
    }

    pub async fn ensure_running(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        fallback_proxy: Option<&str>,
        saved_profile: Option<&WarpSavedProfile>,
    ) -> Result<Option<WarpSavedProfile>, String> {
        let _op = self.op_lock.lock().await;

        #[cfg(target_os = "android")]
        {
            let _ = (fallback_proxy, saved_profile);
            return self
                .activate_no_warp_fallback(
                    app,
                    "Android: нативный режим (TLS-фрагментер + Piped/Invidious)",
                )
                .await;
        }

        if self.is_process_alive() {
            let port = WARP_SOCKS_PORT.load(Ordering::Relaxed);
            if port != 0 {
                crate::yt_fallback::set_tls_fallback_active(false);
                self.set_status(app, "connected", format!("Подключено (127.0.0.1:{port})"))
                    .await;
                return Ok(None);
            }
        }

        crate::yt_fallback::set_tls_fallback_active(false);

        let warp_dir = Self::data_dir();
        if let Err(e) = tokio::fs::create_dir_all(&warp_dir).await {
            let msg = format!("Не удалось создать папку WARP: {e}");
            return self.activate_no_warp_fallback(app, &msg).await;
        }

        let bin_path = Self::binary_path();
        if !bin_path.is_file() {
            if let Some(local_bin) = find_bundled_usque() {
                self.push_log(app, format!("[warp] Копирую {} -> {}", local_bin.display(), bin_path.display()));
                if let Err(e) = tokio::fs::copy(&local_bin, &bin_path).await {
                    let msg = format!("Ошибка копирования usque: {e}");
                    return self.activate_no_warp_fallback(app, &msg).await;
                }
                if let Err(e) = ensure_executable(&bin_path) {
                    let msg = format!("Ошибка прав на usque: {e}");
                    return self.activate_no_warp_fallback(app, &msg).await;
                }
            } else {
                self.set_status(app, "downloading", "Скачивание usque...").await;
                self.push_log(app, "[warp] Скачиваю usque с GitHub...");
                if let Err(e) = download_usque(&bin_path).await {
                    let msg = format!("Ошибка скачивания usque: {e}");
                    self.push_log(app, format!("[warp] {msg}"));
                    return self.activate_no_warp_fallback(app, &msg).await;
                }
            }
        } else if let Err(e) = ensure_executable(&bin_path) {
            let msg = format!("Ошибка прав на usque: {e}");
            return self.activate_no_warp_fallback(app, &msg).await;
        }

        let cfg_path = Self::config_path();
        let has_valid_cfg = cfg_path.exists()
            && std::fs::metadata(&cfg_path)
                .map(|m| m.len() > 10)
                .unwrap_or(false);
        if !has_valid_cfg {
            if let Some(bundled_cfg) = find_bundled_config() {
                self.push_log(
                    app,
                    format!(
                        "[warp] Найден готовый конфиг {}, копирую в {}",
                        bundled_cfg.display(),
                        cfg_path.display()
                    ),
                );
                if let Err(e) = tokio::fs::copy(&bundled_cfg, &cfg_path).await {
                    self.push_log(app, format!("[warp] Не удалось скопировать готовый конфиг: {e}"));
                }
            }
        }

        let still_missing = !cfg_path.exists()
            || !std::fs::metadata(&cfg_path)
                .map(|m| m.len() > 10)
                .unwrap_or(false);
        if still_missing {
            if let Err(e) = self
                .run_register(&bin_path, &warp_dir, &cfg_path, fallback_proxy, app)
                .await
            {
                return self.activate_no_warp_fallback(app, &e).await;
            }
        }

        let mut attempts: Vec<(&str, WarpSavedProfile)> = Vec::new();
        if let Some(sp) = saved_profile {
            attempts.push(("Сохранённый профиль", sp.clone()));
        }
        let standard = [
            (
                "HTTP/2 (дефолт)",
                WarpSavedProfile {
                    http2: true,
                    sni: None,
                    endpoint: None,
                    insecure: false,
                },
            ),
            (
                "HTTP/2 + SNI www.cloudflare.com",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("www.cloudflare.com".to_string()),
                    endpoint: None,
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + SNI speed.cloudflare.com",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("speed.cloudflare.com".to_string()),
                    endpoint: None,
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 162.159.195.1",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("www.cloudflare.com".to_string()),
                    endpoint: Some("162.159.195.1".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 162.159.195.2",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("www.cloudflare.com".to_string()),
                    endpoint: Some("162.159.195.2".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 162.159.193.1",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("speed.cloudflare.com".to_string()),
                    endpoint: Some("162.159.193.1".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 162.159.193.2",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("speed.cloudflare.com".to_string()),
                    endpoint: Some("162.159.193.2".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 162.159.192.1",
                WarpSavedProfile {
                    http2: true,
                    sni: None,
                    endpoint: Some("162.159.192.1".to_string()),
                    insecure: false,
                },
            ),
            (
                "HTTP/2 + 104.16.132.229",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("www.cloudflare.com".to_string()),
                    endpoint: Some("104.16.132.229".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 104.16.133.229",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("speed.cloudflare.com".to_string()),
                    endpoint: Some("104.16.133.229".to_string()),
                    insecure: true,
                },
            ),
            (
                "HTTP/2 + 172.64.155.209",
                WarpSavedProfile {
                    http2: true,
                    sni: Some("www.cloudflare.com".to_string()),
                    endpoint: Some("172.64.155.209".to_string()),
                    insecure: true,
                },
            ),
            (
                "QUIC/HTTP3",
                WarpSavedProfile {
                    http2: false,
                    sni: None,
                    endpoint: None,
                    insecure: false,
                },
            ),
        ];
        for (label, prof) in standard {
            if !attempts.iter().any(|(_, existing)| existing == &prof) {
                attempts.push((label, prof));
            }
        }

        let mut last_err = String::from("Не удалось подключиться к Cloudflare WARP");
        let mut tried_reregister = false;
        let warp_budget_start = std::time::Instant::now();
        let original_cfg = std::fs::read_to_string(&cfg_path).ok();

        for (label, prof) in attempts {
            if warp_budget_start.elapsed() >= std::time::Duration::from_secs(20) {
                self.push_log(
                    app,
                    "[warp] Бюджет времени на usque (20с) исчерпан — переход на резервный канал.",
                );
                break;
            }
            if let Some(ep) = prof.endpoint.as_deref() {
                let _ = patch_config_endpoint(&cfg_path, ep);
            } else if let Some(orig) = original_cfg.as_deref() {
                let _ = std::fs::write(&cfg_path, orig);
            }
            self.kill_child();

            let port = pick_free_port().map_err(|e| format!("Не удалось выбрать порт: {e}"))?;
            let port_str = port.to_string();
            let mut socks_args: Vec<String> = vec![
                "-c".to_string(),
                cfg_path.to_string_lossy().into_owned(),
                "socks".to_string(),
            ];
            if prof.http2 {
                socks_args.push("--http2".to_string());
            }
            if prof.insecure {
                socks_args.push("--insecure".to_string());
            }
            if let Some(sni) = prof.sni.as_deref() {
                socks_args.push("-s".to_string());
                socks_args.push(sni.to_string());
            }
            socks_args.extend([
                "-b".to_string(),
                "127.0.0.1".to_string(),
                "-p".to_string(),
                port_str,
                "--always-reconnect".to_string(),
            ]);

            let flags_display = socks_args.join(" ");
            self.set_status(
                app,
                "connecting",
                format!("{label} -> 127.0.0.1:{port}..."),
            )
            .await;
            self.push_log(app, format!("[warp] {label}: usque {flags_display}"));

            let mut cmd = Command::new(&bin_path);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000);
            cmd.current_dir(&warp_dir)
                .args(&socks_args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    last_err = format!("Не удалось запустить usque socks: {e}");
                    self.push_log(app, format!("[warp] {last_err}"));
                    continue;
                }
            };

            let connected_flag = Arc::new(AtomicBool::new(false));
            let auth_err_flag = Arc::new(AtomicBool::new(false));
            let last_line_buf = Arc::new(Mutex::new(String::new()));

            if let Some(stdout) = child.stdout.take() {
                let mgr = Arc::clone(self);
                let app_c = app.cloned();
                let conn_c = Arc::clone(&connected_flag);
                let auth_c = Arc::clone(&auth_err_flag);
                let ll_c = Arc::clone(&last_line_buf);
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if line.contains("Connected to MASQUE server") {
                            conn_c.store(true, Ordering::Relaxed);
                        }
                        if line.contains("401") || line.contains("403") || line.contains("unauthorized") {
                            auth_c.store(true, Ordering::Relaxed);
                        }
                        if !line.trim().is_empty() {
                            if let Ok(mut g) = ll_c.lock() {
                                *g = line.clone();
                            }
                        }
                        mgr.push_log(app_c.as_ref(), line);
                    }
                });
            }
            if let Some(stderr) = child.stderr.take() {
                let mgr = Arc::clone(self);
                let app_c = app.cloned();
                let conn_c = Arc::clone(&connected_flag);
                let auth_c = Arc::clone(&auth_err_flag);
                let ll_c = Arc::clone(&last_line_buf);
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if line.contains("Connected to MASQUE server") {
                            conn_c.store(true, Ordering::Relaxed);
                        }
                        if line.contains("401") || line.contains("403") || line.contains("unauthorized") {
                            auth_c.store(true, Ordering::Relaxed);
                        }
                        if !line.trim().is_empty() {
                            if let Ok(mut g) = ll_c.lock() {
                                *g = line.clone();
                            }
                        }
                        mgr.push_log(app_c.as_ref(), line);
                    }
                });
            }

            // Wait up to 3.2 seconds per attempt for slower ISPs/handshakes; fast connections break immediately
            let mut connected = false;
            let mut exited_early = false;
            for _ in 0..16 {
                if connected_flag.load(Ordering::Relaxed) {
                    connected = true;
                    break;
                }
                if let Ok(Some(exit_status)) = child.try_wait() {
                    let detail = last_line_buf
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    last_err = if detail.is_empty() {
                        format!("{label}: usque завершился ({exit_status})")
                    } else {
                        format!("{label}: usque завершился ({exit_status}) — {detail}")
                    };
                    exited_early = true;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }

            if connected {
                let yt_ok = verify_youtube_through_socks(port).await;
                if yt_ok {
                    WARP_SOCKS_PORT.store(port, Ordering::Relaxed);
                    if let Ok(mut guard) = self.child.lock() {
                        *guard = Some(child);
                    }
                    let _ = ensure_http_to_socks_bridge().await;
                    self.push_log(
                        app,
                        format!("[warp] Успех! YouTube доступен. Флаги: {flags_display}"),
                    );
                    self.set_status(app, "connected", format!("Подключено (127.0.0.1:{port})"))
                        .await;
                    return Ok(Some(prof));
                }
                self.push_log(
                    app,
                    format!("[warp] MASQUE подключился, но тестовый запрос к youtube.com не прошёл ({label})"),
                );
                last_err = format!("{label}: туннель поднялся, но youtube.com не отвечает");
            } else if !exited_early {
                let detail = last_line_buf
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                last_err = if detail.is_empty() {
                    format!("{label}: таймаут MASQUE (3.2с)")
                } else {
                    format!("{label}: таймаут MASQUE — {detail}")
                };
            }

            let _ = child.start_kill();
            if auth_err_flag.load(Ordering::Relaxed) && !tried_reregister {
                tried_reregister = true;
                self.push_log(app, "[warp] Ошибка авторизации в config.json — перерегистрирую...");
                let _ = tokio::fs::remove_file(&cfg_path).await;
                if self
                    .run_register(&bin_path, &warp_dir, &cfg_path, fallback_proxy, app)
                    .await
                    .is_ok()
                {
                    continue;
                }
            }
        }

        if let Some(orig) = original_cfg.as_deref() {
            let _ = std::fs::write(&cfg_path, orig);
        }
        self.activate_no_warp_fallback(app, &last_err).await
    }
}

async fn verify_youtube_through_socks(port: u16) -> bool {
    let proxy_url = format!("socks5h://127.0.0.1:{port}");
    let Ok(proxy) = reqwest::Proxy::all(&proxy_url) else {
        return false;
    };
    let Ok(client) = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(std::time::Duration::from_secs(4))
        .user_agent("Mozilla/5.0")
        .build()
    else {
        return false;
    };
    if let Ok(resp) = client.get("https://www.youtube.com/generate_204").send().await {
        if resp.status().as_u16() < 500 {
            return true;
        }
    }
    match client.head("https://www.youtube.com").send().await {
        Ok(resp) => resp.status().as_u16() < 500,
        Err(_) => false,
    }
}

fn pick_free_port() -> std::io::Result<u16> {
    let listener = StdTcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn patch_config_endpoint(cfg_path: &Path, endpoint: &str) -> anyhow::Result<()> {
    let raw = std::fs::read_to_string(cfg_path)?;
    let mut val: serde_json::Value = serde_json::from_str(&raw)?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("endpoint_v4".to_string(), serde_json::json!(endpoint));
        obj.insert("endpoint_h2_v4".to_string(), serde_json::json!(endpoint));
    }
    std::fs::write(cfg_path, serde_json::to_string_pretty(&val)?)?;
    Ok(())
}

async fn ensure_http_to_socks_bridge() -> anyhow::Result<u16> {
    let existing = MP_BRIDGE_PORT.load(Ordering::Relaxed);
    if existing != 0 {
        return Ok(existing);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    MP_BRIDGE_PORT.store(port, Ordering::Relaxed);

    tokio::spawn(async move {
        loop {
            if let Ok((client, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let _ = bridge_http_connect_to_socks5(client).await;
                });
            }
        }
    });
    Ok(port)
}

async fn bridge_http_connect_to_socks5(mut client: TcpStream) -> anyhow::Result<()> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 512];
    let header_end = loop {
        let n = client.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 8192 {
            return Ok(());
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if !method.eq_ignore_ascii_case("CONNECT") || target.is_empty() {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n").await;
        return Ok(());
    }

    let (host, port) = if let Some((h, p)) = target.rsplit_once(':') {
        (h.trim_matches(['[', ']']), p.parse::<u16>().unwrap_or(443))
    } else {
        (target, 443)
    };

    let Some(socks_target) = socks_addr() else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
        return Ok(());
    };
    let mut socks = TcpStream::connect(socks_target).await?;
    // SOCKS5 greeting: version 5, 1 auth method (no auth = 0x00)
    socks.write_all(&[0x05, 0x01, 0x00]).await?;
    let mut greet_resp = [0u8; 2];
    socks.read_exact(&mut greet_resp).await?;
    if greet_resp != [0x05, 0x00] {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
        return Ok(());
    }

    // SOCKS5 CONNECT with domain name (ATYP = 0x03) so DNS resolves inside WARP
    let host_bytes = host.as_bytes();
    if host_bytes.len() > 255 {
        return Ok(());
    }
    let mut req = Vec::with_capacity(7 + host_bytes.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    req.extend_from_slice(host_bytes);
    req.extend_from_slice(&port.to_be_bytes());
    socks.write_all(&req).await?;

    let mut rep_head = [0u8; 4];
    socks.read_exact(&mut rep_head).await?;
    if rep_head[1] != 0x00 {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
        return Ok(());
    }
    match rep_head[3] {
        0x01 => {
            let mut b = [0u8; 6];
            socks.read_exact(&mut b).await?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            socks.read_exact(&mut len).await?;
            let mut b = vec![0u8; len[0] as usize + 2];
            socks.read_exact(&mut b).await?;
        }
        0x04 => {
            let mut b = [0u8; 18];
            socks.read_exact(&mut b).await?;
        }
        _ => return Ok(()),
    }

    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    let leftover = &buf[header_end + 4..];
    if !leftover.is_empty() {
        socks.write_all(leftover).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut socks).await;
    Ok(())
}

impl Drop for WarpManager {
    fn drop(&mut self) {
        self.kill_child();
    }
}

fn find_bundled_usque() -> Option<PathBuf> {
    let bin_name = WarpManager::binary_name();
    let mut candidates = Vec::new();
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            candidates.push(dir.join(bin_name));
            candidates.push(dir.join("bin").join(bin_name));
        }
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local").join("bin").join(bin_name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn find_bundled_config() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            candidates.push(dir.join("config.json"));
            candidates.push(dir.join("usque.json"));
            candidates.push(dir.join("bin").join("config.json"));
            candidates.push(dir.join("bin").join("usque.json"));
        }
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local").join("bin").join("usque.json"));
    }
    candidates.into_iter().find(|p| {
        p.is_file()
            && std::fs::metadata(p)
                .map(|m| m.len() > 10)
                .unwrap_or(false)
    })
}

fn ensure_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

async fn download_usque(dest_path: &Path) -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-WARP")
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let release: serde_json::Value = client
        .get(USQUE_RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let os_tag = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        anyhow::bail!("Неподдерживаемая ОС для usque");
    };

    let arch_tag = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };

    let assets = release
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("В релизе usque не найден список assets"))?;

    let asset_url = assets
        .iter()
        .find_map(|a| {
            let name = a.get("name")?.as_str()?.to_ascii_lowercase();
            if name.contains(os_tag) && name.contains(arch_tag) && name.ends_with(".zip") {
                a.get("browser_download_url")?.as_str().map(str::to_string)
            } else {
                None
            }
        })
        .ok_or_else(|| {
            anyhow::anyhow!("Не найден архив usque для {os_tag}/{arch_tag} в последнем релизе")
        })?;

    let zip_bytes = client
        .get(&asset_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let target_name = WarpManager::binary_name().to_string();
    let dest = dest_path.to_path_buf();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let cursor = std::io::Cursor::new(zip_bytes);
        let mut archive = zip::ZipArchive::new(cursor)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name_only = Path::new(file.name())
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if name_only.eq_ignore_ascii_case(&target_name) {
                let mut out = Vec::new();
                file.read_to_end(&mut out)?;
                std::fs::write(&dest, out)?;
                ensure_executable(&dest)?;
                return Ok(());
            }
        }
        anyhow::bail!("В архиве usque не найден файл {target_name}")
    })
    .await??;

    Ok(())
}
