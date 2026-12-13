# ScoutDeck Mobile Redesign, Icon Refresh & Android YouTube Fix Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a bug-free mobile-native UI for Android (`Obsidian Velvet` + `Tactical Studio` source tags), replace the app/header icon with `Retro Vinyl Cyber` across Android & Desktop, and fix YouTube Music playback failures on Android via multi-client InnerTube, proxied fallback, clean Direct/VPN routing, and `ExoPlayer` auto-recovery.

**Architecture:** We split the backend YouTube reliability work (pure Rust DoH/routing cleanup, multi-client InnerTube resolution, and `ExoPlayer` error recovery hooks) from the frontend visual overhaul (an isolated `ui/mobile.css` layout shell plus mobile-aware state management in `ui/app.js` and `ui/index.html`, and regenerated PNG/ICO/SVG icon assets). Both repositories stay synchronized via explicit rsync/cp excluding `AndroidManifest.xml` in `ScoutDeck-Android`.

**Architecture Diagram:**

```mermaid
flowchart TD
    UI["Mobile UI Shell (mobile.css + app.js)"] -->|Tauri IPC| LIB["src-tauri/src/lib.rs"]
    LIB -->|get_config / proxies| CFG["config.rs + warp_manager.rs"]
    LIB -->|resolve_stream_url / fallback| YTM["ytmusic.rs (Multi-Client InnerTube)"]
    YTM -->|on InnerTube fail or Android| YTF["yt_fallback.rs (DoH + TLS Frag + Proxied Piped/Invidious)"]
    LIB -->|load / getState / poll| PLY["player.rs (PlayerEvent::Error + retry)"]
    PLY -->|PluginHandle| KT["AudioPlugin.kt + AudioService.kt (ExoPlayer)"]
    KT -->|onPlayerError| PLY
```

**Tech Stack:** Rust (Tauri 2, Reqwest `rustls-tls`, Tokio), Kotlin (`androidx.media3` ExoPlayer, `androidx.webkit`), Vanilla JS / HTML5 / CSS3 (`mobile.css`).

