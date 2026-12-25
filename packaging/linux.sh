#!/bin/sh
# Builds dist/periscope_VERSION_amd64.deb and a .tar.gz from a release build.
#   ./packaging/linux.sh VERSION
set -e
cd "$(dirname "$0")/.."
version="$1"
ID=io.github.douggreenak.Periscope
PERISCOPE_VERSION="$version" cargo build --release --locked -p periscope

root="$(mktemp -d)"
chmod 755 "$root"
install -Dm755 target/release/periscope "$root/usr/bin/periscope"
install -Dm644 "linux/data/$ID.desktop" "$root/usr/share/applications/$ID.desktop"
install -Dm644 "linux/data/$ID.svg" "$root/usr/share/icons/hicolor/scalable/apps/$ID.svg"
install -Dm644 LICENSE "$root/usr/share/doc/periscope/copyright"
cat LICENSE-EXCEPTION >> "$root/usr/share/doc/periscope/copyright"
python3 packaging/notices.py "$root/usr/share/doc/periscope/THIRD-PARTY-NOTICES"

mkdir -p dist
tar -C "$root/usr" -czf "dist/periscope-$version-linux-x86_64.tar.gz" .

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: periscope
Version: $version
Section: graphics
Priority: optional
Architecture: amd64
Maintainer: Periscope <douggreenak@users.noreply.github.com>
Depends: libc6 (>= 2.39), libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5)
Recommends: libgtk-4-media-gstreamer, gstreamer1.0-libav, gstreamer1.0-plugins-good, heif-gdk-pixbuf, ffmpeg, pkexec
Homepage: https://github.com/douggreenak/Periscope
Description: fast viewer for every kind of file
 Opens pictures, camera RAW, video, audio, 3D models, PDF, text, archives
 and, failing all else, the bytes of a file.
CONTROL
dpkg-deb --root-owner-group --build "$root" "dist/periscope_${version}_amd64.deb"
rm -rf "$root"
