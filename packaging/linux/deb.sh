#!/bin/bash
# Makes the Ubuntu/Debian package.
#   packaging/linux/deb.sh <binary> <output folder>
# The binary needs the glibc of the system it was built on or a newer one: build it on
# Ubuntu 22.04 to have it run there and on everything after.
set -euo pipefail

binary=$1
out=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | tr -d '\r' | head -1)
glibc=$(objdump -T "$binary" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

install -Dm755 "$binary" "$stage/usr/bin/symphony-canvas"
install -Dm644 "$root/packaging/linux/symphony-canvas.desktop" \
  "$stage/usr/share/applications/symphony-canvas.desktop"
install -Dm644 "$root/packaging/linux/symphony-canvas.png" \
  "$stage/usr/share/icons/hicolor/256x256/apps/symphony-canvas.png"
install -Dm644 "$root/assets/icon.png" \
  "$stage/usr/share/icons/hicolor/64x64/apps/symphony-canvas.png"
doc="$stage/usr/share/doc/symphony-canvas"
install -d "$doc"
install -m644 "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.txt" "$doc/"
cat > "$doc/copyright" <<END
Symphony Canvas, https://github.com/lightgo-la/Symphony-Canvas
Copyright 2026 yhlee. Licensed under the Apache License, Version 2.0: see LICENSE and
NOTICE in this folder. THIRD_PARTY_NOTICES.txt has the notices of everything it contains.
END
chmod -R u=rwX,go=rX "$stage"

mkdir -p "$stage/DEBIAN"
# Most of the libraries are opened by name at start, so no tool finds them in the binary.
cat > "$stage/DEBIAN/control" <<END
Package: symphony-canvas
Version: $version
Architecture: amd64
Maintainer: yhlee <lightgo-la@users.noreply.github.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$stage" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libgl1, libegl1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libxrandr2, libdbus-1-3, ca-certificates, xdg-utils, fonts-noto-cjk
Recommends: espeak-ng, gnome-keyring | org.freedesktop.secrets, xdg-desktop-portal
Section: utils
Priority: optional
Homepage: https://github.com/lightgo-la/Symphony-Canvas
Description: node canvas for multi-provider AI prompts and agents
 Symphony Canvas runs prompts, MCP agents, local knowledge bases and document
 export as a graph of nodes, with Claude, OpenAI, Gemini, DeepSeek, Meta and
 local Ollama models.
END

mkdir -p "$out"
deb="$out/SymphonyCanvas-v$version-ubuntu-amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$deb"
echo "$deb"
