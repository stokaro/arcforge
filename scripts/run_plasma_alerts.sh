#!/usr/bin/env bash
# Show every alert of the inventory in a Plasma session of its own and check
# the keys, the parent and the modality (#210).
#
#   run_plasma_alerts.sh APPLICATION INVENTORY NEW_OUTPUT x11|wayland [light|dark]
#
# APPLICATION is built with the native-capture feature. INVENTORY is the file
# that ARCFORGE_ALERT_INVENTORY named for `cargo test -p arcforge-ui-egui`.
# The KDE companion has to be installed. The session runs in Xvfb with its own
# settings, so the desktop of the machine is not used.
set -euo pipefail

app=$(realpath "$1")
inventory=$(realpath "$2")
output=$3
session=$4
appearance=${5:-light}
root=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${6:-} != inner ]]; then
    mkdir "$output"
    output=$(realpath "$output")
    export DISPLAY=:86 XDG_SESSION_TYPE=$session LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
    export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
    export QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 QT_QPA_PLATFORMTHEME=kde ARCFORGE_PORTABLE_HOME="$output/portable"
    unset WAYLAND_DISPLAY
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$ARCFORGE_PORTABLE_HOME"
    Xvfb "$DISPLAY" -screen 0 1440x900x24 -dpi 96 -nolisten tcp >"$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$app" "$inventory" "$output" "$session" "$appearance" inner
    exit
fi

scheme=BreezeLight
if [[ $appearance == dark ]]; then scheme=BreezeDark; fi
# Also writes the title bar colors that KWin reads.
QT_QPA_PLATFORM=offscreen plasma-apply-colorscheme "$scheme"
kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
kwin=kwin-x11
if [[ $session == wayland ]]; then kwin=kwin-wayland; fi
{
    sed -n 's/^PRETTY_NAME=//p' /etc/os-release
    dpkg-query -W "$kwin" plasma-integration kde-style-breeze libkf6windowsystem6 libqt6widgets6 libgl1-mesa-dri
} >"$output/versions.txt"

processes=()
trap 'if (("${#processes[@]}" > 0)); then kill "${processes[@]}" 2>/dev/null || true; fi' EXIT
if [[ $session == wayland ]]; then
    export WAYLAND_DISPLAY=arcforge-plasma
    # A container may not run a program with file capabilities; a copy has none.
    install -m 755 "$(command -v kwin_wayland)" "$XDG_RUNTIME_DIR/arcforge-kwin"
    # The server's trace shows the parent and the modality of each dialog.
    KWIN_COMPOSE=Q WAYLAND_DEBUG=server "$XDG_RUNTIME_DIR/arcforge-kwin" -platform offscreen --x11-display "$DISPLAY" --width 1440 --height 900 \
        --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities --no-global-shortcuts >"$output/kwin.log" 2>&1 &
    processes+=("$!")
    timeout 25 bash -c 'until wayland-info >/dev/null 2>&1; do sleep .2; done'
else
    kwin_x11 --no-kactivities >"$output/kwin.log" 2>&1 &
    processes+=("$!")
    timeout 25 bash -c 'until xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; do sleep .2; done'
fi
dbus-update-activation-environment --all
for name in IsEnabled ScreenReaderEnabled; do
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status "$name" '<true>' >/dev/null
done
/usr/bin/python3 -B "$root/scripts/check_plasma_alerts.py" "$app" "$inventory" "$output" "$session" "$appearance"
