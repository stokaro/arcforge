#!/bin/bash
set -euo pipefail

output=$1
export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
export XDG_CURRENT_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
export QT_QPA_PLATFORMTHEME=kde XDG_MENU_PREFIX=plasma-
bundle=/opt/package/arcforge-0.1.0-dev-aarch64-unknown-linux-gnu
fixture=/opt/replay/workspace-demo.zip

if [[ ${2:-} != inner ]]; then
    install -d -m 700 "$output" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    cp -R "$bundle/share/." "$XDG_DATA_HOME/"
    Xvfb "$DISPLAY" -screen 0 3200x2200x24 -dpi 96 -nolisten tcp >"$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$output" inner
    exit
fi

kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
weston --backend=x11 --socket=arcforge-outer --renderer=pixman --idle-time=0 \
    --width=1560 --height=1040 --scale=2 --no-config >"$output/weston.log" 2>&1 &
weston=$!
trap 'kill ${shell:-} ${kwin:-} "$weston" 2>/dev/null || true' EXIT
timeout 20 bash -c 'until WAYLAND_DISPLAY=arcforge-outer wayland-info >/dev/null 2>&1; do kill -0 "$1"; sleep .15; done' bash "$weston"
WAYLAND_DISPLAY=arcforge-outer wayland-info >"$output/weston-output.txt"
export WAYLAND_DISPLAY=arcforge-plasma
KWIN_COMPOSE=Q /opt/kwin-wayland-unprivileged -platform offscreen --wayland-display arcforge-outer \
    --width 1440 --height 900 --scale 2 --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities \
    --no-global-shortcuts >"$output/kwin.log" 2>&1 &
kwin=$!
timeout 25 bash -c 'until wayland-info >"$1" 2>&1; do kill -0 "$2"; sleep .2; done' bash "$output/wayland-info.txt" "$kwin"
export QT_QPA_PLATFORM=wayland
dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR \
    XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME XDG_MENU_PREFIX
kbuildsycoca6 --noincremental >"$output/desktop-index.log" 2>&1
env -u DISPLAY plasmashell --no-respawn >"$output/plasmashell.log" 2>&1 &
shell=$!
gdbus wait --session --timeout 20 org.kde.plasmashell
dpkg-query -W kwin-wayland plasma-workspace breeze weston at-spi2-core libegl-mesa0 >"$output/versions.txt"
cat /etc/os-release >>"$output/versions.txt"
kscreen-doctor --outputs >"$output/outputs-before.txt"
kscreen-doctor output.1.scale.2 >"$output/scale-change.txt" 2>&1
kscreen-doctor --outputs >"$output/outputs.txt"
wayland-info >"$output/wayland-info.txt"
cp "$bundle/BUILD-INFO.json" "$output/build-info.json"
source_commit=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["source_commit"])' "$output/build-info.json")
xdotool mousemove 1100 640 key Escape
result=0
for appearance in light dark; do
    scheme=BreezeLight
    if [[ $appearance == dark ]]; then scheme=BreezeDark; fi
    plasma-apply-colorscheme "$scheme" >"$output/$appearance-color-scheme.txt" 2>&1
    /usr/bin/python3 -B /opt/replay/plasma_workspace.py "$bundle/arcforge" "$fixture" "$output/$appearance" "$source_commit" "$appearance" || result=1
done
exit "$result"
