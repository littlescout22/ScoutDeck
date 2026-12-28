use crate::config::{build_client, config_path};
use crate::models::{ProxyConfig, Source, Track};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

pub const LOCAL_YT_LIKED_ID: &str = "local_yt_liked";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalPlaylist {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub mood: Option<String>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverResult {
    pub url: String,
    pub title: String,
    pub artist: String,
}

#[cfg(test)]
fn store_path() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| std::env::temp_dir().join(format!("scoutdeck-test-{}", rand::random::<u64>())))
        .join("local_playlists.json")
}

#[cfg(not(test))]
fn store_path() -> PathBuf {
    config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("local_playlists.json")
}

fn read_playlists(path: &std::path::Path) -> anyhow::Result<Vec<LocalPlaylist>> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut lists: Vec<LocalPlaylist> = serde_json::from_slice(&raw)
        .map_err(|e| anyhow::anyhow!("Ошибка чтения плейлистов. Файл сохранён без изменений. {e}"))?;
    for track in lists.iter_mut().flat_map(|p| &mut p.tracks) {
        track.stream_url = None;
    }
    Ok(lists)
}

pub fn load_local_playlists() -> anyhow::Result<Vec<LocalPlaylist>> {
    read_playlists(&store_path())
}

// Keep the lock across the entire read-modify-write cycle, even with two app windows.
pub(crate) fn lock_store(path: &std::path::Path) -> anyhow::Result<fs::File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

pub(crate) fn atomic_write(path: &PathBuf, content: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn save_local_playlists(lists: &[LocalPlaylist]) -> anyhow::Result<()> {
    let path = store_path();
    let json = serde_json::to_string_pretty(lists)?;
    atomic_write(&path, &json)?;
    Ok(())
}

fn now_ts() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn create_local_playlist(
    title: String,
    description: String,
    cover_url: Option<String>,
    mood: Option<String>,
    tracks: Vec<Track>,
) -> anyhow::Result<LocalPlaylist> {
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let ts = now_ts();
    let id = format!("local_{ts}_{:016x}", rand::random::<u64>());
    let mut tracks = tracks;
    for t in &mut tracks { t.stream_url = None; }
    let clean_cover = cover_url.filter(|s| !s.trim().is_empty());
    let pl = LocalPlaylist {
        id,
        title: title.trim().to_string(),
        description: description.trim().to_string(),
        cover_url: clean_cover.or_else(|| tracks.iter().find_map(|t| t.cover_url.clone())),
        mood,
        tracks,
        created_at: ts,
    };
    lists.insert(0, pl.clone());
    save_local_playlists(&lists)?;
    Ok(pl)
}

pub fn update_local_playlist_meta(
    id: &str,
    title: Option<String>,
    description: Option<String>,
    cover_url: Option<String>,
) -> anyhow::Result<Option<LocalPlaylist>> {
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let mut updated = None;
    if let Some(pl) = lists.iter_mut().find(|p| p.id == id) {
        if let Some(t) = title.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            pl.title = t;
        }
        if let Some(d) = description {
            pl.description = d.trim().to_string();
        }
        if let Some(c) = cover_url {
            pl.cover_url = if c.trim().is_empty() { None } else { Some(c.trim().to_string()) };
        }
        updated = Some(pl.clone());
    }
    if updated.is_some() {
        save_local_playlists(&lists)?;
    }
    Ok(updated)
}

pub fn delete_local_playlist(id: &str) -> anyhow::Result<bool> {
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let before = lists.len();
    lists.retain(|p| p.id != id);
    let removed = lists.len() != before;
    if removed {
        save_local_playlists(&lists)?;
    }
    Ok(removed)
}

pub fn add_track_to_local_playlist(id: &str, mut track: Track) -> anyhow::Result<Option<LocalPlaylist>> {
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let mut out = None;
    if let Some(pl) = lists.iter_mut().find(|p| p.id == id) {
        anyhow::ensure!(id != LOCAL_YT_LIKED_ID, "Используйте кнопку «Нравится»");
        track.stream_url = None;
        if !pl.tracks.iter().any(|t| t.id == track.id && t.source == track.source) {
            if pl.cover_url.is_none() {
                pl.cover_url = track.cover_url.clone();
            }
            pl.tracks.push(track);
        }
        out = Some(pl.clone());
    }
    if out.is_some() {
        save_local_playlists(&lists)?;
    }
    Ok(out)
}

