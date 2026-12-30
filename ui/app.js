const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const isAndroidEnv = /Android/i.test(navigator.userAgent);
const isLinuxDesktop = !isAndroidEnv && /Linux/i.test(navigator.userAgent);
if (isAndroidEnv) {
  document.documentElement.classList.add('is-android');
}

const contentEl = document.getElementById('content-scroll');
const searchInput = document.getElementById('global-search');
const searchPills = document.getElementById('search-source-pills');

const ambientCover = document.getElementById('ambient-cover');
const vinylDisc = document.getElementById('vinyl-disc');
const tonearm = document.getElementById('tonearm');
const coverArtImg = document.getElementById('cover-art-img');
const coverArtPlaceholder = document.getElementById('cover-art-placeholder');
const mobileSheetBackdrop = document.getElementById('mobile-sheet-backdrop');
const trackActionSheet = document.getElementById('track-action-sheet');
const vinylCover = document.getElementById('vinyl-cover');
const vinylPlaceholder = document.getElementById('vinyl-placeholder');
const deckSource = document.getElementById('deck-source');
const deckTitle = document.getElementById('deck-title');
const deckArtist = document.getElementById('deck-artist');

const btnLike = document.getElementById('btn-like');
const btnPlay = document.getElementById('btn-play');
const iconPlay = document.getElementById('icon-play');
const iconPause = document.getElementById('icon-pause');
const btnPrev = document.getElementById('btn-prev');
const btnNext = document.getElementById('btn-next');
const btnShuffle = document.getElementById('btn-shuffle');
const btnRepeat = document.getElementById('btn-repeat');

const seekSlider = document.getElementById('seek-slider');
const volumeSlider = document.getElementById('volume-slider');
const timeCurrent = document.getElementById('time-current');
const timeTotal = document.getElementById('time-total');

const vkStatusDot = document.getElementById('vk-status-dot');
const ytStatusDot = document.getElementById('yt-status-dot');
const btnVkChip = document.getElementById('btn-vk-chip');
const btnYtChip = document.getElementById('btn-yt-chip');

const eqModal = document.getElementById('eq-modal');
const btnEqToggle = document.getElementById('btn-eq-toggle');
const btnCloseEq = document.getElementById('btn-close-eq');
const eqPresetsEl = document.getElementById('eq-presets');
const eqSlidersEl = document.getElementById('eq-sliders');
const btnLyrics = document.getElementById('btn-lyrics');
const btnDeckCache = document.getElementById('btn-deck-cache');
const btnMute = document.getElementById('btn-mute');
const vinylDeck = document.getElementById('vinyl-deck');
const deckVisualizer = document.getElementById('deck-visualizer');
const visCover = document.getElementById('vis-cover');
const visPlaceholder = document.getElementById('vis-placeholder');
const visBarsEl = document.getElementById('vis-bars');
const lyricsBody = document.getElementById('lyrics-body');

if (visBarsEl) {
  const barCount = 24;
  let barsHtml = '';
  for (let i = 0; i < barCount; i++) {
    const centerDist = Math.abs(i - (barCount - 1) / 2) / ((barCount - 1) / 2);
    const peak = (0.98 - centerDist * 0.45 - (i % 3) * 0.08).toFixed(2);
    const dur = (0.48 + ((i * 7) % 5) * 0.11).toFixed(2);
    const del = (-((i * 0.13) % 0.9)).toFixed(2);
    barsHtml += `<span class="vis-bar" style="--peak:${peak};--dur:${dur}s;--del:${del}s"></span>`;
  }
  visBarsEl.innerHTML = barsHtml;
}

const ICON_CACHE_DL = '<svg viewBox="0 0 24 24" width="15" height="15"><path fill="currentColor" d="M5 20h14v-2H5v2zM19 9h-4V3H9v6H5l7 7 7-7z"/></svg>';
const ICON_CACHE_OK = '<svg viewBox="0 0 24 24" width="15" height="15"><path fill="currentColor" d="M9 16.17L4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z"/></svg>';
const cachedTrackIds = new Set();

