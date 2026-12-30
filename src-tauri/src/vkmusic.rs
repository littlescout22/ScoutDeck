use crate::config::build_client;
use crate::models::{Playlist, ProxyConfig, Source, Track};
use serde_json::Value;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::{Mutex, RwLock};
use crate::models::AppConfig;
static AUTH_CONFIG: OnceLock<Arc<RwLock<AppConfig>>> = OnceLock::new();
static REFRESH: Mutex<()> = Mutex::const_new(());
static TOKEN_ALIASES: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();
pub fn set_auth_config(config: Arc<RwLock<AppConfig>>) { let _ = AUTH_CONFIG.set(config); }
pub fn user_agent(token: &str) -> &'static str { if token.starts_with("vk1.a.") { VK_WEB_UA } else { VK_UA } }
pub async fn current_token(token: &str) -> String {
    TOKEN_ALIASES.get_or_init(|| RwLock::new(HashMap::new())).read().await.get(token).cloned().unwrap_or_else(|| token.to_string())
}
fn auth_error(status: u16, value: &Value) -> bool {
    status == 401 || value.pointer("/error/error_code").and_then(Value::as_i64) == Some(5)
}
async fn refresh_token(failed: &str, proxy: &ProxyConfig) -> anyhow::Result<String> {
    let _guard = REFRESH.lock().await;
    let current = current_token(failed).await;
    if current != failed { return Ok(current); }
    let config = AUTH_CONFIG.get().ok_or_else(|| anyhow::anyhow!("VK: сессия недоступна"))?;
    let cfg = config.read().await.clone();
    anyhow::ensure!(cfg.vk_token.as_deref() == Some(failed), "Сессия VK изменилась");
    let cookie = cfg.vk_cookie.clone().or_else(read_webkit_vk_cookies).ok_or_else(|| anyhow::anyhow!("Токен VK истёк. Войдите через окно VK для автоматического обновления"))?;
    let (fresh, uid) = fetch_web_token(&cookie, proxy).await?;
    anyhow::ensure!(cfg.vk_user_id.is_none() || uid.is_none() || cfg.vk_user_id == uid, "Обновление VK вернуло другой аккаунт. Войдите заново");
    let mut cfg = config.write().await;
    anyhow::ensure!(cfg.vk_token.as_deref() == Some(failed), "Сессия VK изменилась во время обновления");
    cfg.vk_token = Some(fresh.clone()); cfg.vk_cookie = Some(cookie);
    if uid.is_some() { cfg.vk_user_id = uid; }
    crate::config::save_config(&cfg)?;
    let mut aliases = TOKEN_ALIASES.get_or_init(|| RwLock::new(HashMap::new())).write().await;
    for value in aliases.values_mut() { if value == failed { *value = fresh.clone(); } }
    aliases.insert(failed.to_string(), fresh.clone());
    Ok(fresh)
}

pub const VK_UA: &str =
    "KateMobileAndroid/56 lite-460 (Android 4.4.2; SDK 19; x86; unknown Android SDK built for x86; en)";

#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VkAuthResult {
    Ok {
        token: String,
        user_id: i64,
    },
    Need2fa {
        message: String,
    },
    NeedCaptcha {
        captcha_sid: String,
        captcha_img: String,
    },
    Error {
        message: String,
    },
}

