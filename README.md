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

## Highlights
- Frameless window with its own rounded title bar (tabs, update pill, min/max/close, edge resizing) — no KDE title bar to disable.
- 7 app themes × 8 accent colours, 8 board themes, 6 piece sets.
- Right-click a square for a red mark, right-drag for arrows (knight moves draw an L); Ctrl = green, Shift = blue, Alt = red.
- Synthesised wooden move / capture / castle / check / game-end sounds.
- Click an engine line to play it on the board.

## Sounds
Built-in wood move/capture sounds come from Lichess's open sound set (see `assets/sounds/LICENSE.md`). To use your own (for example sounds you own from another app), drop `move`, `capture`, `check`, `castle` and `end` files (`.ogg`, `.mp3`, `.wav` or `.flac`) into `~/.config/kibitz/sounds/` and restart. Crash reports go to `~/.cache/kibitz/crash.log`.
