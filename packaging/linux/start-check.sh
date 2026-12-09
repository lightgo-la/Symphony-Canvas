#!/bin/bash
# Starts the installed app on a screen of its own and checks that its window opens and
# draws: run as a user who is not root.
#   packaging/linux/start-check.sh x11|wayland <picture.png>
# x11 needs Xvfb, xdotool, xprop and ImageMagick; wayland (for systems without an X server,
# such as RHEL 10) needs weston.
set -euo pipefail

mode=$1
shot=$2
log=$(mktemp)
fail() {
  echo "$1"
  tail -40 "$log"
  exit 1
}

if [ "$mode" = x11 ]; then
  export DISPLAY=:9
  Xvfb :9 -screen 0 1600x900x24 &
  sleep 3
  symphony-canvas >"$log" 2>&1 &
  app=$!
  sleep 20
  kill -0 "$app" || fail "the app ended"
  import -window root "$shot" || true
  window=$(xdotool search --name 'Symphony Canvas' | head -1)
  [ -n "$window" ] || fail "no window named Symphony Canvas"
  xprop -id "$window" WM_CLASS | grep symphony-canvas
else
  XDG_RUNTIME_DIR=$(mktemp -d)
  export XDG_RUNTIME_DIR
  weston --backend=headless --renderer=gl --width=1600 --height=900 \
    --socket=wayland-9 --idle-time=0 --debug >"$log.weston" 2>&1 &
  sleep 5
  export WAYLAND_DISPLAY=wayland-9
  unset DISPLAY
  WAYLAND_DEBUG=1 symphony-canvas >"$log" 2>&1 &
  app=$!
  sleep 20
  kill -0 "$app" || fail "the app ended"
  grep -q 'xdg_toplevel[@#][0-9]*\.set_title("Symphony Canvas")' "$log" || fail "no window"
  grep -q 'set_app_id("symphony-canvas")' "$log" || fail "no app id"
  frames=$(grep -c 'wl_surface[@#][0-9]*\.commit()' "$log" || true)
  echo "frames committed: $frames"
  [ "$frames" -gt 3 ] || fail "the window drew nothing"
  weston-screenshooter >/dev/null 2>&1 && mv wayland-screenshot-*.png "$shot" || true
fi
kill "$app"
echo "started"