pub async fn auth_password(
    login: &str,
    password: &str,
    code_2fa: Option<&str>,
    captcha_sid: Option<&str>,
    captcha_key: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<VkAuthResult> {
    let client = build_client(proxy, VK_UA)?;
    let mut params = vec![
        ("grant_type", "password".to_string()),
        ("client_id", "2685278".to_string()),
        ("client_secret", "lxhD8OD7dMsqtXIm5IUY".to_string()),
        ("username", login.to_string()),
        ("password", password.to_string()),
        ("scope", "audio,offline".to_string()),
        ("2fa_supported", "1".to_string()),
        ("v", "5.131".to_string()),
    ];
    if let Some(c) = code_2fa.filter(|s| !s.trim().is_empty()) {
        params.push(("code", c.trim().to_string()));
    }
    if let (Some(sid), Some(key)) = (captcha_sid, captcha_key) {
        params.push(("captcha_sid", sid.to_string()));
        params.push(("captcha_key", key.to_string()));
    }

    let resp: Value = client
        .post("https://oauth.vk.com/token")
        .form(&params)
        .send()
        .await?
        .json()
        .await?;

    if let Some(token) = resp.get("access_token").and_then(|v| v.as_str()) {
        let user_id = resp.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
        return Ok(VkAuthResult::Ok {
            token: token.to_string(),
            user_id,
        });
    }

    let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("");
    if err == "need_validation" {
        let msg = resp
            .get("error_description")
            .and_then(|v| v.as_str())
            .unwrap_or("Введите код подтверждения (2FA)")
            .to_string();
        return Ok(VkAuthResult::Need2fa { message: msg });
    }
    if err == "need_captcha" {
        let sid = resp
            .get("captcha_sid")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let img = resp
            .get("captcha_img")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        return Ok(VkAuthResult::NeedCaptcha {
            captcha_sid: sid,
            captcha_img: img,
        });
    }

    let desc = resp
        .get("error_description")
        .and_then(|v| v.as_str())
        .unwrap_or("Ошибка авторизации VK")
        .to_string();
    Ok(VkAuthResult::Error { message: desc })
}

pub const VK_WEB_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub fn read_webkit_vk_cookies() -> Option<String> {
    let data_dir = dirs::data_dir()?;
    let cookie_file = data_dir.join("ru.littlescout.unimusic").join("cookies");
    let text = std::fs::read_to_string(cookie_file).ok()?;
    let mut map = std::collections::BTreeMap::<String, String>::new();
    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(stripped) = line.strip_prefix("#HttpOnly_") {
            line = stripped;
        } else if line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 7
            && (parts[0].contains("vk.ru") || parts[0].contains("vk.com"))
            && !parts[6].is_empty()
        {
            map.insert(parts[5].to_string(), parts[6].to_string());
        }
    }
    if map.contains_key("remixsid") || map.contains_key("remixnsid") {
        let joined = map
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        Some(joined)
    } else {
        None
    }
}

