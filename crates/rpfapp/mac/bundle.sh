#!/bin/sh
# Run this on a Mac after `cargo build --profile desktop -p rpfapp`. Give it a name to get a zip file too.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
built=$here/../../../target/desktop
app="$built/RPF9 Browser.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$built/rpf9-browser" "$app/Contents/MacOS/"
cp "$here/icon.icns" "$app/Contents/Resources/"
sed "s/APP_VERSION/${APP_VERSION:-0.0.0}/" "$here/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
# a Mac with an Apple chip refuses to run a program without a signature, and this one needs no account
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"
if [ $# -gt 0 ]; then
  rm -f "$1"
  ditto -c -k --norsrc --keepParent "$app" "$1"
fi
