#!/usr/bin/env bash
# Build TinyXDroid.app and a drag-to-Applications DMG for one macOS architecture.
# Usage: scripts/build_macos_dmg.sh <rust-target> <x64|arm64>
set -euo pipefail

TARGET="${1:?usage: build_macos_dmg.sh <rust-target> <x64|arm64>}"
ARCH_LABEL="${2:?usage: build_macos_dmg.sh <rust-target> <x64|arm64>}"

case "$ARCH_LABEL" in
  x64|arm64) ;;
  *) echo "arch label must be x64 or arm64" >&2; exit 2 ;;
esac

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${VERSION:-$(awk -F '"' '/^version = / {print $2; exit}' "$ROOT/Cargo.toml")}"
BIN="$ROOT/target/$TARGET/release/tinyxdroid"
STAGE="$ROOT/dist/macos-$ARCH_LABEL"
APP="$STAGE/TinyXDroid.app"
DMG_NAME="tinyxdroid-macos-${ARCH_LABEL}.dmg"
DMG_PATH="$ROOT/dist/$DMG_NAME"

if [ ! -f "$BIN" ]; then
  echo "missing binary: $BIN" >&2
  exit 1
fi

rm -rf "$STAGE"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ROOT/dist"

cp "$BIN" "$APP/Contents/MacOS/tinyxdroid"
chmod 755 "$APP/Contents/MacOS/tinyxdroid"

sed -e "s/@VERSION@/${VERSION}/g" \
  "$ROOT/packaging/macos/Info.plist.in" > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Build the .icns icon from the 1024x1024 master PNG with the macOS tools.
ICONSET="$STAGE/TinyXDroid.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ROOT/assets/icon.png" \
    --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$ROOT/assets/icon.png" \
    --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/TinyXDroid.icns"

# Ad-hoc signature: required for Apple Silicon and avoids some Gatekeeper prompts.
codesign --force --deep --sign - "$APP"

DMGROOT="$STAGE/dmgroot"
rm -rf "$DMGROOT"
mkdir -p "$DMGROOT"
cp -R "$APP" "$DMGROOT/TinyXDroid.app"
ln -s /Applications "$DMGROOT/Applications"

rm -f "$DMG_PATH"
hdiutil create \
  -volname "TinyXDroid" \
  -srcfolder "$DMGROOT" \
  -ov -format UDZO \
  "$DMG_PATH" >/dev/null

echo "Built $DMG_PATH (v$VERSION, $ARCH_LABEL)"
shasum -a 256 "$DMG_PATH" | tee "$DMG_PATH.sha256"
