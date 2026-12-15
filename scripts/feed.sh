#!/usr/bin/env bash
# Builds what installed copies of Rampa need to update themselves, from the
# app that dmg.sh has built:
#
#   target/release/Rampa-<version>.zip   the app
#   target/release/latest.json           its version and signature
#
# RAMPA_UPDATE_KEY is the path of the private key (PEM) that belongs to
# assets/update-key.bin. Rampa does not install anything signed with another
# key, so losing it cuts installed copies off from updates.
set -euo pipefail
cd "$(dirname "$0")/.."

key="${RAMPA_UPDATE_KEY:?is the path of the private key for updates}"
app="target/release/Rampa.app"
plist="$app/Contents/Info.plist"
version="$(plutil -extract CFBundleShortVersionString raw "$plist")"
minimum="$(plutil -extract LSMinimumSystemVersion raw "$plist")"
zip="target/release/Rampa-$version.zip"
feed="target/release/latest.json"

# The public key is the uncompressed point at the end of its DER form.
if ! openssl pkey -in "$key" -pubout -outform DER | tail -c 65 | cmp -s - assets/update-key.bin; then
    echo "error: RAMPA_UPDATE_KEY does not belong to assets/update-key.bin" >&2
    exit 1
fi
codesign --verify --strict "$app"
lipo "$app/Contents/MacOS/rampa" -verify_arch arm64 x86_64

rm -f "$zip" "$feed"
ditto -c -k --keepParent "$app" "$zip"
signature="$(openssl dgst -sha256 -sign "$key" "$zip" | base64 | tr -d '\n')"
printf '{"version":"%s","minimum_system":"%s","signature":"%s"}\n' \
    "$version" "$minimum" "$signature" > "$feed"

echo "Built $zip and $feed"