const EQ_FREQS = ['32', '64', '125', '250', '500', '1k', '2k', '4k', '8k', '16k'];
const EQ_PRESETS = [
  { id: 'flat', name: 'Flat', bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  { id: 'spotify-bass', name: 'Spotify · Bass Boost', bands: [6, 5, 4, 2, 0, 0, 0, 1, 2, 2] },
  { id: 'spotify-loud', name: 'Spotify · Loudness', bands: [4, 3, 1, 0, -1, 0, 1, 3, 4, 4] },
  { id: 'apple-vocal', name: 'Apple Music · Vocal', bands: [-2, -1, 0, 2, 4, 5, 4, 3, 1, 0] },
  { id: 'apple-acoustic', name: 'Apple · Acoustic', bands: [2, 2, 1, 0, 1, 2, 3, 3, 2, 1] },
  { id: 'apple-night', name: 'Apple · Late Night', bands: [3, 2, 1, 0, -1, -1, 0, 1, 2, 2] },
  { id: 'yandex-rock', name: 'Яндекс · Rock', bands: [4, 3, 1, -1, -2, 0, 2, 4, 5, 5] },
  { id: 'yandex-rap', name: 'Яндекс · Хип-хоп', bands: [5, 5, 3, 1, -1, 0, 1, 2, 3, 3] },
  { id: 'yt-club', name: 'YouTube · Club', bands: [5, 4, 2, 0, -1, 1, 3, 4, 4, 3] },
  { id: 'sc-lofi', name: 'SoundCloud · Lo-Fi', bands: [3, 4, 2, 1, 0, -1, -2, -3, -4, -5] },
  { id: 'vk-dance', name: 'VK · Dance', bands: [4, 4, 2, 0, 0, 1, 3, 4, 4, 2] },
  { id: 'tidal-hifi', name: 'Tidal · Hi-Fi', bands: [1, 1, 0, 0, 0, 1, 2, 2, 3, 3] },
  { id: 'deep-bass', name: 'Deep Bass', bands: [8, 7, 5, 2, 0, -1, -1, 0, 1, 1] },
  { id: 'pop', name: 'Pop', bands: [-1, 1, 3, 4, 3, 0, -1, 1, 2, 3] },
  { id: 'jazz', name: 'Jazz', bands: [3, 2, 1, 2, -1, -1, 0, 2, 3, 4] },
  { id: 'classic', name: 'Classic', bands: [0, 0, 0, 0, 0, 0, -2, -2, -2, -3] },
  { id: 'metal', name: 'Metal', bands: [4, 3, 0, -2, -3, -1, 2, 4, 5, 4] },
  { id: 'speech', name: 'Podcast / Речь', bands: [-4, -3, -1, 2, 4, 5, 4, 2, 0, -2] }
];

let currentView = 'home';
let activeRenderSeq = 0;
let searchFilter = 'all';
let searchArtistMode = false;
let homeCache = null;
let lastSearchResults = [];
let playerSnapshot = null;
let appConfig = null;
let isSeeking = false;

function showToast(msg) {
  msg = String(msg);
  let action = null;
  if (msg.includes('YT_UNAVAILABLE:')) {
    msg = msg.slice(msg.indexOf('YT_UNAVAILABLE:') + 'YT_UNAVAILABLE:'.length).trim();
    const track = playerSnapshot?.current_track;
    if (track) {
      const query = [track.artist, track.title].filter(Boolean).join(' ');
      action = { label: 'Найти другую версию', run: () => {
        searchInput.value = query;
        syncSearchClearBtn();
        switchView('search');
      }};
    }
  } else if (msg.includes('YT_LOGIN_REQUIRED:')) {
    msg = msg.slice(msg.indexOf('YT_LOGIN_REQUIRED:') + 'YT_LOGIN_REQUIRED:'.length).trim();
    action = { label: 'Настройки YouTube', run: () => switchView('settings') };
  }
  const t = document.getElementById('toast');
  t.textContent = msg;
  if (action) {
    const button = document.createElement('button');
    button.className = 'secondary-btn';
    button.style.marginLeft = '12px';
    button.textContent = action.label;
    button.onclick = () => { t.classList.add('hidden'); action.run(); };
    t.appendChild(button);
  }
  t.classList.remove('hidden');
  clearTimeout(showToast._timer);
  showToast._timer = setTimeout(() => t.classList.add('hidden'), action ? 15000 : 2600);
}

function fmtTime(sec) {
  const s = Math.max(0, Math.floor(sec || 0));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${m}:${r.toString().padStart(2, '0')}`;
}

function esc(str) {
  return String(str || '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

let lastRenderedTrackId = null;

function hexToRgba(hex, alpha) {
  const clean = String(hex || '').replace('#', '');
  const full = clean.length === 3 ? clean.split('').map((c) => c + c).join('') : clean;
  if (!/^[0-9a-fA-F]{6}$/.test(full)) return `rgba(245, 185, 66, ${alpha})`;
  const r = parseInt(full.slice(0, 2), 16);
  const g = parseInt(full.slice(2, 4), 16);
  const b = parseInt(full.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function applyTheme(theme, accent, gameMode, bgEffect) {
  const normalizedTheme = theme === 'liquid-glass' ? 'retro' : (theme || 'obsidian');
  const allowedAndroidThemes = new Set(['obsidian', 'cyber-deck', 'retro', 'minimal-zen', 'tf2', 'minecraft']);
  const safeTheme = isAndroidEnv
    ? (allowedAndroidThemes.has(normalizedTheme) ? normalizedTheme : 'obsidian')
    : normalizedTheme;
  document.documentElement.setAttribute('data-theme', safeTheme);
  document.documentElement.setAttribute('data-game-mode', gameMode ? 'true' : 'false');
  const safeBg = isAndroidEnv ? 'clean' : (bgEffect || appConfig?.bg_effect || 'orbs');
  document.documentElement.setAttribute('data-bg', safeBg);
  const isLockedSecretTheme = safeTheme === 'tf2' || safeTheme === 'minecraft';
  if (isLockedSecretTheme) {
    document.documentElement.style.removeProperty('--accent');
    document.documentElement.style.removeProperty('--accent-contrast');
    document.documentElement.style.removeProperty('--accent-soft');
    document.documentElement.style.removeProperty('--accent-glow');
  } else if (isAndroidEnv) {
    const mobileAccent = accent || '#4e8cff';
    const cleanHex = String(mobileAccent).replace('#', '');
    const fullHex = cleanHex.length === 3 ? cleanHex.split('').map((c) => c + c).join('') : cleanHex;
    const r = parseInt(fullHex.slice(0, 2), 16) || 78;
    const g = parseInt(fullHex.slice(2, 4), 16) || 140;
    const b = parseInt(fullHex.slice(4, 6), 16) || 255;
    const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
    document.documentElement.style.setProperty('--accent', mobileAccent);
    document.documentElement.style.setProperty('--accent-contrast', lum > 0.62 ? '#0a0b0e' : '#ffffff');
    document.documentElement.style.setProperty('--accent-soft', hexToRgba(mobileAccent, 0.16));
    document.documentElement.style.setProperty('--accent-glow', hexToRgba(mobileAccent, 0.34));
  } else if (accent) {
    document.documentElement.style.setProperty('--accent', accent);
  } else {
    document.documentElement.style.removeProperty('--accent');
  }
}

window.addEventListener('blur', () => document.documentElement.classList.add('window-unfocused'));
window.addEventListener('focus', () => document.documentElement.classList.remove('window-unfocused'));

function spawnRipple(el, event) {
  const rect = el.getBoundingClientRect();
  const circle = document.createElement('span');
  const size = Math.max(rect.width, rect.height) * 0.45;
  circle.className = 'ripple';
  circle.style.width = circle.style.height = `${size}px`;
  circle.style.left = `${event.clientX - rect.left - size / 2}px`;
  circle.style.top = `${event.clientY - rect.top - size / 2}px`;
  el.appendChild(circle);
  setTimeout(() => circle.remove(), 600);
}

function setSliderFill(slider) {
  if (!slider) return;
  const min = Number(slider.min) || 0;
  const max = Number(slider.max) || 100;
  const val = Number(slider.value) || 0;
  const pct = max > min ? Math.max(0, Math.min(100, ((val - min) / (max - min)) * 100)) : 0;
  slider.style.setProperty('--fill-pct', `${pct.toFixed(1)}%`);
  if (slider === seekSlider) {
    const miniFill = document.getElementById('mobile-mini-progress-fill');
    if (miniFill) miniFill.style.width = `${pct.toFixed(1)}%`;
  }
}

function renderTrackList(tracks, listTitle = null, options = {}) {
  if (!tracks || tracks.length === 0) {
    return `<p class="section-sub" style="padding:14px 0;">Ничего не найдено</p>`;
  }
  const activeId = playerSnapshot?.current_track?.id;
  const isQueueView = Boolean(options.isQueue);
  const removePlaylistId = options.removePlaylistId || null;
  const rows = tracks
    .map((t, idx) => {
      const isActive = isQueueView ? idx === playerSnapshot?.queue_index : t.id === activeId;
      const isActivePlaying = isActive && playerSnapshot?.is_playing;
      const idxHtml = isActivePlaying
        ? '<span class="eq-bars"><i></i><i></i><i></i></span>'
        : `${(idx + 1).toString().padStart(2, '0')}`;
      const badge = t.source === 'vk'
        ? '<span class="source-badge tactical vk">VK</span>'
        : '<span class="source-badge tactical yt">YT</span>';
      const cover = t.cover_url
        ? `<img class="track-cover" src="${esc(t.cover_url)}" loading="lazy" alt="" />`
        : `<div class="track-cover" style="display:grid;place-items:center;color:#64748b">♪</div>`;
      const queueActionBtn = isQueueView
        ? isActive ? '<span class="queue-current" title="Текущий трек" aria-label="Текущий трек">●</span>' : `<button class="glass-icon-btn track-remove-btn" data-remove-idx="${idx}" title="Убрать из очереди" aria-label="Убрать из очереди">✕</button>`
        : removePlaylistId
          ? `<button class="glass-icon-btn track-remove-pl-btn" data-removepl-idx="${idx}" data-pl-id="${esc(removePlaylistId)}" title="Убрать из плейлиста" aria-label="Убрать из плейлиста">✕</button>`
          : `<button class="glass-icon-btn track-next-btn" data-next-idx="${idx}" title="Играть следующим" aria-label="Играть следующим">↳</button>`;
      const mobileRightAction = (isQueueView || removePlaylistId)
        ? ''
        : `<button class="mobile-track-more" type="button" data-more-idx="${idx}" aria-label="Действия с треком">⋮</button>`;
      const dragHandle = isQueueView
        ? `<span class="queue-drag-handle" title="Перетащите для изменения порядка" aria-hidden="true">⋮⋮</span>`
        : '';
      return `
        <div class="track-row ${isActive ? 'active' : ''}${isQueueView ? ' queue-draggable' : ''}" data-idx="${idx}" data-track-id="${esc(t.id)}"${isQueueView ? ' draggable="true"' : ''}>
          ${dragHandle}
          <div class="track-idx">${idxHtml}</div>
          ${cover}
          <div class="track-info">
            <div class="track-title" title="${esc(t.title)}">${esc(t.title)}</div>
            <div class="track-artist">${esc(t.artist)}</div>
          </div>
          ${badge}
          <button class="glass-icon-btn track-save-yt-btn" data-saveyt-idx="${idx}" title="Добавить в плейлист" aria-label="Добавить в плейлист">
            <svg viewBox="0 0 24 24" width="15" height="15" aria-hidden="true"><path fill="currentColor" d="M17 3H7c-1.1 0-2 .9-2 2v16l7-3 7 3V5c0-1.1-.9-2-2-2z"/></svg>
          </button>
          <button class="glass-icon-btn track-cache-btn ${cachedTrackIds.has(t.id) ? 'cached' : ''}" data-cache-idx="${idx}" title="${cachedTrackIds.has(t.id) ? 'В оффлайн-кэше (нажмите, чтобы удалить)' : 'Сохранить оффлайн (Opus)'}" aria-label="Оффлайн-кэш">${cachedTrackIds.has(t.id) ? ICON_CACHE_OK : ICON_CACHE_DL}</button>
          ${queueActionBtn}
          <button class="glass-icon-btn track-enqueue-btn" data-enq-idx="${idx}" title="Добавить в конец очереди" aria-label="Добавить в конец очереди">+</button>
          <button class="glass-icon-btn track-like-btn ${t.liked ? 'liked' : ''}" data-like-idx="${idx}" title="${t.source === 'yt' ? 'Сохранить в «Понравившиеся YouTube»' : 'Нравится'}" aria-label="Нравится">
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>
          </button>
          <div class="track-dur">${fmtTime(t.duration)}</div>
          ${mobileRightAction}
        </div>`;
    })
    .join('');

  return `
    ${listTitle ? `<div class="section-header"><h2>${esc(listTitle)}</h2></div>` : ''}
    <div class="track-list">${rows}</div>
  `;
}

function updateCacheButtonUI(btn, isCached, isLoading = false) {
  if (!btn) return;
  btn.classList.toggle('cached', isCached);
  btn.classList.toggle('caching', isLoading);
  btn.innerHTML = isCached ? ICON_CACHE_OK : ICON_CACHE_DL;
  btn.title = isLoading
    ? 'Сохранение в Opus...'
    : (isCached ? 'В оффлайн-кэше (нажмите, чтобы удалить)' : 'Сохранить оффлайн (Opus)');
}

async function toggleTrackOfflineCache(track, btn = null) {
  if (!track) return;
  const currentlyCached = cachedTrackIds.has(track.id);
  if (currentlyCached) {
    try {
      await invoke('uncache_track', { track });
      showToast(`Удалено из оффлайн-кэша: ${track.title}`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
    return;
  }

  updateCacheButtonUI(btn, false, true);
  try {
    await invoke('cache_track_now', { track });
    showToast(`Сохранено оффлайн (Opus): ${track.title}`);
  } catch (err) {
    updateCacheButtonUI(btn, false, false);
    showToast('Ошибка кэширования: ' + err);
  }
}

function bindTrackClicks(container, tracks, playlistObj = null, playTracks = tracks, onRemoved = null) {
  container.querySelectorAll('.track-row').forEach((row) => {
    if (row.classList.contains('rec-card') && !isAndroidEnv) {
      const save = document.createElement('button');
      save.className = 'glass-icon-btn track-save-yt-btn rec-save';
      save.title = 'Добавить в плейлист';
      save.setAttribute('aria-label', save.title);
      save.dataset.saveytIdx = row.dataset.idx;
      save.innerHTML = document.querySelector('#btn-deck-save-yt svg')?.outerHTML || '＋';
      row.querySelector('.rec-cover-wrap')?.append(save);
    }
    row.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      const idx = Number(row.dataset.idx);
      const track = tracks[idx];
      if (track) openTrackActionSheet(track);
    });
    row.addEventListener('click', async (e) => {
      if (
        e.target.closest('.track-like-btn') ||
        e.target.closest('.track-enqueue-btn') ||
        e.target.closest('.track-next-btn') ||
        e.target.closest('.track-remove-btn') ||
        e.target.closest('.track-remove-pl-btn') ||
        e.target.closest('.track-save-yt-btn') ||
        e.target.closest('.track-cache-btn') ||
        e.target.closest('.mobile-track-more')
      ) return;
      spawnRipple(row, e);
      const idx = Number(row.dataset.idx);
      try {
        if (currentView === 'queue' && idx === playerSnapshot?.queue_index) {
          await invoke('toggle_play');
        } else {
          await invoke('play_queue', { tracks: playTracks, startIndex: idx, playlist: playlistObj });
        }
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  container.querySelectorAll('.track-cache-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const track = tracks[Number(btn.dataset.cacheIdx)];
      await toggleTrackOfflineCache(track, btn);
    });
  });

  if (tracks && tracks.length > 0) {
    invoke('check_cached_tracks', { tracks })
      .then((ids) => {
        const hitSet = new Set(ids);
        tracks.forEach((t) => {
          if (hitSet.has(t.id)) cachedTrackIds.add(t.id);
          else cachedTrackIds.delete(t.id);
        });
        container.querySelectorAll('.track-row').forEach((row) => {
          const tid = row.dataset.trackId;
          const btn = row.querySelector('.track-cache-btn');
          if (btn && !btn.classList.contains('caching')) {
            updateCacheButtonUI(btn, cachedTrackIds.has(tid), false);
          }
        });
      })
      .catch(() => {});
  }

  container.querySelectorAll('.track-save-yt-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const track = tracks[Number(btn.dataset.saveytIdx)];
      openPlaylistPicker(track);
    });
  });

  container.querySelectorAll('.track-next-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const track = tracks[Number(btn.dataset.nextIdx)];
      try {
        await invoke('enqueue_next', { track });
        showToast(`Будет играть следующим: ${track.title}`);
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  container.querySelectorAll('.track-remove-pl-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const idx = Number(btn.dataset.removeplIdx);
      const playlistId = btn.dataset.plId;
      const track = tracks[idx];
      if (!track || !playlistId) return;
      confirmPlaylistAction('Убрать трек?', `«${track.title}» из «${playlistObj.title}»`, async () => {
        if (playlistObj.access_key === 'local') {
          const updated = await invoke('remove_track_from_local_playlist', {
            id: playlistId, trackId: track.id, source: track.source
          });
          if (!updated) throw new Error('Плейлист больше не существует');
        } else {
          await invoke('remove_track_from_yt_playlist', { playlistId, track });
        }
        onRemoved?.(track);
        showToast(`Убрано из плейлиста: ${track.title}`);
      });
    });
  });

  container.querySelectorAll('.track-remove-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const index = Number(btn.dataset.removeIdx);
      try {
        await invoke('remove_from_queue', { index });
        if (currentView === 'queue') {
          setTimeout(() => { if (currentView === 'queue') renderQueue(); }, 30);
        }
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  container.querySelectorAll('.track-enqueue-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const track = tracks[Number(btn.dataset.enqIdx)];
      try {
        await invoke('enqueue_track', { track });
        showToast(`Добавлено в очередь: ${track.title}`);
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  container.querySelectorAll('.track-like-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const idx = Number(btn.dataset.likeIdx);
      const track = tracks[idx];
      try {
        const liked = await invoke('toggle_like', { track });
        track.liked = liked;
        if (!liked && playlistObj?.id === 'local_yt_liked') onRemoved?.(track);
        btn.classList.toggle('liked', liked);
        if (track.source === 'yt') {
          showToast(liked ? `Сохранено в «Понравившиеся YouTube»: ${track.title}` : `Удалено из «Понравившиеся YouTube»`);
        }
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  container.querySelectorAll('.mobile-track-more').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      const track = tracks[Number(btn.dataset.moreIdx)];
      if (track) openTrackActionSheet(track);
    });
  });
}

function closeMobileSheets() {
  trackActionSheet?.classList.add('hidden');
  deckOptionsPopover?.classList.add('hidden');
  btnDeckOptions?.setAttribute('aria-expanded', 'false');
  mobileSheetBackdrop?.classList.add('hidden');
}

function openTrackActionSheet(track) {
  if (!trackActionSheet || !track) return;
  const isCached = cachedTrackIds.has(track.id);
  const coverHtml = track.cover_url
    ? `<img src="${esc(track.cover_url)}" alt="" />`
    : `<div style="width:44px;height:44px;border-radius:8px;background:#1c2230;display:grid;place-items:center;color:#949bb2;">♪</div>`;
  trackActionSheet.innerHTML = `
    <div class="track-sheet-head">
      ${coverHtml}
      <div style="min-width:0;flex:1;">
        <div style="font-size:15px;font-weight:700;color:#f4f6fb;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${esc(track.title)}</div>
        <div style="font-size:12.5px;color:#949bb2;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${esc(track.artist)}</div>
      </div>
      <span class="source-badge tactical ${track.source === 'vk' ? 'vk' : 'yt'}">${track.source === 'vk' ? 'VK' : 'YT'}</span>
    </div>
    <button type="button" class="track-sheet-btn" data-act="related">Найти похожие треки</button>
    <button type="button" class="track-sheet-btn" data-act="artist">Перейти к артисту (${esc(track.artist)})</button>
    <button type="button" class="track-sheet-btn" data-act="next">Играть следующим</button>
    <button type="button" class="track-sheet-btn" data-act="enqueue">Добавить в конец очереди</button>
    <button type="button" class="track-sheet-btn" data-act="cache">${isCached ? 'Удалить из оффлайн-кэша' : 'Сохранить оффлайн (Opus)'}</button>
    <button type="button" class="track-sheet-btn" data-act="save-yt">Добавить в плейлист</button>
    <button type="button" class="track-sheet-btn" data-act="save-vk">Добавить в Мою музыку VK</button>
    ${track.source === 'vk' ? `<button type="button" class="track-sheet-btn" data-act="like">${track.liked ? 'Убрать лайк в VK' : 'Нравится в VK'}</button>` : ''}
    <button type="button" class="secondary-btn" data-act="close" style="width:100%;margin-top:6px;">Закрыть</button>
  `;
  trackActionSheet.querySelector('[data-act="close"]')?.addEventListener('click', closeMobileSheets);
  trackActionSheet.querySelector('[data-act="related"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    contentEl.innerHTML = `<div class="section-header"><h2>Ищем похожие на «${esc(track.title)}»...</h2></div>`;
    try {
      const tracks = await invoke('get_related_tracks', { track, limit: 35 });
      if (!tracks || tracks.length === 0) {
        showToast('Похожие треки не найдены');
        renderHome();
        return;
      }
      renderPlaylistView(tracks, `Похожие на: ${track.title}`, { showFilter: false });
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.querySelector('[data-act="artist"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    const artistName = track.artist || '';
    contentEl.innerHTML = `<div class="section-header"><h2>Загружаем «${esc(artistName)}»...</h2></div>`;
    try {
      const tracks = await invoke('get_artist_tracks', { artistName });
      if (!tracks || tracks.length === 0) {
        showToast('Треки артиста не найдены');
        renderHome();
        return;
      }
      renderPlaylistView(tracks, `Артист: ${artistName}`, { showFilter: false });
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.querySelector('[data-act="next"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    try {
      await invoke('enqueue_next', { track });
      showToast(`Будет играть следующим: ${track.title}`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.querySelector('[data-act="enqueue"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    try {
      await invoke('enqueue_track', { track });
      showToast(`Добавлено в очередь: ${track.title}`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.querySelector('[data-act="cache"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    await toggleTrackOfflineCache(track, null);
  });
  trackActionSheet.querySelector('[data-act="save-yt"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    openPlaylistPicker(track);
  });
  trackActionSheet.querySelector('[data-act="save-vk"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    try {
      const addedTitle = await invoke('save_track_to_vk', { track });
      showToast(`Добавлено в Мою музыку VK: ${addedTitle}`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.querySelector('[data-act="like"]')?.addEventListener('click', async () => {
    closeMobileSheets();
    try {
      const liked = await invoke('toggle_like', { track });
      track.liked = liked;
      const where = track.source === 'yt' ? 'понравившиеся YouTube' : 'понравившиеся VK';
      showToast(liked ? `Добавлено в ${where}` : `Удалено из ${where}`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  trackActionSheet.classList.remove('hidden');
  mobileSheetBackdrop?.classList.remove('hidden');
}

function mobileMusicSubtabsHtml(activeTab) {
  return `
    <div class="mobile-music-subtabs" role="tablist" aria-label="Разделы музыки">
      <button type="button" class="seg-btn ${activeTab === 'library' ? 'active' : ''}" data-subtab="library">Треки</button>
      <button type="button" class="seg-btn ${activeTab === 'playlists' ? 'active' : ''}" data-subtab="playlists">Плейлисты</button>
      <button type="button" class="seg-btn ${activeTab === 'offline' ? 'active' : ''}" data-subtab="offline">Оффлайн</button>
    </div>
  `;
}

function bindMobileSubtabs() {
  contentEl.querySelectorAll('.mobile-music-subtabs [data-subtab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const target = btn.dataset.subtab;
      if (target) switchView(target);
    });
  });
}

function sampleShuffled(arr, count) {
  if (!arr || arr.length === 0) return [];
  const copy = [...arr];
  for (let i = copy.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [copy[i], copy[j]] = [copy[j], copy[i]];
  }
  return count ? copy.slice(0, count) : copy;
}

function renderRecGrid(tracks) {
  if (!tracks || tracks.length === 0) {
    return `<p class="section-sub" style="padding:10px 0;">Ничего не найдено</p>`;
  }
  const activeId = playerSnapshot?.current_track?.id;
  const cards = tracks
    .map((t, idx) => {
      const isActive = t.id === activeId;
      const isActivePlaying = isActive && playerSnapshot?.is_playing;
      const badge = t.source === 'vk'
        ? '<span class="source-badge tactical vk">VK</span>'
        : '<span class="source-badge tactical yt">YT</span>';
      const cover = t.cover_url
        ? `<img class="track-cover" src="${esc(t.cover_url)}" loading="lazy" alt="" />`
        : `<div class="track-cover" style="display:grid;place-items:center;color:#64748b">♪</div>`;
      const overlayIcon = isActivePlaying
        ? '<span class="eq-bars"><i></i><i></i><i></i></span>'
        : '<svg viewBox="0 0 24 24" width="18" height="18"><path fill="currentColor" d="M8 5v14l11-7z"/></svg>';
      return `
        <div class="track-row rec-card ${isActive ? 'active' : ''}" data-idx="${idx}" data-track-id="${esc(t.id)}">
          <div class="rec-cover-wrap">
            ${cover}
            <div class="rec-cover-play">${overlayIcon}</div>
          </div>
          <div class="track-info">
            <div class="track-title">${esc(t.title)}</div>
            <div class="track-artist">${esc(t.artist)}</div>
          </div>
          ${badge}
          <button class="glass-icon-btn track-cache-btn ${cachedTrackIds.has(t.id) ? 'cached' : ''}" data-cache-idx="${idx}" title="${cachedTrackIds.has(t.id) ? 'В оффлайн-кэше (нажмите, чтобы удалить)' : 'Сохранить оффлайн (Opus)'}">${cachedTrackIds.has(t.id) ? ICON_CACHE_OK : ICON_CACHE_DL}</button>
          <button class="glass-icon-btn track-enqueue-btn" data-enq-idx="${idx}" title="Добавить в очередь">+</button>
          <button class="glass-icon-btn track-like-btn ${t.liked ? 'liked' : ''}" data-like-idx="${idx}" title="${t.source === 'yt' ? 'Сохранить в «Понравившиеся YouTube»' : 'Нравится'}">
            <svg viewBox="0 0 24 24" width="16" height="16"><path fill="currentColor" d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>
          </button>
          <div class="track-dur">${fmtTime(t.duration)}</div>
          <button class="mobile-track-more" type="button" data-more-idx="${idx}" aria-label="Действия с треком">⋮</button>
        </div>`;
    })
    .join('');

  return `<div class="rec-grid">${cards}</div>`;
}

function renderJamsShelf(jams) {
  return `
    <div class="jams-shelf">
      ${jams.map((p, i) => {
        const isJam = p.id.startsWith('RD') || p.id.startsWith('VLRD');
        const cover = p.cover_url
          ? `<img class="jam-cover" src="${esc(p.cover_url)}" loading="lazy" alt="" />`
          : `<div class="jam-cover" style="display:grid;place-items:center;color:#64748b;font-size:28px;">♫</div>`;
        return `
          <div class="jam-card" data-jam-idx="${i}">
            <div class="jam-cover-wrap">
              ${cover}
              <span class="jam-badge">${isJam ? 'Джем' : 'Микс'}</span>
              <button class="jam-play-btn" data-jam-play-idx="${i}" title="Запустить">
                <svg viewBox="0 0 24 24" width="16" height="16"><path fill="currentColor" d="M8 5v14l11-7z"/></svg>
              </button>
            </div>
            <div class="jam-title">${esc(p.title)}</div>
            <div class="jam-sub">${esc(p.subtitle)}</div>
          </div>`;
      }).join('')}
    </div>`;
}

function fmtTotalDuration(tracks) {
  const totalSec = (tracks || []).reduce((acc, t) => acc + (t.duration || 0), 0);
  const mins = Math.floor(totalSec / 60);
  const hrs = Math.floor(mins / 60);
  if (hrs > 0) return `${hrs} ч ${mins % 60} мин`;
  return `${mins} мин`;
}

function buildSearchKeys(tracks) {
  return (tracks || []).map((t) => `${t.title || ''}\n${t.artist || ''}`.toLowerCase());
}

function debounce(fn, wait = 160) {
  let timer = null;
  return (...args) => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      fn(...args);
    }, wait);
  };
}

function renderPlaylistView(tracks, title, options = {}) {
  const { playlist = null, onBack = null, onRefresh = null, showFilter = true, allowCacheAll = true, subtitle = null, prefixHtml = '' } = options;
  const pageSize = isAndroidEnv ? 80 : 120;
  let visibleLimit = pageSize;
  const allTracks = [...(tracks || [])];
  const local = playlist?.access_key === 'local';
  const editableLocal = local && playlist.id !== 'local_yt_liked' && !options.offline;
  let searchKeys = buildSearchKeys(allTracks);
  let filtered = allTracks;

  contentEl.innerHTML = isAndroidEnv
    ? `
      ${prefixHtml}
      <div class="mobile-pl-header">
        <div class="mobile-pl-top">
          ${onBack ? `<button id="pv-back-btn" class="glass-icon-btn" aria-label="Назад">←</button>` : ''}
          <div style="min-width:0; flex:1;">
            <h2 style="margin:0; font-size:20px; font-weight:700;">${esc(title)}</h2>
            <p class="section-sub" id="pv-stats" style="margin:2px 0 0;">${subtitle ? esc(subtitle) : `${tracks.length} треков · ${fmtTotalDuration(tracks)}`}</p>
          </div>
          ${onRefresh ? `<button id="pv-refresh-btn" class="glass-icon-btn" aria-label="Обновить">↻</button>` : ''}
        </div>
        <div class="mobile-pl-actions">
          <button id="pv-play-btn" class="primary-btn" style="flex:1;">▶ Слушать</button>
          <button id="pv-shuffle-btn" class="secondary-btn" aria-label="Перемешать" title="Слушать вперемешку">🔀</button>
          ${allowCacheAll && tracks.length > 0 ? `<button id="pv-cache-all-btn" class="secondary-btn" aria-label="Сохранить оффлайн" title="Сохранить оффлайн">⬇</button>` : ''}
        </div>
      </div>
      ${showFilter && tracks.length > 8 ? `
        <div style="margin-bottom:10px;">
          <input id="pv-filter-input" class="text-input" type="text" style="width:100%;" placeholder="Поиск в плейлисте..." />
        </div>
      ` : ''}
      <div id="pv-list-container"></div>
      <div id="pv-more-container" style="display:flex; justify-content:center; gap:8px; margin-top:14px;"></div>
    `
    : `
      ${prefixHtml}
      <div class="home-section-head" style="margin-bottom:14px;">
        <div style="display:flex; align-items:center; gap:10px; flex-wrap:wrap;">
          ${onBack ? `<button id="pv-back-btn" class="pill-action-btn">← Назад</button>` : ''}
          <div>
            <h2 style="margin:0;">${esc(title)}</h2>
            <p class="section-sub" id="pv-stats">${subtitle ? esc(subtitle) : `${tracks.length} треков · ${fmtTotalDuration(tracks)}`}</p>
          </div>
        </div>
        <div class="home-section-actions">
          <button id="pv-play-btn" class="pill-action-btn primary">▶ По порядку</button>
          <button id="pv-shuffle-btn" class="pill-action-btn">⇄ Перемешать</button>
          ${editableLocal ? '<button id="pv-edit" class="pill-action-btn">Изменить</button>' : ''}
          ${playlist && !local && !options.offline ? '<button id="pv-copy" class="pill-action-btn">Создать копию</button>' : ''}
          ${allowCacheAll && tracks.length > 0 ? `<button id="pv-cache-all-btn" class="pill-action-btn">⬇ Сохранить оффлайн</button>` : ''}
          ${onRefresh ? `<button id="pv-refresh-btn" class="pill-action-btn">↻ Обновить</button>` : ''}
        </div>
      </div>
      ${showFilter && tracks.length > 8 ? `
        <div style="margin-bottom:12px;">
          <input id="pv-filter-input" class="text-input" type="text" style="width:100%;" placeholder="Быстрый фильтр по названию или артисту..." />
        </div>
      ` : ''}
      <div id="pv-list-container"></div>
      <div id="pv-more-container" style="display:flex; justify-content:center; gap:8px; margin-top:14px;"></div>
    `;

  if (prefixHtml) bindMobileSubtabs();
  const listContainer = document.getElementById('pv-list-container');
  const moreContainer = document.getElementById('pv-more-container');
  const statsEl = document.getElementById('pv-stats');

  const back = onBack || (() => switchView('playlists'));
  contentEl.scrollTop = 0;
  document.getElementById('pv-edit')?.addEventListener('click', () =>
    openCreatePlaylistModal({ edit: playlist, onSaved: pl => openLocalPlaylist(pl, back) }));
  document.getElementById('pv-copy')?.addEventListener('click', () =>
    openCreatePlaylistModal({ tracks: allTracks, title }));

  const renderSlice = () => {
    if (!listContainer.isConnected) return;
    const slice = filtered.slice(0, visibleLimit);
    const isEditableYtPl = Boolean(
      playlist && !local && !options.offline &&
      playlist.source === 'yt' &&
      !String(playlist.id || '').startsWith('RD') &&
      !String(playlist.id || '').startsWith('VLRD')
    );
    listContainer.innerHTML = renderTrackList(slice, '', {
      removePlaylistId: (editableLocal || isEditableYtPl) ? playlist.id : null
    });
    bindTrackClicks(listContainer, slice, playlist, filtered, track => {
      if (!listContainer.isConnected) return;
      const i = allTracks.indexOf(track);
      if (i < 0) return;
      allTracks.splice(i, 1);
      if (filtered !== allTracks) filtered = filtered.filter(t => t !== track);
      searchKeys = buildSearchKeys(allTracks);
      playlist.track_count = allTracks.length;
      renderSlice();
    });
    for (const id of ['pv-play-btn', 'pv-shuffle-btn']) {
      document.getElementById(id).disabled = !filtered.length;
    }
    const saveBtn = document.getElementById('pv-cache-all-btn');
    if (saveBtn) {
      saveBtn.disabled = !(playlist ? allTracks : filtered).length;
      if (playlist && !isAndroidEnv) saveBtn.textContent = '⬇ Весь плейлист офлайн';
    }
    if (!allTracks.length && editableLocal) {
      listContainer.innerHTML = '<div class="card pl-empty"><h3>Добавьте первый трек</h3><p class="section-sub">Нажмите закладку рядом с песней и выберите этот плейлист.</p><button class="primary-btn">Найти музыку</button></div>';
      listContainer.querySelector('button').onclick = () => { switchView('search'); searchInput.focus(); };
    }

    if (statsEl) {
      statsEl.textContent = filtered.length === allTracks.length
        ? (subtitle || `${allTracks.length} треков · ${fmtTotalDuration(allTracks)}`)
        : `Найдено ${filtered.length} из ${allTracks.length} · ${fmtTotalDuration(filtered)}`;
    }

    const remaining = filtered.length - slice.length;
    if (remaining > 0) {
      moreContainer.innerHTML = `
        <button id="pv-load-more" class="pill-action-btn">Показать ещё (${Math.min(remaining, pageSize)})</button>
        <button id="pv-load-all" class="pill-action-btn">Показать все (осталось ${remaining})</button>
      `;
      document.getElementById('pv-load-more')?.addEventListener('click', () => {
        visibleLimit += pageSize;
        renderSlice();
      });
      document.getElementById('pv-load-all')?.addEventListener('click', () => {
        visibleLimit = filtered.length;
        renderSlice();
      });
    } else {
      moreContainer.innerHTML = '';
    }
  };

  renderSlice();

  document.getElementById('pv-back-btn')?.addEventListener('click', () => onBack?.());
  document.getElementById('pv-refresh-btn')?.addEventListener('click', () => onRefresh?.());
  const play = async shuffle => {
    if (!filtered.length) return;
    try {
      const startIndex = shuffle ? Math.floor(Math.random() * filtered.length) : 0;
      await invoke('play_queue', { tracks: filtered, startIndex, playlist, shuffle });
    } catch (err) { showToast(String(err)); }
  };
  document.getElementById('pv-play-btn')?.addEventListener('click', () => play(false));
  document.getElementById('pv-shuffle-btn')?.addEventListener('click', () => play(true));

  const cacheAllBtn = document.getElementById('pv-cache-all-btn');
  cacheAllBtn?.addEventListener('click', async () => {
    try {
      let added = 0;
      if (playlist) {
        added = await invoke('save_playlist_offline', { playlist, tracks: allTracks });
      } else {
        added = await invoke('enqueue_downloads', { tracks: filtered });
      }
      if (added === 0) {
        showToast(playlist ? 'Список сохранён. Новых загрузок нет' : 'Все треки уже сохранены оффлайн');
      } else {
        showToast(`Добавлено в загрузки: ${added} треков`);
        openDownloadsModal();
      }
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });

  const applyPlaylistFilter = (rawQuery) => {
    const q = rawQuery.trim().toLowerCase();
    if (!q) {
      filtered = allTracks;
    } else {
      const next = [];
      for (let i = 0; i < allTracks.length; i++) {
        if (searchKeys[i].includes(q)) next.push(allTracks[i]);
      }
      filtered = next;
    }
    visibleLimit = pageSize;
    renderSlice();
  };

  document.getElementById('pv-filter-input')?.addEventListener('input', (e) => {
    applyPlaylistFilter(e.target.value);
  });
}

async function renderHome(force = false) {
  const renderId = ++activeRenderSeq;
  contentEl.innerHTML = `<div class="section-header"><h2>Загрузка...</h2></div>`;
  const remote = (!homeCache || force)
    ? invoke('get_home').catch(() => null)
    : Promise.resolve(homeCache);
  const [recentList, lastPlaylist, offlineTracks, offlinePlaylists, localLists] = await Promise.all([
    invoke('get_recent').catch(() => []),
    invoke('get_last_playlist').catch(() => null),
    invoke('get_offline_tracks').catch(() => []),
    invoke('get_offline_playlists').catch(() => []),
    invoke('get_local_playlists').catch(() => [])
  ]);
  if (renderId !== activeRenderSeq) return;
  const quickLists = localLists.filter(p => p.tracks?.length).slice(0, 5);
  const quickActions = `
    <button type="button" class="pill-action-btn" id="home-queue">Очередь</button>
    <button type="button" class="pill-action-btn" id="btn-all-playlists">Все плейлисты →</button>`;
  const quickHtml = quickLists.length ? `
    <div class="home-shortcuts">
      ${quickLists.map((p, i) => `<button type="button" class="pill-action-btn" data-home-local="${i}" title="${esc(p.title)}"><span>${esc(p.title)}</span> · ${p.tracks.length}</button>`).join('')}
    </div>` : '';
  const bindQuick = () => {
    document.getElementById('btn-all-playlists')?.addEventListener('click', () => switchView('playlists'));
    document.getElementById('home-queue')?.addEventListener('click', () => switchView('queue'));
    contentEl.querySelectorAll('[data-home-local]').forEach(btn => btn.addEventListener('click', () => {
      const pl = quickLists[Number(btn.dataset.homeLocal)];
      openLocalPlaylist(pl, () => renderHome());
    }));
  };
  if (!isAndroidEnv) {
    contentEl.innerHTML = `<div class="home-section-actions">${quickActions}</div>` + quickHtml + '<p class="section-sub">Загружаем рекомендации…</p>';
    bindQuick();
  }
  const loaded = await remote;
  if (renderId !== activeRenderSeq) return;
  homeCache = loaded || homeCache || {};
  if (!loaded) showToast('Не удалось обновить рекомендации');
  updateAuthChips(homeCache.vk_logged_in, homeCache.yt_logged_in);

  const hour = new Date().getHours();
  const greeting = hour < 6
    ? 'Доброй ночи'
    : hour < 12
      ? 'Доброе утро'
      : hour < 18
        ? 'Добрый день'
        : 'Добрый вечер';

  const sleepSec = playerSnapshot?.sleep_remaining_sec || 0;
  const sleepLabel = sleepSec > 0 ? `${Math.ceil(sleepSec / 60)} мин` : 'Выкл';

  let myPool = [];
  if (searchFilter === 'all' || searchFilter === 'vk') myPool = myPool.concat(homeCache.vk_my || []);
  if (searchFilter === 'all' || searchFilter === 'yt') myPool = myPool.concat(homeCache.yt_liked || []);
  let mySample = sampleShuffled(myPool, 12);
  const vkRecsSlice = (homeCache.vk_recs || []).slice(0, 16);
  const ytJams = homeCache.yt_jams || [];
  const ytCharts = homeCache.yt_charts || [];
  let chartsExpanded = false;

  const isMobileLayout = isAndroidEnv;
  let html = '';
  if (isMobileLayout) {
    const mixCards = [
      { kind: 'wave', title: lastPlaylist ? lastPlaylist.title : 'Общая волна', sub: 'VK + YT', cover: recentList[0]?.cover_url || mySample[0]?.cover_url || '' },
      { kind: 'offline', title: 'Оффлайн-кэш', sub: `${offlineTracks.length} треков`, cover: offlineTracks[0]?.cover_url || '' },
      ...ytJams.slice(0, 8).map((pl, idx) => ({ kind: 'jam', idx, title: pl.title, sub: 'YouTube Mix', cover: pl.cover_url || '' }))
    ];
    const homeTracks = mySample.length > 0 ? mySample : (recentList.length > 0 ? recentList : vkRecsSlice);
    html = `
      <div class="home-section-head" style="margin-bottom:10px;">
        <h2 style="margin:0; font-size:19px; font-weight:700;">Обзор · VK + YT</h2>
        <div class="home-section-actions">
          <button id="w-smart-mix" class="pill-action-btn primary" style="min-height:34px; padding:4px 10px;">✨ Микс</button>
          <button id="home-refresh-btn" class="pill-action-btn" aria-label="Обновить обзор" style="min-height:34px; padding:4px 10px;">↻</button>
        </div>
      </div>
      <div class="mobile-mix-row">
        ${mixCards.map((c) => `
          <button type="button" class="mobile-mix-card" ${c.kind === 'wave' ? 'id="w-play-mix"' : c.kind === 'offline' ? 'id="w-open-offline"' : `data-mobile-jam="${c.idx}"`}>
            ${c.cover ? `<img class="mobile-mix-cover" src="${esc(c.cover)}" alt="" loading="lazy" />` : `<div class="mobile-mix-cover mobile-mix-placeholder">♪</div>`}
            <div class="mobile-mix-title">${esc(c.title)}</div>
          </button>
        `).join('')}
      </div>
      <div class="mobile-home-tracks">
        ${renderTrackList(homeTracks.slice(0, 20), '')}
      </div>
    `;
  } else {
    let savedNovelty = 'mix';
    try { savedNovelty = localStorage.getItem('scoutdeck_home_novelty') || 'mix'; } catch {}
    if (!['new', 'mix', 'familiar'].includes(savedNovelty)) savedNovelty = 'mix';

    html = `
      <div class="home-section-head overview-heading">
        <h2>${greeting}</h2>
        <div class="home-section-actions">
          ${quickActions}
          <button type="button" id="home-refresh-btn" class="pill-action-btn" title="Обновить обзор" aria-label="Обновить обзор">↻</button>
        </div>
      </div>
      ${quickHtml}
      <div class="widgets-grid overview-grid">
        <div class="widget-card hero-wave">
          <div class="widget-title"><span>Быстрый микс</span><span>VK + YT</span></div>
          <div class="wave-copy">
            <h3>Общая волна</h3>
            <p class="section-sub">Любимые треки и рекомендации из обоих источников</p>
          </div>
          <button id="w-play-mix" class="primary-btn">▶ Запустить волну</button>
          ${lastPlaylist ? `<button id="w-open-last-pl" class="secondary-btn" title="Открыть плейлист · ${esc(lastPlaylist.title)}">↺ ${esc(lastPlaylist.title)}</button>` : ''}
          <div class="wave-timer">
            <div class="widget-title"><span>Таймер сна</span><span id="w-sleep-status">${sleepLabel}</span></div>
            <div class="sleep-pills">
              ${[15, 30, 60, 0].map(m => `<button class="eq-preset-btn" data-sleep="${m}">${m ? m + ' мин' : 'Выкл'}</button>`).join('')}
            </div>
          </div>
        </div>
        <div class="widget-card history-card">
          <div class="widget-title">Недавно играли</div>
          <div class="recent-chips">
            ${recentList.length === 0
              ? '<p class="section-sub">Здесь появятся последние прослушанные треки</p>'
              : recentList.slice(0, 5).map((t, i) => `
                <button type="button" class="recent-chip" data-rec-idx="${i}" title="${esc(t.artist)} · ${esc(t.title)}">
                  ${t.cover_url ? `<img src="${esc(t.cover_url)}" alt="" />` : '<i aria-hidden="true">♪</i>'}
                  <span><strong>${esc(t.title)}</strong><small>${esc(t.artist)}</small></span>
                  <small>${fmtTime(t.duration)}</small>
                </button>
              `).join('')}
          </div>
        </div>
      </div>

      <section class="home-mood-card" id="home-mood-section">
        <div class="home-mood-head">
          <div>
            <div class="widget-title" style="margin-bottom:2px;"><span>По настроению</span><span class="home-mood-hint">Подбор с YouTube + библиотека</span></div>
          </div>
          <div class="home-mood-controls">
            <div class="seg-group" id="home-novelty-group" role="tablist" aria-label="Режим подбора">
              <button type="button" class="seg-btn ${savedNovelty === 'new' ? 'active' : ''}" data-novelty="new">Новое</button>
              <button type="button" class="seg-btn ${savedNovelty === 'mix' ? 'active' : ''}" data-novelty="mix">Микс</button>
              <button type="button" class="seg-btn ${savedNovelty === 'familiar' ? 'active' : ''}" data-novelty="familiar">Знакомое</button>
            </div>
            <button id="w-smart-mix" type="button" class="secondary-btn home-mood-open-btn">✨ Настроить</button>
          </div>
        </div>
        <div class="home-mood-chips">
          ${SMART_MOODS.filter((m) => m.id !== 'mix').map((m) => `
            <button type="button" class="home-mood-chip" data-quick-mood="${m.id}" title="${esc(m.desc)}">
              <span>${m.icon}</span>
              <span>${esc(m.title)}</span>
            </button>
          `).join('')}
        </div>
      </section>
    `;
  }
  if (!homeCache.vk_logged_in || !homeCache.yt_logged_in) {
    html += `<div style="display:grid; grid-template-columns:repeat(auto-fit, minmax(240px, 1fr)); gap:12px; margin-bottom:18px;">`;
    if (!homeCache.vk_logged_in) {
      html += `
        <div class="card" style="display:flex; align-items:center; justify-content:space-between; gap:12px;">
          <div>
            <h3>VK Музыка</h3>
            <p class="section-sub">Подключите аккаунт для треков и плейлистов.</p>
          </div>
          <button id="home-vk-login" class="primary-btn">Войти</button>
        </div>`;
    }
    if (!homeCache.yt_logged_in) {
      html += `
        <div class="card" style="display:flex; align-items:center; justify-content:space-between; gap:12px;">
          <div>
            <h3>YouTube Music</h3>
            <p class="section-sub">Подключите Google для лайков и джемов.</p>
          </div>
          <button id="home-yt-login" class="primary-btn" style="background:linear-gradient(135deg, #ff3b5c, #d92648);">Войти</button>
        </div>`;
    }
    html += `</div>`;
  }

  if (homeCache.vk_error) {
    html += `<div class="card" style="margin-bottom:14px;"><h3>VK Музыка</h3><p class="section-sub">${esc(homeCache.vk_error)}</p></div>`;
  }

  if (!isMobileLayout && (searchFilter === 'all' || searchFilter === 'yt') && ytJams.length > 0) {
    html += `
      <section class="home-section" id="sec-yt-jams">
        <div class="home-section-head">
          <div>
            <h2>Джемы и миксы YouTube</h2>
            <p class="section-sub">Персональные волны, джемы и подборки с главной YouTube Music</p>
          </div>

        </div>
        ${renderJamsShelf(ytJams)}
      </section>`;
  }

  if (!isMobileLayout && mySample.length > 0) {
    html += `
      <section class="home-section" id="sec-my-mix">
        <div class="home-section-head">
          <div>
            <h2>Из моей музыки</h2>
            <p class="section-sub">Случайная подборка из ${myPool.length} треков вашей коллекции</p>
          </div>
          <div class="home-section-actions">
            <button id="btn-my-play" class="pill-action-btn primary">▶ Запустить</button>
            <button id="btn-my-shuffle" class="pill-action-btn">🔀 Перемешать</button>
            <button id="btn-my-refresh" class="pill-action-btn">↻ Обновить</button>
            <button id="btn-my-all" class="pill-action-btn">Все (${myPool.length}) →</button>
          </div>
        </div>
        <div id="sec-my-mix-grid">${renderRecGrid(mySample)}</div>
      </section>`;
  }

  if (!isMobileLayout && (searchFilter === 'all' || searchFilter === 'vk') && vkRecsSlice.length > 0) {
    html += `
      <section class="home-section" id="sec-vk-recs">
        <div class="home-section-head">
          <div>
            <h2>Рекомендации VK</h2>
            <p class="section-sub">Подобрано на основе ваших аудиозаписей и лайков</p>
          </div>
          <div class="home-section-actions">
            <button id="btn-vk-play" class="pill-action-btn primary">▶ Запустить</button>
            <button id="btn-vk-shuffle" class="pill-action-btn">🔀 Перемешать</button>
          </div>
        </div>
        ${renderRecGrid(vkRecsSlice)}
      </section>`;
  }

  if (!isMobileLayout && (searchFilter === 'all' || searchFilter === 'yt') && ytCharts.length > 0) {
    const visibleCharts = ytCharts.slice(0, 15);
    html += `
      <section class="home-section" id="sec-yt-charts">
        <div class="home-section-head">
          <div>
            <h2>Чарты YouTube Music</h2>
            <p class="section-sub">Популярные треки прямо сейчас</p>
          </div>
          <div class="home-section-actions">
            <button id="btn-charts-play" class="pill-action-btn primary">▶ Запустить</button>
            <button id="btn-charts-shuffle" class="pill-action-btn">🔀 Перемешать</button>
            ${ytCharts.length > 15 ? `<button id="btn-charts-toggle" class="pill-action-btn">Показать все (${ytCharts.length})</button>` : ''}
          </div>
        </div>
        <div id="sec-yt-charts-list">${renderTrackList(visibleCharts, '')}</div>
      </section>`;
  }

  contentEl.innerHTML = html;

  document.getElementById('home-refresh-btn')?.addEventListener('click', () => renderHome(true));
  document.getElementById('w-open-offline')?.addEventListener('click', () => switchView('offline'));
  document.getElementById('w-smart-mix')?.addEventListener('click', openSmartMixModal);

  let homeNovelty = 'mix';
  try { homeNovelty = localStorage.getItem('scoutdeck_home_novelty') || 'mix'; } catch {}
  if (!['new', 'mix', 'familiar'].includes(homeNovelty)) homeNovelty = 'mix';

  contentEl.querySelectorAll('#home-novelty-group .seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      homeNovelty = btn.dataset.novelty || 'mix';
      try { localStorage.setItem('scoutdeck_home_novelty', homeNovelty); } catch {}
      contentEl.querySelectorAll('#home-novelty-group .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
    });
  });

  contentEl.querySelectorAll('[data-quick-mood]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const moodId = btn.dataset.quickMood;
      const moodObj = SMART_MOODS.find((m) => m.id === moodId) || SMART_MOODS[0];
      btn.disabled = true;
      showToast(`${moodObj.icon} Подбираю «${moodObj.title}» (${homeNovelty === 'new' ? 'новое' : homeNovelty === 'familiar' ? 'знакомое' : 'микс'})...`);
      try {
        const pool = await gatherAllTrackPool();
        const tracks = await invoke('generate_smart_playlist', {
          pool,
          mood: moodId,
          limit: 30,
          source: searchFilter,
          novelty: homeNovelty
        });
        if (!tracks || tracks.length === 0) {
          showToast('Не удалось подобрать треки');
          return;
        }
        await invoke('play_queue', { tracks, startIndex: 0 });
        showToast(`${moodObj.icon} ${moodObj.title}: запущено ${tracks.length} треков`);
      } catch (err) {
        showToast('Ошибка подбора: ' + err);
      } finally {
        btn.disabled = false;
      }
    });
  });
  document.getElementById('w-play-offline')?.addEventListener('click', async () => {
    if (!offlineTracks || offlineTracks.length === 0) return;
    await invoke('play_queue', { tracks: sampleShuffled(offlineTracks), startIndex: 0 });
    showToast(`Запущен оффлайн-микс (${offlineTracks.length} треков)`);
  });

  document.getElementById('home-vk-login')?.addEventListener('click', openVkModal);
  document.getElementById('home-yt-login')?.addEventListener('click', openYtModal);
  bindQuick();
  document.getElementById('btn-my-all')?.addEventListener('click', () => switchView('library'));

  document.getElementById('w-open-last-pl')?.addEventListener('click', async () => {
    if (!lastPlaylist) return;
    openPlaylist(lastPlaylist, () => renderHome());
  });

  document.getElementById('w-play-mix')?.addEventListener('click', async () => {
    const vkPool = sampleShuffled([
      ...(homeCache.vk_my || []),
      ...(homeCache.vk_recs || [])
    ], 35);
    const ytPool = sampleShuffled([
      ...(homeCache.yt_liked || []),
      ...(homeCache.yt_charts || [])
    ], 35);
    // Interleave VK and YT tracks 1:1 and deduplicate
    const seen = new Set();
    const pool = [];
    const maxLen = Math.max(vkPool.length, ytPool.length);
    for (let i = 0; i < maxLen; i++) {
      for (const list of [vkPool, ytPool]) {
        const t = list[i];
        if (!t) continue;
        const key = [t.artist, t.title].map(v => String(v || '').normalize('NFKC').trim().toLowerCase()).join('|');
        if (!seen.has(key)) {
          seen.add(key);
          pool.push(t);
        }
      }
    }
    const finalPool = pool.length > 0 ? pool : sampleShuffled(offlineTracks || []);
    if (finalPool.length === 0) {
      showToast('Нет доступных треков для микса');
      return;
    }
    await invoke('play_queue', { tracks: finalPool, startIndex: 0 });
    showToast(pool.length ? 'Волна запущена' : 'Запущен офлайн-микс');
  });

  contentEl.querySelectorAll('[data-sleep]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const mins = Number(btn.dataset.sleep);
      await invoke('set_sleep_timer', { minutes: mins });
      showToast(mins === 0 ? 'Таймер сна выключен' : `Таймер сна: ${mins} мин`);
      renderHome();
    });
  });

  contentEl.querySelectorAll('.recent-chip').forEach((chip) => {
    chip.addEventListener('click', async () => {
      const idx = Number(chip.dataset.recIdx);
      await invoke('play_queue', { tracks: recentList, startIndex: idx });
    });
  });

  // YouTube Jams shelf interactions
  contentEl.querySelectorAll('.jam-play-btn').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      const pl = ytJams[Number(btn.dataset.jamPlayIdx)];
      if (!pl) return;
      showToast(`Запуск: ${pl.title}...`);
      try {
        const tracks = await invoke('get_playlist_tracks_unified', { playlist: pl });
        if (!tracks || tracks.length === 0) {
          showToast('В джеме не найдено треков');
          return;
        }
        await invoke('play_queue', { tracks, startIndex: 0, playlist: pl });
      } catch (err) {
        showToast('Ошибка: ' + err);
      }
    });
  });

  const mobileHomeTracksEl = contentEl.querySelector('.mobile-home-tracks');
  if (mobileHomeTracksEl) {
    const homeTracks = (mySample.length > 0 ? mySample : (recentList.length > 0 ? recentList : vkRecsSlice)).slice(0, 20);
    bindTrackClicks(mobileHomeTracksEl, homeTracks);
  }

  contentEl.querySelectorAll('.mobile-mix-card[data-mobile-jam], .jam-card').forEach((card) => {
    card.addEventListener('click', async () => {
      const idx = card.dataset.mobileJam ?? card.dataset.jamIdx;
      const pl = ytJams[Number(idx)];
      if (!pl) return;
      openPlaylist(pl, () => renderHome());
    });
  });

  // "Из моей музыки" section
  const myMixGrid = document.getElementById('sec-my-mix-grid');
  if (myMixGrid) {
    bindTrackClicks(myMixGrid, mySample);
    document.getElementById('btn-my-play')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: mySample, startIndex: 0 })
    );
    document.getElementById('btn-my-shuffle')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: sampleShuffled(myPool), startIndex: 0 })
    );
    document.getElementById('btn-my-refresh')?.addEventListener('click', () => {
      mySample = sampleShuffled(myPool, 12);
      myMixGrid.innerHTML = renderRecGrid(mySample);
      bindTrackClicks(myMixGrid, mySample);
    });
  }

  // "Рекомендации VK" section
  const vkRecsEl = document.getElementById('sec-vk-recs');
  if (vkRecsEl) {
    bindTrackClicks(vkRecsEl, vkRecsSlice);
    document.getElementById('btn-vk-play')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: homeCache.vk_recs, startIndex: 0 })
    );
    document.getElementById('btn-vk-shuffle')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: sampleShuffled(homeCache.vk_recs), startIndex: 0 })
    );
  }

  // "Чарты YouTube Music" section
  const chartsListEl = document.getElementById('sec-yt-charts-list');
  if (chartsListEl) {
    bindTrackClicks(chartsListEl, ytCharts.slice(0, 15));
    document.getElementById('btn-charts-play')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: ytCharts, startIndex: 0 })
    );
    document.getElementById('btn-charts-shuffle')?.addEventListener('click', () =>
      invoke('play_queue', { tracks: sampleShuffled(ytCharts), startIndex: 0 })
    );
    const toggleBtn = document.getElementById('btn-charts-toggle');
    toggleBtn?.addEventListener('click', () => {
      chartsExpanded = !chartsExpanded;
      const list = chartsExpanded ? ytCharts : ytCharts.slice(0, 15);
      chartsListEl.innerHTML = renderTrackList(list, '');
      bindTrackClicks(chartsListEl, list);
      toggleBtn.textContent = chartsExpanded ? 'Свернуть' : `Показать все (${ytCharts.length})`;
    });
  }
}

function getSearchHistory() {
  try {
    const raw = localStorage.getItem('scoutdeck_search_history');
    const parsed = JSON.parse(raw || '[]');
    return Array.isArray(parsed) ? parsed.slice(0, 8) : [];
  } catch {
    return [];
  }
}

function pushSearchHistory(query) {
  const q = (query || '').trim();
  if (!q) return;
  const next = [q, ...getSearchHistory().filter((item) => item.toLowerCase() !== q.toLowerCase())].slice(0, 8);
  try {
    localStorage.setItem('scoutdeck_search_history', JSON.stringify(next));
  } catch {}
}

async function renderSearch() {
  const renderId = ++activeRenderSeq;
  const q = searchInput.value.trim();
  if (!q) {
    const hist = getSearchHistory();
    const histHtml = hist.length > 0
      ? `
        <div class="card" style="margin-top:12px;">
          <div style="display:flex; align-items:center; justify-content:space-between; gap:8px; margin-bottom:10px;">
            <span style="font-size:13px; font-weight:600;">Недавние запросы</span>
            <button id="btn-clear-search-hist" type="button" class="secondary-btn" style="padding:4px 10px; font-size:11.5px;">Очистить</button>
          </div>
          <div style="display:flex; gap:8px; flex-wrap:wrap;">
            ${hist.map((item) => `<button type="button" class="pill-action-btn search-hist-chip" data-q="${esc(item)}">${esc(item)}</button>`).join('')}
          </div>
        </div>`
      : '';
    contentEl.innerHTML = `<div class="section-header"><h2>Поиск</h2></div><p class="section-sub">Введите название трека или артиста в строку поиска выше.</p>${histHtml}`;
    contentEl.querySelectorAll('.search-hist-chip').forEach((chip) => {
      chip.addEventListener('click', () => {
        searchInput.value = chip.dataset.q || '';
        renderSearch();
      });
    });
    document.getElementById('btn-clear-search-hist')?.addEventListener('click', () => {
      try { localStorage.removeItem('scoutdeck_search_history'); } catch {}
      renderSearch();
    });
    return;
  }
  pushSearchHistory(q);
  contentEl.innerHTML = `<div class="section-header"><h2>Поиск «${esc(q)}»...</h2></div>`;
  let detailed;
  if (searchArtistMode) {
    try {
      const artistTracks = await invoke('get_artist_tracks', { artistName: q });
      detailed = {
        tracks: artistTracks || [],
        vk_count: (artistTracks || []).filter((t) => t.source === 'vk').length,
        yt_count: (artistTracks || []).filter((t) => t.source === 'yt').length,
        vk_error: null,
        yt_error: null,
      };
    } catch (err) {
      detailed = { tracks: [], vk_count: 0, yt_count: 0, vk_error: null, yt_error: String(err) };
    }
  } else {
    detailed = await invoke('search_all_detailed', { query: q, source: searchFilter });
  }
  if (renderId !== activeRenderSeq) return;
  lastSearchResults = detailed.tracks || [];

  const artistToggleHtml = `<button id="btn-search-artist-mode" type="button" class="pill-action-btn ${searchArtistMode ? 'active' : ''}" style="margin-left:10px;padding:4px 10px;font-size:11.5px;">По артисту</button>`;
  const statusParts = [];
  if (searchFilter === 'all' || searchFilter === 'vk') {
    statusParts.push(detailed.vk_error ? `VK: ошибка` : `VK: ${detailed.vk_count}`);
  }
  if (searchFilter === 'all' || searchFilter === 'yt') {
    statusParts.push(detailed.yt_error ? `YT: ошибка` : `YT: ${detailed.yt_count}`);
  }
  const warningHtml = [
    detailed.vk_error ? `<div class="search-warn-banner">VK Музыка: ${esc(detailed.vk_error)}</div>` : '',
    detailed.yt_error ? `<div class="search-warn-banner">YouTube Music: ${esc(detailed.yt_error)}</div>` : ''
  ].filter(Boolean).join('');

  if (lastSearchResults.length === 0) {
    contentEl.innerHTML = `
      <div class="section-header">
        <div>
          <h2>Результаты: ${esc(q)}</h2>
          <p class="section-sub">${esc(statusParts.join(' · '))} ${artistToggleHtml}</p>
        </div>
      </div>
      ${warningHtml}
      <div class="card" style="margin-top:10px;">
        <p class="section-sub">Ничего не найдено. Попробуйте другой запрос или переключите источник (Все / VK / YouTube).</p>
      </div>`;
    document.getElementById('btn-search-artist-mode')?.addEventListener('click', () => {
      searchArtistMode = !searchArtistMode;
      renderSearch();
    });
    return;
  }

  renderPlaylistView(lastSearchResults, `Результаты: ${q}`, {
    showFilter: false,
    prefixHtml: `${warningHtml}<div class="search-status-row">${esc(statusParts.join(' · '))}${artistToggleHtml}</div>`
  });
  document.getElementById('btn-search-artist-mode')?.addEventListener('click', () => {
    searchArtistMode = !searchArtistMode;
    renderSearch();
  });
}

async function renderLibrary(force = false) {
  const renderId = ++activeRenderSeq;
  contentEl.innerHTML = `<div class="section-header"><h2>Загрузка...</h2></div>`;
  if (!homeCache || force) {
    try {
      const loaded = await invoke('get_home');
      if (renderId !== activeRenderSeq) return;
      homeCache = loaded;
    } catch (error) {
      if (renderId !== activeRenderSeq) return;
      contentEl.innerHTML = `<div class="card pl-empty"><h3>Не удалось загрузить медиатеку</h3><p class="section-sub">${esc(String(error))}</p><div class="library-error-actions"><button id="library-retry" class="primary-btn">Повторить</button><button id="library-settings" class="secondary-btn">Настройки подключения</button></div></div>`;
      document.getElementById('library-retry').onclick = () => renderLibrary(true);
      document.getElementById('library-settings').onclick = () => switchView('settings');
      return;
    }
  }
  updateAuthChips(homeCache.vk_logged_in, homeCache.yt_logged_in);

  let tracks = [];
  if (searchFilter === 'all' || searchFilter === 'vk') tracks = tracks.concat(homeCache.vk_my || []);
  if (searchFilter === 'all' || searchFilter === 'yt') tracks = tracks.concat(homeCache.yt_liked || []);

  if (tracks.length === 0) {
    contentEl.innerHTML = `
      ${mobileMusicSubtabsHtml('library')}
      <div class="card">
        <h3>Моя музыка</h3>
        <p class="section-sub" style="margin:8px 0 14px;">
          ${homeCache.vk_error ? esc(homeCache.vk_error) : 'Войдите в VK Музыку или YouTube Music, чтобы увидеть свою коллекцию.'}
        </p>
        <div style="display:flex; gap:10px; flex-wrap:wrap;">
          ${!homeCache.vk_logged_in ? '<button id="lib-vk-login" class="primary-btn">Войти в VK</button>' : ''}
          ${!homeCache.yt_logged_in ? '<button id="lib-yt-login" class="primary-btn" style="background:#ff3b5c; color:#fff;">Войти в YouTube</button>' : ''}
        </div>
      </div>`;
    bindMobileSubtabs();
    document.getElementById('lib-vk-login')?.addEventListener('click', openVkModal);
    document.getElementById('lib-yt-login')?.addEventListener('click', openYtModal);
    return;
  }

  renderPlaylistView(tracks, 'Моя музыка', {
    prefixHtml: mobileMusicSubtabsHtml('library'),
    onRefresh: () => renderLibrary(true)
  });
}

const SMART_MOODS = [
  { id: 'mix', icon: '✨', title: 'Умный микс', desc: 'Баланс лайков, недавних артистов и свежего' },
  { id: 'energy', icon: '⚡', title: 'Энергия', desc: 'Драйв, фонк, рок, рэп и бодрые ремиксы' },
  { id: 'chill', icon: '☁️', title: 'Чилл', desc: 'Спокойные, мягкие, lo-fi и акустика' },
  { id: 'focus', icon: '🎯', title: 'Фокус', desc: 'Инструментал, OST и фон для работы' },
  { id: 'night', icon: '🌙', title: 'Ночь', desc: 'Синтвейв, ночной город и атмосферный звук' },
  { id: 'workout', icon: '🔥', title: 'Тренировка', desc: 'Высокий темп, бас и ритмичный кач' },
  { id: 'party', icon: '🎉', title: 'Вечеринка', desc: 'Танцевальные хиты, клуб и грув' },
  { id: 'nostalgia', icon: '📼', title: 'Ностальгия', desc: 'Классика, ретро и любимые проверенные' }
];

let modalStackCounter = 0;

function createOverlayModal(title, bodyHtml, onClose = null) {
  modalStackCounter += 1;
  const wrap = document.createElement('div');
  wrap.className = 'sd-modal-backdrop';
  wrap.style.zIndex = String(1200 + modalStackCounter);
  wrap.innerHTML = `
    <div class="sd-modal-dialog" role="dialog" aria-modal="true" aria-label="${esc(title)}">
      <div class="sd-modal-head">
        <h3>${esc(title)}</h3>
        <button type="button" class="glass-icon-btn sd-modal-close" aria-label="Закрыть">✕</button>
      </div>
      <div class="sd-modal-body">${bodyHtml}</div>
    </div>
  `;
  const close = () => {
    wrap.remove();
    onClose?.();
  };
  wrap.addEventListener('click', (e) => {
    if (e.target === wrap) close();
  });
  wrap.querySelector('.sd-modal-close')?.addEventListener('click', close);
  document.body.appendChild(wrap);
  return { el: wrap, close };
}

async function gatherAllTrackPool() {
  if (!homeCache) {
    homeCache = await invoke('get_home').catch(() => null);
  }
  const [recentList, offlineTracks, localPls] = await Promise.all([
    invoke('get_recent').catch(() => []),
    invoke('get_offline_tracks').catch(() => []),
    invoke('get_local_playlists').catch(() => [])
  ]);
  const pool = [
    ...(homeCache?.vk_my || []),
    ...(homeCache?.vk_recs || []),
    ...(homeCache?.yt_liked || []),
    ...(homeCache?.yt_charts || []),
    ...(recentList || []),
    ...(offlineTracks || []),
    ...((localPls || []).flatMap((p) => p.tracks || []))
  ];
  return pool;
}

function openSmartMixModal() {
  let selectedMood = 'mix';
  let selectedSource = 'all';
  let selectedLimit = 30;
  let selectedNovelty = 'mix';
  try {
    const saved = localStorage.getItem('scoutdeck_home_novelty');
    if (saved && ['new', 'mix', 'familiar'].includes(saved)) selectedNovelty = saved;
  } catch {}

  const { el, close } = createOverlayModal(
    'Умный авто-плейлист',
    `
      <p class="section-sub" style="margin-bottom:12px;">Подбирает треки по настроению, вашим артистам и реальному поиску новинок на YouTube.</p>
      <div class="smart-mood-grid">
        ${SMART_MOODS.map((m) => `
          <button type="button" class="smart-mood-card ${m.id === selectedMood ? 'active' : ''}" data-mood="${m.id}">
            <span class="smart-mood-icon">${m.icon}</span>
            <span class="smart-mood-title">${esc(m.title)}</span>
            <span class="smart-mood-desc">${esc(m.desc)}</span>
          </button>
        `).join('')}
      </div>
      <div class="smart-controls-row">
        <div class="seg-group" id="smart-novelty-group">
          <button type="button" class="seg-btn ${selectedNovelty === 'new' ? 'active' : ''}" data-novelty="new">Новое</button>
          <button type="button" class="seg-btn ${selectedNovelty === 'mix' ? 'active' : ''}" data-novelty="mix">Микс</button>
          <button type="button" class="seg-btn ${selectedNovelty === 'familiar' ? 'active' : ''}" data-novelty="familiar">Знакомое</button>
        </div>
        <div class="seg-group" id="smart-source-group">
          <button type="button" class="seg-btn active" data-src="all">VK + YT</button>
          <button type="button" class="seg-btn" data-src="vk">Только VK</button>
          <button type="button" class="seg-btn" data-src="yt">Только YT</button>
        </div>
        <div class="seg-group" id="smart-limit-group">
          ${[15, 25, 40, 60].map((n) => `<button type="button" class="seg-btn ${n === selectedLimit ? 'active' : ''}" data-lim="${n}">${n}</button>`).join('')}
        </div>
      </div>
      <div style="display:flex; gap:8px; margin-top:14px; flex-wrap:wrap;">
        <button type="button" id="smart-run-btn" class="primary-btn" style="flex:1;">▶ Собрать и слушать</button>
        <button type="button" id="smart-save-btn" class="secondary-btn">Сохранить как плейлист</button>
      </div>
    `
  );

  el.querySelectorAll('.smart-mood-card').forEach((btn) => {
    btn.addEventListener('click', () => {
      selectedMood = btn.dataset.mood;
      el.querySelectorAll('.smart-mood-card').forEach((b) => b.classList.toggle('active', b === btn));
    });
  });
  el.querySelectorAll('#smart-novelty-group .seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      selectedNovelty = btn.dataset.novelty;
      try { localStorage.setItem('scoutdeck_home_novelty', selectedNovelty); } catch {}
      el.querySelectorAll('#smart-novelty-group .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
    });
  });
  el.querySelectorAll('#smart-source-group .seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      selectedSource = btn.dataset.src;
      el.querySelectorAll('#smart-source-group .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
    });
  });
  el.querySelectorAll('#smart-limit-group .seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      selectedLimit = Number(btn.dataset.lim);
      el.querySelectorAll('#smart-limit-group .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
    });
  });

  const generate = async () => {
    const pool = await gatherAllTrackPool();
    if (!pool.length && selectedNovelty === 'familiar') {
      showToast('Нет треков для подбора — войдите в VK/YT или добавьте оффлайн');
      return [];
    }
    return invoke('generate_smart_playlist', {
      pool,
      mood: selectedMood,
      limit: selectedLimit,
      source: selectedSource,
      novelty: selectedNovelty
    });
  };

  el.querySelector('#smart-run-btn')?.addEventListener('click', async () => {
    const moodObj = SMART_MOODS.find((m) => m.id === selectedMood) || SMART_MOODS[0];
    const tracks = await generate();
    if (!tracks.length) return;
    close();
    await invoke('play_queue', { tracks, startIndex: 0 });
    showToast(`${moodObj.icon} ${moodObj.title}: запущено ${tracks.length} треков`);
  });

  el.querySelector('#smart-save-btn')?.addEventListener('click', async () => {
    const moodObj = SMART_MOODS.find((m) => m.id === selectedMood) || SMART_MOODS[0];
    const tracks = await generate();
    if (!tracks.length) return;
    try {
      await invoke('create_local_playlist', {
        title: `${moodObj.icon} ${moodObj.title}`,
        description: `Умный авто-плейлист (${selectedSource.toUpperCase()}, ${tracks.length} треков)`,
        coverUrl: tracks.find((t) => t.cover_url)?.cover_url || null,
        mood: selectedMood,
        tracks
      });
      close();
      showToast(`Сохранён умный плейлист «${moodObj.title}»`);
      if (currentView === 'playlists') renderPlaylists();
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
}

function openCoverPickerModal(initialQuery, onSelect) {
  const { el, close } = createOverlayModal(
    'Выбор обложки',
    `
      <div style="display:flex; gap:8px; margin-bottom:10px; flex-wrap:wrap;">
        <input id="cov-search-input" class="text-input" type="text" style="flex:1; min-width:180px;" placeholder="Поиск обложки (альбом, артист, настроение)..." value="${esc(initialQuery || '')}" />
        <button id="cov-search-btn" type="button" class="primary-btn">Найти</button>
      </div>
      <div style="display:flex; gap:8px; margin-bottom:12px; flex-wrap:wrap;">
        <input id="cov-url-input" class="text-input" type="text" style="flex:1; min-width:180px;" placeholder="Или вставьте прямую ссылку на картинку..." />
        <button id="cov-url-apply" type="button" class="secondary-btn">Применить</button>
        <label class="secondary-btn" style="display:inline-flex; align-items:center; cursor:pointer;">
          С диска
          <input id="cov-file-input" type="file" accept="image/*" style="display:none;" />
        </label>
      </div>
      <div id="cov-results-grid" class="cover-search-grid">
        <p class="section-sub">Введите запрос и нажмите «Найти» для подбора обложек 600×600.</p>
      </div>
    `
  );

  const grid = el.querySelector('#cov-results-grid');
  const searchIn = el.querySelector('#cov-search-input');

  const runSearch = async () => {
    const q = searchIn.value.trim();
    if (!q) return;
    grid.innerHTML = `<p class="section-sub">Ищу обложки «${esc(q)}»...</p>`;
    try {
      const items = await invoke('search_covers', { query: q });
      if (!items || items.length === 0) {
        grid.innerHTML = `<p class="section-sub">Ничего не найдено. Попробуйте другой запрос.</p>`;
        return;
      }
      grid.innerHTML = items.map((c, i) => `
        <button type="button" class="cover-pick-tile" data-cov-idx="${i}" title="${esc(c.artist)} — ${esc(c.title)}">
          <img src="${esc(c.url)}" alt="" loading="lazy" />
          <span>${esc(c.title || c.artist)}</span>
        </button>
      `).join('');
      grid.querySelectorAll('.cover-pick-tile').forEach((tile) => {
        tile.addEventListener('click', async () => {
          const chosen = items[Number(tile.dataset.covIdx)];
          if (chosen) {
            await onSelect(chosen.url);
            close();
          }
        });
      });
    } catch (err) {
      grid.innerHTML = `<p class="section-sub">Ошибка поиска: ${esc(err)}</p>`;
    }
  };

  el.querySelector('#cov-search-btn')?.addEventListener('click', runSearch);
  searchIn?.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') runSearch();
  });
  el.querySelector('#cov-url-apply')?.addEventListener('click', async () => {
    const u = el.querySelector('#cov-url-input')?.value.trim();
    if (!u) return;
    if (!/^(https?:\/\/|data:image\/)/i.test(u)) {
      showToast('Укажите корректную ссылку https://, http:// или изображение');
      return;
    }
    try {
      await onSelect(u);
      close();
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
  el.querySelector('#cov-file-input')?.addEventListener('change', (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = async () => {
      if (typeof reader.result === 'string') {
        await onSelect(reader.result);
        close();
      }
    };
    reader.readAsDataURL(file);
  });

  if (initialQuery) runSearch();
}

function confirmPlaylistAction(title, detail, action) {
  const { el, close } = createOverlayModal(title, `
    <p class="pl-confirm-detail">${esc(detail)}</p>
    <div class="home-section-actions">
      <button class="secondary-btn" data-cancel>Отмена</button>
      <button class="primary-btn" data-confirm>Убрать</button>
    </div>`);
  el.querySelector('[data-cancel]').onclick = close;
  el.querySelector('[data-confirm]').onclick = async e => {
    const btn = e.currentTarget;
    btn.disabled = true;
    try { await action(); close(); }
    catch (err) { btn.disabled = false; showToast(String(err)); }
  };
}

function localDescriptor(pl) {
  return {
    id: pl.id, title: pl.title, source: pl.id === 'local_yt_liked' ? 'yt' : 'vk',
    access_key: 'local', subtitle: pl.description || '', cover_url: pl.cover_url,
    track_count: pl.tracks.length, owner_id: null
  };
}

function openLocalPlaylist(pl, onBack) {
  activeRenderSeq++;
  renderPlaylistView(pl.tracks, pl.title, { playlist: localDescriptor(pl), onBack });
}

async function openPlaylist(playlist, onBack) {
  const seq = ++activeRenderSeq;
  contentEl.innerHTML = `<button class="pill-action-btn">← Назад</button><h2 class="pl-confirm-detail">${esc(playlist.title)}</h2><p class="section-sub">Загружаем треки…</p>`;
  contentEl.querySelector('button').onclick = onBack;
  try {
    const tracks = await invoke('get_playlist_tracks_unified', { playlist });
    if (seq !== activeRenderSeq) return;
    if (!tracks.length && playlist.access_key !== 'local') throw new Error('Плейлист пуст или недоступен');
    renderPlaylistView(tracks, playlist.title, { playlist, onBack });
  } catch (err) {
    if (seq !== activeRenderSeq) return;
    contentEl.querySelector('p').textContent = String(err);
    const retry = document.createElement('button');
    retry.className = 'secondary-btn';
    retry.textContent = 'Повторить';
    retry.onclick = () => openPlaylist(playlist, onBack);
    contentEl.append(retry);
  }
}

async function openPlaylistPicker(track) {
  const { el, close } = createOverlayModal('Добавить в плейлист', `
    <p class="pl-confirm-detail">${esc(track.artist)} · ${esc(track.title)}</p>
    <div class="pl-picker"><button class="primary-btn" data-new>＋ Новый плейлист</button>
    <div class="pl-picker" data-lists>Загрузка…</div>
    <button class="secondary-btn" data-yt>Сохранить в YouTube · ScoutDeck Saved</button></div>`);
  el.querySelector('[data-new]').onclick = () => { close(); openCreatePlaylistModal({ tracks: [track] }); };
  el.querySelector('[data-yt]').onclick = async e => {
    const btn = e.currentTarget;
    btn.disabled = true;
    try {
      const res = await invoke('save_track_to_yt_playlist', { track });
      close();
      showToast(`Сохранено в «${res.playlist_title}»: ${res.matched_title}`);
    } catch (err) { btn.disabled = false; showToast(String(err)); }
  };
  const host = el.querySelector('[data-lists]');
  try {
    const lists = (await invoke('get_local_playlists')).filter(p => p.id !== 'local_yt_liked');
    host.innerHTML = lists.map((pl, i) => {
      const exists = pl.tracks.some(t => t.source === track.source && t.id === track.id);
      return `<button class="secondary-btn" data-list="${i}" ${exists ? 'disabled' : ''}>
        <span>${esc(pl.title)}</span><small>${exists ? '✓ Уже добавлено' : pl.tracks.length + ' треков'}</small></button>`;
    }).join('');
    host.querySelectorAll('[data-list]').forEach(btn => btn.onclick = async () => {
      const pl = lists[Number(btn.dataset.list)];
      btn.disabled = true;
      try {
        const updated = await invoke('add_track_to_local_playlist', { id: pl.id, track });
        if (!updated) throw new Error('Плейлист больше не существует');
        close();
        showToast(`Добавлено в «${pl.title}»`);
        if (document.getElementById('pl-collection')) renderPlaylists();
        else if (document.querySelector('.overview-grid')) renderHome();
      } catch (err) { btn.disabled = false; showToast(String(err)); }
    });
  } catch (err) { host.textContent = String(err); }
}

function openCreatePlaylistModal({ tracks = [], title: initialTitle = '', edit = null, onSaved = null } = {}) {
  let chosenCover = edit?.cover_url || '';
  const { el, close } = createOverlayModal(
    edit ? 'Изменить плейлист' : 'Новый плейлист',
    `
      <div style="display:flex; gap:12px; align-items:flex-start; flex-wrap:wrap;">
        <button type="button" id="cp-cover-btn" class="cp-cover-preview" title="Выбрать обложку">
          <span>+ Обложка</span>
        </button>
        <div style="flex:1; min-width:200px; display:flex; flex-direction:column; gap:8px;">
          <input id="cp-title-input" class="text-input" type="text" placeholder="Название или Папка / Название" value="${esc(edit?.title || initialTitle)}" />
          <input id="cp-desc-input" class="text-input" type="text" placeholder="Описание (необязательно)" value="${esc(edit?.subtitle)}" />
          <button type="button" id="cp-search-cover-btn" class="secondary-btn" style="align-self:flex-start;">🔍 Найти обложку</button>
        </div>
      </div>
      <div style="display:flex; justify-content:flex-end; gap:8px; margin-top:14px;">
        <button type="button" id="cp-submit-btn" class="primary-btn">${edit ? 'Сохранить' : tracks.length ? `Создать · ${tracks.length} треков` : 'Создать'}</button>
      </div>
    `
  );

  if (chosenCover) el.querySelector('#cp-cover-btn').innerHTML = `<img src="${esc(chosenCover)}" alt="" />`;
  el.querySelector('#cp-title-input').focus();
  el.querySelector('#cp-title-input').onkeydown = e => {
    if (e.key === 'Enter') el.querySelector('#cp-submit-btn').click();
  };
  const pickCover = () => {
    const hint = el.querySelector('#cp-title-input')?.value.trim() || '';
    openCoverPickerModal(hint, (url) => {
      chosenCover = url;
      const preview = el.querySelector('#cp-cover-btn');
      if (preview) preview.innerHTML = `<img src="${esc(url)}" alt="" />`;
    });
  };
  el.querySelector('#cp-cover-btn')?.addEventListener('click', pickCover);
  el.querySelector('#cp-search-cover-btn')?.addEventListener('click', pickCover);

  el.querySelector('#cp-submit-btn')?.addEventListener('click', async () => {
    const title = el.querySelector('#cp-title-input')?.value.trim();
    const desc = el.querySelector('#cp-desc-input')?.value.trim();
    if (!title) {
      showToast('Введите название плейлиста');
      return;
    }
    const submit = el.querySelector('#cp-submit-btn');
    submit.disabled = true;
    try {
      const fields = { title, description: desc || '', coverUrl: chosenCover || null };
      const pl = edit
        ? await invoke('update_local_playlist_meta', { id: edit.id, ...fields })
        : await invoke('create_local_playlist', { ...fields, mood: null, tracks });
      if (!pl) throw new Error('Плейлист больше не существует');
      close();
      showToast(`Плейлист «${title}» ${edit ? 'обновлён' : 'создан'}`);
      if (onSaved) onSaved(pl);
      else if (document.getElementById('pl-collection')) openLocalPlaylist(pl, () => renderPlaylists());
      else if (document.querySelector('.overview-grid')) renderHome();
    } catch (err) {
      submit.disabled = false;
      showToast('Ошибка: ' + err);
    }
  });
}

function playlistKey(pl) {
  return `${pl.source}:${pl.owner_id ?? ''}:${pl.id}`;
}

async function renderPlaylists(query = '') {
  const renderId = ++activeRenderSeq;
  contentEl.scrollTop = 0;
  const source = searchFilter;
  contentEl.innerHTML = `${mobileMusicSubtabsHtml('playlists')}
    <div id="pl-collection">
      <div class="home-section-head overview-heading">
        <h2>Плейлисты</h2>
        <div class="home-section-actions">
          <button id="btn-create-local-pl" type="button" class="primary-btn">＋ Новый плейлист</button>
          <button id="btn-open-smart-mix" type="button" class="secondary-btn">Умный микс</button>
        </div>
      </div>
      <div class="pl-toolbar">
        <input id="pl-search" class="text-input" type="search" aria-label="Поиск плейлистов" placeholder="Найти плейлист или папку" />
        <button id="pl-import" class="secondary-btn" aria-expanded="false">Импорт из YouTube</button>
      </div>
      <form class="pl-toolbar hidden" id="pl-import-form">
        <input id="yt-playlist-url" class="text-input" aria-label="Ссылка на плейлист YouTube" placeholder="Ссылка или ID плейлиста YouTube" required />
        <button id="btn-import-yt-pl" type="submit" class="primary-btn">Добавить</button>
      </form>
      <div id="pl-local"></div>
      <div id="pl-online"></div>
      <div id="pl-vk"></div>
      <div id="pl-yt"></div>
    </div>`;
  bindMobileSubtabs();
  const root = document.getElementById('pl-collection');
  const search = root.querySelector('#pl-search');
  search.value = query;
  const back = () => renderPlaylists(search.value);
  const current = () => root.isConnected && renderId === activeRenderSeq;
  const importForm = root.querySelector('#pl-import-form');
  root.querySelector('#pl-import').onclick = e => {
    const hidden = importForm.classList.toggle('hidden');
    e.currentTarget.setAttribute('aria-expanded', String(!hidden));
    if (!hidden) importForm.querySelector('input').focus();
  };
  root.querySelector('#btn-create-local-pl').onclick = () => openCreatePlaylistModal();
  root.querySelector('#btn-open-smart-mix').onclick = openSmartMixModal;
  importForm.onsubmit = async e => {
    e.preventDefault();
    const urlOrId = importForm.querySelector('input').value.trim();
    const btn = importForm.querySelector('button');
    if (!urlOrId || btn.disabled) return;
    btn.disabled = true;
    btn.textContent = 'Загрузка…';
    try {
      const pl = await invoke('add_custom_yt_playlist', { urlOrId });
      if (current()) openPlaylist(pl, () => renderPlaylists());
    } catch (err) {
      showToast(String(err));
    } finally {
      btn.disabled = false;
      btn.textContent = 'Добавить';
    }
  };

  const covers = invoke('get_playlist_cover_overrides').catch(() => ({}));
  async function section(id, heading, request, local = false) {
    const host = root.querySelector(id);
    host.innerHTML = `<p class="section-sub">${heading} · Загрузка…</p>`;
    let playlists;
    try {
      const [items, overrides] = await Promise.all([request, covers]);
      if (!current()) return;
      playlists = items.map(item => {
        if (local) return localDescriptor(item);
        const cover_url = overrides[playlistKey(item)] || overrides[item.id] || item.cover_url;
        return { ...item, cover_url };
      }).filter(p => local || source === 'all' || source === p.source);
    } catch (err) {
      if (!current()) return;
      host.innerHTML = `<p class="section-sub">${heading} · ${esc(String(err))}</p><button class="pill-action-btn">Повторить</button>`;
      host.querySelector('button').onclick = back;
      return;
    }
    const storageKey = id === '#pl-online' ? 'remote' : id.slice(1);
    const allRenderedPlaylists = [];
    const renderPlGrid = (list) =>
      list
        .map((p) => {
          const globalIdx = allRenderedPlaylists.length;
          allRenderedPlaylists.push(p);
          const isLocal = p.access_key === 'local';
          const isRemovable = p.access_key === 'custom' || (isLocal && p.id !== 'local_yt_liked');
          const badgeCls = isLocal ? 'local' : (p.source === 'vk' ? 'vk' : 'yt');
          const badgeTxt = isLocal ? (p.id === 'local_yt_liked' ? 'YT ❤️' : 'MIX') : (p.source === 'vk' ? 'VK' : 'YT');
          return `
            <div class="playlist-card" data-pl-idx="${globalIdx}" tabindex="0" title="${esc(p.title)}">
              <span class="pl-source-badge ${badgeCls}">${badgeTxt}</span>
              <button class="glass-icon-btn pl-cover-edit-btn" data-pl-id="${esc(p.id)}" data-pl-title="${esc(p.title)}" data-pl-local="${isLocal ? '1' : '0'}" title="Сменить обложку" aria-label="Сменить обложку">🖼</button>
              ${isRemovable ? `<button class="glass-icon-btn pl-remove-btn" data-pl-id="${esc(p.id)}" data-pl-local="${isLocal ? '1' : '0'}" title="Удалить плейлист" aria-label="Удалить плейлист">✕</button>` : ''}
              ${p.cover_url
                ? `<img class="playlist-cover" src="${esc(p.cover_url)}" alt="" loading="lazy" />`
                : `<div class="playlist-cover playlist-cover-empty">♪</div>`}
              <div class="playlist-title">${esc(p.leafTitle || p.title)}</div>
              <div class="playlist-sub">${isLocal ? p.track_count + ' треков' : esc(p.subtitle)}</div>
              <button type="button" class="pl-play" title="Слушать по порядку" aria-label="Слушать ${esc(p.title)}">▶</button>
            </div>`;
        })
        .join('');

    const renderFolderedGrid = (list, storagePrefix) => {
      const folders = new Map();
      const loose = [];
      for (const p of list) {
        const rawTitle = String(p.title || '');
        const sepIdx = storagePrefix === 'local' ? rawTitle.indexOf('/') : rawTitle.indexOf(' / ');
        if (sepIdx > 0 && sepIdx < rawTitle.length - 1) {
          const folderName = rawTitle.slice(0, sepIdx).trim();
          const leafTitle = rawTitle.slice(sepIdx + (storagePrefix === 'local' ? 1 : 3)).trim();
          if (folderName && leafTitle) {
            if (!folders.has(folderName)) folders.set(folderName, []);
            folders.get(folderName).push({ ...p, leafTitle });
            continue;
          }
        }
        loose.push(p);
      }
      if (folders.size === 0) {
        return `<div class="playlist-grid">${renderPlGrid(list)}</div>`;
      }
      let collapsedSet = {};
      try {
        collapsedSet = JSON.parse(localStorage.getItem('sd_collapsed_pl_folders') || '{}') || {};
      } catch (_) {}
      const folderHtml = Array.from(folders.entries())
        .map(([folderName, items]) => {
          const fKey = `${storagePrefix}:${folderName}`;
          const isOpen = !collapsedSet[fKey];
          return `
            <details class="pl-folder-group" data-folder-key="${esc(fKey)}"${isOpen ? ' open' : ''}>
              <summary class="pl-folder-summary">
                <span class="pl-folder-icon">▸</span>
                <span class="pl-folder-name">${esc(folderName)}</span>
                <span class="pl-folder-count">${items.length}</span>
              </summary>
              <div class="playlist-grid pl-folder-grid">${renderPlGrid(items)}</div>
            </details>`;
        })
        .join('');
      const looseHtml = loose.length > 0 ? `<div class="playlist-grid" style="margin-top:10px;">${renderPlGrid(loose)}</div>` : '';
      return folderHtml + looseHtml;
    };

    const draw = () => {
      const q = search.value.trim().toLowerCase();
      const matches = playlists.filter(pl => `${pl.title} ${pl.subtitle}`.toLowerCase().includes(q));
      allRenderedPlaylists.length = 0;
      if (!matches.length) {
        const hint = q ? 'Совпадений нет' : local
          ? 'Создайте плейлист или сохраните очередь. Треки VK и YouTube можно объединять.'
          : 'Список пуст или сервис недоступен';
        host.innerHTML = local || id === '#pl-online'
          ? `<p class="section-sub">${heading} · ${hint}</p>` : '';
        return;
      }
      host.innerHTML = `<div class="section-header"><h3>${heading} · ${matches.length}</h3></div>` +
        (q ? `<div class="playlist-grid">${renderPlGrid(matches)}</div>`
          : renderFolderedGrid(matches, local ? 'local' : storageKey));
      host.querySelectorAll('.pl-folder-group').forEach(det => {
        det.addEventListener('toggle', () => {
          if (!det.isConnected) return;
          try {
            const map = JSON.parse(localStorage.getItem('sd_collapsed_pl_folders') || '{}') || {};
            if (det.open) delete map[det.dataset.folderKey];
            else map[det.dataset.folderKey] = 1;
            localStorage.setItem('sd_collapsed_pl_folders', JSON.stringify(map));
          } catch {}
        });
      });
    };
    search.addEventListener('input', draw);
    draw();
    host.onkeydown = e => {
      if (e.target.matches('.playlist-card') && ['Enter', ' '].includes(e.key)) {
        e.preventDefault();
        e.target.click();
      }
    };
    host.onclick = async e => {
      const card = e.target.closest('[data-pl-idx]');
      if (!card) return;
      const { leafTitle, ...pl } = allRenderedPlaylists[Number(card.dataset.plIdx)];
      if (e.target.closest('.pl-cover-edit-btn')) {
        openCoverPickerModal(pl.title, async coverUrl => {
          try {
            if (local) await invoke('update_local_playlist_meta', { id: pl.id, coverUrl });
            else await invoke('set_playlist_cover_override', { playlistId: playlistKey(pl), coverUrl });
            if (current()) back();
          } catch (err) { showToast(String(err)); }
        });
      } else if (e.target.closest('.pl-remove-btn')) {
        confirmPlaylistAction(local ? 'Удалить локальный плейлист?' : 'Убрать из коллекции?', pl.title, async () => {
          if (local) await invoke('delete_local_playlist', { id: pl.id });
          else await invoke('remove_custom_yt_playlist', { playlistId: pl.id });
          if (current()) back();
        });
      } else if (e.target.closest('.pl-play')) {
        const btn = card.querySelector('.pl-play');
        if (btn.disabled) return;
        btn.disabled = true;
        btn.textContent = '…';
        try {
          const tracks = await invoke('get_playlist_tracks_unified', { playlist: pl });
          if (!current() || !card.isConnected) return;
          if (!tracks.length) return showToast('Плейлист пуст или недоступен');
          await invoke('play_queue', { tracks, startIndex: 0, playlist: pl, shuffle: false });
        } catch (err) { showToast(String(err)); }
        finally { btn.disabled = false; btn.textContent = '▶'; }
      } else {
        openPlaylist(pl, back);
      }
    };
  }
  await Promise.all([
    section('#pl-local', 'На этом устройстве', invoke('get_local_playlists'), true),
    section('#pl-online', 'Моя коллекция', invoke('get_all_playlists')),
    source !== 'yt' && section('#pl-vk', 'Подборки VK', invoke('get_vk_selections')),
    source !== 'vk' && section('#pl-yt', 'Подборки YouTube', invoke('get_yt_selections'))
  ]);
}

function renderQueue() {
  activeRenderSeq++;
  const q = playerSnapshot?.queue || [];
  if (q.length === 0) {
    contentEl.innerHTML = `
      <div class="section-header"><h2>Очередь воспроизведения</h2></div>
      <div class="card empty-state" style="text-align:left;">
        <p style="font-weight:600; color:var(--text); margin-bottom:6px;">Очередь сейчас пуста</p>
        <p class="section-sub" style="margin-bottom:14px;">Запустите любой трек на вкладке «Обзор» или найдите через поиск, чтобы наполнить очередь.</p>
        <div style="display:flex; gap:8px; flex-wrap:wrap;">
          <button id="q-go-home" type="button" class="primary-btn">Перейти в Обзор</button>
          <button id="q-go-search" type="button" class="secondary-btn">Открыть Поиск</button>
        </div>
      </div>
    `;
    document.getElementById('q-go-home')?.addEventListener('click', () => switchView('home'));
    document.getElementById('q-go-search')?.addEventListener('click', () => {
      switchView('search');
      searchInput?.focus();
    });
    return;
  }
  const totalSec = q.reduce((acc, t) => acc + (Number(t.duration) || 0), 0);
  const totalMins = Math.floor(totalSec / 60);
  const hasActive = Boolean(playerSnapshot?.current_track);
  const summaryHtml = `
    <div class="queue-summary-bar">
      <div class="queue-summary-stats">
        <span>Треков: <strong>${q.length}</strong></span>
        ${totalSec > 0 ? `<span>·</span><span>Длительность: <strong>${totalMins} мин</strong></span>` : ''}
      </div>
      <div class="queue-summary-actions">
        ${hasActive ? '<button id="q-scroll-active" type="button" class="secondary-btn" style="padding:5px 10px; font-size:12px;">К текущему</button>' : ''}
        <button id="q-save-pl" type="button" class="pill-action-btn">Сохранить как плейлист</button>
        <button id="q-clear-queue" type="button" class="secondary-btn" style="padding:5px 10px; font-size:12px;">${hasActive ? 'Очистить кроме текущего' : 'Очистить очередь'}</button>
      </div>
    </div>
  `;
  contentEl.innerHTML = `<div class="section-header"><h2>Очередь воспроизведения</h2></div>${summaryHtml}${renderTrackList(q, null, { isQueue: true })}`;
  bindTrackClicks(contentEl, q);
  document.getElementById('q-save-pl').onclick = () => openCreatePlaylistModal({ tracks: q });

  // Drag-and-drop reordering in queue
  let dragFromIdx = null;
  contentEl.querySelectorAll('.track-row.queue-draggable').forEach((row) => {
    row.addEventListener('dragstart', (e) => {
      dragFromIdx = Number(row.dataset.idx);
      row.classList.add('is-dragging');
      if (e.dataTransfer) {
        e.dataTransfer.effectAllowed = 'move';
        e.dataTransfer.setData('text/plain', String(dragFromIdx));
      }
    });
    row.addEventListener('dragover', (e) => {
      if (dragFromIdx === null) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
      const overIdx = Number(row.dataset.idx);
      row.classList.toggle('drag-over-top', overIdx < dragFromIdx);
      row.classList.toggle('drag-over-bottom', overIdx > dragFromIdx);
    });
    row.addEventListener('dragleave', () => {
      row.classList.remove('drag-over-top', 'drag-over-bottom');
    });
    row.addEventListener('drop', async (e) => {
      e.preventDefault();
      row.classList.remove('drag-over-top', 'drag-over-bottom');
      const toIdx = Number(row.dataset.idx);
      const fromIdx = dragFromIdx;
      dragFromIdx = null;
      if (fromIdx === null || Number.isNaN(toIdx) || fromIdx === toIdx) return;
      try {
        await invoke('reorder_queue', { from: fromIdx, to: toIdx });
        renderQueue();
      } catch (err) {
        showToast('Ошибка перемещения: ' + err);
      }
    });
    row.addEventListener('dragend', () => {
      dragFromIdx = null;
      contentEl.querySelectorAll('.track-row.queue-draggable').forEach((r) => {
        r.classList.remove('is-dragging', 'drag-over-top', 'drag-over-bottom');
      });
    });
  });

  document.getElementById('q-scroll-active')?.addEventListener('click', () => {
    const activeRow = contentEl.querySelector('.track-row.active');
    if (activeRow) {
      activeRow.scrollIntoView({ behavior: 'smooth', block: 'center' });
    } else {
      showToast('Текущий трек не найден в списке');
    }
  });

  document.getElementById('q-clear-queue')?.addEventListener('click', async () => {
    try {
      await invoke('clear_queue', { keepCurrent: hasActive });
      showToast(hasActive ? 'Очередь очищена (текущий трек оставлен)' : 'Очередь очищена');
      renderQueue();
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });
}

async function renderOffline() {
  const renderId = ++activeRenderSeq;
  contentEl.innerHTML = '<div class="empty-state">Загружаю оффлайн-библиотеку...</div>';
  try {
    const [tracks, playlists, stats, offlineDir] = await Promise.all([
      invoke('get_offline_tracks'),
      invoke('get_offline_playlists').catch(() => []),
      invoke('get_audio_cache_stats').catch(() => ({ count: 0, total_bytes: 0 })),
      invoke('get_offline_dir').catch(() => '')
    ]);
    if (renderId !== activeRenderSeq) return;

    const mb = ((stats.total_bytes || 0) / (1024 * 1024)).toFixed(1);
    const hasAnything = (tracks && tracks.length > 0) || (playlists && playlists.length > 0);

    if (!hasAnything) {
      contentEl.innerHTML = `
        ${mobileMusicSubtabsHtml('offline')}
        <div class="card">
          <div style="display:flex; justify-content:space-between; align-items:center; gap:10px; flex-wrap:wrap; margin-bottom:8px;">
            <h3 style="margin:0;">Оффлайн-библиотека</h3>
            <div style="display:flex; gap:8px;">
              ${!isAndroidEnv ? '<button id="off-open-dir" class="pill-action-btn">📂 Открыть папку</button>' : ''}
              <button id="off-open-dl" class="pill-action-btn">⬇ Загрузки</button>
            </div>
          </div>
          <p class="section-sub">Пока нет сохранённых треков и плейлистов. Нажмите кнопку сохранения на любом треке, чтобы слушать без интернета.</p>
          ${!isAndroidEnv && offlineDir ? `<p class="section-sub" style="margin-top:6px;">Папка: <code>${esc(offlineDir)}</code></p>` : ''}
        </div>`;
      bindMobileSubtabs();
      document.getElementById('off-open-dir')?.addEventListener('click', () => invoke('open_offline_folder').catch((e) => showToast(e)));
      document.getElementById('off-open-dl')?.addEventListener('click', () => openDownloadsModal());
      return;
    }

    const playlistsHtml = playlists.length > 0
      ? `
        <div class="home-section" style="margin-bottom:20px;">
          <div class="home-section-head">
            <h3>Сохранённые плейлисты (${playlists.length})</h3>
          </div>
          <div class="playlist-grid">
            ${playlists.map((item, idx) => {
              const p = item.playlist;
              const cover = p.cover_url
                ? `<img src="${esc(p.cover_url)}" alt="" loading="lazy" />`
                : `<div class="pl-placeholder">♫</div>`;
              return `
                <div class="playlist-card" data-off-pl="${idx}" style="position:relative;">
                  <button class="glass-icon-btn off-pl-del" data-off-pl-id="${esc(p.id)}" title="Убрать плейлист из оффлайна" style="position:absolute; top:8px; right:8px; width:26px; height:26px; z-index:2;">✕</button>
                  <div class="playlist-cover">${cover}</div>
                  <div class="playlist-title">${esc(p.title)}</div>
                  <div class="playlist-sub">${item.tracks.length} треков</div>
                </div>`;
            }).join('')}
          </div>
        </div>`
      : '';

    contentEl.innerHTML = `
      ${mobileMusicSubtabsHtml('offline')}
      <div class="home-section-head" style="margin-bottom:14px;">
        <div>
          <h2 style="margin:0;">Оффлайн-библиотека</h2>
          <p class="section-sub">${tracks.length} треков · ${playlists.length} плейлистов · ${mb} МБ${!isAndroidEnv && offlineDir ? ` · <code>${esc(offlineDir)}</code>` : ''}</p>
        </div>
        <div class="home-section-actions">
          ${!isAndroidEnv ? '<button id="off-open-dir" class="pill-action-btn">📂 Открыть папку</button>' : ''}
          <button id="off-open-dl" class="pill-action-btn">⬇ Загрузки</button>
          <button id="off-refresh" class="pill-action-btn">↻ Обновить</button>
        </div>
      </div>
      ${playlistsHtml}
      <div id="off-tracks-section"></div>
    `;
    bindMobileSubtabs();

    document.getElementById('off-open-dir')?.addEventListener('click', () => invoke('open_offline_folder').catch((e) => showToast(e)));
    document.getElementById('off-open-dl')?.addEventListener('click', () => openDownloadsModal());
    document.getElementById('off-refresh')?.addEventListener('click', () => renderOffline());

    contentEl.querySelectorAll('.off-pl-del').forEach((btn) => {
      btn.addEventListener('click', async (e) => {
        e.stopPropagation();
        const item = playlists[Number(btn.closest('[data-off-pl]').dataset.offPl)];
        confirmPlaylistAction('Убрать из офлайна?', item.playlist.title, async () => {
          await invoke('remove_offline_playlist', { playlist: item.playlist });
          if (btn.isConnected) renderOffline();
        });
      });
    });

    contentEl.querySelectorAll('.playlist-card[data-off-pl]').forEach((card) => {
      card.addEventListener('click', (e) => {
        if (e.target.closest('.off-pl-del')) return;
        const item = playlists[Number(card.dataset.offPl)];
        if (!item) return;
        renderPlaylistView(item.tracks, item.playlist.title, {
          playlist: item.playlist,
          onBack: () => renderOffline(),
          allowCacheAll: true, offline: true
        });
      });
    });

    const tracksContainer = document.getElementById('off-tracks-section');
    if (tracks.length > 0 && tracksContainer) {
      tracksContainer.innerHTML = `
        <div class="home-section-head" style="margin-bottom:10px;">
          <h3>Сохранённые треки (${tracks.length})</h3>
          <div class="home-section-actions">
            <button id="off-shuffle-btn" class="pill-action-btn primary">🔀 Слушать вперемешку</button>
            <button id="off-play-btn" class="pill-action-btn">▶ По порядку</button>
          </div>
        </div>
        ${tracks.length > 8 ? `<div style="margin-bottom:10px;"><input id="off-filter-input" class="text-input" type="text" style="width:100%;" placeholder="Фильтр по оффлайн-трекам..." /></div>` : ''}
        <div id="off-tracks-list"></div>
      `;
      const listEl = document.getElementById('off-tracks-list');
      const offPageSize = isAndroidEnv ? 80 : 120;
      let offLimit = offPageSize;
      const offSearchKeys = buildSearchKeys(tracks);
      let filtered = tracks;
      const draw = () => {
        const slice = filtered.slice(0, offLimit);
        listEl.innerHTML = renderTrackList(slice, '') + (filtered.length > slice.length
          ? `<div style="display:flex; justify-content:center; margin-top:12px;"><button id="off-load-more" class="pill-action-btn">Показать ещё (${Math.min(filtered.length - slice.length, offPageSize)})</button></div>`
          : '');
        bindTrackClicks(listEl, slice, null, filtered);
        document.getElementById('off-load-more')?.addEventListener('click', () => {
          offLimit += offPageSize;
          draw();
        });
      };
      draw();
      document.getElementById('off-play-btn')?.addEventListener('click', () => {
        if (filtered.length) invoke('play_queue', { tracks: filtered, startIndex: 0 });
      });
      document.getElementById('off-shuffle-btn')?.addEventListener('click', () => {
        if (filtered.length) invoke('play_queue', { tracks: sampleShuffled(filtered), startIndex: 0 });
      });
      const applyOffFilter = debounce((rawQuery) => {
        const q = rawQuery.trim().toLowerCase();
        if (!q) {
          filtered = tracks;
        } else {
          const next = [];
          for (let i = 0; i < tracks.length; i++) {
            if (offSearchKeys[i].includes(q)) next.push(tracks[i]);
          }
          filtered = next;
        }
        offLimit = offPageSize;
        draw();
      }, 160);
      document.getElementById('off-filter-input')?.addEventListener('input', (e) => {
        applyOffFilter(e.target.value);
      });
    }
  } catch (err) {
    contentEl.innerHTML = `<div class="card"><h3>Оффлайн-библиотека</h3><p class="section-sub">${esc(err)}</p></div>`;
  }
}

function proxySegmentHtml(idPrefix, currentMode) {
  const opts = [
    ['system', 'Системный'],
    ['direct', 'Напрямую'],
    ['custom', 'Свой']
  ];
  return `
    <div class="seg-control" id="${idPrefix}-seg">
      ${opts
        .map(
          ([val, label]) =>
            `<button type="button" class="seg-btn ${currentMode === val ? 'active' : ''}" data-val="${val}">${label}</button>`
        )
        .join('')}
    </div>
  `;
}

function ytProxySegmentHtml(idPrefix, currentMode) {
  const normalized = currentMode === 'warp' || currentMode === 'custom' ? currentMode : 'direct';
  const opts = isAndroidEnv
    ? [
        ['warp', 'Авто-обход (DoH + TLS)'],
        ['direct', 'Системный VPN / Напрямую'],
        ['custom', 'Свой прокси / порт']
      ]
    : [
        ['direct', 'Прямой'],
        ['warp', 'Встроенный WARP (авто-резерв)'],
        ['custom', 'Свой прокси / vless:// / порт VPN']
      ];
  return `
    <div class="seg-control" id="${idPrefix}-seg" style="flex-wrap:wrap;">
      ${opts
        .map(
          ([val, label]) =>
            `<button type="button" class="seg-btn ${normalized === val ? 'active' : ''}" data-val="${val}">${label}</button>`
        )
        .join('')}
    </div>
  `;
}

async function renderSettings() {
  const renderId = ++activeRenderSeq;
  appConfig = await invoke('get_config');
  if (renderId !== activeRenderSeq) return;
  const vkConnected = Boolean(appConfig.vk_cookie || appConfig.vk_token);
  const ytConnected = Boolean(appConfig.yt_cookie && appConfig.yt_sapisid);
  let selectedTheme = appConfig.theme === 'liquid-glass' ? 'retro' : (appConfig.theme || 'obsidian');
  let selectedAccent = appConfig.accent_color || (isAndroidEnv ? '#ffcc26' : '#e5a95c');
  let selectedDeckVisual = appConfig.deck_visual || (isAndroidEnv ? 'cover' : 'vinyl');
  let selectedBgEffect = appConfig.bg_effect || 'orbs';
  let ytMode = appConfig.proxies.yt.mode || 'direct';
  if (ytMode !== 'warp' && ytMode !== 'custom') ytMode = 'direct';
  let vkMode = appConfig.proxies.vk.mode || 'direct';

  const accents = isAndroidEnv
    ? [
        ['#4e8cff', 'VK X Синий'],
        ['#ffcc26', 'Яндекс Золото'],
        ['#38bdf8', 'Электрик циан'],
        ['#34d399', 'Изумруд'],
        ['#ff3b5c', 'Нео-кримсон'],
        ['#f4f4f5', 'Платина']
      ]
    : [
        ['#f5b942', 'Янтарное золото'],
        ['#FCEE0A', 'Самурай (Кислотно-жёлтый)'],
        ['#00f0ff', 'Кибер-циан'],
        ['#ff3b5c', 'Нео-кримсон'],
        ['#34d399', 'Матрица'],
        ['#a78bfa', 'Синтвейв']
      ];

  const desktopAppearanceHtml = isAndroidEnv
    ? `
        <div class="proxy-row">
          <label>Тема оформления</label>
          <div class="seg-control" id="theme-seg" style="flex-wrap:wrap;">
            <button type="button" class="seg-btn ${selectedTheme === 'obsidian' ? 'active' : ''}" data-theme="obsidian">VK X Dark</button>
            <button type="button" class="seg-btn ${selectedTheme === 'cyber-deck' ? 'active' : ''}" data-theme="cyber-deck">Полночь</button>
            <button type="button" class="seg-btn ${selectedTheme === 'retro' ? 'active' : ''}" data-theme="retro">Изумруд</button>
            <button type="button" class="seg-btn ${selectedTheme === 'minimal-zen' ? 'active' : ''}" data-theme="minimal-zen">Графит</button>
          </div>
        </div>`
    : `
        <div class="proxy-row">
          <label>Раскладка и тема</label>
          <div class="seg-control" id="theme-seg" style="flex-wrap:wrap;">
            <button type="button" class="seg-btn ${selectedTheme === 'obsidian' ? 'active' : ''}" data-theme="obsidian">Obsidian (Дека справа)</button>
            <button type="button" class="seg-btn ${selectedTheme === 'cyber-deck' ? 'active' : ''}" data-theme="cyber-deck">Cyber Deck (Тактический HUD)</button>
            <button type="button" class="seg-btn ${selectedTheme === 'retro' ? 'active' : ''}" data-theme="retro">Retro CRT (Кассетник 80-х)</button>
            <button type="button" class="seg-btn ${selectedTheme === 'minimal-zen' ? 'active' : ''}" data-theme="minimal-zen">Minimal Zen (Дзен-консоль)</button>
            ${(localStorage.getItem('unimusic_mc_unlocked') === '1' || selectedTheme === 'minecraft')
              ? `<button type="button" class="seg-btn ${selectedTheme === 'minecraft' ? 'active' : ''}" data-theme="minecraft">⛏ Minecraft (Секрет)</button>`
              : ''}
            ${(localStorage.getItem('unimusic_tf2_unlocked') === '1' || selectedTheme === 'tf2')
              ? `<button type="button" class="seg-btn ${selectedTheme === 'tf2' ? 'active' : ''}" data-theme="tf2">🎩 Mann Co. (TF2 Секрет)</button>`
              : ''}
          </div>
        </div>`;

  const desktopBgHtml = isAndroidEnv ? '' : `
        <div class="proxy-row">
          <label>Фон и эффекты</label>
          <div class="seg-control" id="bg-effect-seg" style="flex-wrap:wrap;">
            <button type="button" class="seg-btn ${selectedBgEffect === 'orbs' ? 'active' : ''}" data-bg="orbs">Обложка + орбы</button>
            <button type="button" class="seg-btn ${selectedBgEffect === 'grid' ? 'active' : ''}" data-bg="grid">Неоновая сетка</button>
            <button type="button" class="seg-btn ${selectedBgEffect === 'aurora' ? 'active' : ''}" data-bg="aurora">Аврора</button>
            <button type="button" class="seg-btn ${selectedBgEffect === 'clean' ? 'active' : ''}" data-bg="clean">Чистый тёмный</button>
          </div>
        </div>`;

  contentEl.innerHTML = `
    <div class="settings-panel">
      <div class="section-header"><h2>${isAndroidEnv ? 'Настройки' : 'ScoutDeck // sys.cfg'}</h2></div>

      <div class="card">
        <h3>${isAndroidEnv ? 'Внешний вид плеера' : 'Оболочка и визуал деки'}</h3>
        ${desktopAppearanceHtml}
        <div class="proxy-row">
          <label>${isAndroidEnv ? 'Вид экрана плеера' : 'Монитор деки'}</label>
          <div class="seg-control" id="deck-visual-seg">
            <button type="button" class="seg-btn ${selectedDeckVisual === 'cover' ? 'active' : ''}" data-vis="cover">Обложка</button>
            <button type="button" class="seg-btn ${selectedDeckVisual === 'vinyl' ? 'active' : ''}" data-vis="vinyl">Винил</button>
            ${!isAndroidEnv ? `<button type="button" class="seg-btn ${selectedDeckVisual === 'equalizer' ? 'active' : ''}" data-vis="equalizer">Спектр-эквалайзер</button>` : ''}
          </div>
        </div>
        ${desktopBgHtml}
        <div class="proxy-row" style="margin-bottom:0;">
          <label>${isAndroidEnv ? 'Акцент цвета' : 'Подсветка импланта'}</label>
          <div id="accent-swatches" style="display:flex; gap:10px; align-items:center; flex-wrap:wrap;">
            ${accents.map(([col, name]) => `
              <button type="button" class="accent-dot ${selectedAccent.toLowerCase() === col.toLowerCase() ? 'active' : ''}" data-col="${col}" title="${name}" aria-label="${name}" style="width:32px;height:32px;border-radius:50%;border:2px solid ${selectedAccent.toLowerCase() === col.toLowerCase() ? '#fff' : 'transparent'};background:${col};cursor:pointer;"></button>
            `).join('')}
          </div>
        </div>
      </div>

      <div class="card">
        <h3>Аккаунты</h3>
        <div style="display:flex; flex-direction:column; gap:14px;">
          <div style="display:flex; align-items:center; justify-content:space-between; gap:12px; flex-wrap:wrap;">
            <div>
              <strong>VK Музыка</strong>
              <p class="section-sub">${vkConnected ? 'Подключено' : 'Не выполнен вход'}</p>
            </div>
            <div style="display:flex; gap:8px;">
              <button id="set-vk-login" class="primary-btn">${vkConnected ? 'Переподключить' : 'Войти в VK'}</button>
              ${vkConnected ? '<button id="set-vk-logout" class="secondary-btn">Выйти</button>' : ''}
            </div>
          </div>

          <div style="display:flex; align-items:center; justify-content:space-between; gap:12px; flex-wrap:wrap;">
            <div>
              <strong>YouTube Music</strong>
              <p class="section-sub">${ytConnected ? 'Подключено' : 'Гостевой режим'}</p>
            </div>
            <div style="display:flex; gap:8px;">
              <button id="set-yt-login" class="primary-btn" style="background:linear-gradient(135deg, #ff3b5c, #d92648); color:#fff;">${ytConnected ? 'Переподключить' : 'Войти в YouTube'}</button>
              ${ytConnected ? '<button id="set-yt-logout" class="secondary-btn">Выйти</button>' : ''}
            </div>
          </div>
        </div>
      </div>

      <div class="card">
        <h3>${isAndroidEnv ? 'Сеть и обход YouTube' : 'Раздельный роутинг (VK напрямую / YouTube через WARP)'}</h3>
        <p class="section-sub" style="margin-bottom:12px;">${isAndroidEnv
          ? 'Если используете VPN на телефоне, выберите «Системный VPN / Напрямую». Без VPN включите «Авто-обход (DoH + TLS)».'
          : 'Трафик VK идёт строго напрямую. Для YouTube и <code>googlevideo.com</code> можно включить встроенный Cloudflare WARP (при сбое сам переключится на резервный канал) или указать свой прокси / <code>vless://</code>.'}</p>

        <div class="proxy-row">
          <label>Режим подключения YouTube</label>
          ${ytProxySegmentHtml('cfg-yt', ytMode)}
          <input id="cfg-yt-url" class="text-input" style="width:100%; box-sizing:border-box;" type="text" aria-label="Адрес прокси для YouTube" placeholder="socks5h://127.0.0.1:10808 или 2080" value="${esc(appConfig.proxies.yt.url)}" ${ytMode !== 'custom' ? 'disabled' : ''} />
          ${!isAndroidEnv ? `
          <div style="width:100%; display:flex; align-items:center; justify-content:space-between; gap:8px; margin-top:4px; flex-wrap:wrap;">
            <div style="display:flex; align-items:center; gap:8px; flex-wrap:wrap;">
              <span style="font-size:12.5px; color:var(--text-dim);">Статус WARP:</span>
              <span id="warp-status-badge" class="section-sub" style="margin:0; font-weight:600;">Проверка...</span>
            </div>
            <div style="display:flex; align-items:center; gap:6px; flex-wrap:wrap;">
              <button id="btn-warp-reconnect" type="button" class="secondary-btn" style="padding:4px 10px; font-size:12px;">↻ Переподключить</button>
              <button id="btn-warp-reset" type="button" class="secondary-btn" style="padding:4px 10px; font-size:12px;">Сбросить ключи</button>
            </div>
          </div>
          <details style="width:100%; margin-top:4px;">
            <summary style="cursor:pointer; font-size:12px; color:var(--text-dim); user-select:none;">Технические логи (usque)</summary>
            <pre id="warp-logs-box" style="width:100%; box-sizing:border-box; margin:6px 0 0; max-height:130px; overflow:auto; padding:8px; border-radius:8px; background:rgba(0,0,0,0.35); border:1px solid rgba(255,255,255,0.08); font-size:11px; line-height:1.4; color:var(--text-dim); white-space:pre-wrap; word-break:break-word;">Логи usque пусты</pre>
          </details>` : ''}
        </div>

        <div class="proxy-row" style="margin-bottom:12px;">
          <label>VK Музыка (напрямую по умолчанию)</label>
          ${proxySegmentHtml('cfg-vk', vkMode)}
          <input id="cfg-vk-url" class="text-input" style="width:100%; box-sizing:border-box;" type="text" placeholder="socks5://127.0.0.1:1080" value="${esc(appConfig.proxies.vk.url)}" ${vkMode !== 'custom' ? 'disabled' : ''} />
        </div>

        <div style="display:flex; justify-content:space-between; gap:8px; flex-wrap:wrap;">
          <button id="btn-clear-cache" type="button" class="secondary-btn">Сбросить кэш потоков</button>
          <button id="cfg-save" class="primary-btn">Сохранить сеть</button>
        </div>
      </div>

      <div class="card">
        <h3>${isAndroidEnv ? 'Воспроизведение' : 'Железо, звук и бинды'}</h3>
        <div style="display:flex; flex-direction:column; gap:12px;">
          ${!isAndroidEnv ? `
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-game-mode" type="checkbox" ${appConfig.game_mode ? 'checked' : ''} />
            <span>Режим «FPS-буст»: отключает CSS-анимации, чтобы не нагружать GPU в играх</span>
          </label>` : ''}
          ${isLinuxDesktop ? `
          <label><input id="cfg-notify" type="checkbox" ${appConfig.track_notifications ? 'checked' : ''} /> Уведомлять о смене трека</label>
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-hotkeys" type="checkbox" ${appConfig.global_hotkeys ? 'checked' : ''} />
            <span>Глобальные хоткеи KDE (<code>Ctrl+Alt+Space</code> пауза, <code>Ctrl+Alt+←/→</code> треки)</span>
          </label>` : ''}
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-norm" type="checkbox" ${appConfig.normalize_audio ? 'checked' : ''} />
            <span>Нормализация громкости</span>
          </label>
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-auto-wave" type="checkbox" ${appConfig.auto_wave !== false ? 'checked' : ''} />
            <span>Бесконечная авто-волна (подбирать похожие треки)</span>
          </label>
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-spin" type="checkbox" ${appConfig.spin_vinyl !== false ? 'checked' : ''} />
            <span>Вращение винила в режиме пластинки</span>
          </label>
          ${isLinuxDesktop ? `
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-audio-focus" type="checkbox" ${appConfig.pause_on_external_audio !== false ? 'checked' : ''} />
            <span>Приостанавливать при звуке или записи в других приложениях</span>
          </label>
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-tray" type="checkbox" ${appConfig.minimize_to_tray ? 'checked' : ''} />
            <span>Сворачивать в системный трей при закрытии</span>
          </label>` : ''}
          ${!isAndroidEnv ? `
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-autostart" type="checkbox" ${appConfig.autostart ? 'checked' : ''} />
            <span>Автозапуск при старте системы (Windows / Linux)</span>
          </label>` : ''}
        </div>
      </div>

      <div class="card">
        <h3>Оффлайн-кэш (Opus)</h3>
        <p class="section-sub" style="margin-bottom:10px;">Сжатие в Opus (~96 кбит/с) экономит память телефона и работает без интернета.</p>
        <div style="display:flex; flex-direction:column; gap:10px;">
          <label style="display:flex; align-items:center; gap:10px; font-size:13.5px; cursor:pointer;">
            <input id="cfg-cache-tracks" type="checkbox" ${appConfig.cache_tracks === true ? 'checked' : ''} />
            <span>Автоматически сохранять прослушанные треки</span>
          </label>
          <div style="display:flex; align-items:center; gap:10px; flex-wrap:wrap;">
            <span style="font-size:13px; color:var(--text-dim);">Лимит памяти:</span>
            <div id="cfg-cache-seg" class="seg-group">
              ${[
                [512, '512 МБ'],
                [1024, '1 ГБ'],
                [2048, '2 ГБ'],
                [5120, '5 ГБ'],
                [0, 'Без лимита']
              ].map(([mb, lbl]) => `<button type="button" class="seg-btn ${(appConfig.cache_max_mb ?? 1024) === mb ? 'active' : ''}" data-mb="${mb}">${lbl}</button>`).join('')}
            </div>
          </div>
          ${!isAndroidEnv ? `
          <div style="display:flex; gap:8px; align-items:center;">
            <input id="cfg-offline-dir" class="text-input" type="text" style="flex:1;" placeholder="По умолчанию (~/.cache/unimusic/tracks)" value="${esc(appConfig.offline_dir || '')}" />
            <button id="btn-cfg-open-offline" type="button" class="secondary-btn">📂 Открыть папку</button>
          </div>` : ''}
          <div style="display:flex; align-items:center; justify-content:space-between; gap:10px; flex-wrap:wrap;">
            <span id="audio-cache-stats" class="section-sub">Кэш: сканирую...</span>
            <button id="btn-clear-audio-cache" type="button" class="secondary-btn">Очистить аудиокэш</button>
          </div>
        </div>
      </div>

      <div class="card">
        <h3>Обновления (OTA)</h3>
        <div style="display:flex; align-items:center; justify-content:space-between; gap:12px; flex-wrap:wrap;">
          <div>
            <strong>ScoutDeck</strong>
            <p class="section-sub" id="settings-ota-status">Проверка новых релизов с GitHub</p>
          </div>
          <button id="btn-check-ota" class="secondary-btn">Проверить обновления</button>
        </div>
      </div>

      ${!isAndroidEnv ? `
      <div class="card">
        <h3>Горячие клавиши</h3>
        <p class="section-sub">Быстрое управление плеером с клавиатуры.</p>
        <div class="shortcuts-grid">
          <div class="shortcut-item"><span>Пауза / Старт</span><kbd class="shortcut-kbd">Space</kbd></div>
          <div class="shortcut-item"><span>Перемотка ±5 сек</span><kbd class="shortcut-kbd">← / →</kbd></div>
          <div class="shortcut-item"><span>Пред. / След. трек</span><kbd class="shortcut-kbd">Ctrl + ← / →</kbd></div>
          <div class="shortcut-item"><span>Поиск</span><kbd class="shortcut-kbd">Ctrl + F</kbd></div>
          <div class="shortcut-item"><span>Перемешать</span><kbd class="shortcut-kbd">S</kbd></div>
          <div class="shortcut-item"><span>Выкл. / Вкл. звук</span><kbd class="shortcut-kbd">M</kbd></div>
          <div class="shortcut-item"><span>Закрыть окно</span><kbd class="shortcut-kbd">Esc</kbd></div>
        </div>
      </div>` : ''}
    </div>
  `;

  let cacheMaxMb = appConfig.cache_max_mb ?? 1024;
  const refreshAudioCacheStats = async () => {
    const el = document.getElementById('audio-cache-stats');
    if (!el) return;
    try {
      const st = await invoke('get_audio_cache_stats');
      const mb = (st.total_bytes / (1024 * 1024)).toFixed(1);
      el.textContent = `В кэше: ${st.count} треков (${mb} МБ)`;
    } catch {
      el.textContent = 'Кэш: недоступно';
    }
  };
  refreshAudioCacheStats();

  const persistSettingsNow = async () => {
    const gm = document.getElementById('cfg-game-mode')?.checked ?? appConfig.game_mode ?? false;
    const updated = {
      ...appConfig,
      theme: selectedTheme,
      accent_color: selectedAccent,
      deck_visual: selectedDeckVisual,
      bg_effect: selectedBgEffect,
      game_mode: gm,
      track_notifications: document.getElementById('cfg-notify')?.checked ?? appConfig.track_notifications ?? false,
      global_hotkeys: document.getElementById('cfg-hotkeys')?.checked ?? appConfig.global_hotkeys ?? false,
      spin_vinyl: document.getElementById('cfg-spin')?.checked ?? true,
      normalize_audio: document.getElementById('cfg-norm')?.checked ?? false,
      auto_wave: document.getElementById('cfg-auto-wave')?.checked ?? true,
      cache_tracks: document.getElementById('cfg-cache-tracks')?.checked ?? false,
      cache_max_mb: cacheMaxMb,
      offline_dir: document.getElementById('cfg-offline-dir') ? (document.getElementById('cfg-offline-dir').value.trim() || null) : (appConfig.offline_dir || null),
      proxies: {
        yt: { mode: ytMode, url: ytUrlInput.value.trim() },
        vk: { mode: vkMode, url: vkUrlInput.value.trim() }
      },
      pause_on_external_audio: document.getElementById('cfg-audio-focus')?.checked ?? appConfig.pause_on_external_audio ?? true,
      minimize_to_tray: document.getElementById('cfg-tray')?.checked ?? appConfig.minimize_to_tray ?? false,
      autostart: document.getElementById('cfg-autostart')?.checked ?? appConfig.autostart ?? false
    };
    applyTheme(selectedTheme, selectedAccent, gm, selectedBgEffect);
    await invoke('save_app_config', { newCfg: updated });
    appConfig = updated;
    if (playerSnapshot) applySnapshot(playerSnapshot);
  };

  document.getElementById('cfg-autostart')?.addEventListener('change', async (e) => {
    try {
      await invoke('set_autostart', { enable: e.target.checked });
      appConfig.autostart = e.target.checked;
      showToast(e.target.checked ? 'Автозапуск включён' : 'Автозапуск отключён');
    } catch (err) {
      e.target.checked = !e.target.checked;
      showToast('Ошибка автозапуска: ' + err);
    }
  });

  document.querySelectorAll('#bg-effect-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      selectedBgEffect = btn.dataset.bg;
      document.querySelectorAll('#bg-effect-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      await persistSettingsNow();
    });
  });

  document.getElementById('cfg-hotkeys')?.addEventListener('change', async (e) => {
    try {
      await invoke('setup_kde_hotkeys', { enable: e.target.checked });
    } catch (err) {
      e.target.checked = !e.target.checked;
      showToast(String(err));
      return;
    }
    await persistSettingsNow();
    showToast(e.target.checked ? 'Глобальные хоткеи KDE включены' : 'Глобальные хоткеи KDE отключены');
  });

  ['cfg-notify', 'cfg-audio-focus', 'cfg-game-mode', 'cfg-spin', 'cfg-norm', 'cfg-tray', 'cfg-cache-tracks'].forEach((id) => {
    document.getElementById(id)?.addEventListener('change', persistSettingsNow);
  });

  document.querySelectorAll('#cfg-cache-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      cacheMaxMb = Number(btn.dataset.mb);
      document.querySelectorAll('#cfg-cache-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      await persistSettingsNow();
    });
  });

  const otaBtn = document.getElementById('btn-check-ota');
  if (otaBtn) otaBtn.onclick = () => checkForUpdates(true);

  document.getElementById('btn-cfg-open-offline')?.addEventListener('click', () => {
    invoke('open_offline_folder').catch((e) => showToast('Ошибка: ' + e));
  });

  document.getElementById('btn-clear-audio-cache')?.addEventListener('click', async () => {
    try {
      const removed = await invoke('clear_audio_cache');
      await refreshAudioCacheStats();
      showToast(`Аудиокэш очищен (удалено файлов: ${removed})`);
    } catch (err) {
      showToast('Ошибка: ' + err);
    }
  });

  document.querySelectorAll('#theme-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      selectedTheme = btn.dataset.theme;
      if (isAndroidEnv) {
        const themeDefaultAccent = {
          'obsidian': '#4e8cff',
          'cyber-deck': '#38bdf8',
          'retro': '#34d399',
          'minimal-zen': '#f4f4f5'
        };
        if (themeDefaultAccent[selectedTheme]) {
          selectedAccent = themeDefaultAccent[selectedTheme];
          document.querySelectorAll('#accent-swatches .accent-dot').forEach((d) => {
            d.style.borderColor = d.dataset.col?.toLowerCase() === selectedAccent ? '#fff' : 'transparent';
          });
        }
      }
      document.querySelectorAll('#theme-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      await persistSettingsNow();
    });
  });

  document.querySelectorAll('#deck-visual-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      selectedDeckVisual = btn.dataset.vis;
      document.querySelectorAll('#deck-visual-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      await persistSettingsNow();
    });
  });

  document.querySelectorAll('#accent-swatches .accent-dot').forEach((dot) => {
    dot.addEventListener('click', async () => {
      selectedAccent = dot.dataset.col;
      document.querySelectorAll('#accent-swatches .accent-dot').forEach((d) => {
        d.style.borderColor = d === dot ? '#fff' : 'transparent';
      });
      await persistSettingsNow();
    });
  });

  document.getElementById('btn-clear-cache')?.addEventListener('click', async () => {
    await invoke('clear_stream_cache');
    showToast('Кэш потоков очищен');
  });

  const ytUrlInput = document.getElementById('cfg-yt-url');
  const vkUrlInput = document.getElementById('cfg-vk-url');

  const applyWarpBadge = (st) => {
    const badge = document.getElementById('warp-status-badge');
    if (!badge || !st) return;
    badge.textContent = st.message || 'Отключен';
    badge.style.color =
      st.state === 'connected'
        ? '#34d399'
        : st.state === 'fallback'
          ? '#f59e0b'
          : st.state === 'error'
            ? '#ff5c77'
            : st.state === 'downloading' || st.state === 'registering' || st.state === 'connecting'
              ? 'var(--accent)'
              : 'var(--text-dim)';
  };
  invoke('get_warp_status').then(applyWarpBadge).catch(() => {});
  invoke('get_warp_logs')
    .then((lines) => {
      const box = document.getElementById('warp-logs-box');
      if (box && Array.isArray(lines) && lines.length > 0) {
        box.textContent = lines.join('\n');
        box.scrollTop = box.scrollHeight;
      }
    })
    .catch(() => {});

  document.getElementById('btn-warp-reconnect')?.addEventListener('click', async (e) => {
    const btn = e.currentTarget;
    btn.disabled = true;
    const prevText = btn.textContent;
    btn.textContent = 'Подключение...';
    try {
      const st = await invoke('reconnect_warp');
      applyWarpBadge(st);
      showToast(st?.state === 'connected' ? 'WARP подключён' : (st?.message || 'Статус WARP обновлён'));
    } catch (err) {
      showToast('Ошибка переподключения WARP: ' + err);
    } finally {
      btn.disabled = false;
      btn.textContent = prevText;
    }
  });

  document.getElementById('btn-warp-reset')?.addEventListener('click', async () => {
    try {
      const st = await invoke('reset_warp_config');
      applyWarpBadge(st);
      showToast('Ключи WARP сброшены');
    } catch (err) {
      showToast('Ошибка сброса WARP: ' + err);
    }
  });

  document.querySelectorAll('#cfg-yt-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      ytMode = btn.dataset.val;
      document.querySelectorAll('#cfg-yt-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      ytUrlInput.disabled = ytMode !== 'custom';
      try {
        await persistSettingsNow();
        const st = await invoke('get_warp_status');
        applyWarpBadge(st);
      } catch (err) {
        applyWarpBadge({ state: 'error', message: String(err) });
        showToast('Ошибка WARP: ' + err);
      }
    });
  });

  document.querySelectorAll('#cfg-vk-seg .seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      vkMode = btn.dataset.val;
      document.querySelectorAll('#cfg-vk-seg .seg-btn').forEach((b) => b.classList.toggle('active', b === btn));
      vkUrlInput.disabled = vkMode !== 'custom';
    });
  });

  document.getElementById('set-vk-login')?.addEventListener('click', openVkModal);
  document.getElementById('set-vk-logout')?.addEventListener('click', async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    try { await invoke('logout_vk'); }
    catch (error) { showToast('Не удалось выйти: ' + String(error)); button.disabled = false; }
  });
  document.getElementById('set-yt-login')?.addEventListener('click', openYtModal);
  document.getElementById('set-yt-logout')?.addEventListener('click', async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    try { await invoke('logout_yt'); }
    catch (error) { showToast('Не удалось выйти: ' + String(error)); button.disabled = false; }
  });

  document.getElementById('cfg-save').addEventListener('click', async () => {
    const updated = {
      ...appConfig,
      theme: selectedTheme,
      accent_color: selectedAccent,
      deck_visual: selectedDeckVisual,
      spin_vinyl: document.getElementById('cfg-spin')?.checked ?? true,
      normalize_audio: document.getElementById('cfg-norm')?.checked ?? false,
      auto_wave: document.getElementById('cfg-auto-wave')?.checked ?? true,
      cache_tracks: document.getElementById('cfg-cache-tracks')?.checked ?? false,
      cache_max_mb: cacheMaxMb,
      offline_dir: document.getElementById('cfg-offline-dir') ? (document.getElementById('cfg-offline-dir').value.trim() || null) : (appConfig.offline_dir || null),
      proxies: {
        yt: { mode: ytMode, url: ytUrlInput.value.trim() },
        vk: { mode: vkMode, url: vkUrlInput.value.trim() }
      },
      pause_on_external_audio: document.getElementById('cfg-audio-focus')?.checked ?? appConfig.pause_on_external_audio ?? true,
      minimize_to_tray: document.getElementById('cfg-tray')?.checked ?? appConfig.minimize_to_tray ?? false
    };
    try {
      const warpSt = await invoke('save_app_config', { newCfg: updated });
      appConfig = updated;
      if (playerSnapshot) applySnapshot(playerSnapshot);
      homeCache = null;
      applyWarpBadge(warpSt);
      showToast('Настройки сохранены');
    } catch (err) {
      applyWarpBadge({ state: 'error', message: String(err) });
      showToast('Ошибка сохранения: ' + err);
    }
  });
}

function renderEqualizer() {
  const preset = appConfig?.eq_preset || 'flat';
  if (appConfig && (!Array.isArray(appConfig.eq_bands) || appConfig.eq_bands.length !== 10)) {
    appConfig.eq_bands = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  }
  const bands = Array.isArray(appConfig?.eq_bands) && appConfig.eq_bands.length === 10
    ? appConfig.eq_bands
    : [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

  eqPresetsEl.innerHTML = EQ_PRESETS.map(
    (p) => `<button class="eq-preset-btn ${p.id === preset ? 'active' : ''}" data-preset="${p.id}">${p.name}</button>`
  ).join('');

  eqSlidersEl.innerHTML = EQ_FREQS.map((freq, idx) => {
    const val = bands[idx] ?? 0;
    return `
      <div class="eq-col">
        <span class="eq-db" id="eq-db-${idx}">${val > 0 ? '+' : ''}${val} dB</span>
        <div class="eq-range-wrap">
          <input type="range" min="-12" max="12" step="0.5" value="${val}" class="slider eq-range" data-band="${idx}" />
        </div>
        <span class="eq-freq">${freq}</span>
      </div>`;
  }).join('');

  eqPresetsEl.querySelectorAll('.eq-preset-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const found = EQ_PRESETS.find((p) => p.id === btn.dataset.preset);
      if (!found) return;
      appConfig.eq_preset = found.id;
      appConfig.eq_bands = [...found.bands];
      await invoke('set_equalizer', { preset: found.id, bands: found.bands });
      renderEqualizer();
    });
  });

  eqSlidersEl.querySelectorAll('.eq-range').forEach((slider) => {
    slider.addEventListener('input', () => {
      const idx = Number(slider.dataset.band);
      const val = Number(slider.value);
      appConfig.eq_bands[idx] = val;
      appConfig.eq_preset = 'custom';
      document.getElementById(`eq-db-${idx}`).textContent = `${val > 0 ? '+' : ''}${val} dB`;
      eqPresetsEl.querySelectorAll('.eq-preset-btn').forEach((b) => b.classList.remove('active'));
    });
    slider.addEventListener('change', async () => {
      await invoke('set_equalizer', { preset: 'custom', bands: appConfig.eq_bands });
    });
  });
}

function switchView(view) {
  toggleMobileDeck(false);
  closeMobileSheets();
  currentView = view;
  document.body.dataset.view = view;
  const isCompactNav = isAndroidEnv;
  document.querySelectorAll('.nav-tab').forEach((b) => {
    const targetTab = (isCompactNav && (view === 'playlists' || view === 'offline')) ? 'library' : view;
    const isActive = b.dataset.view === targetTab;
    b.classList.toggle('active', isActive);
    b.setAttribute('aria-selected', String(isActive));
  });

  if (view === 'home') renderHome();
  else if (view === 'search') {
    renderSearch();
    if (isCompactNav) setTimeout(() => document.getElementById('global-search')?.focus(), 80);
  }
  else if (view === 'library') renderLibrary();
  else if (view === 'playlists') renderPlaylists();
  else if (view === 'offline') renderOffline();
  else if (view === 'queue') renderQueue();
  else if (view === 'settings') renderSettings();

  if (isAndroidEnv && contentEl) {
    contentEl.classList.remove('view-entering');
    void contentEl.offsetWidth;
    contentEl.classList.add('view-entering');
  }
}

function updateAuthChips(vkLoggedIn, ytLoggedIn) {
  if (typeof vkLoggedIn === 'boolean') vkStatusDot.classList.toggle('online', vkLoggedIn);
  if (typeof ytLoggedIn === 'boolean') ytStatusDot.classList.toggle('online', ytLoggedIn);
}

function syncActiveTrackRow() {
  const activeId = playerSnapshot?.current_track?.id ?? null;
  const isPlaying = Boolean(playerSnapshot?.is_playing);
  document.querySelectorAll('.track-row').forEach((row) => {
    const isActive = currentView === 'queue'
      ? Number(row.dataset.idx) === playerSnapshot?.queue_index
      : activeId !== null && row.dataset.trackId === String(activeId);
    row.classList.toggle('active', isActive);
    const idxEl = row.querySelector('.track-idx');
    if (idxEl) {
      if (isActive && isPlaying) {
        idxEl.innerHTML = '<span class="eq-bars"><i></i><i></i><i></i></span>';
      } else {
        const idx = Number(row.dataset.idx);
        idxEl.textContent = (idx + 1).toString().padStart(2, '0');
      }
    }
  });
}

function applySnapshot(snap) {
  const previous = playerSnapshot;
  playerSnapshot = snap;
  if (currentView === 'queue' && (previous?.queue_index !== snap.queue_index ||
      previous?.queue?.length !== snap.queue.length ||
      snap.queue.some((t, i) => t.id !== previous?.queue?.[i]?.id))) {
    renderQueue();
  }
  const track = snap.current_track;
  const queuePreview = document.getElementById('deck-queue-preview');
  if (queuePreview) {
    queuePreview.onclick = () => switchView('queue');
    document.getElementById('deck-queue-count').textContent = String(snap.queue.length);
    const next = snap.queue[(snap.queue_index ?? -1) + 1];
    const label = snap.shuffle ? 'Случайный порядок' : next ? `Далее · ${next.artist} — ${next.title}` : 'Конец очереди';
    document.getElementById('deck-queue-next').textContent = label;
    queuePreview.title = label + ' · Открыть очередь';
  }

  const playing = snap.wants_playback ?? snap.is_playing;
  iconPlay.classList.toggle('hidden', playing);
  iconPause.classList.toggle('hidden', !playing);
  btnPlay.setAttribute('aria-pressed', String(playing));
  btnPlay.title = playing ? 'Пауза' : 'Воспроизвести';
  btnPlay.setAttribute('aria-label', btnPlay.title);
  btnShuffle.classList.toggle('active', snap.shuffle);
  btnShuffle.setAttribute('aria-pressed', String(Boolean(snap.shuffle)));
  const bitrateBadge = document.getElementById('deck-bitrate');
  if (bitrateBadge) {
    const kbps = snap.audio_bitrate_kbps;
    const codec = snap.audio_codec;
    if (track && (kbps || codec)) {
      const parts = [];
      if (kbps) parts.push(`${kbps} kbps`);
      if (codec) parts.push(codec);
      bitrateBadge.textContent = parts.join(' · ');
      bitrateBadge.classList.remove('hidden');
    } else {
      bitrateBadge.classList.add('hidden');
      bitrateBadge.textContent = '';
    }
  }

  const repeatMode = snap.repeat || 'off';
  btnRepeat.classList.toggle('active', repeatMode !== 'off');
  btnRepeat.classList.toggle('repeat-one', repeatMode === 'one');
  btnRepeat.setAttribute('aria-pressed', String(repeatMode !== 'off'));
  if (repeatMode === 'one') {
    btnRepeat.title = 'Повтор: один трек';
    btnRepeat.setAttribute('aria-label', 'Повтор: один трек');
    btnRepeat.innerHTML = `<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4zm-4-2V9h-1l-2 1v1h1.5v4H13z"/></svg>`;
  } else if (repeatMode === 'all') {
    btnRepeat.title = 'Повтор: весь плейлист';
    btnRepeat.setAttribute('aria-label', 'Повтор: весь плейлист');
    btnRepeat.innerHTML = `<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z"/></svg>`;
  } else {
    btnRepeat.title = 'Повтор: выкл';
    btnRepeat.setAttribute('aria-label', 'Повтор: выкл');
    btnRepeat.innerHTML = `<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z"/></svg>`;
  }

  const shouldSpin = snap.is_playing && !snap.is_buffering && (appConfig?.spin_vinyl !== false);
  vinylDisc.classList.toggle('spinning', shouldSpin);
  tonearm.classList.toggle('engaged', snap.is_playing && !snap.is_buffering);
  btnPlay.classList.toggle('buffering', Boolean(snap.is_buffering));
  vinylDeck?.classList.toggle('is-playing', Boolean(snap.is_playing && !snap.is_buffering));

  let deckVisual = appConfig?.deck_visual || (isAndroidEnv ? 'cover' : 'vinyl');
  if (isAndroidEnv && deckVisual === 'equalizer') deckVisual = 'cover';
  const useCover = deckVisual === 'cover';
  const useEqVis = deckVisual === 'equalizer';
  vinylDeck?.classList.toggle('visual-cover', useCover);
  vinylDeck?.classList.toggle('visual-equalizer', useEqVis);
  deckVisualizer?.classList.toggle('playing', Boolean(snap.is_playing && !snap.is_buffering));
  syncDeckModeButtons();

  if (!isSeeking) {
    const dur = snap.duration || track?.duration || 0;
    seekSlider.max = dur > 0 ? dur : 100;
    seekSlider.value = snap.position || 0;
    timeCurrent.textContent = fmtTime(snap.position);
    timeTotal.textContent = fmtTime(dur);
    setSliderFill(seekSlider);
  }
  volumeSlider.value = snap.volume;
  setSliderFill(volumeSlider);

  const deckSleepPill = document.getElementById('deck-sleep-pill');
  const sleepSec = Number(snap.sleep_remaining_sec || 0);
  if (deckSleepPill) {
    if (sleepSec > 0) {
      deckSleepPill.textContent = `Сон ${fmtTime(sleepSec)}`;
      deckSleepPill.classList.remove('hidden');
    } else {
      deckSleepPill.classList.add('hidden');
    }
  }
  const wSleepStatus = document.getElementById('w-sleep-status');
  if (wSleepStatus) {
    wSleepStatus.textContent = sleepSec > 0 ? `Через ${Math.ceil(sleepSec / 60)} мин` : 'Выкл';
  }

  if (track && track.id !== lastRenderedTrackId) {
    lastRenderedTrackId = track.id;
    deckTitle.textContent = track.title;
    deckTitle.title = track.title;
    deckArtist.textContent = track.artist;
    deckSource.className = 'source-badge ' + track.source;
    deckSource.textContent = track.source === 'vk' ? 'VK Музыка' : 'YouTube Music';
    deckSource.classList.remove('hidden');

    btnLike.classList.toggle('hidden', !track);
    btnLyrics.classList.toggle('hidden', !track);
    btnDeckCache?.classList.toggle('hidden', !track);
    document.getElementById('btn-deck-save-yt')?.classList.toggle('hidden', !track);
    document.getElementById('btn-deck-save-vk')?.classList.toggle('hidden', !track);
    invoke('check_cached_tracks', { tracks: [track] })
      .then((ids) => {
        const isCached = ids.includes(track.id);
        if (isCached) cachedTrackIds.add(track.id);
        else cachedTrackIds.delete(track.id);
        if (playerSnapshot?.current_track?.id === track.id) {
          updateCacheButtonUI(btnDeckCache, isCached, false);
        }
      })
      .catch(() => {});
    if (vinylDeck?.classList.contains('lyrics-mode') && track.id !== currentLyricsTrackId) {
      loadSmartLyrics(track);
    }

    if (track.cover_url) {
      vinylCover.src = track.cover_url;
      vinylCover.classList.remove('hidden');
      vinylPlaceholder.classList.add('hidden');
      if (coverArtImg) {
        coverArtImg.src = track.cover_url;
        coverArtImg.classList.remove('hidden');
      }
      coverArtPlaceholder?.classList.add('hidden');
      if (visCover) {
        visCover.src = track.cover_url;
        visCover.classList.remove('hidden');
      }
      visPlaceholder?.classList.add('hidden');
      const safeBgUrl = String(track.cover_url).replace(/["\\\n\r]/g, '');
      ambientCover.style.backgroundImage = `url("${safeBgUrl}")`;
      ambientCover.classList.add('visible');
      applyAdaptiveCoverTint(track.cover_url);
    } else {
      vinylCover.classList.add('hidden');
      vinylPlaceholder.classList.remove('hidden');
      coverArtImg?.classList.add('hidden');
      coverArtPlaceholder?.classList.remove('hidden');
      visCover?.classList.add('hidden');
      visPlaceholder?.classList.remove('hidden');
      ambientCover.classList.remove('visible');
      document.documentElement.style.removeProperty('--cover-tint');
    }
  }
  if (track) {
    deckSource.className = 'source-badge tactical ' + track.source + (snap.is_buffering ? ' is-buffering' : '');
    deckSource.textContent = snap.is_buffering
      ? 'Буферизация...'
      : (track.source === 'vk' ? 'VK' : 'YT');
    deckSource.classList.remove('hidden');
    btnLike.classList.toggle('liked', track.liked);
    btnLike.setAttribute('aria-pressed', String(Boolean(track.liked)));
  }
  syncActiveTrackRow();
}

// Event Listeners
document.querySelectorAll('.nav-tab').forEach((btn) => {
  btn.addEventListener('click', () => switchView(btn.dataset.view));
});

const btnClearGlobalSearch = document.getElementById('btn-clear-global-search');
const syncSearchClearBtn = () => {
  btnClearGlobalSearch?.classList.toggle('hidden', !searchInput.value.trim());
};
searchInput.addEventListener('input', syncSearchClearBtn);
btnClearGlobalSearch?.addEventListener('click', () => {
  searchInput.value = '';
  syncSearchClearBtn();
  searchInput.focus();
  if (currentView === 'search') renderSearch();
});
searchInput.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') switchView('search');
});

