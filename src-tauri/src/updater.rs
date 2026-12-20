use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};

const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/littlescout22/ScoutDeck/releases/latest";

#[derive(Debug, Serialize)]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub html_url: String,
    pub can_auto_install: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OtaProgressEvent {
    pub stage: String,
    pub percent: Option<u8>,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

fn ota_log_path() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("unimusic").join("ota.log")
}

fn log_ota(msg: &str) {
    eprintln!("[OTA] {msg}");
    let path = ota_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "[OTA] {msg}");
    }
}

fn emit_progress(app: &AppHandle, stage: &str, percent: Option<u8>, message: impl Into<String>) {
    let msg = message.into();
    log_ota(&format!("progress stage={stage} pct={percent:?} msg={msg}"));
    let _ = app.emit(
        "ota-progress",
        OtaProgressEvent {
            stage: stage.to_string(),
            percent,
            message: msg,
        },
    );
}

fn parse_semver(raw: &str) -> (u64, u64, u64) {
    let clean = raw.trim().trim_start_matches('v');
    let mut parts = clean.split('.');
    let major = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.split('-').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (major, minor, patch)
}

fn validate_binary_payload(bytes: &[u8], is_windows: bool) -> anyhow::Result<()> {
    if bytes.len() < 4096 {
        anyhow::bail!("Скачанный файл слишком мал ({} байт)", bytes.len());
    }
    if is_windows {
        if !bytes.starts_with(b"MZ") {
            anyhow::bail!("Повреждённый Windows бинарник (нет PE/MZ заголовка)");
        }
    } else if !bytes.starts_with(b"\x7fELF") {
        anyhow::bail!("Повреждённый Linux бинарник (нет ELF заголовка)");
    }
    Ok(())
}

fn pick_asset(assets: &[GithubAsset]) -> (Option<GithubAsset>, bool) {
    if cfg!(windows) {
        // Prefer standalone portable .exe or .zip over NSIS -setup.exe for direct self-replace
        if let Some(a) = assets.iter().find(|a| {
            let n = a.name.to_ascii_lowercase();
            n.ends_with(".exe") && !n.contains("setup")
        }) {
            return (Some(a.clone()), true);
        }
        if let Some(a) = assets.iter().find(|a| {
            let n = a.name.to_ascii_lowercase();
            n.ends_with(".zip") && (n.contains("win") || n.contains("x64") || n.contains("amd64"))
        }) {
            return (Some(a.clone()), true);
        }
        if let Some(a) = assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        {
            return (Some(a.clone()), true);
        }
        return (None, false);
    }

    if cfg!(target_os = "linux") {
        let is_appimage = std::env::var_os("APPIMAGE").is_some();
        if is_appimage {
            if let Some(a) = assets.iter().find(|a| a.name.ends_with(".AppImage")) {
                return (Some(a.clone()), true);
            }
        }
        // Raw Linux binary or .tar.gz / .zip archive
        if let Some(a) = assets.iter().find(|a| {
            let n = a.name.to_ascii_lowercase();
            (n.contains("linux") || n.contains("amd64") || n.contains("x86_64"))
                && (n.ends_with(".tar.gz") || n.ends_with(".tgz") || n.ends_with(".zip"))
        }) {
            return (Some(a.clone()), true);
        }
        if let Some(a) = assets.iter().find(|a| {
            let n = a.name.to_ascii_lowercase();
            !n.contains('.') && (n.contains("scoutdeck") || n.contains("unimusic"))
        }) {
            return (Some(a.clone()), true);
        }
        if let Some(a) = assets.iter().find(|a| a.name.ends_with(".AppImage")) {
            return (Some(a.clone()), is_appimage);
        }
        if let Some(a) = assets
            .iter()
            .find(|a| a.name.ends_with(".deb") || a.name.ends_with(".rpm"))
        {
            return (Some(a.clone()), false);
        }
    }

    (None, false)
}

