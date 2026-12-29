use crate::config::mpv_proxy_arg;
use crate::models::{Playlist, ProxyConfig, Source, Track};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const OPUS_BITRATE: &str = "96k";
const MIN_VALID_BYTES: u64 = 4096;

static OFFLINE_DIR_OVERRIDE: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static BASE_CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_base_cache_dir(dir: PathBuf) {
    let _ = BASE_CACHE_DIR.set(dir);
}

pub fn set_offline_dir_override(dir: Option<&str>) {
    let lock = OFFLINE_DIR_OVERRIDE.get_or_init(|| RwLock::new(None));
    if let Ok(mut guard) = lock.write() {
        *guard = dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
    }
}

pub fn tracks_cache_dir() -> PathBuf {
    if let Some(lock) = OFFLINE_DIR_OVERRIDE.get() {
        if let Ok(guard) = lock.read() {
            if let Some(p) = guard.as_ref() {
                return p.clone();
            }
        }
    }
    let base = BASE_CACHE_DIR
        .get()
        .cloned()
        .or_else(dirs::cache_dir)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("unimusic").join("tracks")
}

pub fn track_cache_key(track: &Track) -> String {
    let src = match track.source {
        Source::Vk => "vk",
        Source::Yt => "yt",
    };
    let mut hasher = Sha1::new();
    hasher.update(src.as_bytes());
    hasher.update(b":");
    hasher.update(track.id.as_bytes());
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{src}_{}", &hex[..20])
}

pub fn opus_path_for_track(track: &Track) -> PathBuf {
    tracks_cache_dir().join(format!("{}.opus", track_cache_key(track)))
}

fn meta_path_for_key(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

fn save_track_metadata(dir: &Path, key: &str, track: &Track) -> anyhow::Result<()> {
    let mut clean = track.clone();
    clean.stream_url = None;
    fs::write(meta_path_for_key(dir, key), serde_json::to_string(&clean)?)?;
    Ok(())
}

fn opus_duration(path: &Path) -> anyhow::Result<Option<f64>> {
    let mut file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len < 64 { return Ok(None); }
    let mut header = [0; 64];
    file.read_exact(&mut header)?;
    if &header[..4] != b"OggS" { return Ok(None); }
    let Some(head) = header.windows(8).position(|v| v == b"OpusHead") else { return Ok(None); };
    anyhow::ensure!(head + 12 <= header.len(), "Повреждён заголовок Opus");
    let skip = u16::from_le_bytes(header[head + 10..head + 12].try_into()?) as u64;
    let tail_len = len.min(65536) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64)))?;
    let mut tail = vec![0; tail_len];
    file.read_exact(&mut tail)?;
    for i in (0..tail.len().saturating_sub(26)).rev() {
        if &tail[i..i+4] != b"OggS" || tail[i+4] != 0 || tail[i+5] & 4 == 0 { continue; }
        if tail[i+14..i+18] != header[14..18] { continue; }
        let count = tail[i+26] as usize;
        let body = i + 27 + count;
        if body > tail.len() { continue; }
        let bytes: usize = tail[i+27..body].iter().map(|&v| v as usize).sum();
        if body + bytes != tail.len() { continue; }
        let samples = u64::from_le_bytes(tail[i+6..i+14].try_into()?);
        anyhow::ensure!(samples != u64::MAX && samples >= skip, "Повреждена длительность Opus");
        return Ok(Some((samples - skip) as f64 / 48000.0));
    }
    anyhow::bail!("Opus-файл не завершён")
}

fn cache_file_complete(track: &Track, path: &Path) -> bool {
    if !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() >= MIN_VALID_BYTES) { return false; }
    match opus_duration(path) {
        Ok(Some(duration)) => !crate::player::eof_is_premature(duration, duration, track.duration as f64),
        Ok(None) => cfg!(target_os = "android"),
        Err(_) => false,
    }
}