searchPills.querySelectorAll('.seg-btn').forEach((pill) => {
  pill.addEventListener('click', () => {
    searchFilter = pill.dataset.source;
    searchPills.querySelectorAll('.seg-btn').forEach((p) => p.classList.toggle('active', p === pill));
    if (currentView === 'home') renderHome();
    else if (currentView === 'search' && searchInput.value.trim()) renderSearch();
    else if (currentView === 'library') renderLibrary();
    else if (currentView === 'playlists') renderPlaylists();
  });
});

btnVkChip.addEventListener('click', () => {
  if (homeCache?.vk_logged_in) switchView('settings');
  else openVkModal();
});

// Adaptive cover palette extraction (canvas tint for ambient background)
let adaptiveTintReqId = 0;
function applyAdaptiveCoverTint(url) {
  const reqId = ++adaptiveTintReqId;
  if (!url) {
    document.documentElement.style.removeProperty('--cover-tint');
    return;
  }
  const img = new Image();
  img.crossOrigin = 'anonymous';
  img.onload = () => {
    if (reqId !== adaptiveTintReqId) return;
    try {
      const size = 24;
      const canvas = document.createElement('canvas');
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;
      ctx.drawImage(img, 0, 0, size, size);
      const data = ctx.getImageData(0, 0, size, size).data;
      let rSum = 0;
      let gSum = 0;
      let bSum = 0;
      let wSum = 0;
      for (let i = 0; i < data.length; i += 4) {
        const r = data[i];
        const g = data[i + 1];
        const b = data[i + 2];
        const max = Math.max(r, g, b);
        const min = Math.min(r, g, b);
        const sat = max > 0 ? (max - min) / max : 0;
        const luma = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
        if (luma < 0.08 || luma > 0.92) continue;
        const weight = 0.25 + sat * 1.75;
        rSum += r * weight;
        gSum += g * weight;
        bSum += b * weight;
        wSum += weight;
      }
      if (wSum <= 0) return;
      const r = Math.min(255, Math.round(rSum / wSum));
      const g = Math.min(255, Math.round(gSum / wSum));
      const b = Math.min(255, Math.round(bSum / wSum));
      document.documentElement.style.setProperty('--cover-tint', `rgba(${r}, ${g}, ${b}, 0.28)`);
    } catch (_) {
      document.documentElement.style.removeProperty('--cover-tint');
    }
  };
  img.onerror = () => {
    if (reqId === adaptiveTintReqId) {
      document.documentElement.style.removeProperty('--cover-tint');
    }
  };
  img.src = url;
}

