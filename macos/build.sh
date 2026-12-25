#!/bin/sh
# Builds macos/build/Periscope.app. Needs Rust and the Swift command line tools.
set -e
cd "$(dirname "$0")"
# Also for the C code some libraries build, which would otherwise need this Mac's version.
export MACOSX_DEPLOYMENT_TARGET=13.0
# UNIVERSAL=1 builds for Intel and Apple silicon; needs Xcode and both Rust targets.
if [ -n "$UNIVERSAL" ]; then
    for arch in x86_64 aarch64; do
        (cd .. && cargo build --release -p periscope-core --target $arch-apple-darwin)
    done
    mkdir -p ../target/universal
    lipo -create -output ../target/universal/libperiscope_core.a \
        ../target/x86_64-apple-darwin/release/libperiscope_core.a \
        ../target/aarch64-apple-darwin/release/libperiscope_core.a
    PERISCOPE_CORE="$(cd ../target/universal && pwd)/libperiscope_core.a"
    export PERISCOPE_CORE
    set -- --arch arm64 --arch x86_64
else
    (cd .. && cargo build --release -p periscope-core)
    set --
fi
# Swift does not notice a new core, and would keep the old one in the app.
rm -f "$(swift build -c release "$@" --show-bin-path)/Periscope"
swift build -c release "$@"
app=build/Periscope.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" build/icon.iconset
cp "$(swift build -c release "$@" --show-bin-path)/Periscope" "$app/Contents/MacOS/"
cp Info.plist "$app/Contents/"
if [ -n "$VERSION" ]; then
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" \
        -c "Set :CFBundleVersion $VERSION" "$app/Contents/Info.plist"
fi
cp ../LICENSE ../LICENSE-EXCEPTION "$app/Contents/Resources/"
for size in 16 32 128 256 512; do
    sips -z $size $size icon.png --out build/icon.iconset/icon_${size}x${size}.png >/dev/null
    sips -z $((size * 2)) $((size * 2)) icon.png --out build/icon.iconset/icon_${size}x${size}@2x.png >/dev/null
done
iconutil -c icns build/icon.iconset -o "$app/Contents/Resources/Periscope.icns"
sh sign.sh "$app"
echo "Built macos/$app"
