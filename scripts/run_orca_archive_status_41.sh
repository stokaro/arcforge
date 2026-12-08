#!/usr/bin/env bash
set -euo pipefail

app=$1
output=$2
export HOME="$output/home" XDG_RUNTIME_DIR="$output/runtime" XDG_SESSION_TYPE=x11
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
export XDG_CURRENT_DESKTOP=Openbox GDK_BACKEND=x11 PYTHONUNBUFFERED=1
unset NO_AT_BRIDGE WAYLAND_DISPLAY
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME"
install -d -m 700 "$XDG_RUNTIME_DIR"
dbus-update-activation-environment DISPLAY XAUTHORITY HOME XDG_RUNTIME_DIR XDG_CONFIG_HOME \
    XDG_DATA_HOME XDG_CURRENT_DESKTOP XDG_SESSION_TYPE GDK_BACKEND

atspi_status() {
    gdbus call --session --timeout 5 --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method "org.freedesktop.DBus.Properties.$1" org.a11y.Status "${@:2}"
}
gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
atspi_status Set IsEnabled '<true>'
atspi_status Set ScreenReaderEnabled '<true>'
accessibility=$(atspi_status Get IsEnabled)
screen_reader=$(atspi_status Get ScreenReaderEnabled)
printf '%s\n' "$accessibility" "$screen_reader" > "$output/atspi-status.txt"
[[ "$accessibility" == '(<true>,)' && "$screen_reader" == '(<true>,)' ]]

openbox --sm-disable > "$output/openbox.log" 2>&1 &
wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
deadline=$((SECONDS + 15))
until [[ "$(xprop -root _NET_SUPPORTING_WM_CHECK)" == *'window id #'* ]]; do
    kill -0 "$wm"
    test "$SECONDS" -lt "$deadline"
    sleep 0.1
done
/usr/bin/python3 scripts/check_orca_archive_status_41.py "$app" "$output"
