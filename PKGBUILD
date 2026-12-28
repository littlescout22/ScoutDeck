# Maintainer: littlescout <littlescout@users.noreply.github.com>
pkgname=scoutdeck
pkgver=2.1.1
pkgrel=1
pkgdesc="Киберпанк-дека для VK Музыки и YouTube Music (Tauri + Rust + mpv)"
arch=('x86_64')
url="https://github.com/littlescout22/ScoutDeck"
license=('MIT')
depends=(
  'webkit2gtk-4.1'
  'gtk3'
  'dbus'
  'mpv'
  'ffmpeg'
  'yt-dlp'
  'libayatana-appindicator'
)
optdepends=("libnotify: track notifications" "qt6-tools: KDE shortcuts with qdbus6")
makedepends=(
  'rust'
  'pkgconf'
  'openssl'
)
provides=('scoutdeck' 'unimusic')
conflicts=('unimusic')
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=('d80916bbeca180ff984ea8416f56f1fd15aa09e97619ddaa3cd043771907aaf5')

prepare() {
  cd "$srcdir/ScoutDeck-$pkgver/src-tauri"
  export RUSTUP_TOOLCHAIN=stable
  # Backport the startup and KDE fixes until the next upstream release.
  sed -i '/^pub fn warm_up_async(/,/^}/s/tokio::spawn/tauri::async_runtime::spawn/' src/ytmusic.rs
  sed -i '/fn desktop_entry(/,/^    }/s/"unimusic"/"scoutdeck"/' src/mpris.rs
  cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
  cd "$srcdir/ScoutDeck-$pkgver/src-tauri"
  export RUSTUP_TOOLCHAIN=stable
  export CARGO_TARGET_DIR=target
  cargo build --frozen --release
}

package() {
  cd "$srcdir/ScoutDeck-$pkgver"
  install -Dm755 "src-tauri/target/release/scoutdeck" "$pkgdir/usr/bin/scoutdeck"
  ln -s /usr/bin/scoutdeck "$pkgdir/usr/bin/unimusic"

  install -Dm644 "ui/scoutdeck-logo.svg" "$pkgdir/usr/share/icons/hicolor/scalable/apps/scoutdeck.svg"
  install -Dm644 "src-tauri/icons/icon.png" "$pkgdir/usr/share/icons/hicolor/256x256/apps/scoutdeck.png"
  install -Dm644 "LICENSE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE"

  install -Dm644 /dev/stdin "$pkgdir/usr/share/applications/scoutdeck.desktop" <<'EOF'
[Desktop Entry]
Name=ScoutDeck
Comment=Киберпанк-дека для VK Музыки и YouTube Music
Exec=/usr/bin/scoutdeck %U
Icon=scoutdeck
Terminal=false
Type=Application
Categories=AudioVideo;Audio;Player;
StartupWMClass=scoutdeck
Keywords=music;vk;youtube;player;scoutdeck;
EOF
}
