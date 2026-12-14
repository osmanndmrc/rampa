#!/usr/bin/env bash
# Builds and signs target/release/Rampa.app.
#
#   ./scripts/bundle.sh               for this Mac's architecture
#   ./scripts/bundle.sh --universal   for Apple Silicon and Intel
#
# The signature is ad hoc unless RAMPA_SIGN_IDENTITY names a certificate, such
# as "Developer ID Application: Name (TEAMID)".
set -euo pipefail
cd "$(dirname "$0")/.."

universal=false
case "${1-}" in
    "") ;;
    --universal) universal=true ;;
    *)
        echo "usage: $0 [--universal]" >&2
        exit 2
        ;;
esac

app="target/release/Rampa.app"
binary="$app/Contents/MacOS/rampa"
plist="$app/Contents/Info.plist"
version="$(cargo pkgid)"
version="${version##*[#@]}"

if $universal; then
    cargo build --release --target aarch64-apple-darwin --target x86_64-apple-darwin
    built=(target/{aarch64,x86_64}-apple-darwin/release/rampa)
else
    cargo build --release
    built=(target/release/rampa)
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${built[@]}" -output "$binary"
cp assets/AppIcon.icns "$app/Contents/Resources/"
cp assets/Info.plist "$plist"
# Cargo.toml is the only place that holds the version. A build version may
# only contain numbers, so it drops suffixes such as "-beta.1".
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "${version%%[-+]*}" "$plist"

# A slice built for a newer system than promised would not start on older ones.
minimum="$(plutil -extract LSMinimumSystemVersion raw "$plist")"
for arch in $(lipo -archs "$binary"); do
    found="$(vtool -arch "$arch" -show-build "$binary" | awk '$1 == "minos" || $1 == "version" { print $2; exit }')"
    if [[ "$found" != "$minimum" ]]; then
        echo "error: the $arch slice needs macOS $found instead of $minimum" >&2
        exit 1
    fi
done

identity="${RAMPA_SIGN_IDENTITY:--}"
sign=(codesign --force --sign "$identity")
if [[ "$identity" != "-" ]]; then
    # Both are required for notarization.
    sign+=(--options runtime --timestamp)
fi
"${sign[@]}" "$app"
codesign --verify --strict "$app"

echo "Built $app $version ($(lipo -archs "$binary"), macOS $minimum or later)"
