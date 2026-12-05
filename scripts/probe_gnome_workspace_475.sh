#!/usr/bin/env bash
set -euo pipefail

app=$1
fixture=$2
output=$3
source=$4
root=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${5:-} != inner ]]; then
    export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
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
    if [[ ${ARCFORGE_GNOME_NATIVE_DISPLAY:-} == 1 ]]; then
        sed -i 's|^Exec=.*|Exec=gnome-shell --headless --wayland --no-x11 --virtual-monitor=1440x900 --wayland-display=arcforge-test|' \
            "$XDG_DATA_HOME/applications/arcforge-test-shell.desktop"
    fi
    Xvfb "$DISPLAY" -screen 0 1600x1000x24 -dpi 96 -nolisten tcp > "$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$app" "$fixture" "$output" "$source" inner
    exit
fi

export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome GNOME_SHELL_SESSION_MODE=user
export MUTTER_DEBUG_DUMMY_MODE_SPECS=1440x900 WAYLAND_DISPLAY=arcforge-test
gnome-shell --version > "$output/versions.txt"
dpkg-query -W libmutter-14-0 gnome-session-bin libegl-mesa0 fonts-cantarell >> "$output/versions.txt"
cat /etc/os-release >> "$output/versions.txt"
gsettings set org.gnome.desktop.interface enable-animations false
gsettings set org.gnome.mutter auto-maximize false
gsettings set org.gnome.desktop.screensaver lock-enabled false
gsettings set org.gnome.desktop.notifications show-banners false
gsettings set org.gnome.desktop.interface toolkit-accessibility true
gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
child_processes=()
trap 'if ((${#child_processes[@]} > 0)); then kill "${child_processes[@]}" 2>/dev/null || true; fi' EXIT
session_env=(env)
if [[ ${ARCFORGE_GNOME_NATIVE_DISPLAY:-} == 1 ]]; then
    pipewire > "$output/pipewire.log" 2>&1 &
    child_processes+=("$!")
    timeout 10 bash -c 'until test -S "$XDG_RUNTIME_DIR/pipewire-0"; do sleep .1; done'
    wireplumber > "$output/wireplumber.log" 2>&1 &
    child_processes+=("$!")
    session_env+=( -u DISPLAY )
fi
"${session_env[@]}" gnome-session --session=arcforge-test --disable-acceleration-check > "$output/gnome-session.log" 2>&1 &
session=$!
child_processes+=("$session")
timeout 45 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2" || exit 1; sleep .2; done' bash "$output/wayland-info.txt" "$session"
timeout 35 bash -c 'until gdbus call --session --timeout 2 --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.IsSessionRunning 2>/dev/null | grep -q true; do sleep .2; done'
if [[ ${ARCFORGE_GNOME_NATIVE_DISPLAY:-} == 1 ]]; then
    unset DISPLAY
    dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR
else
    xdotool mousemove 550 320 key Escape
    dbus-update-activation-environment DISPLAY WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR
fi

if [[ ${ARCFORGE_TEST_SESSION:-} == nested-gnome-history ]]; then
    gdbus introspect --session --dest org.gnome.Mutter.RemoteDesktop \
        --object-path /org/gnome/Mutter/RemoteDesktop > "$output/mutter-remote-desktop.txt"
fi

result=0
for appearance in light dark; do
    scheme=default
    if [[ $appearance == dark ]]; then scheme=prefer-dark; fi
    gsettings set org.gnome.desktop.interface color-scheme "$scheme"
    if [[ ${ARCFORGE_TEST_SESSION:-} == nested-gnome-history ]]; then
        route=--mutter-side-buttons
        if [[ ${ARCFORGE_GNOME_NATIVE_DISPLAY:-} == 1 ]]; then route=--mutter-native-display; fi
        /usr/bin/python3 -B "$root/scripts/check_wayland_history.py" "$app" "$output/$appearance" \
            "$route" --appearance "$appearance" || result=1
    else
        /usr/bin/python3 -B "$root/scripts/probe_gnome_compact_file_menu.py" \
            "$app" "$fixture" "$output/$appearance" "$source" "$appearance" || result=1
    fi
done
exit "$result"