// Custom Window Controls
const appWin = window.__TAURI__?.window?.getCurrentWindow?.();
let isMiniMode = false;
let isMiniCompact = false;
let isMiniPinned = false;
const syncMiniWindow = async () => {
  document.body.classList.toggle('mini-mode', isMiniMode);
  document.body.classList.toggle('mini-compact', isMiniMode && isMiniCompact);
  const btn = document.getElementById('btn-mini-mode');
  if (btn) {
    btn.textContent = isMiniMode ? '⊞' : '⊡';
    btn.title = isMiniMode ? 'Развернуть полный режим' : 'Мини-плеер (только дека)';
  }
  const pinBtn = document.getElementById('btn-mini-pin');
  if (pinBtn) {
    pinBtn.classList.toggle('active', isMiniPinned);
    pinBtn.setAttribute('aria-pressed', String(isMiniPinned));
  }
  const compactBtn = document.getElementById('btn-mini-compact');
  if (compactBtn) {
    compactBtn.classList.toggle('active', isMiniCompact);
    compactBtn.setAttribute('aria-pressed', String(isMiniCompact));
    compactBtn.title = isMiniCompact ? 'Обычная мини-дека' : 'Компактная полоска';
  }
  try {
    await invoke('set_mini_mode', {
      mini: isMiniMode,
      compact: isMiniCompact,
      alwaysOnTop: isMiniMode ? isMiniPinned : false
    });
  } catch (e) {
    showToast('Мини-плеер: ' + String(e));
  }
};
document.getElementById('btn-mini-mode')?.addEventListener('click', () => {
  isMiniMode = !isMiniMode;
  if (!isMiniMode) {
    isMiniCompact = false;
  }
  syncMiniWindow();
});
document.getElementById('btn-mini-pin')?.addEventListener('click', () => {
  if (!isMiniMode) return;
  isMiniPinned = !isMiniPinned;
  syncMiniWindow();
});
document.getElementById('btn-mini-compact')?.addEventListener('click', () => {
  if (!isMiniMode) return;
  isMiniCompact = !isMiniCompact;
  syncMiniWindow();
});
document.getElementById('win-min')?.addEventListener('click', () => appWin?.minimize());
document.getElementById('win-max')?.addEventListener('click', () => appWin?.toggleMaximize());
document.getElementById('win-close')?.addEventListener('click', () => appWin?.close());