/// Returns the local `.opus` file path if cached and valid, refreshing its mtime for LRU.
pub fn get_cached_track_path(track: &Track) -> Option<PathBuf> {
    let path = opus_path_for_track(track);
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || !cache_file_complete(track, &path) {
        return None;
    }
    if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
        let _ = file.set_modified(SystemTime::now());
    }
    let dir = tracks_cache_dir();
    let key = track_cache_key(track);
    if !meta_path_for_key(&dir, &key).exists() {
        let _ = save_track_metadata(&dir, &key, track);
    }
    Some(path)
}

pub fn is_track_cached(track: &Track) -> bool {
    cache_file_complete(track, &opus_path_for_track(track))
}

pub fn remove_cached_track(track: &Track) -> anyhow::Result<bool> {
    let dir = tracks_cache_dir();
    let key = track_cache_key(track);
    let path = dir.join(format!("{key}.opus"));
    let meta_path = meta_path_for_key(&dir, &key);
    let _ = fs::remove_file(&meta_path);
    if path.exists() {
        fs::remove_file(&path)?;
        return Ok(true);
    }
    Ok(false)
}

fn build_download_client(proxy_cfg: &ProxyConfig, user_agent: &str) -> anyhow::Result<Client> {
    let builder = Client::builder()
        .user_agent(user_agent)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .cookie_store(true);
    let builder = crate::config::apply_proxy_to_builder(builder, proxy_cfg)?;
    Ok(builder.build()?)
}

pub(crate) async fn download_via_reqwest(
    stream_url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    dest: &Path,
    ranged: bool,
) -> anyhow::Result<()> {
    let local = reqwest::Url::parse(stream_url).ok().is_some_and(|url|
        url.host_str() == Some("127.0.0.1") && url.path().starts_with("/yt/"));
    let (url, route) = if ranged && !local {
        (crate::yt_proxy::register_stream(stream_url.to_string(), user_agent.to_string(), proxy.clone()).await?,
         ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() })
    } else if local { (stream_url.to_string(), ProxyConfig { mode: crate::models::ProxyMode::Direct, url: String::new() }) }
    else { (stream_url.to_string(), proxy.clone()) };
    let client = build_download_client(&route, user_agent)?;
    let mut resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("HTTP {} при загрузке аудио для кэша", resp.status());
    }
    let content_type = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    anyhow::ensure!(!content_type.contains("mpegurl"), "Поток HLS требует загрузки через yt-dlp");
    if resp.status().as_u16() == 206 {
        let range = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).unwrap_or("");
        let (part, total) = range.strip_prefix("bytes ").and_then(|s| s.split_once('/')).ok_or_else(|| anyhow::anyhow!("Некорректный диапазон кэшируемого файла"))?;
        let (start, end) = part.split_once('-').ok_or_else(|| anyhow::anyhow!("Некорректный диапазон"))?;
        anyhow::ensure!(start == "0" && end.parse::<u64>()?.checked_add(1) == Some(total.parse::<u64>()?), "Сервер вернул только часть аудиофайла");
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
        total += chunk.len() as u64;
    }
    file.flush().await?;
    if total < MIN_VALID_BYTES {
        anyhow::bail!("Слишком маленький аудиофайл ({total} байт)");
    }
    Ok(())
}

async fn download_yt_via_ytdlp(
    video_id: &str,
    proxy: &ProxyConfig,
    dest: &Path,
) -> anyhow::Result<()> {
    let _ = tokio::fs::remove_file(dest).await;
    let yt_url = format!("https://music.youtube.com/watch?v={video_id}");
    let ytdlp_bin = crate::config::resolve_tool_bin("yt-dlp");

    let mut cmd = Command::new(&ytdlp_bin);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.arg("-f")
        .arg("bestaudio/best")
        .arg("-o")
        .arg(dest)
        .arg("--force-overwrites")
        .arg("--no-part")
        .arg("--no-warnings")
        .arg("--no-playlist")
        .kill_on_drop(true);

    if std::path::Path::new("/usr/bin/node").exists() {
        cmd.arg("--js-runtimes").arg("node:/usr/bin/node");
    }
    if let Some(p) = mpv_proxy_arg(proxy) {
        cmd.arg("--proxy").arg(p);
    }
    cmd.arg(&yt_url);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);

    let out = tokio::time::timeout(Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| anyhow::anyhow!("Таймаут yt-dlp при скачивании для кэша"))??;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("yt-dlp ошибка кэширования: {}", err.trim());
    }
    let meta = tokio::fs::metadata(dest).await?;
    if meta.len() < MIN_VALID_BYTES {
        anyhow::bail!("yt-dlp скачал слишком маленький файл ({} байт)", meta.len());
    }
    Ok(())
}

