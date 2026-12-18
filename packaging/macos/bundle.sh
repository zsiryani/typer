#!/usr/bin/env bash
# Run from any directory after building BOTH macOS release targets.
set -euo pipefail
cd "$(dirname "$0")/../.."
app="dist/AutoTyper.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp packaging/macos/Info.plist "$app/Contents/Info.plist"
lipo -create \
  target/aarch64-apple-darwin/release/typer \
  target/x86_64-apple-darwin/release/typer \
  -output "$app/Contents/MacOS/typer"
chmod +x "$app/Contents/MacOS/typer"
for architecture in arm64 x86_64; do
  lipo "$app/Contents/MacOS/typer" -verify_arch "$architecture"
done
iconset="$(mktemp -d)/AutoTyper.iconset"
mkdir -p "$iconset"
trap 'rm -rf "$(dirname "$iconset")"' EXIT
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/app.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/app.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AutoTyper.icns"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" dist/typer-macos-universal.zip
(cd dist && shasum -a 256 typer-macos-universal.zip > typer-macos-universal.zip.sha256)
printf '\nBuilt %s\n' "$app"
