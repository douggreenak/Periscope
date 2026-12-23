#!/bin/sh
# Builds macos/build/Periscope.app. Needs Rust and the Swift command line tools.
set -e
cd "$(dirname "$0")"
(cd .. && cargo build --release -p periscope-core)
swift build -c release
app=build/Periscope.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" build/icon.iconset
cp "$(swift build -c release --show-bin-path)/Periscope" "$app/Contents/MacOS/"
cp Info.plist "$app/Contents/"
for size in 16 32 128 256 512; do
    sips -z $size $size icon.png --out build/icon.iconset/icon_${size}x${size}.png >/dev/null
    sips -z $((size * 2)) $((size * 2)) icon.png --out build/icon.iconset/icon_${size}x${size}@2x.png >/dev/null
done
iconutil -c icns build/icon.iconset -o "$app/Contents/Resources/Periscope.icns"
# Ad-hoc signature: runs on this Mac. Distribution needs a Developer ID.
codesign --force --sign - "$app"
echo "Built macos/$app"