/// Downloads the track stream (with yt-dlp fallback for YouTube) and transcodes to Opus (~96 kbps VBR).
pub async fn cache_track_opus(
    track: &Track,
    stream_url: &str,
    user_agent: &str,
    proxy: &ProxyConfig,
    max_mb: u64,
) -> anyhow::Result<PathBuf> {
    cache_track_opus_in_dir(track, stream_url, user_agent, proxy, max_mb, tracks_cache_dir()).await
}

async fn cache_track_opus_in_dir(
    track: &Track, stream_url: &str, user_agent: &str, proxy: &ProxyConfig, max_mb: u64, dir: PathBuf,
) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(&dir)?;

    let key = track_cache_key(track);
    let final_path = dir.join(format!("{key}.opus"));
    if cache_file_complete(track, &final_path) {
        save_track_metadata(&dir, &key, track)?;
        return Ok(final_path);
    }

    let src_tmp = dir.join(format!("{key}.src.tmp"));
    let opus_tmp = dir.join(format!("{key}.opus.tmp"));
    let _ = tokio::fs::remove_file(&src_tmp).await;
    let _ = tokio::fs::remove_file(&opus_tmp).await;

    let dl_res = download_via_reqwest(stream_url, user_agent, proxy, &src_tmp, track.source == Source::Yt).await;
    if let Err(e) = dl_res {
        let _ = tokio::fs::remove_file(&src_tmp).await;
        if track.source == Source::Yt {
            eprintln!("[audio_cache] reqwest не смог скачать YT ({e}), пробую yt-dlp...");
            if let Err(fallback) = download_yt_via_ytdlp(&track.id, proxy, &src_tmp).await {
                let _ = tokio::fs::remove_file(&src_tmp).await;
                anyhow::bail!("{e}; {fallback}");
            }
        } else {
            return Err(e);
        }
    }

    let ffmpeg_bin = crate::config::resolve_tool_bin("ffmpeg");
    let mut ff = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    ff.creation_flags(0x08000000);
    ff.arg("-y")
        .arg("-nostdin")
        .arg("-loglevel")
        .arg("error")
        .arg("-i")
        .arg(&src_tmp)
        .arg("-vn")
        .arg("-c:a")
        .arg("libopus")
        .arg("-b:a")
        .arg(OPUS_BITRATE)
        .arg("-vbr")
        .arg("on")
        .arg("-f")
        .arg("opus")
        .arg(&opus_tmp)
        .kill_on_drop(true);
    #[cfg(windows)]
    ff.creation_flags(0x08000000);
    let output = ff.output().await;

    match output {
        Ok(out) if out.status.success() => {
            let _ = tokio::fs::remove_file(&src_tmp).await;
            let meta = tokio::fs::metadata(&opus_tmp).await?;
            if meta.len() < MIN_VALID_BYTES {
                let _ = tokio::fs::remove_file(&opus_tmp).await;
                anyhow::bail!("ffmpeg создал пустой opus-файл");
            }
            if !cache_file_complete(track, &opus_tmp) {
                let _ = tokio::fs::remove_file(&opus_tmp).await;
                anyhow::bail!("Скачан неполный аудиофайл. Повторите загрузку");
            }
            if max_mb > 0 && meta.len() > max_mb.saturating_mul(1024 * 1024) {
                let _ = tokio::fs::remove_file(&opus_tmp).await;
                anyhow::bail!("Файл больше лимита кэша. Увеличьте лимит в настройках");
            }
            #[cfg(windows)]
            if final_path.exists() { tokio::fs::remove_file(&final_path).await?; }
            tokio::fs::rename(&opus_tmp, &final_path).await?;
            save_track_metadata(&dir, &key, track)?;
            let _ = enforce_cache_limit(&dir, max_mb);
            Ok(final_path)
        }
        Ok(out) => {
            let _ = tokio::fs::remove_file(&src_tmp).await;
            let _ = tokio::fs::remove_file(&opus_tmp).await;
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("ffmpeg завершился с кодом {:?}: {}", out.status.code(), err.trim());
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&opus_tmp).await;
            // On Android (no ffmpeg binary), keep the downloaded stream directly — ExoPlayer sniffs container format.
            if cfg!(target_os = "android") && tokio::fs::metadata(&src_tmp).await.map(|m| m.len() >= MIN_VALID_BYTES).unwrap_or(false) {
                tokio::fs::rename(&src_tmp, &final_path).await?;
                save_track_metadata(&dir, &key, track)?;
                let _ = enforce_cache_limit(&dir, max_mb);
                return Ok(final_path);
            }
            let _ = tokio::fs::remove_file(&src_tmp).await;
            Err(e.into())
        }
    }
}