// Native VK Login Modal
const vkModal = document.getElementById('vk-modal');
const vkLoginInput = document.getElementById('vk-login-input');
const vkPassInput = document.getElementById('vk-pass-input');
const vk2faInput = document.getElementById('vk-2fa-input');
const vkCaptchaBox = document.getElementById('vk-captcha-box');
const vkCaptchaImg = document.getElementById('vk-captcha-img');
const vkCaptchaInput = document.getElementById('vk-captcha-input');
const vkLoginErr = document.getElementById('vk-login-err');
const btnVkSubmit = document.getElementById('btn-vk-submit');
const vkTokenInput = document.getElementById('vk-token-input');
let vkCaptchaSid = null;

function openVkModal() {
  vkLoginErr.textContent = '';
  vk2faInput.classList.add('hidden');
  vkCaptchaBox.classList.add('hidden');
  vk2faInput.value = '';
  vkCaptchaInput.value = '';
  vkCaptchaSid = null;
  if (isAndroidEnv) {
    document.getElementById('vk-other-methods')?.setAttribute('open', '');
    const btnBrowser = document.getElementById('btn-vk-browser');
    if (btnBrowser) btnBrowser.textContent = 'Войти через окно VK (внутри приложения)';
  }
  vkModal.classList.remove('hidden');
}

