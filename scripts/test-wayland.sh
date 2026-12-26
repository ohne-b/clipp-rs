#!/usr/bin/env bash
# Use a private bus, a synthetic PipeWire source and a disposable library.
set -euo pipefail
cd "$(dirname "$0")/.."
home=$(mktemp -d)
trap 'rm -rf -- "$home"' EXIT
export HOME=$home XDG_RUNTIME_DIR="$home/run" XDG_DATA_HOME="$home/data"
export XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache"
export XDG_STATE_HOME="$home/state" CLIPP_SCOPE=linux-smoke
export XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY=wayland-test
export PIPEWIRE_RUNTIME_DIR="$XDG_RUNTIME_DIR" PULSE_SERVER="unix:$home/pulse/native"
export PIPEWIRE_PROPS='{ module.rt = false }'
unset DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE APPIMAGE APPDIR
mkdir -m 700 "$XDG_RUNTIME_DIR"
dbus-run-session -- python3 -B scripts/qa/wayland.py "${1:-target/debug}"