pub fn remove_track_from_local_playlist(id: &str, track_id: &str, source: Source) -> anyhow::Result<Option<LocalPlaylist>> {
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let mut out = None;
    if let Some(pl) = lists.iter_mut().find(|p| p.id == id) {
        if let Some(pos) = pl.tracks.iter().position(|t| t.id == track_id && t.source == source) {
            pl.tracks.remove(pos);
        }
        out = Some(pl.clone());
    }
    if out.is_some() {
        save_local_playlists(&lists)?;
    }
    Ok(out)
}

/// Toggle a YouTube track inside the dedicated local "Понравившиеся YouTube" playlist.
/// Returns `true` if added (liked), `false` if removed (unliked).
pub fn toggle_local_yt_liked(mut track: Track) -> anyhow::Result<bool> {
    track.stream_url = None;
    let _lock = lock_store(&store_path())?;
    let mut lists = load_local_playlists()?;
    let pos = lists.iter().position(|p| p.id == LOCAL_YT_LIKED_ID);
    let liked_now = if let Some(idx) = pos {
        let pl = &mut lists[idx];
        if let Some(existing) = pl.tracks.iter().position(|t| t.id == track.id) {
            pl.tracks.remove(existing);
            false
        } else {
            let mut t = track;
            t.liked = true;
            if pl.cover_url.is_none() {
                pl.cover_url = t.cover_url.clone();
            }
            pl.tracks.insert(0, t);
            true
        }
    } else {
        let mut t = track;
        t.liked = true;
        let cover = t.cover_url.clone();
        lists.insert(
            0,
            LocalPlaylist {
                id: LOCAL_YT_LIKED_ID.to_string(),
                title: "Понравившиеся YouTube".to_string(),
                description: "Автоматически сохраняются по нажатию на сердечко".to_string(),
                cover_url: cover,
                mood: Some("mix".to_string()),
                tracks: vec![t],
                created_at: now_ts(),
            },
        );
        true
    };
    save_local_playlists(&lists)?;
    Ok(liked_now)
}

pub fn local_yt_liked_ids() -> HashSet<String> {
    load_local_playlists().unwrap_or_default()
        .into_iter()
        .find(|p| p.id == LOCAL_YT_LIKED_ID)
        .map(|p| p.tracks.into_iter().map(|t| t.id).collect())
        .unwrap_or_default()
}

