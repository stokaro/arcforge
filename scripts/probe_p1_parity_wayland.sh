#!/usr/bin/env bash
# Start a disposable nested GNOME Shell or KWin Wayland session at 2x and run
# the pane, divider and marquee replay once per desktop motion setting.
set -euo pipefail

desktop=$1
app=$2
fixture=$3
output=$4
source=$5
root=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${6:-} != inner ]]; then
    export DISPLAY=:86 XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    export XDG_RUNTIME_DIR="$output/runtime" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    if [[ $desktop == gnome ]]; then
        session_dir="$XDG_CONFIG_HOME/gnome-session/sessions"
        mkdir -p "$session_dir" "$XDG_DATA_HOME/applications"
        cat > "$session_dir/arcforge-test.session" <<'EOF'
[GNOME Session]
Name=ArcForge Native Probe
RequiredComponents=arcforge-test-shell;
EOF
        # Software rendering would otherwise make the Shell report disabled
        # animations through the Settings portal whatever the preference is.
        cat > "$XDG_DATA_HOME/applications/arcforge-test-shell.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=GNOME Shell (ArcForge probe)
Exec=gnome-shell --nested --wayland --no-x11 --wayland-display=arcforge-test --force-animations
X-GNOME-Autostart-Phase=DisplayServer
X-GNOME-Autostart-Notify=false
OnlyShowIn=GNOME;
EOF
        # Run 48578125104 found no Settings interface on the activated
        # frontend. Select the backends and start them before the frontend.
        install -d -m 700 "$XDG_CONFIG_HOME/xdg-desktop-portal"
        cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=gnome;gtk
org.freedesktop.impl.portal.Settings=gnome;gtk
EOF
    else
        export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
        install -d -m 700 "$XDG_CONFIG_HOME/xdg-desktop-portal"
        cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=kde
EOF
    fi
    Xvfb "$DISPLAY" -screen 0 3000x1940x24 -dpi 96 -nolisten tcp > "$output/xvfb.log" 2>&1 &
    xvfb=$!
    trap 'kill "$xvfb" 2>/dev/null || true' EXIT
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    dbus-run-session -- bash "$0" "$desktop" "$app" "$fixture" "$output" "$source" inner
    exit
fi

processes=()
trap 'if (("${#processes[@]}" > 0)); then kill "${processes[@]}" 2>/dev/null || true; fi' EXIT
cat /etc/os-release > "$output/versions.txt"
if [[ $desktop == gnome ]]; then
    export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome GNOME_SHELL_SESSION_MODE=user
    export MUTTER_DEBUG_DUMMY_MODE_SPECS=2880x1800 MUTTER_DEBUG_DUMMY_MONITOR_SCALES=2 WAYLAND_DISPLAY=arcforge-test
    gnome-shell --version >> "$output/versions.txt"
    dpkg-query -W libmutter-14-0 gnome-session-bin xdg-desktop-portal xdg-desktop-portal-gnome xdg-desktop-portal-gtk libegl-mesa0 >> "$output/versions.txt"
    gsettings set org.gnome.mutter auto-maximize false
    gsettings set org.gnome.mutter center-new-windows true
    gsettings set org.gnome.desktop.screensaver lock-enabled false
    gsettings set org.gnome.desktop.notifications show-banners false
    gsettings set org.gnome.desktop.interface clock-show-date false
    gsettings set org.gnome.desktop.interface enable-animations false
    gnome-session --session=arcforge-test --disable-acceleration-check > "$output/gnome-session.log" 2>&1 &
    processes+=("$!")
    timeout 45 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2" || exit 1; sleep .2; done' bash "$output/wayland-info.txt" "${processes[0]}"
    timeout 35 bash -c 'until gdbus call --session --timeout 2 --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.IsSessionRunning 2>/dev/null | grep -q true; do sleep .2; done'
    gdbus call --session --timeout 5 --dest org.gnome.Mutter.DisplayConfig \
        --object-path /org/gnome/Mutter/DisplayConfig \
        --method org.gnome.Mutter.DisplayConfig.GetCurrentState > "$output/display-config.txt"
    dbus-update-activation-environment DISPLAY WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR \
        XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
    for name in gnome gtk; do
        backend=$(dpkg-query -L "xdg-desktop-portal-$name" | awk -v n="/libexec/xdg-desktop-portal-$name" '$0 ~ n"$" {print; exit}')
        test -x "$backend"
        "$backend" > "$output/portal-$name.log" 2>&1 &
        processes+=("$!")
        gdbus wait --session --timeout 20 "org.freedesktop.impl.portal.desktop.$name"
        gdbus call --session --timeout 5 --dest "org.freedesktop.impl.portal.desktop.$name" \
            --object-path /org/freedesktop/portal/desktop --method org.freedesktop.impl.portal.Settings.Read \
            org.gnome.desktop.interface enable-animations > "$output/settings-$name.txt" 2>&1 || true
    done
    frontend=$(dpkg-query -L xdg-desktop-portal | awk '/\/libexec\/xdg-desktop-portal$/ {print; exit}')
    "$frontend" --verbose > "$output/portal.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop
    gdbus call --session --timeout 5 --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
        --method org.freedesktop.portal.Settings.ReadOne org.gnome.desktop.interface enable-animations
    xdotool mousemove 1440 900 key Escape