pub async fn check_github_update() -> anyhow::Result<UpdateInfo> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    log_ota(&format!(
        "Checking GitHub releases API: {GITHUB_RELEASES_API} (current={current})"
    ));

    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Updater/2.0")
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let resp = client
        .get(GITHUB_RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| {
            log_ota(&format!("GitHub API request error: {e}"));
            anyhow::anyhow!("Ошибка сети при обращении к GitHub API: {e}")
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        log_ota(&format!("GitHub API non-200 status={status} body={body}"));
        anyhow::bail!("GitHub API вернул {status}: {body}");
    }

    let release: GithubRelease = resp.json().await.map_err(|e| {
        log_ota(&format!("GitHub API JSON parse error: {e}"));
        anyhow::anyhow!("Ошибка разбора JSON ответа GitHub: {e}")
    })?;

    let latest = release.tag_name.trim_start_matches('v').to_string();
    let has_update = parse_semver(&latest) > parse_semver(&current);
    let (picked, can_auto_install) = if has_update {
        pick_asset(&release.assets)
    } else {
        (None, false)
    };

    log_ota(&format!(
        "Release tag={} latest={latest} has_update={has_update} picked={:?} auto={can_auto_install}",
        release.tag_name,
        picked.as_ref().map(|a| &a.name)
    ));

    Ok(UpdateInfo {
        has_update,
        current_version: current,
        latest_version: latest,
        release_notes: release.body.unwrap_or_default(),
        download_url: picked.as_ref().map(|a| a.browser_download_url.clone()),
        asset_name: picked.map(|a| a.name),
        html_url: release.html_url,
        can_auto_install,
    })
}

