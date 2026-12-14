#!/usr/bin/env bash
# Pull the latest Kibitz, rebuild only what changed, and install it. Settings and review cache live outside the repo.
set -euo pipefail
cd "$(dirname "$0")/.."
git pull --ff-only
cargo build --release
install -Dm755 target/release/kibitz "$HOME/.local/bin/kibitz"
echo "Kibitz updated."
