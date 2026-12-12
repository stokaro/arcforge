#!/usr/bin/env bash
set -euo pipefail

application=$1
output=$2
mkdir -p "$output"
export XDG_RUNTIME_DIR="$output/runtime"
mkdir -m 700 "$XDG_RUNTIME_DIR"
export WAYLAND_DISPLAY=wayland-arcforge-drag-origin
export WAYLAND_DEBUG=client
compositor_pid=
probe_pid=
cleanup() {
    if [[ -n "$probe_pid" ]]; then kill "$probe_pid" 2>/dev/null || true; fi
    if [[ -n "$compositor_pid" ]]; then kill "$compositor_pid" 2>/dev/null || true; fi
}
trap cleanup EXIT

wait_for() {
    local label=$1
    shift
    for _ in {1..120}; do
        if "$@"; then return; fi
        sleep 0.1
    done
    printf 'Timed out waiting for %s\n' "$label" >&2
    return 1
}

weston --backend=x11-backend.so --shell=kiosk-shell.so --use-pixman --no-config \
    --width=960 --height=640 --idle-time=0 --socket="$WAYLAND_DISPLAY" > "$output/weston.log" 2>&1 &
compositor_pid=$!
wait_for 'the Wayland socket' test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
timeout 30s "$application" > "$output/replay.log" 2> "$output/protocol.log" &
probe_pid=$!
wait_for 'the first committed Winit frame' grep -qs '^ready$' "$output/replay.log"
xdotool mousemove --sync 470 320 click 1
wait_for 'invalidation of the first released button' grep -qs '^expired-release$' "$output/replay.log"
xdotool mousedown 1
if ! wait_for 'the start-drag request for the second press' grep -qs '^started-serial=' "$output/replay.log"; then
    xdotool mouseup 1
    exit 1
fi
xdotool mousemove --sync 560 390 mouseup 1
wait "$probe_pid"
probe_pid=
grep -qx 'cancelled-by-compositor' "$output/replay.log"
serial=$(sed -n 's/^started-serial=\([0-9][0-9]*\)$/\1/p' "$output/replay.log")
[[ "$serial" =~ ^[0-9]+$ ]]
grep -Eq "wl_pointer[#@][0-9]+\\.button\\($serial," "$output/protocol.log"
grep -Eq "wl_data_device[#@][0-9]+\\.start_drag\\(.*,$serial\\)|wl_data_device[#@][0-9]+\\.start_drag\\(.*, $serial\\)" "$output/protocol.log"
cat "$output/replay.log"
