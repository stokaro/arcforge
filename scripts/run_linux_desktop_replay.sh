#!/usr/bin/env bash
# Run one ArcForge replay driver in a disposable Linux desktop session.
#
# Usage: run_linux_desktop_replay.sh SESSION APP OUTPUT SOURCE DRIVER
#
# SESSION is x11 (Openbox on Xvfb with the GTK FileChooser portal),
# gnome (GNOME Shell nested Wayland) or plasma (KWin Wayland and the KDE
# portal). APP is the unpacked arcforge executable, with arcforge-alert-gtk
# beside it. OUTPUT is a new directory. SOURCE is the product commit the
# package was built from. DRIVER is a Python script in this directory; it
# runs as `DRIVER APP OUTPUT/flow SOURCE`.
#
# Optional environment:
#   ARCFORGE_REPLAY_KEYMAP="us intl"   outer XKB layout and variant
#   ARCFORGE_REPLAY_IME=mozc           IBus with the Mozc Japanese engine
#   ARCFORGE_REPLAY_SCREEN=WxH         outer Xvfb screen (default 1600x1000)
#   ARCFORGE_REPLAY_MONITORS=N         GNOME only: N nested monitors
#   ARCFORGE_REPLAY_MONITOR_SCALES=1,2 GNOME only: one scale per monitor
#   ARCFORGE_REPLAY_MODE=WxH           GNOME only: monitor mode (default 1440x900)
#
# Run it only on a disposable machine such as a GitHub-hosted runner: it
# changes no host session, but it does drive real keyboard input.
set -euo pipefail

session=$1
app=$2
output=$3
source=$4
driver=$5
root=$(cd "$(dirname "$0")/.." && pwd)
screen=${ARCFORGE_REPLAY_SCREEN:-1600x1000}

case "$session" in
    x11 | gnome | plasma) ;;
    *) echo "unknown session $session; use x11, gnome or plasma" >&2; exit 2 ;;
esac
export ARCFORGE_REPLAY_SESSION=$session

if [[ ${6:-} != inner ]]; then
    mkdir "$output"
    export DISPLAY=:86 LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
    # Speech Dispatcher and PulseAudio add their own socket names. The
    # artifact directory can already exceed the Unix socket path limit.
    speech_runtime=
    if [[ $session == x11 && $driver == check_x11_form_speech.py ]]; then
        speech_runtime=$(mktemp -d /tmp/af-speech.XXXXXXXX)
    fi
    cleanup_display() {
        if [[ -n ${xvfb:-} ]]; then kill "$xvfb" 2>/dev/null || true; fi
        if [[ -n $speech_runtime ]]; then
            # The document portal can outlive dbus-run-session briefly.
            # Only remove the private runtime once its FUSE mount is gone.
            local attempt
            for ((attempt = 0; attempt < 100; attempt++)); do
                if ! mountpoint -q -- "$speech_runtime/doc"; then
                    rm -rf --one-file-system -- "$speech_runtime"
                    return
                fi
                sleep .1
            done
            echo "Document portal still mounted at $speech_runtime/doc" >&2
            return 1
        fi
    }
    xvfb=
    trap cleanup_display EXIT
    export XDG_RUNTIME_DIR="${speech_runtime:-$output/runtime}" XDG_CONFIG_HOME="$output/config"
    export XDG_DATA_HOME="$output/data" XDG_CACHE_HOME="$output/cache"
    install -d -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    # Keep the XKB layout set below when its client disconnects (-noreset).
    Xvfb "$DISPLAY" -screen 0 "${screen}x24" -dpi 96 -nolisten tcp -noreset > "$output/xvfb.log" 2>&1 &
    xvfb=$!
    timeout 15 bash -c 'until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep .15; done'
    if [[ -n ${ARCFORGE_REPLAY_KEYMAP:-} ]]; then
        read -r layout variant <<< "$ARCFORGE_REPLAY_KEYMAP"
        setxkbmap -layout "$layout" ${variant:+-variant "$variant"}
        setxkbmap -query > "$output/outer-keymap.txt"
        grep -Eq "^layout:[[:space:]]+$layout\$" "$output/outer-keymap.txt"
        if [[ -n ${variant:-} ]]; then
            grep -Eq "^variant:[[:space:]]+$variant\$" "$output/outer-keymap.txt"
        fi
    fi
    if [[ ${ARCFORGE_REPLAY_IME:-} == mozc ]]; then
        # Start Mozc in Hiragana input mode with an exact engine name.
        mkdir -p "$XDG_CONFIG_HOME/mozc"
        printf '%s\n' 'engines { name: "mozc-jp" longname: "Mozc Replay" layout: "us" rank: 80 }' \
            'active_on_launch: true' > "$XDG_CONFIG_HOME/mozc/ibus_config.textproto"
    fi
    dbus-run-session -- bash "$0" "$session" "$app" "$output" "$source" "$driver" inner
    exit
