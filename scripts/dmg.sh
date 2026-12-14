#!/usr/bin/env bash
# Builds target/release/Rampa-<version>.dmg with a universal Rampa.app.
#
# RAMPA_SIGN_IDENTITY signs the app and the disk image, see bundle.sh.
# A signed image is also notarized when one of these is set:
#
#   RAMPA_NOTARY_PROFILE   a profile saved by `notarytool store-credentials`
#   RAMPA_NOTARY_KEY       path of an App Store Connect API key (.p8), along
#                          with RAMPA_NOTARY_KEY_ID and RAMPA_NOTARY_ISSUER
set -euo pipefail
cd "$(dirname "$0")/.."

identity="${RAMPA_SIGN_IDENTITY:--}"
notary=()
if [[ -n "${RAMPA_NOTARY_PROFILE-}" ]]; then
    notary=(--keychain-profile "$RAMPA_NOTARY_PROFILE")
elif [[ -n "${RAMPA_NOTARY_KEY-}" ]]; then
    notary=(
        --key "$RAMPA_NOTARY_KEY"
        --key-id "${RAMPA_NOTARY_KEY_ID:?is needed with RAMPA_NOTARY_KEY}"
        --issuer "${RAMPA_NOTARY_ISSUER:?is needed with RAMPA_NOTARY_KEY}"
    )
fi
if ((${#notary[@]})) && [[ "$identity" == "-" ]]; then
    echo "error: notarization needs RAMPA_SIGN_IDENTITY" >&2
    exit 1
fi

./scripts/bundle.sh --universal

app="target/release/Rampa.app"
version="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
dmg="target/release/Rampa-$version.dmg"

work="$(mktemp -d)"
mount="$work/mount"
cleanup() {
    if [[ -d "$mount/Rampa.app" ]]; then
        hdiutil detach -quiet "$mount" || hdiutil detach -quiet -force "$mount"
    fi
    rm -rf "$work/contents"
    rmdir "$mount" "$work"
}
trap cleanup EXIT

mkdir "$work/contents" "$mount"
ditto "$app" "$work/contents/Rampa.app"
ln -s /Applications "$work/contents/Applications"
hdiutil create -quiet -ov -volname Rampa -srcfolder "$work/contents" \
    -fs HFS+ -format ULMO "$dmg"

if [[ "$identity" != "-" ]]; then
    codesign --force --timestamp --sign "$identity" "$dmg"
fi
if ((${#notary[@]})); then
    xcrun notarytool submit "$dmg" --wait "${notary[@]}"
    # Fails when Apple rejected the image.
    xcrun stapler staple "$dmg"
fi

# Look at the result the way a user gets it, without opening a Finder window.
hdiutil verify -quiet "$dmg"
hdiutil attach -quiet -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg"
codesign --verify --strict "$mount/Rampa.app"
lipo "$mount/Rampa.app/Contents/MacOS/rampa" -verify_arch arm64 x86_64
if [[ "$(readlink "$mount/Applications")" != "/Applications" ]]; then
    echo "error: the Applications link is missing" >&2
    exit 1
fi

echo "Built $dmg"
