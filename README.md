<div align="center">

<img src="ui/scoutdeck-logo.svg" alt="ScoutDeck" width="96" height="96" />

# ScoutDeck

**Нативный музыкальный плеер для VK Музыки и YouTube Music в киберпанк-эстетике**

[![Release](https://img.shields.io/github/v/release/littlescout22/ScoutDeck?style=for-the-badge&color=00f0ff&labelColor=0b0d13)](https://github.com/littlescout22/ScoutDeck/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-ff2a85?style=for-the-badge&labelColor=0b0d13)](https://github.com/littlescout22/ScoutDeck/releases/latest)
[![Tech](https://img.shields.io/badge/Rust%20%2B%20Tauri%20v2-mpv-f7931e?style=for-the-badge&labelColor=0b0d13)](#)
[![License](https://img.shields.io/github/license/littlescout22/ScoutDeck?style=for-the-badge&color=8b5cf6&labelColor=0b0d13)](LICENSE)

</div>

---

## ⚡ Установка

### 🪟 Windows (в 1 клик, всё включено)
1. Перейди на страницу [**Releases**](https://github.com/littlescout22/ScoutDeck/releases/latest).
2. Скачай и запусти установщик **`ScoutDeck_..._x64-setup.exe`**.
3. Готово — `mpv`, `yt-dlp` и `ffmpeg` уже вшиты в установщик, дополнительно ничего ставить не нужно.

### 🐧 Linux
- **Готовый пакет:** скачай `.deb` или `.AppImage` со страницы [**Releases**](https://github.com/littlescout22/ScoutDeck/releases/latest).
- **Системные зависимости** *(если ещё не установлены)*:
  ```bash
  # Arch / CachyOS
  sudo pacman -S mpv ffmpeg yt-dlp webkit2gtk-4.1

  # Ubuntu / Debian
  sudo apt install mpv ffmpeg yt-dlp libwebkit2gtk-4.1-0
  ```

---

## 📋 История изменений (v2.0.0 → v2.1.2)

- **v2.1.2** *(включает 2.1.1)* — лёгкий новогодний снег ❄ (выключается в меню деки, замирает в фоне); смешанные локальные плейлисты VK + YouTube, выбор плейлиста при сохранении трека, редактирование названия/описания, поиск по плейлистам, виртуальные папки через `/` в названии, сохранение текущей очереди и локальные копии онлайн-плейлистов; drag-and-drop в очереди и просмотр следующего трека в панели плеера; обновлённый мини-плеер (закрепление поверх всех окон и компактная полоска); адаптивный оттенок фона под цвет обложки, плавный фейд громкости и запрет ухода ПК в сон во время воспроизведения; починены сборка и падение на старте в Linux, загрузка больших плейлистов VK и YouTube Music, удаление треков при включённом фильтре, надёжность сохранения локальных плейлистов, лайки (❤️) для VK и YouTube и логи `YT_PERF`; ошибки на отдельных треках YouTube больше не ломают профили для всей библиотеки; подкручены попытки подключения WARP и проверка сети *(стабильность YouTube и WARP во всех сетях и регионах пока проверяется)*.

- **v2.1.0** — полная переделка системы плейлистов (единая витрина локальных + VK + YouTube, расширенные подборки до 36 карточек из `home`/`explore`/`charts` с дедупликацией), **умный авто-плейлист** с выбором настроения (8 режимов, лёгкий O(n)-алгоритм без нагрузки), **свои обложки с онлайн-поиском 600×600** и загрузкой с диска, обновлённый **«Обзор»** («Быстрый микс», «Быстрый доступ», компактный «Таймер и история»), **лайк YouTube в 1 клик** с автосохранением в «Понравившиеся YouTube» и синхронизацией в «ScoutDeck Saved», переработанные секретные темы **Team Fortress 2 (Mann Co. HUD)** и **Minecraft GUI**, **Shuffle с историей проигранных** без повторов, параллельный поиск VK + YT и debounce фильтров, фикс YouTube под VPN (приоритет клиента `IOS`, fallback на WARP, передача `Origin`/`Referer`, TTL кэша 10 мин), защита `mpv` (убран `reconnect_at_eof=1`, разделён `paused-for-cache`), чистая нижняя панель деки (без дубля «Текст»), стековые модалки и усиленный OTA (проверка PE/ELF-заголовков, атомарная установка на Linux/Windows).
- **v2.0.11** — встроенный **Cloudflare WARP (`usque` / MASQUE)** для YouTube и `googlevideo.com` (каскад `--http2`, подмена SNI, ротация IPv4, HTTP→SOCKS5 мост для `mpv`, живые логи и кнопка сброса ключей), строгий раздельный роутинг (VK всегда напрямую), полностью переработанные OTA-обновления на Linux и Windows (GitHub API JSON, замена `.exe.old` / `0o755`, прогресс в % и лог `ota.log`), перенос кнопки «Записать конфиг» в карточку роутинга.
- **v2.0.10** — режим мини-плеера (`⊡`), фоновые эффекты (орбы, неоновая сетка, аврора, чистый), автозапуск на Windows/Linux, 1:1 микс VK + YouTube, стабильный реконнект `mpv` на Windows, адаптивный эквалайзер в мини-режиме, фиксы сохранения настроек и тем `Minimal Zen` / `Retro CRT`.
- **v2.0.9** — исправлено OTA-обновление на Windows (удалён UNC-префикс `\\?\` через `.bat`) и открытие релиза на Linux (`xdg-open`).
- **v2.0.8** — принудительное завершение фонового `mpv` при выходе и удалении приложения.
- **v2.0.7** — вход в VK по QR-коду (изолированная сессия), автоизвлечение токена из ссылки, тихое OTA-обновление в 1 клик.
- **v2.0.5** — чистый минимальный размер окна (`1080×640`), перенос кнопок тем в Настройках.
- **v2.0.1** — добавлена система OTA-обновлений через GitHub Releases.
- **v2.0.0** — первый публичный релиз **ScoutDeck** (Windows-установщик с вшитыми `mpv`, `yt-dlp` и `ffmpeg`).

---

## 🎛️ Возможности

| Функция | Описание |
| :--- | :--- |
| **Единая библиотека** | Поиск по **VK Музыке** и **YouTube Music**, рекомендации, смешанные локальные плейлисты VK + YouTube, виртуальные папки через `/`, поиск и локальные копии онлайн-плейлистов |
| **Удобный плеер и очередь** | Drag-and-drop в очереди, следующий трек в панели, мини-плеер (поверх всех окон / компактная полоска), плавный фейд громкости, адаптивный оттенок фона и новогодний снег ❄ |
| **Умный синхронный текст** | Встраивается прямо на место винила с анимацией в стиле TikTok; поддержка субтитров YouTube, базы LRCLIB и текстов VK |
| **Оффлайн-кэш в Opus** | Выборочное или автоматическое сохранение треков на диск (~96 кбит/с) с контролем квоты |
| **Звук и эквалайзер** | 10-полосный эквалайзер `mpv`, нормализация громкости, встроенный прокси-менеджер (отдельно для VK и YouTube) |
| **Темы и визуал** | 4 темы (`Obsidian`, `Cyber Deck`, `Retro CRT`, `Minimal Zen`), переключение **Винил / Спектр-эквалайзер**, режим «FPS-буст» |
| **Интеграция с ОС** | Системный трей, медиа-клавиши (MPRIS на Linux) и запрет ухода ПК в сон во время воспроизведения |

---

<details>
<summary>🛠️ Сборка из исходников и публикация в AUR (для разработчиков)</summary>

### Локальный запуск на Arch Linux / CachyOS

Из корня проекта в fish или bash выполните

```fish
sudo pacman -S --needed base-devel rust pkgconf gtk3 webkit2gtk-4.1 dbus libayatana-appindicator mpv ffmpeg yt-dlp
cargo run --locked --manifest-path src-tauri/Cargo.toml
```

Если используете rustup с установленным stable, уберите `rust` из команды pacman.

### Сборка вручную
```bash
git clone https://github.com/littlescout22/ScoutDeck.git
cd ScoutDeck/src-tauri
cargo build --release --locked
./target/release/scoutdeck
```

### Сборка для Arch Linux (AUR)
Используй готовый [`PKGBUILD`](PKGBUILD). После публикации тега обнови контрольные суммы:
```bash
updpkgsums && makepkg -si
```

</details>

---

## 🤝 Авторы и разработка

- **[@littlescout22](https://github.com/littlescout22)** — идея проекта, концепция дизайна, тестирование и публикация.
- **Antigravity (Google Deepmind)** — разработка значительной части кодовой базы (Rust-бэкенд на Tauri v2, интеграция `mpv` / `yt-dlp` / VK Музыки, оффлайн-кэш, синхронный текст и настройка CI/CD).
