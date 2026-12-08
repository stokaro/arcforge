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

gdbus call --session --timeout 5 --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.ListActivatableNames > "$output/session-services.txt"
[[ "$(cat "$output/session-services.txt")" != *org.freedesktop.portal.Desktop* ]]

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

services=()
trap 'kill "${services[@]}" 2>/dev/null || true' EXIT
socket="$XDG_RUNTIME_DIR/pulse-socket"
pulseaudio -n --daemonize=no --exit-idle-time=-1 --log-target=stderr \
    -L "module-native-protocol-unix socket=$socket" \
    -L "module-null-sink sink_name=arcforge_orca" > "$output/pulseaudio.log" 2>&1 &
pulse=$!
services+=("$pulse")
export PULSE_SERVER="unix:$socket"
deadline=$((SECONDS + 15))
until pactl info > "$output/audio-server.txt" 2>/dev/null; do
    kill -0 "$pulse"
    test "$SECONDS" -lt "$deadline"
    sleep 0.1
done
pactl set-default-sink arcforge_orca
pactl get-default-sink >> "$output/audio-server.txt"
timeout 10 /usr/bin/python3 - <<'SPEECH' > "$output/speech-server.txt"
import time
import speechd

client = speechd.SSIPClient("arcforge-orca-preflight")
client.speak("Speech server ready.")
time.sleep(0.1)
client.cancel()
client.close()
print("Speech Dispatcher accepted a spoken sentence and replied to cancellation.")
SPEECH

openbox --sm-disable > "$output/openbox.log" 2>&1 &
wm=$!
services+=("$wm")
deadline=$((SECONDS + 15))
until [[ "$(xprop -root _NET_SUPPORTING_WM_CHECK)" == *'window id #'* ]]; do
    kill -0 "$wm"
    test "$SECONDS" -lt "$deadline"
    sleep 0.1
done
/usr/bin/python3 scripts/check_orca_archive_status_41.py "$app" "$output"
