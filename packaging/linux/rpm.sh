#!/bin/bash
# Makes the RHEL or Fedora package:
#   packaging/linux/rpm.sh <binary> <output folder> [rhel|fedora]
# The binary needs the glibc of the system it was built on or a newer one: build the RHEL
# one on RHEL 9 (or Rocky/AlmaLinux 9), the Fedora one on the oldest Fedora still kept up.
set -euo pipefail

binary=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
system=${3:-rhel}
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | tr -d '\r' | head -1)
top=$(mktemp -d)
trap 'rm -rf "$top"' EXIT

bash "$root/packaging/linux/stage.sh" "$binary" "$top/stage"

# Most of the libraries are opened by name at start, so no tool finds them in the binary.
# The Korean font is named google-noto-sans-cjk-ttc-fonts on RHEL 9 and
# google-noto-sans-cjk-fonts after; the latter comes first, as on RHEL 10 the former is also
# the name of a variable font the app cannot draw with.
cat > "$top/symphony-canvas.spec" <<END
Name:      symphony-canvas
Version:   $version
Release:   1%{?dist}
Summary:   Node canvas for multi-provider AI prompts and agents
License:   Apache-2.0
URL:       https://github.com/lightgo-la/Symphony-Canvas
BuildArch: x86_64
Requires:  mesa-libGL, mesa-libEGL, libwayland-client, libwayland-cursor, libwayland-egl
Requires:  libX11, libX11-xcb, libxcb, libXcursor, libXi, libXrandr
Requires:  libxkbcommon, libxkbcommon-x11, dbus-libs, ca-certificates, xdg-utils
Requires:  (google-noto-sans-cjk-fonts or google-noto-sans-cjk-ttc-fonts)
Recommends: espeak-ng, gnome-keyring, xdg-desktop-portal

# The binary is built and stripped already.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

%description
Symphony Canvas runs prompts, MCP agents, local knowledge bases and document export as a
graph of nodes, with Claude, OpenAI, Gemini, DeepSeek, Meta and local Ollama models.

%install
cp -a "$top/stage/." %{buildroot}/

%files
/usr/bin/symphony-canvas
/usr/share/applications/symphony-canvas.desktop
/usr/share/icons/hicolor/256x256/apps/symphony-canvas.png
/usr/share/icons/hicolor/64x64/apps/symphony-canvas.png
/usr/share/doc/symphony-canvas
END

rpmbuild -bb --quiet --define "_topdir $top/rpm" "$top/symphony-canvas.spec"
rpm="$out/SymphonyCanvas-v$version-$system-x86_64.rpm"
cp "$top"/rpm/RPMS/x86_64/symphony-canvas-*.rpm "$rpm"
echo "$rpm"