fi

{
    echo "session: $session"
    cat /etc/os-release
    uname -srm
} > "$output/versions.txt"
packages=(xvfb xdotool python3-pyatspi at-spi2-core libgtk-4-1 libadwaita-1-0 libegl-mesa0 imagemagick tesseract-ocr)
processes=()
trap 'if [[ -n ${keyring_pid:-} ]]; then kill "$keyring_pid" 2>/dev/null || true; fi; if (("${#processes[@]}" > 0)); then kill "${processes[@]}" 2>/dev/null || true; fi' EXIT

# Claim the test session's bus name before Plasma can activate KWallet.
# There is no PAM login on the hosted runner.
if [[ $driver == check_linux_desktop_services.py && ${GITHUB_ACTIONS:-} == true ]]; then
    gnome-keyring-daemon --foreground --components=secrets > "$output/keyring.log" 2>&1 &
    keyring_pid=$!
    gdbus wait --session --timeout 15 org.freedesktop.secrets
    if [[ $session == gnome ]]; then
        mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal"
        printf '%s\n' '[preferred]' 'default=gnome;gtk;' 'org.freedesktop.impl.portal.FileChooser=gtk' \
            > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
    fi
fi

enable_accessibility() {
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.a11y.Bus.GetAddress > "$output/at-spi-bus.txt"
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
}

start_ibus() {
    # IBus on the session bus with Mozc; Ubuntu's own sessions start it the same way.
    local flags=(--daemonize --panel disable)
    [[ $session == x11 ]] && flags+=(--xim)
    ibus-daemon "${flags[@]}" > "$output/ibus.log" 2>&1
    timeout 15 bash -c 'until ibus address 2>/dev/null | grep -Eq "^(unix|tcp):"; do sleep .2; done'
    ibus address > "$output/ibus-address.txt"
    timeout 15 bash -c 'until ibus list-engine | grep -q mozc-jp; do sleep .3; done'
    ibus list-engine | grep -i -E 'mozc|intl' > "$output/ibus-engines.txt" || true
    packages+=(ibus ibus-mozc mozc-server)
}

case "$session" in
x11)
    if ! command -v xprop >/dev/null; then
        echo 'The X11 replay needs xprop from the x11-utils package.' >&2
        exit 1
    fi
    export XDG_CURRENT_DESKTOP=ArcForgeReplay XDG_SESSION_TYPE=x11 GDK_BACKEND=x11 GSETTINGS_BACKEND=memory
    unset WAYLAND_DISPLAY
    mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal"
    cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=gtk
org.freedesktop.impl.portal.FileChooser=gtk
EOF
    if [[ ${ARCFORGE_REPLAY_IME:-} == mozc ]]; then
        export XMODIFIERS=@im=ibus GTK_IM_MODULE=ibus
    fi
    dbus-update-activation-environment DISPLAY XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME \
        XDG_CURRENT_DESKTOP XDG_SESSION_TYPE GDK_BACKEND GSETTINGS_BACKEND
    # Openbox goes to another desktop with Super+F1 to Super+F4. The keyboard
    # replay checks what ArcForge does with Super+F2.
    mkdir -p "$XDG_CONFIG_HOME/openbox"
    sed '/<keybind key="W-F[1-4]">/,/<\/keybind>/d' /etc/xdg/openbox/rc.xml > "$XDG_CONFIG_HOME/openbox/rc.xml"
    openbox --sm-disable > "$output/openbox.log" 2>&1 &
    processes+=("$!")
    timeout 20 bash -c 'until xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q "window id"; do sleep .1; done'
    # Openbox leaves the root window black, and Tesseract misreads a light
    # window on a black screen. Give the desktop a light gray instead.
    /usr/bin/python3 -B -c '
from Xlib import display
connection = display.Display()
screen = connection.screen()
pixel = screen.default_colormap.alloc_color(0xD800, 0xDC00, 0xE200).pixel
screen.root.change_attributes(background_pixel=pixel)
screen.root.clear_area()
connection.sync()
'
    # Openbox focuses new windows itself; keep the pointer off them.
    xdotool mousemove 1590 990
    /usr/libexec/xdg-desktop-portal-gtk > "$output/portal-gtk.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.impl.portal.desktop.gtk
    /usr/libexec/xdg-desktop-portal > "$output/portal.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop
    enable_accessibility
    [[ ${ARCFORGE_REPLAY_IME:-} == mozc ]] && start_ibus
    packages+=(openbox x11-utils xdg-desktop-portal xdg-desktop-portal-gtk)
    ;;
