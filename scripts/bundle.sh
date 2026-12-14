#!/usr/bin/env bash
# Builds target/release/Rampa.app for the host architecture.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release

app="target/release/Rampa.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/rampa "$app/Contents/MacOS/rampa"
cp assets/Info.plist "$app/Contents/Info.plist"
if [[ -f assets/AppIcon.icns ]]; then
    cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
fi

# Ad-hoc signature, enough to run locally.
codesign --force --sign - "$app"
echo "Built $app"
