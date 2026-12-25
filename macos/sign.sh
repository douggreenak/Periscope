#!/bin/sh
# Signs an app: sign.sh Periscope.app
#
# With SIGN_P12 (a certificate and its key, in base64) and SIGN_PASSWORD, every
# release has the same signer. macOS ties permissions such as Full Disk Access
# to that, so they outlast updates. The certificate is Periscope's own, not one
# from Apple. Without it the signature is ad hoc, which runs just as well but
# is a stranger to macOS after every build.
set -e
app=$1
if [ -z "$SIGN_P12" ]; then
    codesign --force --sign - "$app"
    exit
fi
work=$(mktemp -d)
keys="$work/sign.keychain-db"
before=$(security list-keychains -d user | tr -d '"')
finish() {
    # shellcheck disable=SC2086 # One argument for each keychain.
    security list-keychains -d user -s $before
    security delete-keychain "$keys" 2>/dev/null || true
    rm -rf "$work"
}
trap finish EXIT
(umask 077 && printf %s "$SIGN_P12" | base64 -D >"$work/sign.p12")
lock=$(uuidgen)
security create-keychain -p "$lock" "$keys"
security unlock-keychain -p "$lock" "$keys"
security import "$work/sign.p12" -k "$keys" -P "$SIGN_PASSWORD" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple: -k "$lock" "$keys" >/dev/null 2>&1
# codesign only looks in listed keychains.
# shellcheck disable=SC2086
security list-keychains -d user -s "$keys" $before
who=$(security find-identity -p codesigning "$keys" | awk '/[0-9]+\)/ {print $2; exit}')
codesign --force --sign "$who" --keychain "$keys" "$app"
codesign --verify --strict "$app"