gnome)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome GNOME_SHELL_SESSION_MODE=user
    export WAYLAND_DISPLAY=arcforge-test MUTTER_DEBUG_DUMMY_MODE_SPECS=${ARCFORGE_REPLAY_MODE:-1440x900}
    if [[ -n ${ARCFORGE_REPLAY_MONITORS:-} ]]; then
        export MUTTER_DEBUG_NUM_DUMMY_MONITORS=$ARCFORGE_REPLAY_MONITORS
        export MUTTER_DEBUG_DUMMY_MONITOR_SCALES=${ARCFORGE_REPLAY_MONITOR_SCALES:-1}
    fi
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
    gnome-shell --version >> "$output/versions.txt"
    if [[ -n ${ARCFORGE_REPLAY_KEYMAP:-} ]]; then
        read -r layout variant <<< "$ARCFORGE_REPLAY_KEYMAP"
        xkb="$layout${variant:++$variant}"
    else
        xkb=us
    fi
    if [[ ${ARCFORGE_REPLAY_IME:-} == mozc ]]; then
        # GNOME Shell starts IBus itself and selects the engine of the
        # current input source.
        gsettings set org.gnome.desktop.input-sources sources "[('ibus', 'mozc-jp'), ('xkb', '$xkb')]"
        packages+=(ibus ibus-mozc mozc-server)
    else
        gsettings set org.gnome.desktop.input-sources sources "[('xkb', '$xkb')]"
    fi
    gsettings set org.gnome.desktop.interface enable-animations false
    gsettings set org.gnome.mutter auto-maximize false
    # The keyboard replay checks what ArcForge does with Alt+F2, which opens the
    # shell's command prompt, and with Ctrl+Alt+S, an old shortcut for rolling
    # up a window that newer schemas can leave out.
    gsettings set org.gnome.desktop.wm.keybindings panel-run-dialog "[]"
    gsettings set org.gnome.desktop.wm.keybindings toggle-shaded "[]" 2> /dev/null || true
    gsettings set org.gnome.desktop.screensaver lock-enabled false
    gsettings set org.gnome.desktop.notifications show-banners false
    gsettings set org.gnome.desktop.interface toolkit-accessibility true
    gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
    gnome-session --session=arcforge-test --disable-acceleration-check > "$output/gnome-session.log" 2>&1 &
    processes+=("$!")
    timeout 45 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2" || exit 1; sleep .2; done' \
        bash "$output/wayland-info.txt" "${processes[0]}"
    timeout 35 bash -c 'until gdbus call --session --timeout 2 --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.IsSessionRunning 2>/dev/null | grep -q true; do sleep .2; done'
    # The nested compositor takes keyboard input while the outer pointer is
    # over it. Park the pointer in its lower right corner, clear of ArcForge,
    # before any window opens. The keyboard replay returns it here after each
    # click it sends.
    xdotool mousemove 1430 890
    # GNOME Shell starts in the Activities overview; leave it before ArcForge
    # opens, or the new window does not receive keyboard focus.
    overview() {
        gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
            --method org.freedesktop.DBus.Properties.Get org.gnome.Shell OverviewActive 2>/dev/null
    }
    for _ in $(seq 1 30); do
        xdotool key Escape
        sleep .5
        state=$(overview || true)
        [[ $state == *false* ]] && break
    done
    overview > "$output/overview-state.txt" || true
    grep -q false "$output/overview-state.txt" || echo "GNOME overview state unknown or still active" >&2
    dbus-update-activation-environment DISPLAY WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR \
        XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
    gdbus call --session --dest org.gnome.Mutter.DisplayConfig --object-path /org/gnome/Mutter/DisplayConfig \
        --method org.gnome.Mutter.DisplayConfig.GetCurrentState > "$output/display-config.txt" || true
    packages+=(gnome-shell gnome-session-bin libmutter-14-0 xdg-desktop-portal-gtk fonts-cantarell)
    ;;
