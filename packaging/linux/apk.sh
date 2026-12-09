#!/bin/bash
# Makes the Alpine package.
#   packaging/linux/apk.sh <binary> <output folder>
# Run on Alpine with abuild and a signing key: `abuild-keygen -a -n`, and its public key
# copied to /etc/apk/keys. Build the binary on the oldest Alpine it is for, with
# RUSTFLAGS="-C target-feature=-crt-static": a static binary cannot open the graphics
# libraries.
set -euo pipefail

binary=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | tr -d '\r' | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/symphony-canvas"
bash "$root/packaging/linux/stage.sh" "$binary" "$work/symphony-canvas/stage"

# Most of the libraries are opened by name at start, so abuild does not find them in the
# binary. Alpine has no recommended packages: espeak-ng, small, comes along.
cat > "$work/symphony-canvas/APKBUILD" <<'END'
# Maintainer: yhlee <lightgo-la@users.noreply.github.com>
pkgname=symphony-canvas
pkgver=@VERSION@
pkgrel=0
pkgdesc="Node canvas for multi-provider AI prompts and agents"
url="https://github.com/lightgo-la/Symphony-Canvas"
arch="x86_64"
license="Apache-2.0"
depends="mesa-gl mesa-egl mesa-dri-gallium wayland-libs-client wayland-libs-cursor
	wayland-libs-egl libx11 libxcb libxcursor libxi libxrandr libxkbcommon libxkbcommon-x11
	dbus-libs ca-certificates xdg-utils font-noto-cjk espeak-ng"
options="!check !strip"
source=""

build() {
	:
}

package() {
	mkdir -p "$pkgdir"
	cp -a "$startdir/stage/." "$pkgdir/"
}
END
sed -i "s/@VERSION@/$version/" "$work/symphony-canvas/APKBUILD"

cd "$work/symphony-canvas"
# -F: in a container the build runs as root.
abuild -F -d -P "$work/repo"
apk="$out/SymphonyCanvas-v$version-alpine-x86_64.apk"
cp "$(find "$work/repo" -name "symphony-canvas-$version-r0.apk")" "$apk"
echo "$apk"
