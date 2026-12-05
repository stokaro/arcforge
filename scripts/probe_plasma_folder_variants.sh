#!/bin/bash
set -euo pipefail

mode=${ARCFORGE_UPDATE_MODE:?Choose update or freshen}
mode+="${ARCFORGE_REPLAY_TAG:+-$ARCFORGE_REPLAY_TAG}"
out="/home/replay/evidence-folder-$mode"
bundle=/opt/arcforge-0.1.0-dev-aarch64-unknown-linux-gnu
export DISPLAY=:92 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
export XDG_RUNTIME_DIR="/home/replay/runtime-folder-$mode" XDG_CONFIG_HOME="/home/replay/config-folder-$mode"
export XDG_DATA_HOME="/home/replay/data-folder-$mode" XDG_CACHE_HOME="/home/replay/cache-folder-$mode"
export XDG_CURRENT_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
export QT_QPA_PLATFORMTHEME=kde ARCFORGE_PROBE_ALERT_HELPER=arcforge-alert-kde

if [[ ${1:-} != inner ]]; then
    install -d -m 700 "$out" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    install -d "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads"
    cp -R "$bundle/share/." "$XDG_DATA_HOME/"
    Xvfb "$DISPLAY" -screen 0 1600x1000x24 -dpi 96 -nolisten tcp >"$out/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" inner
    exit
fi

kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
weston --backend=x11 --socket=arcforge-outer --renderer=pixman --idle-time=0 \
    --width=1560 --height=960 --no-config >"$out/weston.log" 2>&1 &
weston=$!
trap 'kill ${shell:-} ${kwin:-} "$weston" 2>/dev/null || true' EXIT
timeout 20 bash -c 'until WAYLAND_DISPLAY=arcforge-outer wayland-info >/dev/null 2>&1; do sleep .15; done'
export WAYLAND_DISPLAY=arcforge-plasma
KWIN_COMPOSE=Q /opt/kwin-wayland-unprivileged -platform offscreen --wayland-display arcforge-outer \
    --width 1440 --height 900 --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities \
    --no-global-shortcuts >"$out/kwin.log" 2>&1 &
kwin=$!
timeout 25 bash -c 'until wayland-info >"$1" 2>&1; do kill -0 "$2"; sleep .2; done' bash "$out/wayland-info.txt" "$kwin"
export QT_QPA_PLATFORM=wayland
dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR \
    XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME
kbuildsycoca6 --noincremental >"$out/desktop-index.log" 2>&1
env -u DISPLAY plasmashell --no-respawn >"$out/plasmashell.log" 2>&1 &
shell=$!
gdbus wait --session --timeout 20 org.kde.plasmashell
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress >"$out/at-spi-bus.txt"
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>'
dpkg-query -W kwin-wayland plasma-workspace kde-style-breeze weston at-spi2-core libegl-mesa0 arcforge-alert-kde >"$out/versions.txt"
cat /etc/os-release >>"$out/versions.txt"
source=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["source_commit"])' "$bundle/BUILD-INFO.json")
cp "$bundle/BUILD-INFO.json" "$out/build-info.json"
xdotool mousemove 550 320 key Escape
python3 -B /opt/replay/check_wayland_update_from_disk.py "$bundle/arcforge" "$out/flow" "$source"
