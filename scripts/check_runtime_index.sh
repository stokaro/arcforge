#!/usr/bin/env bash
set -euo pipefail
export LANG=C.UTF-8 LC_ALL=C.UTF-8
case "$1" in
    localsearch) top=/dev/shm;export XDG_CURRENT_DESKTOP=GNOME;;
    baloo) top=/tmp;export XDG_CURRENT_DESKTOP=KDE;;
    *) exit 2;;
esac
# Keep the ordinary files out of the system temp directory. On Ubuntu
# the desktop user can mount below /tmp, but cannot mount in /dev/shm.
base=$(mktemp -d "$top/af-index.XXXXXXXX")
place=$(mktemp -d /tmp/af-index.XXXXXXXX)
export HOME="$base/profile" XDG_RUNTIME_DIR="$place/run" XDG_CONFIG_HOME="$base/config" XDG_DATA_HOME="$base/data" XDG_CACHE_HOME="$base/cache"
export XDG_SESSION_TYPE=x11
mkdir -m700 "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
timeout 290 xvfb-run -a -s '-screen 0 1280x820x24 -nolisten tcp' dbus-run-session -- python3 -IBu scripts/check_runtime_index.py "$@"
