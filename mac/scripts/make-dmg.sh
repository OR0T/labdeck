#!/usr/bin/env bash
set -euo pipefail

# Packages labdeck.app into a compressed macOS disk image: labdeck-mac-<version>.dmg
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
MAC_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
APP_PATH="$MAC_DIR/src-tauri/target/release/bundle/macos/labdeck.app"

if [ ! -d "$APP_PATH" ]; then
    echo "labdeck.app not found at $APP_PATH (run 'npm run build -- --bundles app' in mac/ first)" >&2
    exit 1
fi

VERSION="${1:-$(python3 -c "import json; print(json.load(open('$MAC_DIR/src-tauri/tauri.conf.json'))['version'])")}"
OUT_DIR="$MAC_DIR/src-tauri/target/release/bundle/dmg"
mkdir -p "$OUT_DIR"
OUT_DMG="${2:-$OUT_DIR/labdeck-mac-$VERSION.dmg}"
OUT_DMG="$(cd "$(dirname "$OUT_DMG")" && pwd)/$(basename "$OUT_DMG")"

codesign --verify --deep --strict "$APP_PATH"

STAGING="$(mktemp -d /tmp/labdeck-dmg.XXXXXX)"
trap 'rm -rf "$STAGING"' EXIT

ditto "$APP_PATH" "$STAGING/labdeck.app"
ln -s /Applications "$STAGING/Applications"

rm -f "$OUT_DMG"
/usr/bin/hdiutil create \
    -volname "labdeck" \
    -srcfolder "$STAGING" \
    -ov \
    -format UDZO \
    "$OUT_DMG" >/dev/null

(cd "$(dirname "$OUT_DMG")" && shasum -a 256 "$(basename "$OUT_DMG")" > "$(basename "$OUT_DMG").sha256")
echo "Created $OUT_DMG"
cat "$OUT_DMG.sha256"
