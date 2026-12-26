#!/usr/bin/env bash
# Always isolate the display, desktop bus, audio server, settings and library.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=desktop
if [[ ${1:-} == --engine-only ]]; then
    mode=engine
    shift
fi
home=$(mktemp -d)
trap 'rm -rf -- "$home"' EXIT
export HOME=$home XDG_RUNTIME_DIR="$home/run" XDG_DATA_HOME="$home/data"
export XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache"
export XDG_SESSION_TYPE=x11 CLIPP_SCOPE=linux-smoke
export PYTHONDONTWRITEBYTECODE=1
export PULSE_RUNTIME_PATH="$home/pulse" PULSE_SERVER="unix:$home/pulse/native"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS APPIMAGE APPDIR
mkdir -m 700 "$XDG_RUNTIME_DIR" "$PULSE_RUNTIME_PATH"
xvfb-run -a -s '-screen 0 1280x800x24 -nolisten tcp' dbus-run-session -- \
    python3 scripts/qa/linux.py "${1:-target/debug}" "${2:-}" "$mode"
