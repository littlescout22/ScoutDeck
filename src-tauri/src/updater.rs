use serde::{Deserialize, Serialize};
use tauri::AppHandle;

const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/littlescout22/ScoutDeck/releases/latest";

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

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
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

fn pick_asset_url(assets: &[GithubAsset]) -> (Option<String>, bool) {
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

pub async fn check_github_update() -> anyhow::Result<UpdateInfo> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .user_agent("ScoutDeck-Updater")
        .timeout(std::time::Duration::from_secs(12))
        .build()?;

    let resp = client.get(GITHUB_RELEASES_API).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("GitHub API вернул статус {}", resp.status());
    }
    let rel: GithubRelease = resp.json().await?;
    let latest = rel.tag_name.trim().trim_start_matches('v').to_string();
    let has_update = parse_semver(&latest) > parse_semver(&current);
    let (download_url, can_auto_install) = pick_asset_url(&rel.assets);

    Ok(UpdateInfo {
        has_update,
        current_version: current,
        latest_version: latest,
        release_notes: rel.body.unwrap_or_default(),
        download_url,
        html_url: rel.html_url,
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
        let installer_path = std::env::temp_dir().join("ScoutDeck-update-setup.exe");
        tokio::fs::write(&installer_path, &bytes).await?;
        std::process::Command::new(&installer_path).spawn()?;
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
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
