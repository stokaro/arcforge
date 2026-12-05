#!/usr/bin/env bash
set -euo pipefail

app=$1
fixture=$2
output=$3
root=$(cd "$(dirname "$0")/.." && pwd)
session_root="$output-gnome"

if [[ ${4:-} != inner ]]; then
    export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$session_root/runtime" XDG_CONFIG_HOME="$session_root/config"
    export XDG_DATA_HOME="$session_root/data" XDG_CACHE_HOME="$session_root/cache"
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    session_dir="$XDG_CONFIG_HOME/gnome-session/sessions"
    mkdir -p "$session_dir" "$XDG_DATA_HOME/applications"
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
    Xvfb "$DISPLAY" -screen 0 1600x1000x24 -dpi 96 -nolisten tcp > "$session_root/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$app" "$fixture" "$output" inner
    exit
fi

export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome GNOME_SHELL_SESSION_MODE=user
export MUTTER_DEBUG_DUMMY_MODE_SPECS=1440x900 WAYLAND_DISPLAY=arcforge-test
gnome-shell --version > "$session_root/versions.txt"
cat /etc/os-release >> "$session_root/versions.txt"
fc-match 'sans:lang=ja' --format '%{family}\n' >> "$session_root/versions.txt"
gsettings set org.gnome.desktop.interface enable-animations false
gsettings set org.gnome.mutter auto-maximize false
gsettings set org.gnome.desktop.screensaver lock-enabled false
gnome-session --session=arcforge-test --disable-acceleration-check > "$session_root/gnome-session.log" 2>&1 &
session=$!
trap 'kill "$session" 2>/dev/null || true' EXIT
timeout 45 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2" || exit 1; sleep .2; done' bash "$session_root/wayland-info.txt" "$session"
timeout 35 bash -c 'until gdbus call --session --timeout 2 --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.IsSessionRunning 2>/dev/null | grep -q true; do sleep .2; done'
xdotool mousemove 550 320 key Escape
dbus-update-activation-environment DISPLAY WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR
python3 "$root/scripts/replay_cjk_fonts.py" capture "$app" "$fixture" "$output"