else
    export WAYLAND_DISPLAY=arcforge-plasma QT_QPA_PLATFORM=wayland QT_QPA_PLATFORMTHEME=kde
    dpkg-query -W kwin-wayland plasma-workspace xdg-desktop-portal xdg-desktop-portal-kde libegl-mesa0 >> "$output/versions.txt"
    kwriteconfig6 --file kdeglobals --group General --key ColorScheme BreezeLight
    kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
    kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
    kwriteconfig6 --file kdeglobals --group KDE --key AnimationDurationFactor 0
    kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
    KWIN_COMPOSE=Q kwin_wayland -platform offscreen --x11-display "$DISPLAY" --width 1440 --height 900 --scale 2 \
        --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities --no-global-shortcuts > "$output/kwin.log" 2>&1 &
    processes+=("$!")
    timeout 25 bash -c 'until wayland-info >/dev/null 2>&1; do kill -0 "$1"; sleep .2; done' bash "${processes[0]}"
    dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP \
        XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION \
        QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME
    backend=$(dpkg-query -L xdg-desktop-portal-kde | awk '/\/libexec\/xdg-desktop-portal-kde$/ {print; exit}')
    frontend=$(dpkg-query -L xdg-desktop-portal | awk '/\/libexec\/xdg-desktop-portal$/ {print; exit}')
    test -x "$backend"
    test -x "$frontend"
    env -u DISPLAY "$backend" > "$output/portal-kde.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.impl.portal.desktop.kde
    env -u DISPLAY "$frontend" --verbose > "$output/portal.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop
    # KWin's output store keeps an output without a physical size at 1x
    # whatever --scale says, as run 48578125104 showed. Set 2x through
    # output management, as the 200% Plasma workspace replay did.
    kscreen-doctor --outputs > "$output/outputs-before.txt" 2>&1
    kscreen-doctor output.1.scale.2 > "$output/scale-change.txt" 2>&1
    kscreen-doctor --outputs > "$output/outputs.txt" 2>&1
    timeout 10 bash -c 'until wayland-info 2>/dev/null | grep -q "scale: 2,"; do sleep .2; done' ||
        { cat "$output/outputs.txt" "$output/scale-change.txt"; exit 1; }
    wayland-info > "$output/wayland-info.txt" 2>&1
    xdotool mousemove 1440 900
fi

result=0
for motion in disabled enabled; do
    /usr/bin/python3 -B "$root/scripts/check_wayland_pane_replay.py" "$app" "$fixture" "$output/motion-$motion" \
        --desktop "$desktop" --scale 2 --source "$source" --motion "$motion" || result=1
done
exit "$result"
