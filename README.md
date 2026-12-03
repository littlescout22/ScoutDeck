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

## 🎛️ Возможности

| Функция | Описание |
| :--- | :--- |
| **Единая библиотека** | Поиск по **VK Музыке** и **YouTube Music** (включая каверы, ремиксы и видео), рекомендации, плейлисты VK и импорт плейлистов/джемов YouTube по ссылке |
| **Умный синхронный текст** | Встраивается прямо на место винила с анимацией в стиле TikTok; поддержка субтитров YouTube, базы LRCLIB и текстов VK |
| **Оффлайн-кэш в Opus** | Выборочное или автоматическое сохранение треков на диск (~96 кбит/с) с контролем квоты |
| **Звук и эквалайзер** | 10-полосный эквалайзер `mpv`, нормализация громкости, встроенный прокси-менеджер (отдельно для VK и YouTube) |
| **Темы и визуал** | 4 темы (`Obsidian`, `Cyber Deck`, `Retro CRT`, `Minimal Zen`), переключение **Винил / Спектр-эквалайзер**, режим «FPS-буст» |
| **Интеграция с ОС** | Системный трей и медиа-клавиши (MPRIS на Linux) |

---

<details>
<summary>🛠️ Сборка из исходников и публикация в AUR (для разработчиков)</summary>

### Сборка вручную
```bash
git clone https://github.com/littlescout22/ScoutDeck.git
cd ScoutDeck/src-tauri
cargo build --release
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