pub async fn fetch_web_token(
    cookie: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<(String, Option<i64>)> {
    let client = build_client(proxy, VK_WEB_UA)?;
    for (host, origin) in [
        ("login.vk.ru", "https://vk.ru"),
        ("login.vk.com", "https://vk.com"),
    ] {
        let Ok(res) = client
            .post(format!("https://{host}/?act=web_token"))
            .header("Cookie", cookie)
            .header("Origin", origin)
            .header("Referer", format!("{origin}/"))
            .form(&[("version", "1"), ("app_id", "6287487")])
            .send()
            .await
        else {
            continue;
        };
        let Ok(resp) = res.json::<Value>().await else {
            continue;
        };
        if resp.get("type").and_then(|v| v.as_str()) == Some("okay") {
            if let Some(data) = resp.get("data") {
                if let Some(token) = data.get("access_token").and_then(|v| v.as_str()) {
                    let user_id = data.get("user_id").and_then(|v| v.as_i64());
                    return Ok((token.to_string(), user_id));
                }
            }
        }
    }
    anyhow::bail!("VK web_token: сессия не найдена")
}

fn parse_vk_track(item: &Value, liked: bool) -> Option<Track> {
    let id = item.get("id")?.as_i64()?;
    let owner_id = item.get("owner_id")?.as_i64()?;
    let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Без названия").to_string();
    let artist = item.get("artist").and_then(|v| v.as_str()).unwrap_or("Неизвестен").to_string();
    let duration = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
    let url = item
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let access_key = item
        .get("access_key")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let album = item
        .get("album")
        .and_then(|a| a.get("title"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string());

    let cover_url = item
        .get("album")
        .and_then(|a| a.get("thumb"))
        .and_then(|t| {
            t.get("photo_600")
                .or_else(|| t.get("photo_300"))
                .or_else(|| t.get("photo_270"))
                .or_else(|| t.get("photo_135"))
        })
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());

    Some(Track {
        id: format!("{owner_id}_{id}"),
        source: Source::Vk,
        title,
        artist,
        album,
        duration,
        cover_url,
        stream_url: url,
        liked,
        owner_id: Some(owner_id),
        access_key,
    })
}

async fn vk_call(method: &str, params: &[(&str, String)], token: &str, proxy: &ProxyConfig) -> anyhow::Result<Value> {
    let mut token = current_token(token).await;
    for attempt in 0..2 {
        let client = build_client(proxy, user_agent(&token))?;
        let mut form = params.to_vec();
        form.push(("access_token", token.clone())); form.push(("v", "5.131".to_string()));
        let response = client.post(format!("https://api.vk.ru/method/{method}"))
            .header("Origin", "https://vk.ru").header("Referer", "https://vk.ru/").form(&form).send().await?;
        let status = response.status().as_u16();
        let value: Value = response.json().await.unwrap_or(Value::Null);
        if auth_error(status, &value) && attempt == 0 { token = refresh_token(&token, proxy).await?; continue; }
        anyhow::ensure!((200..300).contains(&status), "VK HTTP {status}");
        if let Some(error) = value.get("error") {
            anyhow::bail!("VK API {}: {}", error["error_code"], error["error_msg"].as_str().unwrap_or("ошибка запроса"));
        }
        return value.get("response").cloned().ok_or_else(|| anyhow::anyhow!("VK: отсутствует результат запроса"));
    }
    anyhow::bail!("Не удалось обновить токен VK")
}

pub async fn get_my_audio(
    token: &str,
    count: u32,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let mut all_tracks = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let target = if count == 0 { 20_000 } else { count as usize };
    let mut offset = 0usize;

    while all_tracks.len() < target {
        let batch = (target - all_tracks.len()).min(500);
        let resp = vk_call(
            "audio.get",
            &[("count", batch.to_string()), ("offset", offset.to_string())],
            token,
            proxy,
        )
        .await?;

        let total_count = resp
            .get("count")
            .and_then(|v| v.as_u64())
            .map(|c| c as usize);

        let items = resp
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if items.is_empty() {
            break;
        }

        let fetched_len = items.len();
        let mut added_now = 0usize;
        for item in &items {
            if let Some(t) = parse_vk_track(item, true) {
                if seen.insert(t.id.clone()) {
                    all_tracks.push(t);
                    added_now += 1;
                }
            }
        }
        offset += fetched_len;

        if added_now == 0 {
            break;
        }
        if let Some(total) = total_count {
            if offset >= total {
                break;
            }
        }
    }

    Ok(all_tracks)
}

pub async fn get_recommendations(
    token: &str,
    count: u32,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let resp = vk_call(
        "audio.getRecommendations",
        &[("count", count.to_string()), ("shuffle", "1".into())],
        token,
        proxy,
    )
    .await?;

    let items = resp
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    Ok(items
        .iter()
        .filter_map(|item| parse_vk_track(item, false))
        .collect())
}

pub async fn search(
    token: &str,
    query: &str,
    count: u32,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let resp = vk_call(
        "audio.search",
        &[
            ("q", query.to_string()),
            ("count", count.to_string()),
            ("auto_complete", "1".into()),
            ("sort", "2".into()),
        ],
        token,
        proxy,
    )
    .await?;

    let items = resp
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    Ok(items
        .iter()
        .filter_map(|item| parse_vk_track(item, false))
        .collect())
}

fn parse_vk_playlist(item: &Value, default_owner_id: i64) -> Option<Playlist> {
    let id = item.get("id").and_then(|v| v.as_i64())?;
    let o_id = item
        .get("owner_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(default_owner_id);
    let title = item
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Плейлист")
        .to_string();
    let count = item.get("count").and_then(|v| v.as_u64()).map(|c| c as u32);
    let access_key = item
        .get("access_key")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let cover_url = item
        .get("photo")
        .or_else(|| item.get("thumbs").and_then(|t| t.as_array()).and_then(|a| a.first()))
        .and_then(|p| {
            p.get("photo_600")
                .or_else(|| p.get("photo_300"))
                .or_else(|| p.get("photo_270"))
        })
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());

    Some(Playlist {
        id: id.to_string(),
        source: Source::Vk,
        title,
        subtitle: format!("VK • {} треков", count.unwrap_or(0)),
        cover_url,
        track_count: count,
        owner_id: Some(o_id),
        access_key,
    })
}

async fn playlist_pages(
    method: &str,
    mut params: Vec<(&str, String)>,
    token: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Value>> {
    let mut rows = Vec::new();
    params.push(("count", "100".into()));
    loop {
        params.push(("offset", rows.len().to_string()));
        let resp = vk_call(method, &params, token, proxy).await?;
        params.pop();
        let items = resp.get("items").and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("VK не вернул список для {method}"))?;
        if items.is_empty() { break; }
        if rows.len() >= items.len() && rows.ends_with(items) {
            anyhow::bail!("VK повторил страницу списка");
        }
        rows.extend_from_slice(items);
        let done = resp.get("count").and_then(Value::as_u64)
            .map_or(items.len() < 100, |n| rows.len() as u64 >= n);
        if done { break; }
        anyhow::ensure!(rows.len() < 100_000, "Слишком большой список VK");
    }
    Ok(rows)
}

pub async fn get_playlists(
    token: &str,
    owner_id: i64,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Playlist>> {
    let items = playlist_pages("audio.getPlaylists", vec![("owner_id", owner_id.to_string())], token, proxy).await?;
    Ok(items
        .iter()
        .filter_map(|item| parse_vk_playlist(item, owner_id))
        .collect())
}

pub async fn get_selections_playlists(
    token: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Playlist>> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Ok(resp) = vk_call(
        "audio.getCatalog",
        &[("extended", "1".into()), ("count", "20".into())],
        token,
        proxy,
    )
    .await
    {
        if let Some(items) = resp.get("items").and_then(|v| v.as_array()) {
            for block in items {
                if let Some(pls) = block.get("playlists").and_then(|v| v.as_array()) {
                    for p in pls {
                        if let Some(parsed) = parse_vk_playlist(p, 0) {
                            let key = format!("{}_{}", parsed.owner_id.unwrap_or(0), parsed.id);
                            if seen.insert(key) {
                                out.push(parsed);
                            }
                        }
                    }
                }
            }
        }
    }

    if out.len() < 4 {
        for q in ["Новинки", "Чарт", "Популярное", "Рок"] {
            if let Ok(resp) = vk_call(
                "audio.searchPlaylists",
                &[("q", q.to_string()), ("count", "6".into())],
                token,
                proxy,
            )
            .await
            {
                if let Some(items) = resp.get("items").and_then(|v| v.as_array()) {
                    for p in items {
                        if let Some(parsed) = parse_vk_playlist(p, 0) {
                            let key = format!("{}_{}", parsed.owner_id.unwrap_or(0), parsed.id);
                            if seen.insert(key) {
                                out.push(parsed);
                            }
                        }
                    }
                }
            }
            if out.len() >= 16 {
                break;
            }
        }
    }

    Ok(out)
}

pub async fn get_account_id(token: &str, proxy: &ProxyConfig) -> anyhow::Result<i64> {
    let response = vk_call("users.get", &[], token, proxy).await?;
    response.as_array().and_then(|users| users.first()).and_then(|user| user["id"].as_i64())
        .filter(|id| *id > 0).ok_or_else(|| anyhow::anyhow!("VK не вернул идентификатор аккаунта"))
}

pub async fn add_track_to_vk(
    token: &str,
    owner_id: i64,
    audio_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<()> {
    let response = vk_call(
        "audio.add",
        &[
            ("owner_id", owner_id.to_string()),
            ("audio_id", audio_id.to_string()),
        ],
        token,
        proxy,
    )
    .await?;
    anyhow::ensure!(response.as_i64().is_some_and(|id| id > 0), "VK не подтвердил добавление трека");
    Ok(())
}

pub async fn get_playlist_tracks(
    token: &str,
    owner_id: i64,
    playlist_id: &str,
    access_key: Option<&str>,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let mut params = vec![
        ("owner_id", owner_id.to_string()),
        ("album_id", playlist_id.to_string()),
    ];
    if let Some(ak) = access_key {
        params.push(("access_key", ak.to_string()));
    }
    let items = playlist_pages("audio.get", params, token, proxy).await?;
    Ok(items
        .iter()
        .filter_map(|item| parse_vk_track(item, false))
        .collect())
}

pub async fn toggle_like(
    token: &str,
    track_id: &str,
    currently_liked: bool,
    proxy: &ProxyConfig,
) -> anyhow::Result<bool> {
    let parts: Vec<&str> = track_id.split('_').collect();
    if parts.len() != 2 {
        anyhow::bail!("Invalid VK track id");
    }
    let owner_id = parts[0].to_string();
    let audio_id = parts[1].to_string();

    if currently_liked {
        vk_call(
            "audio.delete",
            &[("owner_id", owner_id), ("audio_id", audio_id)],
            token,
            proxy,
        )
        .await?;
        Ok(false)
    } else {
        vk_call(
            "audio.add",
            &[("owner_id", owner_id), ("audio_id", audio_id)],
            token,
            proxy,
        )
        .await?;
        Ok(true)
    }
}

pub async fn resolve_track_url(
    token: &str,
    track: &Track,
    proxy: &ProxyConfig,
) -> anyhow::Result<String> {
    let audio = match track.access_key.as_deref().filter(|key| !key.is_empty()) {
        Some(key) => format!("{}_{key}", track.id),
        None => track.id.clone(),
    };
    let resp = vk_call("audio.getById", &[("audios", audio)], token, proxy).await?;
    let arr = resp.as_array().cloned().unwrap_or_default();
    if let Some(first) = arr.first() {
        if let Some(url) = first.get("url").and_then(|u| u.as_str()).filter(|s| !s.is_empty()) {
            return Ok(url.to_string());
        }
    }
    anyhow::bail!("Не удалось получить аудиопоток VK")
}

pub async fn get_lyrics(
    token: &str,
    track_id: &str,
    proxy: &ProxyConfig,
) -> anyhow::Result<String> {
    let resp = vk_call(
        "audio.getById",
        &[("audios", track_id.to_string())],
        token,
        proxy,
    )
    .await?;
    let arr = resp.as_array().cloned().unwrap_or_default();
    let lyrics_id = arr
        .first()
        .and_then(|item| item.get("lyrics_id"))
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow::anyhow!("Для этого трека нет текста в VK"))?;

    let lyr_resp = vk_call(
        "audio.getLyrics",
        &[("lyrics_id", lyrics_id.to_string())],
        token,
        proxy,
    )
    .await?;
    let text = lyr_resp
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow::anyhow!("Текст песни пуст"))?;
    Ok(text)
}

pub async fn get_my_audio_web(
    cookie: &str,
    owner_id: i64,
    proxy: &ProxyConfig,
) -> anyhow::Result<Vec<Track>> {
    let client = build_client(proxy, VK_UA)?;
    let mut tracks = Vec::new();
    let mut offset: i64 = 0;

    for _page in 0..200 {
        let offset_str = offset.to_string();
        let owner_str = owner_id.to_string();
        let form = [
            ("al", "1"),
            ("owner_id", owner_str.as_str()),
            ("playlist_id", "-1"),
            ("type", "playlist"),
            ("offset", offset_str.as_str()),
            ("claim", "0"),
            ("is_layer", "0"),
        ];
        let text = client
            .post("https://vk.com/al_audio.php?act=load_section")
            .header("Cookie", cookie)
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Origin", "https://vk.com")
            .header("Referer", "https://vk.com/audios")
            .form(&form)
            .send()
            .await?
            .text()
            .await?;

        let cleaned = text.strip_prefix("<!--").unwrap_or(&text);
        let val: Value = serde_json::from_str(cleaned)?;

        let section = val
            .get("payload")
            .and_then(|p| p.get(1))
            .and_then(|p| p.get(0));

        let Some(list) = section.and_then(|p| p.get("list")).and_then(|l| l.as_array()) else {
            break;
        };
        if list.is_empty() {
            break;
        }

        for item in list {
            let Some(arr) = item.as_array() else { continue };
            let id = arr.first().and_then(|v| v.as_i64()).unwrap_or(0);
            let oid = arr.get(1).and_then(|v| v.as_i64()).unwrap_or(owner_id);
            let title = arr.get(3).and_then(|v| v.as_str()).unwrap_or("Без названия").to_string();
            let artist = arr.get(4).and_then(|v| v.as_str()).unwrap_or("Неизвестен").to_string();
            let duration = arr.get(5).and_then(|v| v.as_u64()).unwrap_or(0);
            let cover_url = arr
                .get(14)
                .and_then(|v| v.as_str())
                .and_then(|s| s.split(',').next())
                .filter(|s| s.starts_with("http"))
                .map(|s| s.to_string());
            if id != 0 {
                tracks.push(Track {
                    id: format!("{oid}_{id}"),
                    source: Source::Vk,
                    title,
                    artist,
                    album: None,
                    duration,
                    cover_url,
                    stream_url: None,
                    liked: true,
                    owner_id: Some(oid),
                    access_key: None,
                });
            }
        }

        let has_more = section
            .and_then(|p| p.get("hasMore"))
            .map(|v| {
                v.as_bool()
                    .unwrap_or_else(|| v.as_i64().unwrap_or(0) != 0)
            })
            .unwrap_or(false);
        let next_offset = section
            .and_then(|p| p.get("nextOffset"))
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            });

        if !has_more {
            break;
        }
        let next = next_offset.unwrap_or(offset + list.len() as i64);
        if next <= offset {
            break;
        }
        offset = next;
    }

    Ok(tracks)
}

#[cfg(test)]
mod auth_tests {
    #[test] fn only_auth_failure_refreshes_session() {
        assert!(super::auth_error(401, &serde_json::Value::Null));
        assert!(super::auth_error(200, &serde_json::json!({"error":{"error_code":5}})));
        assert!(!super::auth_error(200, &serde_json::json!({"error":{"error_code":15}})));
        assert!(!super::auth_error(429, &serde_json::Value::Null));
        assert!(super::user_agent("vk1.a.example").starts_with("Mozilla/"));
    }
}
