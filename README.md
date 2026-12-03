# ScoutDeck

Нативный музыкальный плеер для **VK Музыки** и **YouTube Music** в киберпанк-эстетике (Rust + Tauri v2 + `mpv`).

## Возможности
- **Единая библиотека:** поиск (включая каверы, ремиксы и видео YouTube), рекомендации, плейлисты VK и импорт любых плейлистов/джемов YouTube по ссылке.
- **Умный синхронный текст:** встраивается прямо на место винила с TikTok-style анимацией, поддержкой субтитров YouTube, LRCLIB и VK Музыки.
- **Оффлайн-кэш в Opus (~96 кбит/с):** выборочное или автоматическое кэширование треков на диск с квотой.
- **Визуал и звук:** 10-полосный эквалайзер `mpv`, нормализация громкости, 4 темы (`Obsidian`, `Cyber Deck`, `Retro CRT`, `Minimal Zen`), режим **Винил / Спектр-эквалайзер**, режим «FPS-буст».

## Зависимости (Linux)
- `mpv`, `ffmpeg`, `yt-dlp`, `webkit2gtk-4.1`

## Сборка из исходников
```bash
cd src-tauri
cargo build --release
```

## Публикация релиза (GitHub + Windows `.exe`/`.msi` + AUR)
1. Инициализируйте репозиторий и отправьте на GitHub:
   ```bash
   git init
   git add .
   git commit -m "ScoutDeck v2.0.0"
   git branch -M main
   git remote add origin https://github.com/<USER>/ScoutDeck.git
   git push -u origin main
   git tag v2.0.0
   git push origin v2.0.0
   ```
2. GitHub Actions ([release.yml](.github/workflows/release.yml)) автоматически соберёт **Windows (`.exe` / `.msi`)** и **Linux** релиз.
3. Для **AUR** используйте готовый [PKGBUILD](PKGBUILD) (после публикации тега `v2.0.0` обновите `url` и `sha256sums` через `updpkgsums && makepkg --printsrcinfo > .SRCINFO`).
