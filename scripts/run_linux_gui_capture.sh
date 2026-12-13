#!/usr/bin/env bash
# Run the real ArcForge capture in an isolated X11 desktop and session D-Bus.
# Openbox supplies native window frames; the GTK portal supplies actual dialogs.
# --type-capture runs `cargo xtask type-capture` there instead of gui-capture.
set -euo pipefail

session_directory=""
if [[ "${1:-}" == "--session" ]]; then
    session_directory="${2:?missing private session directory}"
    shift 2
fi

capture_target=""
capture_directory=""
xtask_command="gui-capture"
while (( $# )); do
    case "$1" in
        --type-capture)
            xtask_command="type-capture"
            shift
            ;;
        --gui-capture)
            xtask_command="gui-capture"
            shift
            ;;
        --target)
            capture_target="${2:?missing target}"
            shift 2
            ;;
        --directory)
            capture_directory="${2:?missing output directory}"
            shift 2
            ;;
        *)
            echo "usage: bash scripts/run_linux_gui_capture.sh [--type-capture] --target TARGET --directory NEW_DIRECTORY" >&2
            exit 2
            ;;
    esac
done
if [[ -z "$capture_directory" || ! "$capture_target" =~ ^(x86_64|aarch64)-unknown-linux-gnu$ ]]; then
    echo "a Linux native target and a new output directory are required" >&2
    exit 2
fi
capture_directory="$(realpath -m -- "$capture_directory")"
if [[ -e "$capture_directory" || -L "$capture_directory" ]]; then
    echo "native capture requires a new output directory: $capture_directory" >&2
    exit 1
fi
repository_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd -- "$repository_root"

if [[ -z "$session_directory" ]]; then
    session_directory="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/arcforge-capture-session.XXXXXXXX")"
    mkdir -- "$session_directory/logs"
    finish_session() {
        local result=$?
        trap - EXIT
        # xtask must create its own new directory first. Preserve session logs
        # afterwards, including failures before the native application launched.
        mkdir -p -- "$capture_directory/linux-session" || result=1
        cp -a -- "$session_directory/logs/." "$capture_directory/linux-session/" || result=1
        # The document portal mounts a FUSE file system at runtime/doc and
        # can leave it behind, unreachable, when the session bus ends. rm
        # then fails on it. Detach it first; a leftover temporary directory
        # does not change the capture's result.
        fusermount3 -uz "$session_directory/runtime/doc" 2>/dev/null \
            || fusermount -uz "$session_directory/runtime/doc" 2>/dev/null || true
        rm -rf -- "$session_directory" \
            || echo "warning: could not remove the capture session directory $session_directory" >&2
        exit "$result"
    }
    trap finish_session EXIT
    xvfb-run -a -s "-screen 0 1600x1000x24 -nolisten tcp" \
        dbus-run-session -- env ARCFORGE_CAPTURE_ISOLATED_X11=1 \
        bash "$repository_root/scripts/run_linux_gui_capture.sh" \
        --session "$session_directory" "--$xtask_command" \
        --target "$capture_target" --directory "$capture_directory"
    exit 0
fi

