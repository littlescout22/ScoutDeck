use serde::Serialize;
use tauri::AppHandle;

const GITHUB_LATEST_URL: &str = "https://github.com/littlescout22/ScoutDeck/releases/latest";
const GITHUB_ASSETS_PREFIX: &str =
    "https://github.com/littlescout22/ScoutDeck/releases/expanded_assets/";

#[derive(Debug, Serialize)]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub download_url: Option<String>,
    pub html_url: String,
    pub can_auto_install: bool,
}

#[derive(Debug)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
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

fn pick_asset_url(assets: &[ReleaseAsset]) -> (Option<String>, bool) {
    if cfg!(windows) {
        if let Some(a) = assets
            .iter()
            .find(|a| a.name.ends_with("-setup.exe") || a.name.ends_with(".exe"))
        {
            return (Some(a.browser_download_url.clone()), true);
        }
        return (None, false);
    }

    if cfg!(target_os = "linux") {
        let is_appimage = std::env::var_os("APPIMAGE").is_some();
        if is_appimage {
            if let Some(a) = assets.iter().find(|a| a.name.ends_with(".AppImage")) {
                return (Some(a.browser_download_url.clone()), true);
            }
        }
        if let Some(a) = assets
            .iter()
            .find(|a| a.name.ends_with(".AppImage") || a.name.ends_with(".deb"))
        {
            return (Some(a.browser_download_url.clone()), false);
        }
    }

    (None, false)
}

fn parse_expanded_assets(html: &str) -> Vec<ReleaseAsset> {
    let needle = "/littlescout22/ScoutDeck/releases/download/";
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(idx) = rest.find(needle) {
        let from_path = &rest[idx..];
        let end = from_path.find('"').unwrap_or(from_path.len());
        let rel_url = &from_path[..end];
        if let Some(name) = rel_url.rsplit('/').next() {
            if !name.is_empty() && !out.iter().any(|a: &ReleaseAsset| a.name == name) {
                out.push(ReleaseAsset {
                    name: name.to_string(),
                    browser_download_url: format!("https://github.com{rel_url}"),
                });
            }
        }
        rest = &from_path[end..];
    }
    out
}

pub async fn check_github_update() -> anyhow::Result<UpdateInfo> {
    let current = env!("CARGO_PKG_VERSION").to_string();

    // Use web redirect instead of api.github.com to avoid the 60 req/hr unauthenticated 403 rate limit
    let no_redirect_client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Updater")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()?;

    let head_resp = no_redirect_client.get(GITHUB_LATEST_URL).send().await?;
    let location = head_resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| anyhow::anyhow!("GitHub не вернул редирект на последний релиз ({})", head_resp.status()))?
        .to_string();

    let tag = location
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .ok_or_else(|| anyhow::anyhow!("Не удалось определить тег релиза из {location}"))?
        .to_string();

    let latest = tag.trim_start_matches('v').to_string();
    let has_update = parse_semver(&latest) > parse_semver(&current);

    let (download_url, can_auto_install) = if has_update {
        let client = reqwest::Client::builder()
            .user_agent("ScoutDeck-Updater")
            .timeout(std::time::Duration::from_secs(12))
            .build()?;
        let assets_url = format!("{GITHUB_ASSETS_PREFIX}{tag}");
        let html = client.get(&assets_url).send().await?.text().await?;
        let assets = parse_expanded_assets(&html);
        pick_asset_url(&assets)
    } else {
        (None, false)
    };

    Ok(UpdateInfo {
        has_update,
        current_version: current,
        latest_version: latest,
        release_notes: String::new(),
        download_url,
        html_url: location,
        can_auto_install,
    })
}

pub async fn download_and_install_update(
    app: AppHandle,
    download_url: String,
) -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Updater")
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    let resp = client.get(&download_url).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("Не удалось скачать обновление: {}", resp.status());
    }
    let bytes = resp.bytes().await?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let installer_path = std::env::temp_dir().join("ScoutDeck-update-setup.exe");
        tokio::fs::write(&installer_path, &bytes).await?;

        let current_exe = std::env::current_exe()?;
        let inst_raw = installer_path.to_string_lossy();
        let exe_raw = current_exe.to_string_lossy();
        // Strip Windows \\?\ UNC prefix so cmd/start never fails with "Cannot find \\"
        let inst = inst_raw.strip_prefix(r"\\?\").unwrap_or(&inst_raw);
        let exe = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);

        let bat_path = std::env::temp_dir().join("scoutdeck_update.bat");
        let bat_content = format!(
            "@echo off\r\nping -n 2 127.0.0.1 >nul\r\n\"{inst}\" /S\r\ndel /f /q \"{inst}\"\r\nstart \"\" \"{exe}\"\r\ndel \"%~f0\"\r\n"
        );
        tokio::fs::write(&bat_path, bat_content.as_bytes()).await?;

        let bat_raw = bat_path.to_string_lossy();
        let bat = bat_raw.strip_prefix(r"\\?\").unwrap_or(&bat_raw);
        std::process::Command::new("cmd")
            .args(["/C", bat])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;

        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        app.exit(0);
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            use std::os::unix::fs::PermissionsExt;
            let target = std::path::PathBuf::from(&appimage);
            let tmp_path = target.with_extension("AppImage.new");
            tokio::fs::write(&tmp_path, &bytes).await?;
            let mut perms = std::fs::metadata(&tmp_path)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&tmp_path, perms)?;
            std::fs::rename(&tmp_path, &target)?;
            std::process::Command::new(&target).spawn()?;
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            app.exit(0);
            return Ok(());
        }
        let _ = app;
        anyhow::bail!("Автоустановка поддерживается для Windows (.exe) и Linux AppImage");
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, bytes);
        anyhow::bail!("Автоустановка не поддерживается на этой платформе");
    }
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
    fn test_parse_expanded_assets() {
        let html = r#"
            <a href="/littlescout22/ScoutDeck/releases/download/v2.0.6/ScoutDeck_2.0.6_amd64.AppImage">AppImage</a>
            <a href="/littlescout22/ScoutDeck/releases/download/v2.0.6/ScoutDeck_2.0.6_x64-setup.exe">Setup</a>
        "#;
        let assets = parse_expanded_assets(html);
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].name, "ScoutDeck_2.0.6_amd64.AppImage");
        assert_eq!(
            assets[1].browser_download_url,
            "https://github.com/littlescout22/ScoutDeck/releases/download/v2.0.6/ScoutDeck_2.0.6_x64-setup.exe"
        );
    }

    #[test]
    fn test_strip_unc_prefix() {
        let raw = r"\\?\C:\Users\Test\AppData\Local\ScoutDeck\ScoutDeck.exe";
        let clean = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        assert_eq!(clean, r"C:\Users\Test\AppData\Local\ScoutDeck\ScoutDeck.exe");
    }
}