document.getElementById('btn-close-vk')?.addEventListener('click', () => vkModal.classList.add('hidden'));
vkModal?.addEventListener('click', (e) => {
  if (e.target === vkModal) vkModal.classList.add('hidden');
});

btnVkSubmit?.addEventListener('click', async () => {
  vkLoginErr.textContent = '';
  btnVkSubmit.disabled = true;
  btnVkSubmit.textContent = 'Вход...';
  try {
    const res = await invoke('vk_login_password', {
      login: vkLoginInput.value,
      password: vkPassInput.value,
      code2fa: vk2faInput.classList.contains('hidden') ? null : vk2faInput.value,
      captchaSid: vkCaptchaSid,
      captchaKey: vkCaptchaBox.classList.contains('hidden') ? null : vkCaptchaInput.value
    });
    if (res.status === 'ok') {
      vkModal.classList.add('hidden');
    } else if (res.status === 'need2fa') {
      vk2faInput.classList.remove('hidden');
      vkLoginErr.textContent = res.message || 'Введите код 2FA';
    } else if (res.status === 'need_captcha') {
      vkCaptchaSid = res.captcha_sid;
      vkCaptchaImg.src = res.captcha_img;
      vkCaptchaBox.classList.remove('hidden');
      vkLoginErr.textContent = 'Введите код с картинки';
    } else {
      const msg = res.message || 'Ошибка авторизации';
      if (/слишком много|too many|несколько часов|rate/i.test(msg)) {
        vkLoginErr.textContent = 'VK временно ограничил вход по паролю: нажмите «Войти по QR-коду» выше, он работает сразу.';
      } else {
        vkLoginErr.textContent = msg;
      }
    }
  } catch (err) {
    vkLoginErr.textContent = String(err);
  } finally {
    btnVkSubmit.disabled = false;
    btnVkSubmit.textContent = 'Войти по логину и паролю';
  }
});

