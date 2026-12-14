#!/usr/bin/env bash
# First-time install: build, put the binary in ~/.local/bin, add a launcher with an icon.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
install -Dm755 target/release/kibitz "$HOME/.local/bin/kibitz"
install -Dm644 assets/icon.png "$HOME/.local/share/icons/hicolor/256x256/apps/kibitz.png"
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/kibitz.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Kibitz
Comment=Chess game review
Exec=$HOME/.local/bin/kibitz %f
Icon=kibitz
Terminal=false
Categories=Game;BoardGame;
MimeType=application/x-chess-pgn;
StartupWMClass=kibitz
DESK
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
echo "Installed. Launch Kibitz from your app menu, or run: kibitz"
