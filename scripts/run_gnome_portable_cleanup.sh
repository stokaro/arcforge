#!/usr/bin/env bash
set -euo pipefail

app=$1
output=$2
source=$3
root=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${4:-} != inner ]]; then
    export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    session_dir="$XDG_CONFIG_HOME/gnome-session/sessions"
    mkdir -p "$session_dir" "$XDG_DATA_HOME/applications"
    install -d "$XDG_CONFIG_HOME/xdg-desktop-portal"
    printf '[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.FileChooser=gtk\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
    cat > "$session_dir/arcforge-test.session" <<'EOF'
[GNOME Session]
Name=ArcForge Native Probe
RequiredComponents=arcforge-test-shell;
EOF
    cat > "$XDG_DATA_HOME/applications/arcforge-test-shell.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=GNOME Shell (ArcForge probe)
Exec=gnome-shell --nested --wayland --no-x11 --wayland-display=arcforge-test
X-GNOME-Autostart-Phase=DisplayServer
X-GNOME-Autostart-Notify=false
OnlyShowIn=GNOME;
EOF
    Xvfb "$DISPLAY" -screen 0 3000x1940x24 -dpi 96 -nolisten tcp > "$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$app" "$output" "$source" inner
    exit
fi

export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome GNOME_SHELL_SESSION_MODE=user
export MUTTER_DEBUG_DUMMY_MODE_SPECS=2880x1800 MUTTER_DEBUG_DUMMY_MONITOR_SCALES=2 WAYLAND_DISPLAY=arcforge-test
gnome-shell --version > "$output/versions.txt"
dpkg-query -W libmutter-14-0 gnome-session-bin libegl-mesa0 fonts-cantarell >> "$output/versions.txt"
cat /etc/os-release >> "$output/versions.txt"
gsettings set org.gnome.desktop.interface enable-animations false
gsettings set org.gnome.desktop.interface toolkit-accessibility true
gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
gsettings set org.gnome.mutter auto-maximize false
gsettings set org.gnome.desktop.screensaver lock-enabled false
gsettings set org.gnome.desktop.notifications show-banners false
gnome-session --session=arcforge-test --disable-acceleration-check > "$output/gnome-session.log" 2>&1 &
session=$!
trap 'kill "$session" 2>/dev/null || true' EXIT
# shellcheck disable=SC2016
timeout 45 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2" || exit 1; sleep .2; done' bash "$output/wayland-info.txt" "$session"
timeout 35 bash -c 'until gdbus call --session --timeout 2 --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.IsSessionRunning 2>/dev/null | grep -q true; do sleep .2; done'
gdbus call --session --timeout 5 --dest org.gnome.Mutter.DisplayConfig \
    --object-path /org/gnome/Mutter/DisplayConfig \
    --method org.gnome.Mutter.DisplayConfig.GetCurrentState > "$output/display-config.txt"
dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP \
    XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
gdbus wait --session --timeout 20 --activate=org.freedesktop.portal.Desktop org.freedesktop.portal.Desktop
xdotool mousemove 1100 640 key Escape

result=0
for appearance in light dark; do
    scheme=default
    if [[ $appearance == dark ]]; then scheme=prefer-dark; fi
    gsettings set org.gnome.desktop.interface color-scheme "$scheme"
    /usr/bin/python3 -B "$root/scripts/${ARCFORGE_WAYLAND_REPLAY:-probe_wayland_portable_cleanup.py}" \
        "$app" "$output/$appearance" "$source" "$appearance" 2 || result=1
done
exit "$result"