pub fn cover_override_map() -> std::collections::HashMap<String, String> {
    let path = config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("playlist_covers.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn set_cover_override(playlist_id: &str, cover_url: &str) -> anyhow::Result<()> {
    let path = config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("playlist_covers.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let _lock = lock_store(&path)?;
    let mut map = cover_override_map();
    if cover_url.trim().is_empty() {
        map.remove(playlist_id);
    } else {
        map.insert(playlist_id.to_string(), cover_url.trim().to_string());
    }
    atomic_write(&path, &serde_json::to_string_pretty(&map)?)?;
    Ok(())
}

fn mood_keywords(mood: &str) -> &'static [&'static str] {
    match mood {
        "chill" => &[
            "chill", "lofi", "lo-fi", "ambient", "soft", "slow", "calm", "dream",
            "sunset", "rain", "acoustic", "piano", "jazz", "breeze", "спокой", "чилл",
            "ночь", "тихо", "медляк", "акустик",
        ],
        "energy" | "workout" => &[
            "phonk", "hard", "bass", "remix", "fast", "pump", "power", "fire", "rock",
            "metal", "rap", "trap", "edm", "dubstep", "drift", "gym", "run", "turbo",
            "драйв", "рок", "рэп", "фонк", "кач", "бас", "тренир", "энерг",
        ],
        "focus" => &[
            "instrumental", "ost", "soundtrack", "theme", "score", "synth", "ambient",
            "study", "focus", "flow", "piano", "beats", "mix", "wave", "инструм",
            "саундтрек", "фокус", "работа", "код", "волн",
        ],
        "night" => &[
            "night", "midnight", "dark", "moon", "shadow", "neon", "synthwave", "retrowave",
            "after", "late", "alone", "city", "drive", "rain", "ноч", "темн", "неон",
            "лун", "город", "дожд", "полуноч",
        ],
        "party" => &[
            "dance", "club", "disco", "party", "pop", "hit", "summer", "funk", "groove",
            "house", "techno", "remix", "танц", "клуб", "лето", "хит", "поп", "вечер",
        ],
        "nostalgia" => &[
            "classic", "old", "retro", "80s", "90s", "2000", "legend", "acoustic",
            "ballad", "memory", "love", "ретро", "классик", "стары", "памят", "воспом",
        ],
        _ => &[],
    }
}

pub fn mood_search_queries(mood: &str, seed_artists: &[String]) -> Vec<String> {
    let mood_tag = match mood {
        "chill" => "chill lofi indie",
        "energy" => "phonk rock energy",
        "workout" => "workout bass gym",
        "focus" => "instrumental ambient focus",
        "night" => "synthwave night drive",
        "party" => "dance club house",
        "nostalgia" => "retro classic hits",
        _ => "music mix",
    };

    let mut queries = Vec::new();
    for artist in seed_artists.iter().take(2) {
        let a = artist.trim();
        if !a.is_empty() {
            if mood == "mix" || mood.is_empty() {
                queries.push(format!("{a} similar songs"));
            } else {
                queries.push(format!("{a} {mood_tag}"));
            }
        }
    }
    queries.push(format!("{mood_tag} playlist"));
    if queries.len() < 2 {
        queries.push(format!("new {mood_tag} 2025"));
    }
    queries.truncate(3);
    queries
}

/// Lightweight O(n) local heuristic scorer for smart auto-playlists.
/// Zero ML / zero heavy CPU work.
pub fn build_smart_playlist(
    pool: Vec<Track>,
    recent_tracks: &[Track],
    liked_ids: &HashSet<String>,
    mood: &str,
    limit: usize,
    source_filter: &str,
    novelty: &str,
) -> Vec<Track> {
    use rand::Rng;

    let keywords = mood_keywords(mood);
    let recent_artists: HashSet<String> = recent_tracks
        .iter()
        .map(|t| t.artist.to_lowercase())
        .collect();
    let recent_ids: HashSet<String> = recent_tracks.iter().take(12).map(|t| t.id.clone()).collect();

    let mut seen = HashSet::new();
    let mut rng = rand::thread_rng();
    let mut scored: Vec<(f32, Track)> = Vec::new();

    for t in pool {
        match source_filter {
            "vk" if t.source != Source::Vk => continue,
            "yt" if t.source != Source::Yt => continue,
            _ => {}
        }
        if !seen.insert(t.id.clone()) {
            continue;
        }

        let hay = format!("{} {} {}", t.title, t.artist, t.album.as_deref().unwrap_or("")).to_lowercase();
        let mut score: f32 = rng.gen_range(0.0..2.0);
        let is_liked = t.liked || liked_ids.contains(&t.id);
        let is_recent_artist = recent_artists.contains(&t.artist.to_lowercase());
        let is_recent_track = recent_ids.contains(&t.id);

        match novelty {
            "familiar" => {
                if is_liked {
                    score += 3.6;
                }
                if is_recent_artist {
                    score += 2.2;
                }
                if is_recent_track {
                    score -= 0.8;
                }
            }
            "new" => {
                if is_liked {
                    score -= 2.0;
                }
                if is_recent_track {
                    score -= 5.0;
                } else {
                    score += 2.0;
                }
                if !is_recent_artist {
                    score += 1.4;
                }
            }
            _ => {
                if is_liked {
                    score += 2.4;
                }
                if is_recent_artist {
                    score += 1.6;
                }
                if is_recent_track {
                    score -= 2.4;
                }
            }
        }

        for kw in keywords {
            if hay.contains(kw) {
                score += 4.0;
                break;
            }
        }
        // Subtle duration preference per mood
        match mood {
            "energy" | "workout" | "party" if (110..=230).contains(&t.duration) => score += 1.1,
            "chill" | "night" | "focus" if (160..=360).contains(&t.duration) => score += 1.1,
            "nostalgia" if (180..=320).contains(&t.duration) => score += 0.9,
            _ => {}
        }

        scored.push((score, t));
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(limit.clamp(5, 100)).map(|(_, t)| t).collect()
}

pub async fn search_covers(query: &str, proxy: &ProxyConfig) -> anyhow::Result<Vec<CoverResult>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let client = build_client(proxy, "ScoutDeck/2.0")?;
    let resp: serde_json::Value = client
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", q),
            ("entity", "album"),
            ("media", "music"),
            ("limit", "12"),
        ])
        .send()
        .await?
        .json()
        .await?;

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(items) = resp.get("results").and_then(|v| v.as_array()) {
        for item in items {
            let raw_url = item
                .get("artworkUrl100")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if raw_url.is_empty() {
                continue;
            }
            let hi_res = raw_url.replace("100x100bb", "600x600bb");
            if !seen.insert(hi_res.clone()) {
                continue;
            }
            out.push(CoverResult {
                url: hi_res,
                title: item
                    .get("collectionName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                artist: item
                    .get("artistName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, title: &str, artist: &str, source: Source, liked: bool, duration: u64) -> Track {
        Track {
            id: id.to_string(),
            source,
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            duration,
            cover_url: None,
            stream_url: None,
            liked,
            owner_id: None,
            access_key: None,
        }
    }

    #[test]
    fn local_playlist_roundtrip_and_concurrent_adds() {
        let mut vk = mk_track("same", "first", "artist", Source::Vk, false, 10);
        vk.stream_url = Some("expired".into());
        let yt = mk_track("same", "second", "artist", Source::Yt, false, 12);
        let list = create_local_playlist(" Folder / Mix ".into(), String::new(), None, None, vec![vk.clone()]).unwrap();
        let id = list.id.as_str();
        add_track_to_local_playlist(id, vk).unwrap();
        add_track_to_local_playlist(id, yt).unwrap();
        let pl = load_local_playlists().unwrap().remove(0);
        assert_eq!(pl.title, "Folder / Mix");
        assert_eq!(pl.tracks.len(), 2);
        assert_eq!(pl.tracks[0].stream_url, None);
        assert_eq!(pl.tracks[1].source, Source::Yt);
        remove_track_from_local_playlist(id, "same", Source::Vk).unwrap();
        std::thread::scope(|scope| {
            for i in 0..8 {
                scope.spawn(move || {
                    let t = mk_track(&i.to_string(), "new", "artist", Source::Vk, false, 3);
                    add_track_to_local_playlist(id, t).unwrap();
                });
            }
        });
        let pl = update_local_playlist_meta(id, Some("New".into()), None, None).unwrap().unwrap();
        assert_eq!(pl.tracks.len(), 9);
        assert_eq!(pl.tracks[0].source, Source::Yt);
        assert_eq!(load_local_playlists().unwrap()[0].title, "New");
        assert!(delete_local_playlist(id).unwrap());
        assert!(load_local_playlists().unwrap().is_empty());
        fs::remove_file(store_path()).unwrap();
        fs::remove_file(store_path().with_extension("lock")).unwrap();
        fs::remove_dir(store_path().parent().unwrap()).unwrap();
    }

    #[test]
    fn playlist_read_distinguishes_missing_and_corrupt_files() {
        let path = std::env::temp_dir().join(format!("scoutdeck-{}.json", rand::random::<u64>()));
        assert!(read_playlists(&path).unwrap().is_empty());
        fs::write(&path, b"[").unwrap();
        assert!(read_playlists(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"[");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn smart_playlist_prioritizes_mood_keywords_and_dedups() {
        let pool = vec![
            mk_track("1", "Night Phonk Drift", "Artist A", Source::Vk, false, 160),
            mk_track("1", "Night Phonk Drift", "Artist A", Source::Vk, false, 160),
            mk_track("2", "Soft Piano Rain", "Artist B", Source::Yt, false, 220),
            mk_track("3", "Gym Bass Power", "Artist C", Source::Yt, true, 180),
        ];
        let res = build_smart_playlist(pool, &[], &HashSet::new(), "chill", 10, "all", "balanced");
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].id, "2", "chill mood should rank Soft Piano Rain first");

        let vk_only = build_smart_playlist(
            vec![
                mk_track("1", "Soft Rain", "A", Source::Vk, false, 200),
                mk_track("2", "Soft Snow", "B", Source::Yt, false, 200),
            ],
            &[],
            &HashSet::new(),
            "chill",
            10,
            "vk",
            "balanced",
        );
        assert_eq!(vk_only.len(), 1);
        assert_eq!(vk_only[0].source, Source::Vk);
    }
}