fn enforce_cache_limit(dir: &Path, max_mb: u64) -> anyhow::Result<()> {
    if max_mb == 0 {
        return Ok(());
    }
    let max_bytes = max_mb.saturating_mul(1024 * 1024);
    let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;

    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("opus") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            let len = meta.len();
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            entries.push((path, len, mtime));
        }
    }

    if total <= max_bytes {
        return Ok(());
    }

    entries.sort_by_key(|(_, _, mtime)| *mtime);
    for (path, len, _) in entries {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            let _ = fs::remove_file(path.with_extension("json"));
            total = total.saturating_sub(len);
        }
    }
    Ok(())
}

pub fn get_offline_tracks() -> Vec<Track> {
    let dir = tracks_cache_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut items: Vec<(SystemTime, Track)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("opus") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || meta.len() < MIN_VALID_BYTES {
            continue;
        }
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let json_path = path.with_extension("json");
        if let Ok(raw) = fs::read_to_string(&json_path) {
            if let Ok(track) = serde_json::from_str::<Track>(&raw) {
                if cache_file_complete(&track, &path) { items.push((mtime, track)); }
            }
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, t)| t).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflinePlaylist {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
    pub saved_at: u64,
}

fn offline_playlists_path() -> PathBuf {
    tracks_cache_dir().join("offline_playlists.json")
}