document.getElementById('btn-vk-browser')?.addEventListener('click', () => {
  vkModal.classList.add('hidden');
  invoke('open_vk_login').catch((err) => {
    vkModal.classList.remove('hidden');
    if (vkLoginErr) vkLoginErr.textContent = String(err);
    showToast('Ошибка входа VK: ' + err);
  });
});

const ytModal = document.getElementById('yt-modal');
const ytCookieInput = document.getElementById('yt-cookie-input');
const ytLoginErr = document.getElementById('yt-login-err');

function openYtModal() {
  if (!isAndroidEnv) {
    invoke('open_yt_login').catch((err) => showToast('Ошибка входа YT: ' + err));
    return;
  }
  if (ytLoginErr) ytLoginErr.textContent = '';
  ytModal?.classList.remove('hidden');
}

document.getElementById('btn-close-yt')?.addEventListener('click', () => ytModal?.classList.add('hidden'));
ytModal?.addEventListener('click', (e) => {
  if (e.target === ytModal) ytModal.classList.add('hidden');
});
document.getElementById('btn-yt-open-browser')?.addEventListener('click', () => {
  ytModal?.classList.add('hidden');
  invoke('open_yt_login').catch((err) => {
    ytModal?.classList.remove('hidden');
    if (ytLoginErr) ytLoginErr.textContent = String(err);
    showToast('Ошибка входа YT: ' + err);
  });
});
document.getElementById('btn-yt-cookie-submit')?.addEventListener('click', async (e) => {
  const btn = e.currentTarget;
  const cookie = ytCookieInput?.value.trim() || '';
  if (!cookie) {
    if (ytLoginErr) ytLoginErr.textContent = 'Вставьте Cookie от music.youtube.com';
    return;
  }
  btn.disabled = true;
  btn.textContent = 'Проверка...';
  if (ytLoginErr) ytLoginErr.textContent = '';
  try {
    await invoke('yt_login_cookie', { cookie });
    ytModal?.classList.add('hidden');
    if (ytCookieInput) ytCookieInput.value = '';
    showToast('Вход в YouTube Music выполнен!');
  } catch (err) {
    if (ytLoginErr) ytLoginErr.textContent = String(err);
  } finally {
    btn.disabled = false;
    btn.textContent = 'Войти по Cookie';
  }
});

document.getElementById('btn-vk-token-submit')?.addEventListener('click', async () => {
  vkLoginErr.textContent = '';
  try {
    await invoke('vk_login_token', { token: vkTokenInput.value });
    vkModal.classList.add('hidden');
  } catch (err) {
    vkLoginErr.textContent = String(err);
  }
});

btnYtChip.addEventListener('click', () => {
  if (homeCache?.yt_logged_in) switchView('settings');
  else openYtModal();
});

btnPlay.addEventListener('click', () => invoke('toggle_play').catch(err => showToast(String(err))));
btnNext.addEventListener('click', () => invoke('next_track'));
btnPrev.addEventListener('click', () => invoke('prev_track'));
btnShuffle.addEventListener('click', () => invoke('toggle_shuffle'));
btnRepeat.addEventListener('click', () => invoke('cycle_repeat'));

btnLike.addEventListener('click', async () => {
  const track = playerSnapshot?.current_track;
  if (!track) return;
  try {
    const liked = await invoke('toggle_like', { track });
    if (track.source === 'yt') {
      showToast(liked ? `Сохранено в «Понравившиеся YouTube»: ${track.title}` : `Удалено из «Понравившиеся YouTube»`);
    }
  } catch (err) {
    showToast('Ошибка: ' + err);
  }
});

seekSlider.addEventListener('input', () => {
  isSeeking = true;
  timeCurrent.textContent = fmtTime(Number(seekSlider.value));
  setSliderFill(seekSlider);
});
seekSlider.addEventListener('change', () => {
  isSeeking = false;
  invoke('seek_to', { position: Number(seekSlider.value) });
});

volumeSlider.addEventListener('input', () => {
  setSliderFill(volumeSlider);
  invoke('set_volume', { volume: Number(volumeSlider.value) });
});

document.getElementById('deck-sleep-pill')?.addEventListener('click', async () => {
  await invoke('set_sleep_timer', { minutes: 0 });
  showToast('Таймер сна отменён');
});

document.getElementById('btn-deck-save-yt')?.addEventListener('click', () => {
  if (playerSnapshot?.current_track) openPlaylistPicker(playerSnapshot.current_track);
});

document.getElementById('btn-deck-save-vk')?.addEventListener('click', async (e) => {
  const track = playerSnapshot?.current_track;
  if (!track) return;
  const btn = e.currentTarget;
  btn.disabled = true;
  try {
    const addedTitle = await invoke('save_track_to_vk', { track });
    btn.classList.add('active');
    showToast(`Добавлено в Мою музыку VK: ${addedTitle}`);
  } catch (err) {
    showToast('Ошибка: ' + err);
  } finally {
    btn.disabled = false;
  }
});

const mobileDeckToggleBtn = document.getElementById('btn-mobile-deck-toggle');
const toggleMobileDeck = (forceState) => {
  if (!vinylDeck) return;
  const expanded = typeof forceState === 'boolean'
    ? vinylDeck.classList.toggle('mobile-expanded', forceState)
    : vinylDeck.classList.toggle('mobile-expanded');
  document.body.classList.toggle('mobile-sheet-open', expanded);
  if (mobileDeckToggleBtn) {
    mobileDeckToggleBtn.textContent = expanded ? '▼' : '▲';
    mobileDeckToggleBtn.setAttribute('aria-expanded', String(expanded));
  }
};
mobileDeckToggleBtn?.addEventListener('click', (e) => {
  e.stopPropagation();
  toggleMobileDeck();
});
document.getElementById('btn-mobile-queue')?.addEventListener('click', (e) => {
  e.stopPropagation();
  switchView('queue');
});
vinylDeck?.addEventListener('click', (e) => {
  if (window.innerWidth <= 768 && !vinylDeck.classList.contains('mobile-expanded')) {
    if (!e.target.closest('button') && !e.target.closest('input')) {
      toggleMobileDeck(true);
    }
  }
});

let deckTouchStartX = 0;
let deckTouchStartY = 0;
vinylDeck?.addEventListener('touchstart', (e) => {
  if (window.innerWidth > 768 || e.touches.length !== 1) return;
  deckTouchStartX = e.touches[0].clientX;
  deckTouchStartY = e.touches[0].clientY;
}, { passive: true });

vinylDeck?.addEventListener('touchend', (e) => {
  if (window.innerWidth > 768 || e.changedTouches.length !== 1) return;
  const dx = e.changedTouches[0].clientX - deckTouchStartX;
  const dy = e.changedTouches[0].clientY - deckTouchStartY;
  const isExpanded = vinylDeck.classList.contains('mobile-expanded');

  if (!isExpanded) {
    if (dy < -42 && Math.abs(dy) > Math.abs(dx)) {
      toggleMobileDeck(true);
    } else if (Math.abs(dx) > 54 && Math.abs(dx) > Math.abs(dy) * 1.4) {
      if (dx < 0) invoke('next_track');
      else invoke('prev_track');
    }
  } else if (dy > 70 && Math.abs(dy) > Math.abs(dx) * 1.3 && vinylDeck.scrollTop <= 2) {
    toggleMobileDeck(false);
  }
}, { passive: true });

let prevVolume = 85;
btnMute?.addEventListener('click', () => {
  const cur = Number(volumeSlider.value);
  if (cur > 0) {
    prevVolume = cur;
    invoke('set_volume', { volume: 0 });
  } else {
    invoke('set_volume', { volume: prevVolume || 85 });
  }
});

let currentLyricsTrackId = null;
let currentLyricsData = null;
let lastActiveLyricIdx = -1;
let lyricsAutoScroll = true;

const lyricsSourceBadge = document.getElementById('lyrics-source-badge');
const btnLyricsAutoScroll = document.getElementById('btn-lyrics-autoscroll');
const lyricsSyncControls = document.getElementById('lyrics-sync-controls');
const lyricsOffsetLabel = document.getElementById('lyrics-offset-label');
let lyricsOffsetSec = 0;

function loadLyricsOffset(trackId) {
  const saved = Number(localStorage.getItem(`scoutdeck_lrc_off_${trackId}`));
  lyricsOffsetSec = Number.isFinite(saved) ? saved : 0;
  if (lyricsOffsetLabel) {
    lyricsOffsetLabel.textContent = `${lyricsOffsetSec >= 0 ? '+' : ''}${lyricsOffsetSec.toFixed(1)}s`;
    if (lyricsOffsetSec === 0) lyricsOffsetLabel.textContent = '0.0s';
  }
}

function adjustLyricsOffset(delta) {
  if (!currentLyricsTrackId) return;
  lyricsOffsetSec = delta === null ? 0 : Math.round((lyricsOffsetSec + delta) * 10) / 10;
  localStorage.setItem(`scoutdeck_lrc_off_${currentLyricsTrackId}`, String(lyricsOffsetSec));
  if (lyricsOffsetLabel) {
    lyricsOffsetLabel.textContent = lyricsOffsetSec === 0
      ? '0.0s'
      : `${lyricsOffsetSec > 0 ? '+' : ''}${lyricsOffsetSec.toFixed(1)}s`;
  }
  lastActiveLyricIdx = -1;
  syncLyricsHighlight(playerSnapshot?.position || 0);
}

let lyricsSyncRafId = null;
let lyricsSnapPos = 0;
let lyricsSnapAt = 0;

function stopLyricsRaf() {
  if (lyricsSyncRafId !== null) {
    cancelAnimationFrame(lyricsSyncRafId);
    lyricsSyncRafId = null;
  }
}

function startLyricsRaf() {
  if (lyricsSyncRafId !== null) return;
  const tick = () => {
    if (!currentLyricsData?.synced || !vinylDeck?.classList.contains('lyrics-mode') || !playerSnapshot?.is_playing) {
      lyricsSyncRafId = null;
      return;
    }
    const elapsed = (performance.now() - lyricsSnapAt) / 1000;
    syncLyricsHighlight(lyricsSnapPos + Math.max(0, Math.min(2.0, elapsed)));
    lyricsSyncRafId = requestAnimationFrame(tick);
  };
  lyricsSyncRafId = requestAnimationFrame(tick);
}

function getInterpolatedPos() {
  const base = playerSnapshot?.position || 0;
  if (!playerSnapshot?.is_playing || !lyricsSnapAt) return base;
  const elapsed = (performance.now() - lyricsSnapAt) / 1000;
  return lyricsSnapPos + Math.max(0, Math.min(2.0, elapsed));
}

document.getElementById('btn-lyrics-slower')?.addEventListener('click', () => adjustLyricsOffset(-0.2));
document.getElementById('btn-lyrics-faster')?.addEventListener('click', () => adjustLyricsOffset(0.2));
lyricsOffsetLabel?.addEventListener('click', () => adjustLyricsOffset(null));

btnLyricsAutoScroll?.addEventListener('click', (e) => {
  e.preventDefault();
  e.stopPropagation();
  lyricsAutoScroll = !lyricsAutoScroll;
  btnLyricsAutoScroll.classList.toggle('active', lyricsAutoScroll);
  if (lyricsAutoScroll) {
    const pos = getInterpolatedPos();
    lastActiveLyricIdx = -1;
    syncLyricsHighlight(pos);
    positionLyricsTrack(lastActiveLyricIdx >= 0 ? lastActiveLyricIdx : 0, true);
    if (playerSnapshot?.is_playing && currentLyricsData?.synced) {
      startLyricsRaf();
    }
  }
});

function positionLyricsTrack(activeIdx, smooth = true) {
  const trackEl = lyricsBody?.querySelector('.lyrics-track');
  if (!trackEl) return;
  const rowEls = trackEl.querySelectorAll('.lyric-line');
  const idx = Math.max(0, Math.min(rowEls.length - 1, activeIdx));
  const target = rowEls[idx];
  if (!target) return;
  const viewportH = lyricsBody.clientHeight || 240;
  const trackRect = trackEl.getBoundingClientRect();
  const targetRect = target.getBoundingClientRect();
  const relativeCenter = (targetRect.top - trackRect.top) + targetRect.height / 2;
  const offset = Math.round(viewportH * 0.44 - relativeCenter);
  trackEl.style.transition = smooth ? 'transform 0.52s cubic-bezier(0.22, 1, 0.36, 1)' : 'none';
  trackEl.style.transform = `translate3d(0, ${offset}px, 0)`;
  lyricsBody.scrollTop = 0;
}

lyricsBody?.addEventListener('wheel', (e) => {
  if (!currentLyricsData?.synced) return;
  if (Math.abs(e.deltaY) > 6 && lyricsAutoScroll) {
    lyricsAutoScroll = false;
    btnLyricsAutoScroll?.classList.remove('active');
    const trackEl = lyricsBody.querySelector('.lyrics-track');
    if (trackEl) {
      const m = /translate3d\([^,]+,\s*([-\d.]+)px/.exec(trackEl.style.transform || '');
      const curY = m ? parseFloat(m[1]) : 0;
      trackEl.style.transition = 'none';
      trackEl.style.transform = `translate3d(0, ${curY}px, 0)`;
    }
  }
  const trackEl = lyricsBody.querySelector('.lyrics-track');
  if (trackEl) {
    const m = /translate3d\([^,]+,\s*([-\d.]+)px/.exec(trackEl.style.transform || '');
    const curY = m ? parseFloat(m[1]) : 0;
    const minY = Math.min(0, (lyricsBody.clientHeight || 240) - trackEl.scrollHeight - 40);
    const nextY = Math.max(minY, Math.min(120, curY - e.deltaY * 0.7));
    trackEl.style.transition = 'transform 0.14s ease-out';
    trackEl.style.transform = `translate3d(0, ${nextY}px, 0)`;
    e.preventDefault();
  }
}, { passive: false });

function syncDeckModeButtons() {
  const isLyrics = vinylDeck?.classList.contains('lyrics-mode');
  let visual = appConfig?.deck_visual || (isAndroidEnv ? 'cover' : 'vinyl');
  if (isAndroidEnv && visual === 'equalizer') visual = 'cover';
  const activeMode = isLyrics ? 'lyrics' : visual;
  document.querySelectorAll('.deck-mode-btn').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.deckMode === activeMode);
  });
}

function setLyricsMode(open) {
  vinylDeck?.classList.toggle('lyrics-mode', open);
  btnLyrics?.classList.toggle('active', open);
  syncDeckModeButtons();
  if (open) {
    const track = playerSnapshot?.current_track;
    if (!track) return;
    lyricsSnapPos = playerSnapshot?.position || 0;
    lyricsSnapAt = performance.now();
    if (currentLyricsTrackId !== track.id || !currentLyricsData) {
      loadSmartLyrics(track);
    } else if (currentLyricsData?.synced) {
      lastActiveLyricIdx = -1;
      syncLyricsHighlight(getInterpolatedPos());
      if (playerSnapshot?.is_playing) startLyricsRaf();
    }
  } else {
    stopLyricsRaf();
  }
}

function syncLyricsHighlight(posSec) {
  if (!currentLyricsData || !currentLyricsData.synced || !vinylDeck?.classList.contains('lyrics-mode')) return;
  const effectivePos = posSec + lyricsOffsetSec;
  const lines = currentLyricsData.lines;
  let activeIdx = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].time_sec !== null && lines[i].time_sec <= effectivePos) {
      activeIdx = i;
    } else if (lines[i].time_sec !== null && lines[i].time_sec > effectivePos) {
      break;
    }
  }

  if (activeIdx === lastActiveLyricIdx) return;
  lastActiveLyricIdx = activeIdx;

  const rowEls = lyricsBody.querySelectorAll('.lyric-line');
  rowEls.forEach((el, idx) => {
    const dist = activeIdx >= 0 ? Math.abs(idx - activeIdx) : idx;
    el.classList.toggle('active', idx === activeIdx);
    el.classList.toggle('near', activeIdx >= 0 && dist === 1);
    el.classList.toggle('mid', activeIdx >= 0 && dist === 2);
    el.classList.toggle('past', activeIdx >= 0 && idx < activeIdx);
    el.classList.toggle('upcoming', (activeIdx < 0 && idx > 0) || (activeIdx >= 0 && idx > activeIdx));
  });

  if (lyricsAutoScroll && activeIdx >= 0) {
    positionLyricsTrack(activeIdx, true);
  }
}

function renderLyricsResult(res) {
  currentLyricsData = res;
  if (lyricsSourceBadge) {
    lyricsSourceBadge.textContent = res.synced ? (res.source || 'Синхронно') : res.source;
    lyricsSourceBadge.className = 'source-badge ' + (res.synced ? 'vk' : 'yt');
    lyricsSourceBadge.classList.remove('hidden');
  }
  btnLyricsAutoScroll?.classList.toggle('hidden', !res.synced);
  lyricsSyncControls?.classList.toggle('hidden', !res.synced);
  if (currentLyricsTrackId) loadLyricsOffset(currentLyricsTrackId);

  const linesHtml = res.lines
    .map((line, idx) => {
      const cls = res.synced ? 'lyric-line synced upcoming' : 'lyric-line plain';
      const txt = line.text ? esc(line.text) : '&nbsp;';
      return `<div class="${cls}" data-lidx="${idx}">${txt}</div>`;
    })
    .join('');

  lyricsBody.innerHTML = res.synced
    ? `<div class="lyrics-track">${linesHtml}</div>`
    : linesHtml;

  if (res.synced) {
    lyricsBody.querySelectorAll('.lyric-line.synced').forEach((el) => {
      el.addEventListener('click', () => {
        const idx = Number(el.dataset.lidx);
        const t = res.lines[idx]?.time_sec;
        if (typeof t === 'number') {
          lyricsAutoScroll = true;
          btnLyricsAutoScroll?.classList.add('active');
          const seekTarget = Math.max(0, t - lyricsOffsetSec);
          invoke('seek_to', { position: seekTarget });
          syncLyricsHighlight(seekTarget);
        }
      });
    });
    lastActiveLyricIdx = -1;
    syncLyricsHighlight(playerSnapshot?.position || 0);
    if (lastActiveLyricIdx >= 0) {
      positionLyricsTrack(lastActiveLyricIdx, false);
    }
  }
}

async function loadSmartLyrics(track) {
  currentLyricsTrackId = track.id;
  currentLyricsData = null;
  lastActiveLyricIdx = -1;
  lyricsSourceBadge?.classList.add('hidden');
  lyricsBody.innerHTML = '<p class="section-sub" style="text-align:center; padding:24px 0;">Ищу текст...</p>';

  try {
    const res = await invoke('get_smart_lyrics', { track });
    if (currentLyricsTrackId !== track.id) return;
    renderLyricsResult(res);
  } catch (err) {
    if (currentLyricsTrackId !== track.id) return;
    const guessed = track.title.replace(/\[[^\]]*\]|\([^\)]*\)/g, '').split('|')[0].trim();
    lyricsBody.innerHTML = `
      <div style="display:flex; flex-direction:column; gap:10px; align-items:center; justify-content:center; padding:18px 8px; text-align:center;">
        <p class="section-sub">${esc(String(err))}</p>
        <div style="display:flex; gap:6px; width:100%;">
          <input id="lyrics-manual-q" class="text-input" type="text" value="${esc(guessed)}" placeholder="Название трека..." style="flex:1; padding:6px 10px; font-size:12px;" />
          <button id="btn-lyrics-manual" class="secondary-btn" style="padding:6px 10px; font-size:12px;">Найти</button>
        </div>
      </div>`;
    const qInput = document.getElementById('lyrics-manual-q');
    const qBtn = document.getElementById('btn-lyrics-manual');
    const runManual = async () => {
      const q = qInput?.value.trim();
      if (!q) return;
      qBtn.disabled = true;
      try {
        const res = await invoke('search_lyrics_manual', { query: q, duration: track.duration || 0 });
        if (currentLyricsTrackId !== track.id) return;
        renderLyricsResult(res);
      } catch (e2) {
        showToast(String(e2));
        qBtn.disabled = false;
      }
    };
    qBtn?.addEventListener('click', runManual);
    qInput?.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') runManual();
    });
  }
}

btnLyrics?.addEventListener('click', () => {
  if (!playerSnapshot?.current_track) return;
  const next = !vinylDeck?.classList.contains('lyrics-mode');
  setLyricsMode(next);
});

btnDeckCache?.addEventListener('click', async () => {
  const track = playerSnapshot?.current_track;
  if (track) await toggleTrackOfflineCache(track, btnDeckCache);
});

document.getElementById('btn-close-lyrics')?.addEventListener('click', () => setLyricsMode(false));

// Deck visual/lyrics mode switch (Винил / Спектр / Текст)
document.querySelectorAll('.deck-mode-btn').forEach((btn) => {
  btn.addEventListener('click', async () => {
    const mode = btn.dataset.deckMode;
    if (mode === 'lyrics') {
      if (!playerSnapshot?.current_track) {
        showToast('Сначала запустите трек');
        return;
      }
      setLyricsMode(true);
      return;
    }
    setLyricsMode(false);
    if (!appConfig) appConfig = await invoke('get_config');
    appConfig.deck_visual = mode;
    vinylDeck?.classList.toggle('visual-cover', mode === 'cover');
    vinylDeck?.classList.toggle('visual-equalizer', mode === 'equalizer');
    syncDeckModeButtons();
    await invoke('save_app_config', { newCfg: appConfig }).catch(() => {});
  });
});

// Deck Capabilities Popover (✦ Опции)
const btnDeckOptions = document.getElementById('btn-deck-options');
const deckOptionsPopover = document.getElementById('deck-options-popover');
const optSpinVinyl = document.getElementById('opt-spin-vinyl');
const optNormalize = document.getElementById('opt-normalize');
const optCacheTracks = document.getElementById('opt-cache-tracks');
const optAudioFocus = document.getElementById('opt-audio-focus');
const optAudioFocusRow = document.getElementById('opt-audio-focus-row');

function syncDeckOptionsUI() {
  if (!appConfig) return;
  if (optSpinVinyl) optSpinVinyl.checked = appConfig.spin_vinyl !== false;
  if (optNormalize) optNormalize.checked = Boolean(appConfig.normalize_audio);
  if (optCacheTracks) optCacheTracks.checked = appConfig.cache_tracks === true;
  if (optAudioFocusRow) optAudioFocusRow.classList.toggle('hidden', !isLinuxDesktop);
  if (optAudioFocus) optAudioFocus.checked = appConfig.pause_on_external_audio !== false;
  syncDeckModeButtons();
}

btnDeckOptions?.addEventListener('click', async (e) => {
  e.stopPropagation();
  if (!appConfig) appConfig = await invoke('get_config');
  syncDeckOptionsUI();
  const isOpen = deckOptionsPopover ? !deckOptionsPopover.classList.toggle('hidden') : false;
  btnDeckOptions.setAttribute('aria-expanded', String(isOpen));
  if (window.innerWidth <= 768) {
    mobileSheetBackdrop?.classList.toggle('hidden', !isOpen);
  }
});

mobileSheetBackdrop?.addEventListener('click', closeMobileSheets);
document.getElementById('mob-opt-close')?.addEventListener('click', closeMobileSheets);
document.getElementById('mob-opt-save-yt')?.addEventListener('click', () => {
  closeMobileSheets();
  document.getElementById('btn-deck-save-yt')?.click();
});
document.getElementById('mob-opt-save-vk')?.addEventListener('click', () => {
  closeMobileSheets();
  document.getElementById('btn-deck-save-vk')?.click();
});
document.getElementById('mob-opt-cache')?.addEventListener('click', () => {
  closeMobileSheets();
  btnDeckCache?.click();
});

window.__scoutdeckHandleBack = function () {
  if (trackActionSheet && !trackActionSheet.classList.contains('hidden')) {
    closeMobileSheets();
    return true;
  }
  if (deckOptionsPopover && !deckOptionsPopover.classList.contains('hidden')) {
    closeMobileSheets();
    return true;
  }
  for (const m of [eqModal, vkModal, ytModal, downloadsModal]) {
    if (m && !m.classList.contains('hidden')) {
      m.classList.add('hidden');
      return true;
    }
  }
  if (vinylDeck && vinylDeck.classList.contains('mobile-expanded')) {
    toggleMobileDeck(false);
    return true;
  }
  if (currentView !== 'home') {
    switchView('home');
    return true;
  }
  return false;
};

document.addEventListener('click', (e) => {
  if (
    deckOptionsPopover &&
    !deckOptionsPopover.classList.contains('hidden') &&
    !deckOptionsPopover.contains(e.target) &&
    e.target !== btnDeckOptions
  ) {
    closeMobileSheets();
  }
});

async function saveDeckOptionPatch(patch) {
  if (!appConfig) appConfig = await invoke('get_config');
  Object.assign(appConfig, patch);
  await invoke('save_app_config', { newCfg: appConfig });
  if (playerSnapshot) applySnapshot(playerSnapshot);
}

