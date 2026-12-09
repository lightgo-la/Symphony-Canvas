#!/bin/bash
# Makes the Arch Linux package.
#   packaging/linux/arch.sh <binary> <output folder>
# Run on Arch as a user who is not root (makepkg will not run as root). The binary built on
# Ubuntu 22.04 runs here too: Arch's glibc is newer.
set -euo pipefail

binary=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | tr -d '\r' | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

bash "$root/packaging/linux/stage.sh" "$binary" "$work/stage"

# Most of the libraries are opened by name at start, so no tool finds them in the binary.
cat > "$work/PKGBUILD" <<'END'
pkgname=symphony-canvas
pkgver=@VERSION@
pkgrel=1
pkgdesc="Node canvas for multi-provider AI prompts and agents"
arch=(x86_64)
url="https://github.com/lightgo-la/Symphony-Canvas"
license=(Apache-2.0)
depends=(glibc gcc-libs libglvnd wayland libx11 libxcb libxcursor libxi libxrandr
         libxkbcommon libxkbcommon-x11 dbus ca-certificates xdg-utils noto-fonts-cjk)
optdepends=('espeak-ng: audio nodes'
            'gnome-keyring: keeping saved keys'
            'chromium: PDF export')
options=(!strip !debug)

package() {
	cp -a "$startdir/stage/." "$pkgdir/"
	install -d "$pkgdir/usr/share/licenses/$pkgname"
	ln -s "../../doc/$pkgname/LICENSE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
	ln -s "../../doc/$pkgname/NOTICE" "$pkgdir/usr/share/licenses/$pkgname/NOTICE"
}
END
sed -i "s/@VERSION@/$version/" "$work/PKGBUILD"

cd "$work"
PKGEXT=.pkg.tar.zst makepkg --nodeps --noconfirm
pkg="$out/SymphonyCanvas-v$version-arch-x86_64.pkg.tar.zst"
cp "$work"/symphony-canvas-"$version"-1-x86_64.pkg.tar.zst "$pkg"
echo "$pkg"