pub fn get_offline_playlists() -> anyhow::Result<Vec<OfflinePlaylist>> {
    match fs::read(offline_playlists_path()) {
        Ok(raw) => Ok(serde_json::from_slice(&raw)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

pub fn save_offline_playlist(playlist: Playlist, tracks: Vec<Track>) -> anyhow::Result<()> {
    let dir = tracks_cache_dir();
    fs::create_dir_all(&dir)?;
    let path = offline_playlists_path();
    let _lock = crate::smart_playlists::lock_store(&path)?;
    let mut list = get_offline_playlists()?;
    let clean_tracks: Vec<Track> = tracks
        .into_iter()
        .map(|mut t| {
            t.stream_url = None;
            t
        })
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    list.retain(|item| item.playlist.id != playlist.id || item.playlist.source != playlist.source
        || item.playlist.owner_id != playlist.owner_id);
    list.insert(
        0,
        OfflinePlaylist {
            playlist,
            tracks: clean_tracks,
            saved_at: now,
        },
    );
    let json = serde_json::to_string_pretty(&list)?;
    crate::smart_playlists::atomic_write(&path, &json)?;
    Ok(())
}

pub fn remove_offline_playlist(playlist: &Playlist) -> anyhow::Result<bool> {
    let path = offline_playlists_path();
    let _lock = crate::smart_playlists::lock_store(&path)?;
    let mut list = get_offline_playlists()?;
    let before = list.len();
    list.retain(|item| item.playlist.id != playlist.id || item.playlist.source != playlist.source
        || item.playlist.owner_id != playlist.owner_id);
    if list.len() == before {
        return Ok(false);
    }
    let dir = tracks_cache_dir();
    fs::create_dir_all(&dir)?;
    let json = serde_json::to_string_pretty(&list)?;
    crate::smart_playlists::atomic_write(&path, &json)?;
    Ok(true)
}

pub fn get_cache_stats() -> (usize, u64) {
    let dir = tracks_cache_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut total = 0u64;
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("opus") {
            if let Ok(meta) = entry.metadata() {
                count += 1;
                total = total.saturating_add(meta.len());
            }
        }
    }
    (count, total)
}

pub fn clear_cache() -> anyhow::Result<usize> {
    let dir = tracks_cache_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Ok(0);
    };
    let mut removed = 0usize;
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_file() && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}


#[cfg(test)]
mod cache_tests {
    use super::*;
    struct TestDir(PathBuf);
    impl TestDir { fn new() -> Self { let dir = std::env::temp_dir().join(format!("scout-cache-test-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())); fs::create_dir_all(&dir).unwrap(); Self(dir) } }
    impl Drop for TestDir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn track(id: &str, duration: u32) -> Track {
        serde_json::from_value(serde_json::json!({"id":id,"source":"vk","title":"Silent test","artist":"Test","duration":duration,"liked":false})).unwrap()
    }
    fn page(flags: u8, granule: u64, payload: &[u8]) -> Vec<u8> {
        let mut header = vec![0;27]; header[..4].copy_from_slice(b"OggS"); header[5]=flags;
        header[6..14].copy_from_slice(&granule.to_le_bytes());
        let mut segments = vec![255;payload.len()/255]; segments.push((payload.len()%255) as u8);
        header[26] = segments.len() as u8; header.extend(segments); header.extend(payload); header
    }
    #[test]
    fn completed_container_still_must_have_full_track_duration() {
        let dir = TestDir::new(); let path=dir.0.join("test.opus");
        let mut head=b"OpusHead".to_vec(); head.extend([1,1]); head.extend(312u16.to_le_bytes()); head.extend([0;7]);
        let mut data=page(2,0,&head); let final_page=page(4,48000*20+312,&vec![0;5000]); data.extend(&final_page);
        fs::write(&path,&data).unwrap();
        assert_eq!(opus_duration(&path).unwrap(),Some(20.0));
        assert!(cache_file_complete(&track("ok",20),&path));
        assert!(!cache_file_complete(&track("truncated",100),&path));
        fs::write(&path,&data[..data.len()-10]).unwrap();
        assert!(!cache_file_complete(&track("incomplete",20),&path));
    }
    fn wav(seconds: usize) -> Vec<u8> {
        let size=(seconds*48000*2) as u32;
        let mut data=b"RIFF".to_vec();data.extend((36+size).to_le_bytes());data.extend(b"WAVEfmt ");
        data.extend(16u32.to_le_bytes());data.extend(1u16.to_le_bytes());data.extend(1u16.to_le_bytes());
        data.extend(48000u32.to_le_bytes());data.extend(96000u32.to_le_bytes());data.extend(2u16.to_le_bytes());data.extend(16u16.to_le_bytes());
        data.extend(b"data");data.extend(size.to_le_bytes());data.resize(44+size as usize,0);data
    }
    #[tokio::test]
    async fn full_download_is_committed_and_truncated_download_is_rejected() {
        use tokio::io::AsyncReadExt;
        let dir=TestDir::new();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
        let server=tokio::spawn(async move {
            for seconds in [35,20] {
                let (mut socket,_)=listener.accept().await.unwrap();let mut request=[0;4096];let _=socket.read(&mut request).await;
                let body=wav(seconds);
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        let proxy=ProxyConfig { mode:crate::models::ProxyMode::Direct,url:String::new() };
        let good=track("full",35);
        let path=cache_track_opus_in_dir(&good,&format!("http://{addr}/full"),"Test",&proxy,0,dir.0.clone()).await.unwrap();
        assert!(cache_file_complete(&good,&path));
        assert!(path.with_extension("json").is_file());
        let bad=track("truncated",100);
        assert!(cache_track_opus_in_dir(&bad,&format!("http://{addr}/short"),"Test",&proxy,0,dir.0.clone()).await.is_err());
        assert!(!dir.0.join(format!("{}.opus",track_cache_key(&bad))).exists());
        assert!(!dir.0.join(format!("{}.opus.tmp",track_cache_key(&bad))).exists());
        server.await.unwrap();
    }
}