**Spec:** [`docs/superpowers/specs/2026-12-13-android-redesign-and-yt-fix-design.md`](file:///home/littlescout/Проекты/UniMusic-RS/docs/superpowers/specs/2026-12-13-android-redesign-and-yt-fix-design.md)

## Global Constraints

- **Isolated mobile layout:** `html.is-android` and `@media (max-width: 768px)` must completely override desktop theme layouts (`retro`, `cyber-deck`, `minimal-zen`, `tf2`) without breaking desktop rendering (`> 768px` non-Android).
- **Tap targets & safe area (`antislop` R-03):** All mobile interactive buttons >= `44px x 44px`, zero horizontal overflow, bottom scroll padding >= `calc(144px + env(safe-area-inset-bottom))`.
- **Visual craft (`antislop` R-01, R-10, R-25, R-29):** Base `#0B0D12`, Surface `#141822`, Text `#F4F6FB` / Dim `#949BB2` (>= 4.5:1 contrast), Accent `#F5B942`, Tactical `VK` / `YT` pills; `backdrop-filter` blur capped at <= 2 surfaces (mini-player and modal/bottom sheet); no em dashes (`—`) in UI copy (`R-02`).
- **Android W^X & tools:** Never invoke `yt-dlp` or `/usr/bin/node` under `#[cfg(target_os = "android")]`.
- **Repo sync safety:** Never copy `UniMusic-RS/src-tauri/android-overlay/app/src/main/AndroidManifest.xml` into `ScoutDeck-Android/src-tauri/android-overlay/`.

## Review Focus

1. **`Direct` ("Системный VPN") accidentally routing through `127.0.0.1`:** When `ProxyMode::Direct` is chosen on Android while VPN is active, neither `reqwest` nor `ExoPlayer` may receive a `127.0.0.1` proxy URL. Verified by Task 1 unit tests on `effective_proxy_url` and `mpv_proxy_arg`.
2. **Piped/Invidious fallback ignoring proxy & failing on blocked ISPs:** `yt_fallback::resolve_stream_fallback` and `search_fallback` must build clients via `crate::config::build_client(proxy, ua)`. Verified by Task 1 signature & client builder tests.
3. **Android `ANDROID_VR` 403/cipher stall with no `yt-dlp`:** `resolve_stream_url` must iterate `ANDROID_VR`, `IOS`, `ANDROID`, `TVHTML5_SIMPLY_EMBEDDED_PLAYER` cleanly without spawning `yt-dlp` on Android. Verified by Task 2 JSON extraction & client list unit tests.
4. **`ExoPlayer` silent stall on `PlaybackException`:** `AudioService.kt` must capture `onPlayerError` into `AudioBridge.lastError`, and `lib.rs` must retry once via `resolve_stream_url_fallback` before emitting `"player-error"`. Verified by Task 3 deserialization + retry-guard tests.
5. **Fullscreen player / bottom sheet stuck across tab switches or Back button:** Switching tabs via `switchView()` or pressing Android Back (`window.__scoutdeckHandleBack`) must dismiss expanded sheet, bottom action sheet, and modals cleanly. Verified by Task 5 Node DOM/state script check.

---

### Task 1: Proxied Fallback & Clean Direct/DoH Routing

**Files:**
- Modify: `src-tauri/src/yt_fallback.rs:240-310,360-595`
- Modify: `src-tauri/src/ytmusic.rs:460-465,1064-1068`
- Modify: `src-tauri/src/warp_manager.rs:360-401`
- Test: `src-tauri/src/yt_fallback.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces: `yt_fallback::resolve_stream_fallback(video_id: &str, proxy: &ProxyConfig) -> anyhow::Result<(String, String)>`
- Produces: `yt_fallback::search_fallback(query: &str, proxy: &ProxyConfig) -> anyhow::Result<Vec<Track>>`
- Produces: `yt_fallback::extract_ip_from_doh_json(val: &Value) -> Vec<std::net::IpAddr>`
- Consumes: `crate::config::build_client(proxy_cfg: &ProxyConfig, user_agent: &str) -> anyhow::Result<reqwest::Client>`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/yt_fallback.rs`**

Add `#[cfg(test)] mod tests` testing:
1. `doh_json_filters_invalid_ips`: parses Cloudflare/Google JSON `"Answer"` ignoring `0.0.0.0`, `127.0.0.1`, non-A (`type != 1`), and keeps valid IPv4 addresses.
2. `direct_mode_returns_no_proxy_urls`: verifies `effective_proxy_url(&ProxyConfig { mode: ProxyMode::Direct, url: String::new() }) == None` and `mpv_proxy_arg(...) == Some(String::new())` even when `set_tls_fallback_active(true)` has been called.

- [ ] **Step 2: Run unit test to verify failure before implementation**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml yt_fallback::tests`
Expected: FAIL (`extract_ip_from_doh_json` not defined).

- [ ] **Step 3: Implement proxied fallback & Quad9 DoH in `yt_fallback.rs` and update callers**

1. Extract `pub(crate) fn extract_ip_from_doh_json(json: &Value) -> Vec<std::net::IpAddr>` and add `https://9.9.9.9:5053/dns-query?name={host}&type=A` after `1.1.1.1` and `8.8.8.8` in `resolve_via_doh`.
2. Update `search_fallback(query: &str, proxy: &ProxyConfig)` and `resolve_stream_fallback(video_id: &str, proxy: &ProxyConfig)` to call `crate::config::build_client(proxy, ua)?` instead of bare `reqwest::Client::builder()`.
3. Update callers in `src-tauri/src/ytmusic.rs` lines ~461 and ~1065 to pass `proxy`.
4. Ensure in `warp_manager.rs` that when `yt_cfg.mode != ProxyMode::Warp`, `set_tls_fallback_active(false)` is guaranteed (already called in `stop()` and `update_proxy_config`).

- [ ] **Step 4: Run unit tests to verify pass**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml yt_fallback::tests`
Expected: PASS (2 passed, 0 failed).

---

### Task 2: Multi-Client InnerTube Stream Resolver & `AppConfig` Cover Default

**Files:**
- Modify: `src-tauri/src/models.rs:185-195`
- Modify: `src-tauri/src/ytmusic.rs:964-1070`
- Test: `src-tauri/src/ytmusic.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces: `ytmusic::resolve_stream_url(video_id: &str, proxy: &ProxyConfig) -> anyhow::Result<(String, String)>`
- Produces: `ytmusic::resolve_stream_url_fallback(video_id: &str, proxy: &ProxyConfig) -> anyhow::Result<(String, String)>` (skips primary `ANDROID_VR` client so broken 403 streams actually switch source)
- Produces: `AppConfig.deck_visual` supports `"cover"` (alongside `"vinyl"` and `"equalizer"`; `#[cfg(target_os = "android")]` defaults `"cover"`, otherwise `"vinyl"`)

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/ytmusic.rs`**

Add `#[cfg(test)] mod tests` testing:
1. `extract_best_audio_url_prefers_highest_bitrate`: given sample `streamingData.adaptiveFormats` JSON containing `video/mp4`, `audio/mp4` (128k), and `audio/webm` (160k), verifies `extract_best_audio_url(&val)` selects the `audio/webm` (160k) URL.
2. `innertube_clients_order_and_fallback_skip`: verifies `INNERTUBE_CLIENTS` starts with `ANDROID_VR`, includes `IOS`, `ANDROID`, and `TVHTML5_SIMPLY_EMBEDDED_PLAYER`, and that skipping index 0 yields the remaining 3 clients.

- [ ] **Step 2: Run unit test to verify failure**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml ytmusic::tests`
Expected: FAIL (`extract_best_audio_url` / `INNERTUBE_CLIENTS` not defined).

- [ ] **Step 3: Implement multi-client resolver & Android `deck_visual` default**

1. In `src-tauri/src/models.rs`: set `deck_visual: if cfg!(target_os = "android") { "cover".to_string() } else { "vinyl".to_string() }`.
2. In `src-tauri/src/ytmusic.rs`: define `struct InnerTubeProfile { name: &'static str, version: &'static str, ua: &'static str, os_name: &'static str, os_version: &'static str }` and `const INNERTUBE_CLIENTS: &[InnerTubeProfile]` with `ANDROID_VR`, `IOS`, `ANDROID`, `TVHTML5_SIMPLY_EMBEDDED_PLAYER`.
3. Extract `pub(crate) fn extract_best_audio_url(val: &Value) -> Option<String>`.
4. Add `async fn resolve_via_innertube(video_id: &str, proxy: &ProxyConfig, start_idx: usize) -> Option<(String, String)>` querying `https://music.youtube.com/youtubei/v1/player?prettyPrint=false` (and `https://www.youtube.com/youtubei/v1/player?prettyPrint=false` on failure).
5. Update `resolve_stream_url`: try `resolve_via_innertube(..., 0)` -> `#[cfg(not(target_os = "android"))]` `yt-dlp` -> `yt_fallback::resolve_stream_fallback(video_id, proxy)`.
6. Add `pub async fn resolve_stream_url_fallback(video_id: &str, proxy: &ProxyConfig) -> anyhow::Result<(String, String)>`: try `resolve_via_innertube(..., 1)` -> `yt_fallback::resolve_stream_fallback(video_id, proxy)`.

- [ ] **Step 4: Run unit tests to verify pass**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml ytmusic::tests`
Expected: PASS (2 passed, 0 failed).

---

### Task 3: `ExoPlayer` Error Reporting & Automatic Fallback Retry

**Files:**
- Modify: `src-tauri/android-overlay/app/src/main/java/ru/littlescout/unimusic/AudioService.kt:38-55,97-114,200-206`
- Modify: `src-tauri/android-overlay/app/src/main/java/ru/littlescout/unimusic/AudioPlugin.kt:194-207`
- Modify: `src-tauri/src/player.rs:69-77,326-434`
- Modify: `src-tauri/src/lib.rs:2850-2876`

**Interfaces:**
- Produces in `AudioService.kt` / `AudioPlugin.kt`: `getState` JSON adds optional `"error": String?` (`AudioBridge.consumeError()`), cleared on every `loadTrack`.
- Produces in `player.rs`: `PlayerEvent::Error(String)` emitted when `st.error` is non-empty.
- Consumes in `lib.rs`: `ytmusic::resolve_stream_url_fallback(&track.id, &proxy)` on first playback error per track, then emits `"player-error"` payload `{ "trackId": ..., "message": ... }` if retry fails.

- [ ] **Step 1: Write failing unit test in `src-tauri/src/player.rs`**

Add `#[cfg(test)] mod tests` verifying `AndroidPlayerState` deserialization when `"error": "403 Forbidden"` is present (and absent -> `None`), gating the struct behind `#[cfg(any(target_os = "android", test))]` cleanly so `cargo test` compiles on Linux too.

- [ ] **Step 2: Run unit test to verify failure**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml player::tests`
Expected: FAIL (`AndroidPlayerState` does not have field `error`).

- [ ] **Step 3: Implement Kotlin `onPlayerError`, `PlayerEvent::Error`, and `lib.rs` auto-retry**

1. In `AudioService.kt`: add `@Volatile var lastError: String? = null` + `consumeError()` to `AudioBridge`. Clear `AudioBridge.lastError = null` at start of `loadTrack`. In `exo.addListener`, override `onPlayerError(error: PlaybackException)` setting `AudioBridge.lastError = "${error.errorCodeName}: ${error.message ?: "Stream error"}"` and `AudioBridge.isBuffering = false`.
2. In `AudioPlugin.kt` `getState`: call `AudioBridge.consumeError()?.let { res.put("error", it) }`.
3. In `player.rs`: add `Error(String)` to `PlayerEvent`, add `error: Option<String>` to `AndroidPlayerState`, emit `PlayerEvent::Error(err)` in `start_android`.
4. In `lib.rs` `PlayerEvent` match arm (`#[cfg(target_os = "android")]` & desktop): maintain `retried_track_id: Option<String>`; on `PlayerEvent::Error(err)`, if `current_track.source == Source::Yt` and `retried_track_id.as_deref() != Some(&track.id)`, set `retried_track_id = Some(track.id.clone())`, remove `track.id` from `stream_cache`, spawn async fallback re-resolve using `ytmusic::resolve_stream_url_fallback(&track.id, &yt_proxy)` -> reload `MpvCmd::Load`; otherwise set `is_buffering = false`, `is_playing = false`, emit `snapshot` + `state.app_handle.emit("player-error", err)`. Reset `retried_track_id` when a new track plays successfully past 2s.

- [ ] **Step 4: Run `cargo test` and `cargo check` to verify pass**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml player::tests && cargo check --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml`
Expected: PASS and exit code 0.

---

### Task 4: Retro Vinyl Cyber Icon & Brand Header Refresh (Android + Desktop)

**Files:**
- Modify: `src-tauri/icons/icon.png` (512x512 master RGBA PNG generated from Variant B Retro Vinyl Cyber)
- Modify / Create: `src-tauri/icons/32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.ico`
- Modify: `ui/index.html:18-27` (update `.brand-svg` header logo to Retro Vinyl Cyber vector mark)
- Modify: `ScoutDeck-Android/.github/workflows/android.yml` (ensure `cargo tauri icon src-tauri/icons/icon.png` or `cargo tauri android init --ci` uses new `icon.png` for `mipmap-*`)

- [ ] **Step 1: Generate clean standalone Retro Vinyl Cyber icon master (Variant B)**

Use `image-generator` subagent to generate a single centered 1:1 high-res Retro Vinyl Cyber app icon (full-bleed square/rounded icon artwork matching approved Variant B from `scoutdeck_icon_concepts_ab_v2_1797163534369.jpg`), inspect visually via `read_file`.

- [ ] **Step 2: Export Tauri & Android icon assets cleanly**

Resize master image with Python Pillow into `src-tauri/icons/icon.png` (`512x512`), `32x32.png`, `128x128.png`, `128x128@2x.png`, and `icon.ico` (multi-size ICO `16, 32, 48, 64, 128, 256`), and verify dimensions with Python/`file`.

- [ ] **Step 3: Update header `.brand-svg` in `ui/index.html` and Android CI icon generation**

Replace the old yellow polygon `.brand-svg` SVG in `ui/index.html` lines 18-27 with a clean crisp 64x64 Retro Vinyl Cyber SVG (concentric neon-amber-to-pink rings + cyan chamfered play triangle). In `ScoutDeck-Android/.github/workflows/android.yml`, verify `cargo tauri icon src-tauri/icons/icon.png` runs before `cargo tauri android init --ci` so all `mipmap-*` launcher icons match Variant B.

---

### Task 5: Mobile-Native Redesign (`ui/mobile.css`, `ui/index.html`, `ui/app.js`)

**Files:**
- Create: `ui/mobile.css`
- Modify: `ui/index.html:5-12,31-60,113-262,280-382`
- Modify: `ui/app.js` (`isAndroidEnv` theme isolation, `switchView`, `toggleMobileDeck`, `window.__scoutdeckHandleBack`, `applySnapshot`, `renderHome`, `renderLibrary`, `renderSettings`, `listen('player-error')`, tactical `VK`/`YT` track rows)
- Test: `scripts/verify_mobile_ui.mjs` (temporary Node syntax + logic verification script in scratch or deleted before final commit — actually run directly with `node` from scratch dir so no test script pollutes repo!)

**Interfaces:**
- Consumes: Tauri events `player-error`, `player-snapshot`, `vk-auth-changed`, `yt-auth-changed`
- Produces: Isolated `#vinyl-deck` mobile mini-player & fullscreen sheet (`Cover` | `Vinyl` | `Lyrics` switcher), 4-tab mobile bottom nav (`Обзор`, `Поиск`, `Музыка` with `Треки/Плейлисты/Оффлайн` pills, `Настройки`), bottom-sheet deck options (`#deck-options-popover` moved outside scroll/overflow clipping at root `#app` level or fixed bottom sheet), tactile `VK`/`YT` pills + tabular timestamps on `.track-row`.

- [ ] **Step 1: Verify `antislop` R-02/R-03/R-25/R-27 requirements & write UI checks**

Write a Node check script in `/home/littlescout/.gemini/antigravity-cli/brain/679c75c0-47d6-4c80-90ac-d7ac13d6b8a6/scratch/check_ui.mjs` asserting:
1. `ui/mobile.css` is linked in `ui/index.html`.
2. Zero em dashes (`—`) in `ui/index.html` and new mobile UI copy in `ui/app.js`.
3. `ui/app.js` passes `node --check`.
4. `switchView` calls `toggleMobileDeck(false)` when mobile sheet is open.

- [ ] **Step 2: Create `ui/mobile.css` (isolated mobile-first sheet, Obsidian Velvet + Tactical tags)**

Design clean rules scoped to `html.is-android, @media (max-width: 768px)`:
- Force `Obsidian Velvet` tokens (`#0B0D12` base, `#141822` card, `#F5B942` default accent overridable by `--accent`, `#F4F6FB` / `#949BB2` text) regardless of desktop theme, hiding desktop `body::after` CRT scanlines / theme hacks that deform layout.
- Fix stacking context: `.top-dock` `z-index: 30`, `.nav-capsule` `z-index: 40`, `.vinyl-deck:not(.mobile-expanded)` `z-index: 45` (positioned cleanly above bottom nav with `backdrop-filter: blur(16px)`), `.vinyl-deck.mobile-expanded` `z-index: 60` covering `inset: 0` cleanly (AND `body.mobile-sheet-open .top-dock, body.mobile-sheet-open .nav-capsule { pointer-events: none; }` as belt-and-suspenders!), `.deck-options-popover` as a `position: fixed; left: 0; right: 0; bottom: 0; z-index: 80` bottom action sheet, `.eq-modal` / `#vk-modal` / `#yt-modal` `z-index: 90`, `.toast` `z-index: 100; bottom: calc(144px + env(safe-area-inset-bottom))`.
- Style `#deck-cover-stage` (`aspect-ratio: 1/1`, `width: min(74vw, 300px)`, `border-radius: 18px`), `.vinyl-platter` (`240px`) + visible cover placeholder fallback, tactical track row (`.track-source-pill.vk` / `.yt` + tabular `.track-dur`), 4-tab bottom nav (`Обзор`, `Поиск`, `Музыка`, `Настройки`), `min-height: 44px; min-width: 44px` tap targets, zero horizontal overflow (`overflow-x: hidden`), `padding-bottom: calc(148px + env(safe-area-inset-bottom))` on `.content-scroll`.

- [ ] **Step 3: Update `ui/index.html` & `ui/app.js`**

1. Link `<link rel="stylesheet" href="mobile.css" />` in `ui/index.html`.
2. Add `#deck-cover-stage` (`<img id="cover-art-img" ...>`) and `Обложка` button in `.deck-mode-switch`, add `#deck-mobile-header` (`▼` collapse, mode switch, tactical source pill, queue shortcut button), streamline `.deck-bottom-tools` on mobile to the clean 4-item row (`Лайк`, `Текст`, `EQ`, `Ещё` toggling `#deck-options-popover`), move `#btn-deck-save-vk` / `#btn-deck-save-yt` / `#btn-deck-cache` into `#deck-options-popover` on mobile (`mobile-only-opt`) so nothing wraps into a stray `+` row, and keep desktop layout unchanged.
3. In `ui/app.js`:
   - Sync `body.classList.toggle('mobile-sheet-open', expanded)` in `toggleMobileDeck` and call `toggleMobileDeck(false)` at start of `switchView`.
   - Implement `window.__scoutdeckHandleBack` closing modals -> options sheet -> expanded deck sheet cleanly.
   - Support `'cover'` mode cleanly alongside `'vinyl'`, `'equalizer'`, `'lyrics'` (updating `#cover-art-img` + placeholder cleanly).
   - Add tactical `.track-source-pill` (`VK` / `YT`) + tabular `mm:ss` on `.track-row` via `renderTrackList`.
   - In `renderLibrary` on `isAndroidEnv`, add top segmented sub-switcher (`Мои треки | Плейлисты | Оффлайн`) so Playlists & Offline are 1 tap away under the 4-tab bar.
   - In `renderSettings` on `isAndroidEnv`, show clean mobile settings (Accent color, Default deck view `Обложка / Винил`, Accounts `VK` / `YT`, YouTube Network `Авто-обход (DoH + TLS) / Системный VPN (Напрямую) / Свой прокси` + Reset Stream Cache, Offline Opus cache & quota, OTA Update check) while hiding desktop-only toggles (KDE hotkeys, tray, autostart, FPS boost, desktop multi-themes).
   - Add `"Показать очередь"` (`#opt-open-queue`) and `player-error` toast listener showing actionable message.

- [ ] **Step 4: Run UI verification checks**

Run: `node --check /home/littlescout/Проекты/UniMusic-RS/ui/app.js && node /home/littlescout/.gemini/antigravity-cli/brain/679c75c0-47d6-4c80-90ac-d7ac13d6b8a6/scratch/check_ui.mjs`
Expected: PASS (`JS_SYNTAX_OK`, all UI checks green).

---

### Task 6: Full Verification, Repo Sync, CI Build & Phone Install (`2526882d`)

**Files:**
- Sync to: `/home/littlescout/Проекты/ScoutDeck-Android/` (`ui/`, `src-tauri/src/`, `src-tauri/icons/`, `AudioPlugin.kt`, `AudioService.kt` — never `AndroidManifest.xml`)

- [ ] **Step 1: Run full Rust test suite & check on `UniMusic-RS`**

Run: `cargo test --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml && cargo check --manifest-path /home/littlescout/Проекты/UniMusic-RS/src-tauri/Cargo.toml`
Expected: All tests PASS, `Finished dev profile` with 0 errors.

- [ ] **Step 2: Sync to `ScoutDeck-Android`, verify git diff, commit & push both repos**

Run `rsync` for `ui/`, `src-tauri/src/`, `src-tauri/icons/` + copy `AudioPlugin.kt`, `AudioService.kt`; verify `git status` confirms `AndroidManifest.xml` was not touched; commit and push `UniMusic-RS` and `ScoutDeck-Android`.

- [ ] **Step 3: Trigger Android CI build, download APK, install on `2526882d` & inspect live run**

Trigger `gh workflow run android.yml -R littlescout22/ScoutDeck-Android --ref main`, watch to completion, download artifact, `adb -s 2526882d uninstall ru.littlescout.unimusic && adb -s 2526882d install ...apk`, launch app via `monkey`, capture screenshot via `adb exec-out screencap -p` to verify mobile UI visually (`read_file`) and inspect `logcat` for zero errors!
