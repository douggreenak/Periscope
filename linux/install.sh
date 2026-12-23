#!/bin/sh
# Builds Periscope and installs it for the current user.
set -e
cd "$(dirname "$0")/.."
ID=io.github.douggreenak.Periscope
data="${XDG_DATA_HOME:-$HOME/.local/share}"
cargo build --release -p periscope
install -Dm755 target/release/periscope "$HOME/.local/bin/periscope"
mkdir -p "$data/applications"
sed "s|^Exec=periscope|Exec=$HOME/.local/bin/periscope|" "linux/data/$ID.desktop" > "$data/applications/$ID.desktop"
install -Dm644 "linux/data/$ID.svg" "$data/icons/hicolor/scalable/apps/$ID.svg"
update-desktop-database "$data/applications" 2>/dev/null || true
echo "Installed. Run: periscope PICTURE"
