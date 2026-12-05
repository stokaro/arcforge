#!/usr/bin/env bash
set -euo pipefail

app=$1
fixture=$2
output=$3
source=$4
appearance=$5
root=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${6:-} != inner ]]; then
    export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
    export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
    export QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 XDG_MENU_PREFIX=plasma-
    export PATH="$(dirname "$app"):$PATH"
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/xdg-desktop-portal" "$XDG_DATA_HOME/applications" "$XDG_CACHE_HOME"
    install -m 644 "$root/assets/brand/org.stokaro.arcforge.desktop" "$XDG_DATA_HOME/applications/"
    cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=kde
org.freedesktop.impl.portal.FileChooser=kde
EOF
    Xvfb "$DISPLAY" -screen 0 1600x1000x24 -dpi 96 -nolisten tcp >"$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$app" "$fixture" "$output" "$source" "$appearance" inner
    exit
fi

export WAYLAND_DISPLAY=arcforge-plasma
dpkg-query -W kwin-wayland plasma-workspace plasma-desktop xdg-desktop-portal xdg-desktop-portal-kde     plasma-integration libegl-mesa0 python3-pyatspi > "$output/versions.txt"
cat /etc/os-release >> "$output/versions.txt"
scheme=BreezeLight
if [[ $appearance == dark ]]; then scheme=BreezeDark; fi
kwriteconfig6 --file kdeglobals --group General --key ColorScheme "$scheme"
kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
kwriteconfig6 --file kwinrc --group Windows --key Placement Centered

processes=()
trap 'if (("${#processes[@]}" > 0)); then kill "${processes[@]}" 2>/dev/null || true; fi' EXIT
KWIN_COMPOSE=Q kwin_wayland -platform offscreen --x11-display "$DISPLAY" --width 1440 --height 900     --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities --no-global-shortcuts > "$output/kwin.log" 2>&1 &
kwin=$!
processes+=("$kwin")
timeout 25 bash -c 'until wayland-info >"$1" 2>&1; do kill -0 "$2"; sleep .2; done' bash "$output/wayland-info.txt" "$kwin"

export QT_QPA_PLATFORM=wayland QT_QPA_PLATFORMTHEME=kde
dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP     XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION     QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME QT_LINUX_ACCESSIBILITY_ALWAYS_ON XDG_MENU_PREFIX
kbuildsycoca6 --noincremental >"$output/desktop-index.log" 2>&1

gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress >"$output/at-spi-bus.txt"
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>'

backend=$(dpkg-query -L xdg-desktop-portal-kde | awk '/\/libexec\/xdg-desktop-portal-kde$/ {print; exit}')
frontend=$(dpkg-query -L xdg-desktop-portal | awk '/\/libexec\/xdg-desktop-portal$/ {print; exit}')
test -x "$backend"
test -x "$frontend"
env -u DISPLAY WAYLAND_DEBUG=client "$backend" >"$output/portal-kde.log" 2>&1 &
export ARCFORGE_KDE_CHOOSER_PID=$!
processes+=("$ARCFORGE_KDE_CHOOSER_PID")
gdbus wait --session --timeout 20 org.freedesktop.impl.portal.desktop.kde
env -u DISPLAY "$frontend" --verbose >"$output/portal.log" 2>&1 &
processes+=("$!")
gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop

env -u DISPLAY plasmashell --no-respawn >"$output/plasmashell.log" 2>&1 &
processes+=("$!")
gdbus wait --session --timeout 25 org.kde.plasmashell
gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.GetConnectionUnixProcessID org.kde.plasmashell > "$output/plasma-owner.txt"
gdbus call --session --timeout 15 --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
    --method org.freedesktop.DBus.Properties.Get org.freedesktop.portal.FileChooser version >"$output/filechooser-version.txt"

dbus-monitor --session "type='method_call',interface='org.freedesktop.portal.FileChooser',member='SaveFile'" \
    "type='method_call',interface='org.freedesktop.impl.portal.FileChooser',member='SaveFile'" \
    "type='signal',interface='org.freedesktop.portal.Request',member='Response'" > "$output/filechooser-bus.log" 2>&1 &
processes+=("$!")
sha256sum "$app" "$fixture" > "$output/input-sha256.txt"
printf '%s\n' "$source" > "$output/product-commit.txt"
/usr/bin/python3 -B "$root/scripts/probe_gnome_nested_menu.py" "$app" "$fixture" "$output/replay" "$source" "$appearance"
python3 - "$output/filechooser-bus.log" <<'PY'
from pathlib import Path
import re
import sys
bus = Path(sys.argv[1]).read_text()
forwarded = len(re.findall(r"^method call .*interface=org\.freedesktop\.impl\.portal\.FileChooser; member=SaveFile$", bus, re.M))
results = re.findall(r"interface=org\.freedesktop\.portal\.Request; member=Response\n\s+uint32 (\d+)", bus)
assert forwarded == 6 and sorted(results) == ["0", "0", "0", "0", "1", "1"], (forwarded, results)
print("Confirmed six KDE SaveFile forwards, four accepted saves, and two cancellations.")
PY
