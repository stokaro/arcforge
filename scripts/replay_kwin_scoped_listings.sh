#!/bin/bash
set -euo pipefail

mode=$1
attempt=$2
case "$mode" in nested) ;; *) exit 2 ;; esac
export DISPLAY=":$attempt" XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
export XDG_RUNTIME_DIR="$HOME/runtime-$attempt" XDG_CONFIG_HOME="$HOME/config-$attempt"
export XDG_DATA_HOME="$HOME/data-$attempt" XDG_CACHE_HOME="$HOME/cache-$attempt"
export XDG_CURRENT_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
export QT_QPA_PLATFORMTHEME=kde XDG_MENU_PREFIX=plasma- QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1
out="$HOME/evidence-$attempt"
bundle="${ARCFORGE_SCOPED_BUNDLE:?missing clean bundle path}"
export ARCFORGE_PLASMA_BUNDLE="$bundle"
if [[ ${3:-} != inner ]]; then
    install -d -m 700 "$out" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    install -d "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads"
    install -d "$XDG_CONFIG_HOME/xdg-desktop-portal"
    printf '[preferred]\ndefault=none\norg.freedesktop.impl.portal.FileChooser=kde\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
    cp -R "$bundle/share/." "$XDG_DATA_HOME/"
    Xvfb "$DISPLAY" -screen 0 1600x1000x24 -dpi 96 -nolisten tcp >"$out/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$mode" "$attempt" inner
    exit
fi
kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
compositor=(--x11-display "$DISPLAY")
if [[ ${ARCFORGE_KWIN_DIRECT:-0} != 1 ]]; then
    weston --backend=x11 --socket=arcforge-outer --renderer=pixman --idle-time=0 \
        --width=1560 --height=960 --no-config >"$out/weston.log" 2>&1 &
    weston=$!
    trap 'kill ${shell:-} ${kwin:-} "$weston" 2>/dev/null || true' EXIT
    timeout 20 bash -c 'until WAYLAND_DISPLAY=arcforge-outer wayland-info >/dev/null 2>&1; do sleep .15; done'
    compositor=(--wayland-display arcforge-outer)
fi
export WAYLAND_DISPLAY=arcforge-plasma
KWIN_COMPOSE="${ARCFORGE_KWIN_RENDERER:-Q}" /opt/kwin-wayland-unprivileged -platform offscreen "${compositor[@]}" \
    --width 1440 --height 900 --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities \
    --no-global-shortcuts >"$out/kwin.log" 2>&1 &
kwin=$!
timeout 25 bash -c 'until wayland-info >"$1" 2>&1; do kill -0 "$2"; sleep .2; done' bash "$out/wayland-info.txt" "$kwin"
export QT_QPA_PLATFORM=wayland
dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR \
    XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME XDG_MENU_PREFIX QT_LINUX_ACCESSIBILITY_ALWAYS_ON
kbuildsycoca6 --noincremental >"$out/desktop-index.log" 2>&1
portal="/usr/lib/$(uname -m)-linux-gnu/libexec/xdg-desktop-portal-kde"
env -u DISPLAY QT_QPA_PLATFORMTHEME= QT_STYLE_OVERRIDE=Breeze "$portal" >"$out/kde-portal.log" 2>&1 &
backend=$!
trap 'kill ${shell:-} "$backend" ${kwin:-} ${weston:-} 2>/dev/null || true' EXIT
gdbus wait --session --timeout 15 org.freedesktop.impl.portal.desktop.kde
timeout 12 gdbus introspect --session --dest org.freedesktop.impl.portal.desktop.kde \
    --object-path /org/freedesktop/portal/desktop >"$out/kde-portal-interfaces.txt"
grep -Fq 'interface org.freedesktop.impl.portal.FileChooser' "$out/kde-portal-interfaces.txt"
gdbus wait --session --timeout 40 --activate=org.freedesktop.portal.Desktop org.freedesktop.portal.Desktop
timeout 12 gdbus introspect --session --dest org.freedesktop.portal.Desktop \
    --object-path /org/freedesktop/portal/desktop >"$out/desktop-portal-interfaces.txt"
dbus-monitor --session "type='method_call',interface='org.freedesktop.portal.FileChooser'" \
    "type='method_call',interface='org.freedesktop.impl.portal.FileChooser'" \
    "type='error',sender='org.freedesktop.portal.Desktop'" \
    >"$out/file-chooser-bus.log" 2>&1 &
if [[ ${ARCFORGE_KWIN_ONLY:-0} != 1 ]]; then
    env -u DISPLAY plasmashell --no-respawn >"$out/plasmashell.log" 2>&1 &
    shell=$!
    gdbus wait --session --timeout 20 org.kde.plasmashell
fi
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress >"$out/at-spi-bus.txt"
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>'
dpkg-query -W kwin-wayland plasma-workspace breeze at-spi2-core libegl-mesa0 >"$out/versions.txt"
cat /etc/os-release >>"$out/versions.txt"
source_commit=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["source_commit"])' "$bundle/BUILD-INFO.json")
cp "$bundle/BUILD-INFO.json" "$out/build-info.json"
sha256sum "$bundle/arcforge" /opt/replay/scoped.zip >"$out/inputs.sha256"
result=0
for appearance in light dark; do
    scheme=BreezeLight
    if [[ $appearance == dark ]]; then scheme=BreezeDark; fi
    kwriteconfig6 --file kdeglobals --group General --key ColorScheme "$scheme"
    python3 -B "/opt/replay/probe_gnome_nested_menu.py" "$bundle/arcforge" /opt/replay/scoped.zip "$out/$appearance" "$source_commit" "$appearance" || result=1
done
exit "$result"