pub async fn download_and_install_update(
    app: AppHandle,
    download_url: String,
) -> anyhow::Result<()> {
    let cur_exe = std::env::current_exe().map_err(|e| {
        log_ota(&format!("current_exe() failed: {e} (os={:?})", e.raw_os_error()));
        anyhow::anyhow!("Не удалось определить путь текущего бинарника: {e}")
    })?;
    log_ota(&format!(
        "Starting OTA install: url={download_url} current_exe={}",
        cur_exe.display()
    ));

    emit_progress(&app, "downloading", Some(0), "Скачивание 0%...");

    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Updater/2.0")
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    let mut resp = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| {
            log_ota(&format!("Download request failed: {e}"));
            anyhow::anyhow!("Ошибка сети при скачивании: {e}")
        })?;

    if !resp.status().is_success() {
        let st = resp.status();
        log_ota(&format!("Download HTTP error: {st}"));
        anyhow::bail!("Не удалось скачать обновление: HTTP {st}");
    }

    let total_len = resp.content_length().unwrap_or(0);
    let mut bytes = Vec::with_capacity(total_len as usize);
    let mut last_pct: u8 = 0;

    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        log_ota(&format!("Download stream chunk error: {e}"));
        anyhow::anyhow!("Обрыв загрузки: {e}")
    })? {
        bytes.extend_from_slice(&chunk);
        if total_len > 0 {
            let pct = ((bytes.len() as u64 * 100) / total_len).min(100) as u8;
            if pct >= last_pct.saturating_add(5) || pct == 100 {
                last_pct = pct;
                emit_progress(
                    &app,
                    "downloading",
                    Some(pct),
                    format!("Скачивание {pct}%..."),
                );
            }
        }
    }

    log_ota(&format!("Downloaded {} bytes", bytes.len()));
    emit_progress(&app, "installing", None, "Установка и перезапуск...");

    let lower_url = download_url.to_ascii_lowercase();

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        if lower_url.ends_with("-setup.exe") {
            let installer_path = std::env::temp_dir().join("ScoutDeck-update-setup.exe");
            tokio::fs::write(&installer_path, &bytes).await?;
            let inst_raw = installer_path.to_string_lossy();
            let exe_raw = cur_exe.to_string_lossy();
            let inst = inst_raw.strip_prefix(r"\\?\").unwrap_or(&inst_raw);
            let exe = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);
            let bat_path = std::env::temp_dir().join("scoutdeck_update.bat");
            let bat_content = format!(
                "@echo off\r\nset /a tries=0\r\n:waitloop\r\ntasklist /FI \"IMAGENAME eq scoutdeck.exe\" 2>NUL | find /I \"scoutdeck.exe\" >NUL\r\nif not errorlevel 1 (\r\n  set /a tries+=1\r\n  if %tries% lss 15 (\r\n    ping -n 2 127.0.0.1 >nul\r\n    goto waitloop\r\n  )\r\n)\r\n\"{inst}\" /S\r\ndel /f /q \"{inst}\"\r\nstart \"\" \"{exe}\"\r\ndel \"%~f0\"\r\n"
            );
            tokio::fs::write(&bat_path, bat_content.as_bytes()).await?;
            let bat_raw = bat_path.to_string_lossy();
            let bat = bat_raw.strip_prefix(r"\\?\").unwrap_or(&bat_raw);
            std::process::Command::new("cmd")
                .args(["/C", bat])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()?;
            std::process::exit(0);
        }

        let new_exe_bytes = if lower_url.ends_with(".zip") {
            extract_exe_from_zip(&bytes).map_err(|e| {
                log_ota(&format!("Windows zip extraction failed: {e}"));
                e
            })?
        } else {
            bytes
        };

        validate_binary_payload(&new_exe_bytes, true).map_err(|e| {
            log_ota(&format!("Windows payload validation failed: {e}"));
            e
        })?;

        let old_exe = cur_exe.with_extension("exe.old");
        if old_exe.exists() {
            if let Err(e) = std::fs::remove_file(&old_exe) {
                log_ota(&format!(
                    "Failed removing previous .exe.old: {e} (os={:?})",
                    e.raw_os_error()
                ));
            }
        }

        std::fs::rename(&cur_exe, &old_exe).map_err(|e| {
            log_ota(&format!(
                "Failed renaming current_exe to .exe.old: {e} (os={:?})",
                e.raw_os_error()
            ));
            anyhow::anyhow!("Не удалось переименовать текущий .exe ({e})")
        })?;

        if let Err(e) = std::fs::write(&cur_exe, &new_exe_bytes) {
            log_ota(&format!(
                "Failed writing new .exe: {e} (os={:?}), rolling back",
                e.raw_os_error()
            ));
            let _ = std::fs::rename(&old_exe, &cur_exe);
            anyhow::bail!("Не удалось записать новый .exe ({e})");
        }

        log_ota(&format!("Relaunching {}", cur_exe.display()));
        std::process::Command::new(&cur_exe).spawn().map_err(|e| {
            log_ota(&format!("Failed spawning updated .exe: {e} (os={:?})", e.raw_os_error()));
            anyhow::anyhow!("Не удалось перезапустить обновлённый .exe: {e}")
        })?;

        std::process::exit(0);
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let target = std::env::var("APPIMAGE")
            .map(PathBuf::from)
            .unwrap_or(cur_exe);
        log_ota(&format!("Linux update target={}", target.display()));

        let payload_bytes = if lower_url.ends_with(".tar.gz") || lower_url.ends_with(".tgz") {
            extract_bin_from_targz(&bytes, target.file_name().and_then(|s| s.to_str())).map_err(
                |e| {
                    log_ota(&format!("tar.gz extraction failed: {e}"));
                    e
                },
            )?
        } else if lower_url.ends_with(".zip") {
            extract_bin_from_zip_linux(&bytes, target.file_name().and_then(|s| s.to_str()))
                .map_err(|e| {
                    log_ota(&format!("zip extraction failed: {e}"));
                    e
                })?
        } else {
            bytes
        };

        validate_binary_payload(&payload_bytes, false).map_err(|e| {
            log_ota(&format!("Linux payload validation failed: {e}"));
            e
        })?;

        let tmp_path = target.with_extension("update.new");
        let write_res = tokio::fs::write(&tmp_path, &payload_bytes).await;
        if let Err(e) = write_res {
            log_ota(&format!(
                "Failed writing {} ({}): {e}",
                tmp_path.display(),
                e.kind()
            ));
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                // System-wide install (e.g. /usr/bin/scoutdeck): stage atomically in ~/.local/bin/scoutdeck and relaunch
                if let Some(home) = dirs::home_dir() {
                    let local_bin_dir = home.join(".local/bin");
                    let _ = std::fs::create_dir_all(&local_bin_dir);
                    let bin_name = target
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("scoutdeck");
                    let user_target = local_bin_dir.join(bin_name);
                    let user_tmp = local_bin_dir.join(format!("{bin_name}.update.new"));
                    tokio::fs::write(&user_tmp, &payload_bytes).await?;
                    let mut perms = std::fs::metadata(&user_tmp)?.permissions();
                    perms.set_mode(0o755);
                    std::fs::set_permissions(&user_tmp, perms)?;
                    std::fs::rename(&user_tmp, &user_target)?;
                    log_ota(&format!(
                        "Staged user-local update at {} due to PermissionDenied on {}",
                        user_target.display(),
                        target.display()
                    ));
                    std::process::Command::new(&user_target).spawn()?;
                    std::process::exit(0);
                }
            }
            anyhow::bail!("Нет прав или ошибка записи {}: {e}", tmp_path.display());
        }

        let mut perms = std::fs::metadata(&tmp_path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&tmp_path, perms).map_err(|e| {
            log_ota(&format!("chmod 0755 failed: {e} (os={:?})", e.raw_os_error()));
            anyhow::anyhow!("Не удалось выдать права 0o755: {e}")
        })?;

        std::fs::rename(&tmp_path, &target).map_err(|e| {
            log_ota(&format!(
                "rename {} -> {} failed: {e} (os={:?})",
                tmp_path.display(),
                target.display(),
                e.raw_os_error()
            ));
            let _ = std::fs::remove_file(&tmp_path);
            anyhow::anyhow!("Не удалось заменить бинарник {}: {e}", target.display())
        })?;

        log_ota(&format!("Relaunching {}", target.display()));
        std::process::Command::new(&target).spawn().map_err(|e| {
            log_ota(&format!(
                "Failed spawning updated binary: {e} (os={:?})",
                e.raw_os_error()
            ));
            anyhow::anyhow!("Не удалось перезапустить приложение: {e}")
        })?;

        std::process::exit(0);
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, bytes, lower_url);
        anyhow::bail!("Автоустановка не поддерживается на этой платформе");
    }
}

