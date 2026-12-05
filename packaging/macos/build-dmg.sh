#!/bin/sh
# usage: build-dmg.sh <photox binary> <semver> <out.dmg>   (macOS only: needs sips, iconutil, codesign, hdiutil)
set -eu
exe=$1 version=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
icon=$here/../../assets/icon.png

# CFBundleVersion is numeric MAJOR.MINOR.PATCH: drop any pre-release or build suffix.
numeric=${version%%[-+]*}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dmg=$work/dmg
app=$dmg/photox.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/photox.iconset"

cp "$exe" "$app/Contents/MacOS/photox"
sed "s/@VERSION@/$numeric/g" "$here/Info.plist" > "$app/Contents/Info.plist"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$icon" --out "$work/photox.iconset/icon_${size}x${size}.png" > /dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$icon" --out "$work/photox.iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns "$work/photox.iconset" -o "$app/Contents/Resources/photox.icns"

# Ad-hoc signature (no certificate): arm64 macOS refuses to run bundles without any signature.
codesign --force --deep --sign - "$app"

ln -s /Applications "$dmg/Applications"
hdiutil create -volname photox -srcfolder "$dmg" -ov -format UDZO "$out"
