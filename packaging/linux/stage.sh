#!/bin/bash
# Lays out the files every Linux package installs, below a folder of their own:
#   packaging/linux/stage.sh <binary> <folder>
# The binary, the menu entry and icons, and the licence files.
set -euo pipefail

binary=$1
stage=$2
root=$(cd "$(dirname "$0")/../.." && pwd)

install -Dm755 "$binary" "$stage/usr/bin/symphony-canvas"
install -Dm644 "$root/packaging/linux/symphony-canvas.desktop" \
  "$stage/usr/share/applications/symphony-canvas.desktop"
install -Dm644 "$root/packaging/linux/symphony-canvas.png" \
  "$stage/usr/share/icons/hicolor/256x256/apps/symphony-canvas.png"
install -Dm644 "$root/packaging/linux/symphony-canvas-64.png" \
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
