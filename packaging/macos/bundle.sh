#!/bin/bash
# Makes "Symphony Canvas.app" and a disk image with it.
#   packaging/macos/bundle.sh <binary> <output folder>
# The app is signed ad hoc (no Apple Developer ID), which Apple silicon needs to run it at
# all; it is not notarized, so macOS asks before its first start.
set -euo pipefail

binary=$1
out=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
stage="$out/stage"
app="$stage/Symphony Canvas.app"

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/SymphonyCanvas"
chmod 755 "$app/Contents/MacOS/SymphonyCanvas"
cp "$root/assets/app.icns" "$app/Contents/Resources/"
cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.txt" "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose=2 "$app"

cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.txt" "$stage/"
ln -s /Applications "$stage/Applications"

dmg="$out/SymphonyCanvas-v$version-macos-universal.dmg"
rm -f "$dmg"
# hdiutil now and then finds its volume busy on a loaded machine.
for try in 1 2 3; do
  hdiutil create -volname "Symphony Canvas" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" && break
  [ "$try" = 3 ] && exit 1
  sleep 5
done
echo "$dmg"