plasma)
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE XDG_SESSION_DESKTOP=KDE KDE_FULL_SESSION=true
    export KDE_SESSION_VERSION=6 QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 XDG_MENU_PREFIX=plasma-
    export WAYLAND_DISPLAY=arcforge-plasma PATH="$(dirname "$app"):$PATH"
    install -d "$XDG_CONFIG_HOME/xdg-desktop-portal" "$XDG_DATA_HOME/applications"
    install -m 644 "$(dirname "$app")/share/applications/org.stokaro.arcforge.desktop" "$XDG_DATA_HOME/applications/"
    cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=kde
org.freedesktop.impl.portal.FileChooser=kde
EOF
    kwriteconfig6 --file kdeglobals --group General --key ColorScheme BreezeLight
    kwriteconfig6 --file kdeglobals --group KDE --key widgetStyle Breeze
    kwriteconfig6 --file kdeglobals --group Icons --key Theme breeze
    kwriteconfig6 --file kwinrc --group Windows --key Placement Centered
    KWIN_COMPOSE=Q kwin_wayland -platform offscreen --x11-display "$DISPLAY" --width 1440 --height 900 \
        --socket "$WAYLAND_DISPLAY" --no-lockscreen --no-kactivities --no-global-shortcuts > "$output/kwin.log" 2>&1 &
    processes+=("$!")
    timeout 25 bash -c 'until wayland-info > "$1" 2>&1; do kill -0 "$2"; sleep .2; done' \
        bash "$output/wayland-info.txt" "${processes[0]}"
    export QT_QPA_PLATFORM=wayland QT_QPA_PLATFORMTHEME=kde
    dbus-update-activation-environment WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP \
        XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME KDE_FULL_SESSION KDE_SESSION_VERSION \
        QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME QT_LINUX_ACCESSIBILITY_ALWAYS_ON XDG_MENU_PREFIX
    kbuildsycoca6 --noincremental > "$output/desktop-index.log" 2>&1
    enable_accessibility
    # AT-SPI 2.62 exposes only IsEnabled. On older desktops the extra
    # ScreenReaderEnabled signal still starts some accessibility bridges.
    gdbus introspect --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --only-properties > "$output/at-spi-properties.txt"
    if grep -qw ScreenReaderEnabled "$output/at-spi-properties.txt"; then
        gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
            --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>'
    fi
    backend=$(dpkg-query -L xdg-desktop-portal-kde | awk '/\/libexec\/xdg-desktop-portal-kde$/ {print; exit}')
    frontend=$(dpkg-query -L xdg-desktop-portal | awk '/\/libexec\/xdg-desktop-portal$/ {print; exit}')
    env -u DISPLAY "$backend" > "$output/portal-kde.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.impl.portal.desktop.kde
    env -u DISPLAY "$frontend" --verbose > "$output/portal.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop
    env -u DISPLAY plasmashell --no-respawn > "$output/plasmashell.log" 2>&1 &
    processes+=("$!")
    gdbus wait --session --timeout 25 org.kde.plasmashell
    packages+=(kwin-wayland plasma-workspace plasma-desktop xdg-desktop-portal xdg-desktop-portal-kde)
    ;;
esac
if [[ $session != x11 ]]; then
    gdbus call --session --timeout 15 --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
        --method org.freedesktop.DBus.Properties.Get org.freedesktop.portal.FileChooser version \
        > "$output/filechooser-version.txt" || true
fi
if [[ $session == x11 && $driver == check_x11_form_speech.py ]]; then
    [[ ${RUNNER_ENVIRONMENT:-} == github-hosted && ${GITHUB_ACTIONS:-} == true ]]
    packages+=(orca speech-dispatcher speech-dispatcher-espeak-ng pulseaudio)
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled '<true>'
    socket="$XDG_RUNTIME_DIR/pulse-socket"
    pulseaudio -n --daemonize=no --exit-idle-time=-1 --log-target=stderr \
        -L "module-native-protocol-unix socket=$socket" \
        -L "module-null-sink sink_name=arcforge_orca" > "$output/pulseaudio.log" 2>&1 &
    processes+=("$!")
    export PULSE_SERVER="unix:$socket"
    timeout 15 bash -c 'until pactl info >/dev/null 2>&1; do sleep .1; done'
    pactl set-default-sink arcforge_orca
    timeout 10 /usr/bin/python3 -c 'import speechd; client = speechd.SSIPClient("arcforge-orca-preflight"); client.speak("Ready"); client.cancel(); client.close()'
fi
dpkg-query -W -f='${binary:Package}\t${Version}\n' "${packages[@]}" >> "$output/versions.txt" 2>/dev/null || true

/usr/bin/python3 -B "$root/scripts/$driver" "$app" "$output/flow" "$source"
