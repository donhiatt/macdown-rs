#!/bin/bash
# Builds dist/MacDown-rs.app and dist/MacDown-rs-<version>.dmg (macOS only).
#
#   tools/make_dmg.sh              # universal (Apple Silicon + Intel)
#   HOST_ONLY=1 tools/make_dmg.sh  # just this Mac's architecture, much faster
#
# Needs both Rust targets for the universal build:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
#
# The .app is ad-hoc signed: fine for running on the machine that built it.
# Handing it to others needs a Developer ID signature and notarization.
set -euo pipefail
cd "$(dirname "$0")/.."

NAME="MacDown-rs"
VERSION=$(grep -m1 '^version' crates/macdown-rs-app/Cargo.toml | sed 's/.*"\(.*\)".*/\1/')
OUT=dist
APP="$OUT/$NAME.app"
DMG="$OUT/$NAME-$VERSION.dmg"
RW="$OUT/$NAME-rw.dmg"
STAGE="$OUT/dmg-staging"

# Window geometry, in points. The icon positions match the arrow drawn by
# tools/make_dmg_background.py.
WIN_X=200; WIN_Y=120; WIN_W=660; WIN_H=400
APP_X=165; APPS_X=495; ICON_Y=190

# Match Info.plist's LSMinimumSystemVersion for both architectures.
export MACOSX_DEPLOYMENT_TARGET=11.0

if [ -n "${HOST_ONLY:-}" ]; then
  cargo build --release
  BIN=target/release
else
  for t in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --target "$t"
  done
  BIN=target/universal
  mkdir -p "$BIN"
  for b in macdown-rs-app macdown-rs; do
    lipo -create -output "$BIN/$b" \
      "target/aarch64-apple-darwin/release/$b" "target/x86_64-apple-darwin/release/$b"
  done
fi

rm -rf "$APP" "$STAGE" "$DMG" "$RW" "$OUT/AppIcon.icns"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$STAGE/.background"

# Executables: the GUI, and the command-line launcher next to it.
cp "$BIN/macdown-rs-app" "$BIN/macdown-rs" "$APP/Contents/MacOS/"

# Icon and Info.plist.
iconutil -c icns packaging/macos/AppIcon.iconset -o "$APP/Contents/Resources/AppIcon.icns"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

cp packaging/macos/Credits.rtf "$APP/Contents/Resources/"

codesign --force --deep -s - "$APP"
codesign --verify --deep --strict "$APP"

# Disk image contents: the app, a shortcut to /Applications, the background.
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp packaging/macos/dmg-background.tiff "$STAGE/.background/"
chflags hidden "$STAGE/.background"

# Detach a leftover mount of the same name so ours lands at /Volumes/$NAME.
hdiutil detach "/Volumes/$NAME" >/dev/null 2>&1 || true

hdiutil create -volname "$NAME" -srcfolder "$STAGE" -fs HFS+ -format UDRW -ov "$RW" >/dev/null
hdiutil attach "$RW" -readwrite -noverify -noautoopen >/dev/null

# Icon positions, window size and background are Finder view settings, saved
# in the volume's .DS_Store. Finder needs automation permission for this; if
# it is refused the dmg still works, just without the layout.
if ! osascript >/dev/null <<EOF
tell application "Finder"
  tell disk "$NAME"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {$WIN_X, $WIN_Y, $((WIN_X + WIN_W)), $((WIN_Y + WIN_H))}
    set opts to the icon view options of container window
    set arrangement of opts to not arranged
    set icon size of opts to 128
    set text size of opts to 13
    set background picture of opts to file ".background:dmg-background.tiff"
    set position of item "$NAME.app" of container window to {$APP_X, $ICON_Y}
    set position of item "Applications" of container window to {$APPS_X, $ICON_Y}
    update without registering applications
    delay 2
    close
  end tell
end tell
EOF
then
  echo "warning: could not lay out the dmg window (Finder automation refused?)" >&2
fi

sync
hdiutil detach "/Volumes/$NAME" >/dev/null
hdiutil convert "$RW" -format UDZO -imagekey zlib-level=9 -o "$DMG" >/dev/null
rm -rf "$RW" "$STAGE"

echo "Built $DMG"
lipo -archs "$APP/Contents/MacOS/macdown-rs-app"