optSpinVinyl?.addEventListener('change', () => saveDeckOptionPatch({ spin_vinyl: optSpinVinyl.checked }));
optNormalize?.addEventListener('change', () => saveDeckOptionPatch({ normalize_audio: optNormalize.checked }));
optCacheTracks?.addEventListener('change', () => saveDeckOptionPatch({ cache_tracks: optCacheTracks.checked }));
optAudioFocus?.addEventListener('change', async () => {
  await saveDeckOptionPatch({ pause_on_external_audio: optAudioFocus.checked });
  showToast(optAudioFocus.checked ? 'Пауза при чужом звуке включена' : 'Пауза при чужом звуке отключена');
});

document.querySelectorAll('[data-deck-sleep]').forEach((btn) => {
  btn.addEventListener('click', async () => {
    const mins = Number(btn.dataset.deckSleep);
    await invoke('set_sleep_timer', { minutes: mins });
    showToast(mins === 0 ? 'Таймер сна выключен' : `Таймер сна: ${mins} мин`);
    closeMobileSheets();
    if (currentView === 'home') renderHome();
  });
});

document.getElementById('opt-open-queue')?.addEventListener('click', () => {
  closeMobileSheets();
  switchView('queue');
});

// Disable native browser context menu outside text inputs
document.addEventListener('contextmenu', (e) => {
  const tag = (e.target.tagName || '').toLowerCase();
  if (tag !== 'input' && tag !== 'textarea') {
    e.preventDefault();
  }
});

// Keyboard Shortcuts
document.addEventListener('keydown', (e) => {
  if (e.code === 'Escape') {
    let closed = false;
    const dynModals = document.querySelectorAll('.sd-modal-backdrop');
    if (dynModals.length > 0) {
      dynModals[dynModals.length - 1].remove();
      closed = true;
    }
    if (eqModal && !eqModal.classList.contains('hidden')) {
      eqModal.classList.add('hidden');
      closed = true;
    }
    if (vkModal && !vkModal.classList.contains('hidden')) {
      vkModal.classList.add('hidden');
      closed = true;
    }
    if (ytModal && !ytModal.classList.contains('hidden')) {
      ytModal.classList.add('hidden');
      closed = true;
    }
    if (downloadsModal && !downloadsModal.classList.contains('hidden')) {
      downloadsModal.classList.add('hidden');
      closed = true;
    }
    if (deckOptionsPopover && !deckOptionsPopover.classList.contains('hidden')) {
      deckOptionsPopover.classList.add('hidden');
      btnDeckOptions?.setAttribute('aria-expanded', 'false');
      closed = true;
    }
    if (closed) {
      e.preventDefault();
      return;
    }
  }
  const tag = (e.target.tagName || '').toLowerCase();
  if (e.ctrlKey && e.code === 'KeyF') {
    e.preventDefault();
    searchInput.focus();
    return;
  }
  if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
  const isInteractiveTarget = tag === 'button' || tag === 'a' || tag === 'summary' || e.target.isContentEditable;
  if (e.code === 'Space') {
    if (e.defaultPrevented || isInteractiveTarget || e.repeat) return;
    e.preventDefault();
    btnPlay.click();
  } else if (e.ctrlKey && e.code === 'ArrowRight') {
    e.preventDefault();
    invoke('next_track');
  } else if (e.ctrlKey && e.code === 'ArrowLeft') {
    e.preventDefault();
    invoke('prev_track');
  } else if (e.code === 'ArrowRight') {
    invoke('seek_to', { position: (playerSnapshot?.position || 0) + 5 });
  } else if (e.code === 'ArrowLeft') {
    invoke('seek_to', { position: Math.max(0, (playerSnapshot?.position || 0) - 5) });
  } else if (e.code === 'KeyS' && !e.ctrlKey && !e.metaKey) {
    invoke('toggle_shuffle');
  } else if (e.code === 'KeyM' && !e.ctrlKey && !e.metaKey) {
    btnMute?.click();
  }
});

btnEqToggle.addEventListener('click', async () => {
  if (!appConfig) appConfig = await invoke('get_config');
  renderEqualizer();
  eqModal.classList.remove('hidden');
});

btnCloseEq.addEventListener('click', () => eqModal.classList.add('hidden'));
eqModal.addEventListener('click', (e) => {
  if (e.target === eqModal) eqModal.classList.add('hidden');
});

const downloadsModal = document.getElementById('downloads-modal');
const btnDownloadsChip = document.getElementById('btn-downloads-chip');
const dlStatusDot = document.getElementById('dl-status-dot');
const dlChipLabel = document.getElementById('dl-chip-label');
const dlModalSub = document.getElementById('dl-modal-sub');
const dlProgressBar = document.getElementById('dl-progress-bar');
const dlItemsList = document.getElementById('dl-items-list');

function renderDownloadQueue(snap) {
  if (!snap) return;
  const total = snap.total || 0;
  const done = snap.completed || 0;
  const failed = snap.failed || 0;
  const pct = total > 0 ? Math.round(((done + failed) / total) * 100) : 0;

  if (dlStatusDot) dlStatusDot.classList.toggle('online', Boolean(snap.active));
  if (dlChipLabel) {
    dlChipLabel.textContent = snap.active
      ? `⬇ ${done}/${total}`
      : (total > 0 ? `⬇ ${done}/${total}` : '⬇ Загрузки');
  }
  if (dlModalSub) {
    if (total === 0) {
      dlModalSub.textContent = 'Очередь загрузок пуста';
    } else {
      dlModalSub.textContent = `Готово: ${done} из ${total}` + (failed > 0 ? ` · Ошибок: ${failed}` : '') + (snap.active ? ' · Идёт загрузка...' : '');
    }
  }
  if (dlProgressBar) dlProgressBar.style.width = `${pct}%`;

  if (dlItemsList) {
    if (total === 0) {
      dlItemsList.innerHTML = '<p class="section-sub" style="text-align:center; padding:18px 0;">Нет активных или недавних загрузок.</p>';
    } else {
      dlItemsList.innerHTML = snap.items.map((item) => {
        const badgeColor = item.status === 'done'
          ? 'color:#4ade80;'
          : item.status === 'error'
            ? 'color:#ff7b91;'
            : item.status === 'downloading'
              ? 'color:var(--accent);'
              : 'color:var(--text-dim);';
        return `
          <div style="display:flex; align-items:center; justify-content:space-between; gap:10px; padding:8px 10px; border-radius:10px; background:rgba(255,255,255,0.04);">
            <div style="min-width:0; flex:1;">
              <div style="font-size:13px; font-weight:600; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;">${esc(item.track.title)}</div>
              <div style="font-size:11.5px; color:var(--text-dim); white-space:nowrap; overflow:hidden; text-overflow:ellipsis;">${esc(item.track.artist)} · ${item.track.source.toUpperCase()}${item.error ? `: ${esc(item.error)}` : ''}</div>
            </div>
            <span style="font-size:12px; font-weight:600; flex-shrink:0; ${badgeColor}">${esc(item.stage)}</span>
          </div>`;
      }).join('');
    }
  }
}

async function openDownloadsModal() {
  downloadsModal?.classList.remove('hidden');
  try {
    const snap = await invoke('get_download_queue');
    renderDownloadQueue(snap);
  } catch (_) {}
}

btnDownloadsChip?.addEventListener('click', () => openDownloadsModal());
document.getElementById('btn-close-downloads')?.addEventListener('click', () => downloadsModal?.classList.add('hidden'));
downloadsModal?.addEventListener('click', (e) => {
  if (e.target === downloadsModal) downloadsModal.classList.add('hidden');
});
document.getElementById('btn-dl-open-folder')?.addEventListener('click', () => {
  invoke('open_offline_folder').catch((e) => showToast('Ошибка: ' + e));
});
document.getElementById('btn-dl-retry')?.addEventListener('click', () => {
  invoke('retry_failed_downloads').catch((e) => showToast('Ошибка: ' + e));
});
document.getElementById('btn-dl-clear')?.addEventListener('click', () => {
  invoke('clear_finished_downloads').catch((e) => showToast('Ошибка: ' + e));
});
document.getElementById('btn-dl-cancel')?.addEventListener('click', () => {
  invoke('cancel_pending_downloads').catch((e) => showToast('Ошибка: ' + e));
});

listen('download-queue-state', (e) => renderDownloadQueue(e.payload));

// Secret Easter-Eggs: click brand 5x or type "minecraft"/"creeper", or type "tf2"/"mannco"/"pootis"
async function unlockSecretTheme(storageKey, themeId, activeToast) {
  localStorage.setItem(storageKey, '1');
  const nextTheme = appConfig?.theme === themeId ? 'obsidian' : themeId;
  if (appConfig) {
    appConfig = { ...appConfig, theme: nextTheme };
    applyTheme(nextTheme, appConfig.accent_color, appConfig.game_mode, appConfig.bg_effect);
    await invoke('save_app_config', { newCfg: appConfig }).catch(() => {});
  } else {
    applyTheme(nextTheme, null, false);
  }
  showToast(nextTheme === themeId ? activeToast : 'Тема возвращена на Obsidian');
  if (currentView === 'settings') renderSettings();
}

function unlockMinecraftTheme() {
  return unlockSecretTheme(
    'unimusic_mc_unlocked',
    'minecraft',
    '⛏ Achievement Get! Секретная тема Minecraft включена!'
  );
}

function unlockTf2Theme() {
  return unlockSecretTheme(
    'unimusic_tf2_unlocked',
    'tf2',
    '🎩 Mann Co. Crate! Секретная тема TF2 включена!'
  );
}

let mcBrandClicks = 0;
let mcClickTimer = null;
document.querySelector('.brand')?.addEventListener('click', () => {
  mcBrandClicks++;
  clearTimeout(mcClickTimer);
  mcClickTimer = setTimeout(() => { mcBrandClicks = 0; }, 2200);
  if (mcBrandClicks === 3) {
    showToast('Что-то крафтится... (ещё 2 клика)');
  } else if (mcBrandClicks >= 5) {
    mcBrandClicks = 0;
    unlockMinecraftTheme();
  }
});

let mcKeyBuf = '';
document.addEventListener('keydown', (e) => {
  const tag = document.activeElement?.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA') return;
  if (e.key && e.key.length === 1) {
    mcKeyBuf = (mcKeyBuf + e.key.toLowerCase()).slice(-10);
    if (mcKeyBuf.endsWith('minecraft') || mcKeyBuf.endsWith('creeper')) {
      mcKeyBuf = '';
      unlockMinecraftTheme();
    } else if (mcKeyBuf.endsWith('tf2') || mcKeyBuf.endsWith('mannco') || mcKeyBuf.endsWith('pootis')) {
      mcKeyBuf = '';
      unlockTf2Theme();
    }
  }
});

listen('player-state', (e) => applySnapshot(e.payload));
listen('audio-effect-error', (e) => showToast(String(e.payload)));
listen('player-error', (e) => {
  const msg = e.payload?.message || e.payload || 'Не удалось воспроизвести трек';
  showToast('Ошибка потока: ' + msg);
});
listen('like-sync-status', (e) => {
  const p = e.payload;
  if (p?.message && p.ok === false) {
    showToast(p.message);
  }
});
listen('track-cached', (e) => {
  const { id, cached } = e.payload || {};
  if (!id) return;
  if (cached) cachedTrackIds.add(id);
  else cachedTrackIds.delete(id);

  document.querySelectorAll('.track-row').forEach((row) => {
    if (row.dataset.trackId === String(id)) {
      updateCacheButtonUI(row.querySelector('.track-cache-btn'), Boolean(cached), false);
    }
  });
  if (playerSnapshot?.current_track?.id === id) {
    updateCacheButtonUI(btnDeckCache, Boolean(cached), false);
  }
  if (currentView === 'offline' && !cached) {
    renderOffline();
  }
});
listen('player-pos', (e) => {
  if (!playerSnapshot) return;
  playerSnapshot.position = e.payload.position;
  if (e.payload.duration > 0) playerSnapshot.duration = e.payload.duration;
  if (!isSeeking) {
    const dur = playerSnapshot.duration || playerSnapshot.current_track?.duration || 0;
    seekSlider.max = dur > 0 ? dur : 100;
    seekSlider.value = playerSnapshot.position || 0;
    timeCurrent.textContent = fmtTime(playerSnapshot.position);
    timeTotal.textContent = fmtTime(dur);
    setSliderFill(seekSlider);
  }
  lyricsSnapPos = playerSnapshot.position || 0;
  lyricsSnapAt = performance.now();
  syncLyricsHighlight(lyricsSnapPos);
  if (playerSnapshot.is_playing && currentLyricsData?.synced && vinylDeck?.classList.contains('lyrics-mode')) {
    startLyricsRaf();
  } else {
    stopLyricsRaf();
  }
});
listen('library-changed', () => {
  homeCache = null;
  if (currentView === 'library') renderLibrary(true).catch(error => showToast(String(error)));
});
listen('auth-error', (e) => showToast(String(e.payload)));
listen('vk-auth-changed', (e) => {
  homeCache = null;
  updateAuthChips(Boolean(e.payload), undefined);
  showToast(e.payload ? 'Вход в VK выполнен!' : 'Вы вышли из VK');
  if (currentView === 'home') renderHome(true);
  else if (currentView === 'library') renderLibrary();
  else if (currentView === 'playlists') renderPlaylists();
  else if (currentView === 'settings') renderSettings();
});
listen('yt-auth-changed', (e) => {
  homeCache = null;
  updateAuthChips(undefined, Boolean(e.payload));
  showToast(e.payload ? 'Вход в YouTube Music выполнен!' : 'Вы вышли из YouTube Music');
  if (currentView === 'home') renderHome(true);
  else if (currentView === 'library') renderLibrary();
  else if (currentView === 'playlists') renderPlaylists();
  else if (currentView === 'settings') renderSettings();
});

let latestUpdateInfo = null;
let activeOtaBtn = null;

listen('warp-status', (event) => {
  const badge = document.getElementById('warp-status-badge');
  const st = event.payload;
  if (!badge || !st) return;
  badge.textContent = st.message || 'Отключен';
  badge.style.color =
    st.state === 'connected'
      ? '#34d399'
      : st.state === 'fallback'
        ? '#f59e0b'
        : st.state === 'error'
          ? '#ff5c77'
          : st.state === 'downloading' || st.state === 'registering' || st.state === 'connecting'
            ? 'var(--accent)'
            : 'var(--text-dim)';
});

listen('warp-log', (event) => {
  const box = document.getElementById('warp-logs-box');
  const line = event.payload;
  if (!box || !line) return;
  if (box.textContent === 'Логи usque пусты') {
    box.textContent = line;
  } else {
    box.textContent += '\n' + line;
  }
  box.scrollTop = box.scrollHeight;
});

listen('ota-progress', (event) => {
  const p = event.payload;
  if (!p) return;
  const statusEl = document.getElementById('settings-ota-status');
  if (statusEl) {
    statusEl.textContent = p.message;
    statusEl.style.color = p.stage === 'error' ? '#ff5c77' : 'var(--accent)';
  }
  if (activeOtaBtn) {
    activeOtaBtn.textContent = p.message;
  }
});

async function runAutoInstallUpdate(btnEl, defaultText) {
  if (!latestUpdateInfo) return;
  if (latestUpdateInfo.can_auto_install && latestUpdateInfo.download_url) {
    activeOtaBtn = btnEl || null;
    if (btnEl) {
      btnEl.disabled = true;
      btnEl.textContent = 'Подготовка...';
    }
    try {
      await invoke('install_update', { downloadUrl: latestUpdateInfo.download_url });
    } catch (err) {
      const statusEl = document.getElementById('settings-ota-status');
      if (statusEl) {
        statusEl.textContent = 'Ошибка обновления: ' + err;
        statusEl.style.color = '#ff5c77';
      }
      showToast('Ошибка обновления: ' + err);
      if (btnEl) {
        btnEl.disabled = false;
        btnEl.textContent = defaultText;
      }
    } finally {
      activeOtaBtn = null;
    }
  } else if (latestUpdateInfo.html_url) {
    invoke('open_external_url', { url: latestUpdateInfo.html_url }).catch(() => {
      window.open(latestUpdateInfo.html_url, '_blank');
    });
  }
}

async function checkForUpdates(manual = false) {
  const statusEl = document.getElementById('settings-ota-status');
  const settingsBtn = document.getElementById('btn-check-ota');
  if (manual && statusEl) {
    statusEl.textContent = 'Проверка...';
    statusEl.style.color = 'var(--text-dim)';
  }
  if (manual && settingsBtn) {
    settingsBtn.disabled = true;
    settingsBtn.textContent = 'Проверка...';
  }
  try {
    const info = await invoke('check_for_update');
    latestUpdateInfo = info;
    if (statusEl) {
      statusEl.style.color = 'var(--text-dim)';
      statusEl.textContent = info.has_update
        ? `Доступна v${info.latest_version} (текущая v${info.current_version})${info.asset_name ? ` · ${info.asset_name}` : ''}`
        : `Установлена актуальная версия v${info.current_version}`;
    }
    if (settingsBtn) {
      settingsBtn.disabled = false;
      if (info.has_update) {
        settingsBtn.className = 'primary-btn';
        settingsBtn.textContent = info.can_auto_install
          ? `Обновить до v${info.latest_version}`
          : `Открыть релиз v${info.latest_version}`;
        settingsBtn.onclick = () =>
          runAutoInstallUpdate(settingsBtn, settingsBtn.textContent);
      } else {
        settingsBtn.className = 'secondary-btn';
        settingsBtn.textContent = 'Проверить обновления';
        settingsBtn.onclick = () => checkForUpdates(true);
      }
    }
    if (info.has_update) {
      const banner = document.getElementById('ota-banner');
      const text = document.getElementById('ota-banner-text');
      const btn = document.getElementById('btn-ota-install');
      if (text) text.textContent = `Доступно обновление ScoutDeck v${info.latest_version}`;
      if (btn) btn.textContent = info.can_auto_install ? 'Обновить' : 'Скачать';
      banner?.classList.remove('hidden');
      if (manual) showToast(`Доступна новая версия v${info.latest_version}!`);
    } else if (manual) {
      showToast(`У тебя уже последняя версия (v${info.current_version})`);
    }
  } catch (err) {
    if (settingsBtn) {
      settingsBtn.disabled = false;
      settingsBtn.textContent = 'Проверить обновления';
    }
    if (statusEl) {
      statusEl.textContent = `Ошибка проверки: ${err}`;
      statusEl.style.color = '#ff5c77';
    }
    if (manual) showToast('Ошибка проверки обновлений: ' + err);
  }
}

document.getElementById('btn-ota-dismiss')?.addEventListener('click', () => {
  document.getElementById('ota-banner')?.classList.add('hidden');
});

document.getElementById('btn-ota-install')?.addEventListener('click', () => {
  const btn = document.getElementById('btn-ota-install');
  runAutoInstallUpdate(btn, 'Обновить');
});

function initMobileGestures() {
  if (!isAndroidEnv || !vinylDeck) return;
  const deckOptsEl = document.getElementById('deck-options-popover');
  if (deckOptsEl && deckOptsEl.parentElement !== document.body) {
    document.body.appendChild(deckOptsEl);
  }
  let startX = 0;
  let startY = 0;
  let dx = 0;
  let dy = 0;
  let tracking = false;
  let axis = null;
  let rafId = 0;
  const stageEl = vinylDeck.querySelector('.deck-stage');

  const applyFrame = () => {
    rafId = 0;
    if (!tracking) return;
    const expanded = vinylDeck.classList.contains('mobile-expanded');
    if (axis === 'y') {
      if (expanded && dy > 0) {
        const damped = Math.min(dy * 0.85, 340);
        vinylDeck.style.transform = `translate3d(0, ${damped}px, 0)`;
      } else if (!expanded && dy < 0) {
        const damped = Math.max(dy * 0.5, -72);
        vinylDeck.style.transform = `translate3d(0, ${damped}px, 0)`;
      }
    } else if (axis === 'x' && expanded && stageEl) {
      const clamped = Math.max(-110, Math.min(110, dx * 0.72));
      stageEl.style.transform = `translate3d(${clamped}px, 0, 0)`;
      stageEl.style.opacity = String(Math.max(0.45, 1 - Math.abs(clamped) / 170));
    }
  };

  vinylDeck.addEventListener('touchstart', (e) => {
    if (e.touches.length !== 1) return;
    if (e.target.closest('input, button, .lyrics-body')) return;
    startX = e.touches[0].clientX;
    startY = e.touches[0].clientY;
    dx = 0;
    dy = 0;
    axis = null;
    tracking = true;
    vinylDeck.style.transition = 'none';
    if (stageEl) stageEl.style.transition = 'none';
  }, { passive: true });

  vinylDeck.addEventListener('touchmove', (e) => {
    if (!tracking || e.touches.length !== 1) return;
    dx = e.touches[0].clientX - startX;
    dy = e.touches[0].clientY - startY;
    if (!axis && (Math.abs(dx) > 8 || Math.abs(dy) > 8)) {
      axis = Math.abs(dy) >= Math.abs(dx) ? 'y' : 'x';
    }
    if (!rafId) rafId = requestAnimationFrame(applyFrame);
  }, { passive: true });

  const finishGesture = () => {
    if (!tracking) return;
    tracking = false;
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    const expanded = vinylDeck.classList.contains('mobile-expanded');
    vinylDeck.style.transition = 'transform 0.22s cubic-bezier(0.22, 1, 0.36, 1)';
    vinylDeck.style.transform = '';

    if (axis === 'x' && expanded && stageEl && Math.abs(dx) > 64) {
      const dir = dx < 0 ? -1 : 1;
      stageEl.style.transition = 'transform 0.14s ease-out, opacity 0.14s ease-out';
      stageEl.style.transform = `translate3d(${dir * 48}px, 0, 0)`;
      stageEl.style.opacity = '0';
      if (dir < 0) btnNext?.click();
      else btnPrev?.click();
      setTimeout(() => {
        stageEl.style.transition = 'none';
        stageEl.style.transform = `translate3d(${-dir * 32}px, 0, 0)`;
        void stageEl.offsetWidth;
        stageEl.style.transition = 'transform 0.2s cubic-bezier(0.22, 1, 0.36, 1), opacity 0.2s ease';
        stageEl.style.transform = '';
        stageEl.style.opacity = '';
      }, 145);
      return;
    }

    if (stageEl) {
      stageEl.style.transition = 'transform 0.2s cubic-bezier(0.22, 1, 0.36, 1), opacity 0.18s ease';
      stageEl.style.transform = '';
      stageEl.style.opacity = '';
    }
    if (axis === 'y') {
      if (!expanded && dy < -44) {
        toggleMobileDeck(true);
      } else if (expanded && dy > 82) {
        toggleMobileDeck(false);
      }
    }
  };

  vinylDeck.addEventListener('touchend', finishGesture, { passive: true });
  vinylDeck.addEventListener('touchcancel', finishGesture, { passive: true });
}

// Init
function initNewYearSnow() {
  const canvas = document.getElementById('snow-canvas');
  if (!canvas || !canvas.getContext) return;
  if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  const ctx = canvas.getContext('2d');
  const optSnow = document.getElementById('opt-snow');
  let enabled = localStorage.getItem('sd_snow') !== '0';
  document.body.classList.toggle('no-snow', !enabled);
  if (optSnow) {
    optSnow.checked = enabled;
    optSnow.addEventListener('change', () => {
      enabled = optSnow.checked;
      localStorage.setItem('sd_snow', enabled ? '1' : '0');
      document.body.classList.toggle('no-snow', !enabled);
      if (enabled && !rafId) {
        lastTs = performance.now();
        rafId = requestAnimationFrame(tick);
      }
    });
  }

  let width = 0;
  let height = 0;
  let dpr = 1;
  let flakes = [];
  let rafId = 0;
  let lastTs = performance.now();

  const makeFlake = (randomY) => {
    const far = Math.random() < 0.6;
    return {
      x: Math.random() * width,
      y: randomY ? Math.random() * height : -8 - Math.random() * 24,
      r: far ? (1.0 + Math.random() * 1.4) : (2.1 + Math.random() * 2.1),
      vy: far ? (16 + Math.random() * 18) : (28 + Math.random() * 26),
      swayAmp: far ? (8 + Math.random() * 10) : (14 + Math.random() * 16),
      swayFreq: 0.45 + Math.random() * 0.65,
      phase: Math.random() * Math.PI * 2,
      drift: -4 + Math.random() * 10,
      alpha: far ? (0.28 + Math.random() * 0.3) : (0.5 + Math.random() * 0.36)
    };
  };

  const resize = () => {
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    width = window.innerWidth;
    height = window.innerHeight;
    canvas.width = Math.max(1, Math.floor(width * dpr));
    canvas.height = Math.max(1, Math.floor(height * dpr));
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const target = Math.min(64, Math.max(22, Math.round((width * height) / 24000)));
    while (flakes.length < target) flakes.push(makeFlake(true));
    if (flakes.length > target) flakes.length = target;
  };

  const tick = (now) => {
    rafId = 0;
    if (!enabled || document.visibilityState === 'hidden' || document.body.classList.contains('mini-compact')) {
      return;
    }
    const dt = Math.min(0.05, Math.max(0.001, (now - lastTs) / 1000));
    lastTs = now;
    const tSec = now / 1000;

    ctx.clearRect(0, 0, width, height);
    for (let i = 0; i < flakes.length; i++) {
      const f = flakes[i];
      f.y += f.vy * dt;
      f.x += f.drift * dt;
      const drawX = f.x + Math.sin(tSec * f.swayFreq + f.phase) * f.swayAmp;
      if (f.y > height + 10) {
        flakes[i] = makeFlake(false);
        continue;
      }
      if (f.x < -30) f.x = width + 20;
      else if (f.x > width + 30) f.x = -20;

      ctx.beginPath();
      ctx.arc(drawX, f.y, f.r, 0, Math.PI * 2);
      ctx.fillStyle = `rgba(235, 244, 255, ${f.alpha.toFixed(2)})`;
      ctx.fill();
    }
    rafId = requestAnimationFrame(tick);
  };

  resize();
  window.addEventListener('resize', () => {
    resize();
    if (enabled && !rafId) {
      lastTs = performance.now();
      rafId = requestAnimationFrame(tick);
    }
  });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && enabled && !rafId) {
      lastTs = performance.now();
      rafId = requestAnimationFrame(tick);
    }
  });
  if (enabled) rafId = requestAnimationFrame(tick);
}

(async () => {
  initNewYearSnow();
  initMobileGestures();
  appConfig = await invoke('get_config');
  applyTheme(appConfig.theme, appConfig.accent_color, appConfig.game_mode, appConfig.bg_effect);
  const snap = await invoke('get_snapshot');
  applySnapshot(snap);
  renderHome();
  setTimeout(() => checkForUpdates(false), 4000);
})();