[[ -n "${DISPLAY:-}" && -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]
export XDG_RUNTIME_DIR="$session_directory/runtime"
export XDG_CONFIG_HOME="$session_directory/config"
export XDG_DATA_HOME="$session_directory/data"
export XDG_CURRENT_DESKTOP=ArcForgeCapture
export XDG_SESSION_TYPE=x11
export GDK_BACKEND=x11
export GSETTINGS_BACKEND=memory
export LIBGL_ALWAYS_SOFTWARE=1
export ARCFORGE_CAPTURE_DISPLAY="Xvfb X11; Openbox; isolated D-Bus; GTK XDG FileChooser portal; Mesa software OpenGL"
unset WAYLAND_DISPLAY
mkdir -m 700 -- "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME"
mkdir -- "$XDG_CONFIG_HOME/xdg-desktop-portal"
cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<'EOF'
[preferred]
default=gtk
org.freedesktop.impl.portal.FileChooser=gtk
EOF
cp -- "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" "$session_directory/logs/portals.conf"
dpkg-query -W -f='${binary:Package}\t${Version}\n' \
    xvfb xauth dbus-x11 xdg-desktop-portal xdg-desktop-portal-gtk \
    zenity openbox python3-xlib python3-pil libglib2.0-bin xdotool \
    desktop-file-utils shared-mime-info python3-gi gir1.2-gtk-4.0 fonts-noto-cjk \
    > "$session_directory/logs/packages.txt"
if [[ "$xtask_command" == "type-capture" ]]; then
    dpkg-query -W -f='${binary:Package}\t${Version}\n' \
        fonts-open-sans \
        >> "$session_directory/logs/packages.txt"
fi
# All directly started and D-Bus-activated services share this display and the
# session-only portal configuration. No host login-session service is replaced.
dbus-update-activation-environment \
    DISPLAY XAUTHORITY XDG_RUNTIME_DIR XDG_CONFIG_HOME XDG_DATA_HOME \
    XDG_CURRENT_DESKTOP XDG_SESSION_TYPE GDK_BACKEND GSETTINGS_BACKEND \
    > "$session_directory/logs/activation.stdout.log" \
    2> "$session_directory/logs/activation.stderr.log"

if [[ ${ARCFORGE_CAPTURE_MOUSEPAD:-} == 1 || ${ARCFORGE_CAPTURE_ACCESSIBILITY:-} == 1 ]]; then
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.a11y.Bus.GetAddress > "$session_directory/logs/at-spi-bus.txt"
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
fi

session_pids=()
stop_services() {
    if (( ${#session_pids[@]} )); then
        kill -- "${session_pids[@]}" 2>/dev/null || true
    fi
}
trap stop_services EXIT
openbox --sm-disable > "$session_directory/logs/openbox.stdout.log" \
    2> "$session_directory/logs/openbox.stderr.log" &
session_pids+=("$!")

# Wait for the actual EWMH owner, not an assumed startup sleep.
/usr/bin/python3 - <<'PY'
import time
from Xlib import Xatom, display, error

connection = display.Display()
root = connection.screen().root
check = connection.intern_atom('_NET_SUPPORTING_WM_CHECK')
title = connection.intern_atom('_NET_WM_NAME')
utf8 = connection.intern_atom('UTF8_STRING')
deadline = time.monotonic() + 20
while time.monotonic() < deadline:
    try:
        value = root.get_full_property(check, Xatom.WINDOW)
        if value is not None and len(value.value) == 1:
            owner = connection.create_resource_object('window', int(value.value[0]))
            own_check = owner.get_full_property(check, Xatom.WINDOW)
            name = owner.get_full_property(title, utf8)
            if (own_check is not None and list(own_check.value) == [owner.id]
                    and name is not None and bytes(name.value).decode() == 'Openbox'):
                break
    except error.XError:
        pass
    time.sleep(0.1)
else:
    raise SystemExit('Openbox did not acquire this X11 display within 20 seconds')
connection.close()
PY

portal_backend=/usr/libexec/xdg-desktop-portal-gtk
portal_frontend=/usr/libexec/xdg-desktop-portal
[[ -x "$portal_backend" && -x "$portal_frontend" ]]
"$portal_backend" > "$session_directory/logs/portal-gtk.stdout.log" \
    2> "$session_directory/logs/portal-gtk.stderr.log" &
session_pids+=("$!")
gdbus wait --session --timeout 20 org.freedesktop.impl.portal.desktop.gtk
"$portal_frontend" > "$session_directory/logs/portal.stdout.log" \
    2> "$session_directory/logs/portal.stderr.log" &
session_pids+=("$!")
gdbus wait --session --timeout 20 org.freedesktop.portal.Desktop
gdbus call --session --timeout 5 --dest org.freedesktop.portal.Desktop \
    --object-path /org/freedesktop/portal/desktop \
    --method org.freedesktop.DBus.Properties.Get \
    org.freedesktop.portal.FileChooser version \
    > "$session_directory/logs/file-chooser-version.txt"

cargo xtask "$xtask_command" --target "$capture_target" --directory "$capture_directory"
