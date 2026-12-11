#!/bin/bash
# Builds dist/MacDown-rs.app and dist/MacDown-rs-<version>.dmg (macOS only).
#
#   tools/make_dmg.sh            # uses target/release (run `cargo build --release` first)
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
STAGE="$OUT/dmg-staging"

for f in target/release/macdown-rs-app target/release/macdown-rs; do
  [ -x "$f" ] || { echo "missing $f; run: cargo build --release" >&2; exit 1; }
done

rm -rf "$APP" "$STAGE" "$DMG" "$OUT/AppIcon.icns"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$STAGE"

# Executables: the GUI, and the command-line launcher next to it.
cp target/release/macdown-rs-app target/release/macdown-rs "$APP/Contents/MacOS/"

# Icon and Info.plist.
iconutil -c icns packaging/macos/AppIcon.iconset -o "$APP/Contents/Resources/AppIcon.icns"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

codesign --force --deep -s - "$APP"
codesign --verify --deep --strict "$APP"

# Disk image: the app plus a shortcut to /Applications to drag it onto.
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "$NAME" -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG" >/dev/null
rm -rf "$STAGE"

echo "Built $DMG"