#[cfg(windows)]
fn extract_exe_from_zip(zip_bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        if file.name().to_ascii_lowercase().ends_with(".exe") {
            let mut out = Vec::new();
            file.read_to_end(&mut out)?;
            return Ok(out);
        }
    }
    anyhow::bail!("В .zip архиве не найден .exe файл")
}

#[cfg(target_os = "linux")]
fn extract_bin_from_targz(tgz_bytes: &[u8], preferred_name: Option<&str>) -> anyhow::Result<Vec<u8>> {
    let gz = flate2::read::GzDecoder::new(std::io::Cursor::new(tgz_bytes));
    let mut archive = tar::Archive::new(gz);
    let mut fallback: Option<Vec<u8>> = None;

    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let name = entry
            .path()?
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        if preferred_name.map(|p| name == p).unwrap_or(false)
            || name.eq_ignore_ascii_case("scoutdeck")
            || name.eq_ignore_ascii_case("unimusic")
        {
            return Ok(buf);
        }
        if !name.contains('.') && fallback.as_ref().map(|b| buf.len() > b.len()).unwrap_or(true) {
            fallback = Some(buf);
        }
    }

    fallback.ok_or_else(|| anyhow::anyhow!("В .tar.gz архиве не найден исполняемый файл"))
}

#[cfg(target_os = "linux")]
fn extract_bin_from_zip_linux(
    zip_bytes: &[u8],
    preferred_name: Option<&str>,
) -> anyhow::Result<Vec<u8>> {
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)?;
    let mut fallback: Option<Vec<u8>> = None;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let name = Path::new(file.name())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        if preferred_name.map(|p| name == p).unwrap_or(false)
            || name.eq_ignore_ascii_case("scoutdeck")
            || name.eq_ignore_ascii_case("unimusic")
        {
            return Ok(buf);
        }
        if !name.contains('.') && fallback.as_ref().map(|b| buf.len() > b.len()).unwrap_or(true) {
            fallback = Some(buf);
        }
    }

    fallback.ok_or_else(|| anyhow::anyhow!("В .zip архиве не найден исполняемый файл"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_semver() {
        assert_eq!(parse_semver("v2.0.6"), (2, 0, 6));
        assert_eq!(parse_semver("2.0.5"), (2, 0, 5));
        assert!(parse_semver("v2.0.6") > parse_semver("2.0.5"));
        assert!(parse_semver("2.1.0") > parse_semver("2.0.9"));
        assert!(parse_semver("2.0.6") == parse_semver("v2.0.6"));
    }

    #[test]
    fn test_validate_binary_payload() {
        let mut fake_elf = b"\x7fELF".to_vec();
        fake_elf.resize(5000, 0);
        assert!(validate_binary_payload(&fake_elf, false).is_ok());
        assert!(validate_binary_payload(&fake_elf, true).is_err());

        let mut fake_pe = b"MZ".to_vec();
        fake_pe.resize(5000, 0);
        assert!(validate_binary_payload(&fake_pe, true).is_ok());
        assert!(validate_binary_payload(&fake_pe, false).is_err());

        assert!(validate_binary_payload(b"<html>404</html>", false).is_err());
    }
}
