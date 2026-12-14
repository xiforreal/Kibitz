# Kibitz

A native Linux chess game-review app (Rust + Slint). Reviews start the moment a game opens, with move-quality icons, arrows, eval graph, live engine lines, themes and piece sets.

## Install (Arch / CachyOS)

```fish
sudo pacman -S --needed base-devel git fontconfig libxkbcommon wayland alsa-lib stockfish
rustup default stable
git clone https://github.com/xiforreal/kibitz && cd kibitz
./scripts/install.sh
```

If `stockfish` isn't in your repos, use the AUR (`yay -S stockfish`) or point Settings → Engine at any Stockfish binary (En Croissant's is auto-detected).

## Update

`./scripts/update.sh`, or Settings → Updates → *Check for updates* → *Update & restart*. Settings (`~/.config/kibitz`) and cached reviews (`~/.cache/kibitz`) are kept outside the repo, and only changed crates are recompiled.

## Keys
← → step · ↑ ↓ start/end · F flip · E engine · R retry the move · N next key moment
