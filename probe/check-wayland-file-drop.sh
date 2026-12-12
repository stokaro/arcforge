#!/usr/bin/env bash
set -euo pipefail

application=$1
receiver=$2
output=$3
mode=${4:-gtk}
[[ "$mode" == gtk || "$mode" == nautilus ]]
mkdir -p "$output"
output=$(realpath "$output")
export XDG_RUNTIME_DIR="$output/runtime"
mkdir -m 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=x11 WLR_RENDERER=pixman GDK_BACKEND=wayland GSK_RENDERER=cairo
export GSETTINGS_BACKEND=memory
unset WAYLAND_DISPLAY SWAYSOCK
source_pid=
receiver_pid=
compositor_pid=
cleanup() {
    xdotool mouseup 1 || true
    for pid in "$source_pid" "$receiver_pid" "$compositor_pid"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    done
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

cat > "$output/sway.conf" <<'CONF'
xwayland disable
default_border none
focus_follows_mouse no
CONF

sway --config "$output/sway.conf" > "$output/sway.log" 2>&1 &
compositor_pid=$!
sway_ready() {
    compgen -G "$XDG_RUNTIME_DIR/wayland-*[0-9]" >/dev/null &&
        compgen -G "$XDG_RUNTIME_DIR/sway-ipc.*.sock" >/dev/null
}
wait_for 'the nested Sway session' sway_ready
wayland_socket=( "$XDG_RUNTIME_DIR"/wayland-*[0-9] )
sway_socket=( "$XDG_RUNTIME_DIR"/sway-ipc.*.sock )
export WAYLAND_DISPLAY=${wayland_socket[0]##*/}
export SWAYSOCK=${sway_socket[0]}

window_center() {
    swaymsg -t get_tree -r | jq -er --arg name "$1" '
        recurse(.nodes[]?, .floating_nodes[]?) | select(.name == $name) |
        .rect | select(.width > 0 and .height > 0) |
        [(.x + .width / 2 | floor), (.y + .height / 2 | floor)] | @tsv'
}

if [[ "$mode" == nautilus ]]; then
    target_title='ArcForge Drop Target'
    destination="$output/$target_title"
    mkdir "$destination"
    receiver_protocol="$output/nautilus-protocol.log"
    WAYLAND_DEBUG=client nautilus --new-window "$destination" \
        > "$output/nautilus.log" 2> "$receiver_protocol" &
    receiver_pid=$!
    wait_for 'the Nautilus folder' window_center "$target_title" >/dev/null
fi

receiver_saw() {
    tail -n "+$first_trace_line" "$receiver_protocol" | grep -E "$1" >/dev/null
}

printf 'ArcForge synthetic Wayland fixture\n' > "$output/fixture.txt"
for case_name in accepted canceled accepted-again; do
    staged="$output/$case_name stage.txt"
    received="$output/$case_name.received"
    source_log="$output/$case_name-source.log"
    receiver_log="$output/$case_name-receiver.log"
    uri=$(/usr/bin/python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).as_uri())' "$staged")
    if [[ "$mode" == gtk ]]; then
        receiver_protocol="$output/$case_name-receiver-protocol.log"
        target_title='ArcForge drag receiver'
        WAYLAND_DEBUG=client /usr/bin/python3 "$receiver" "$staged" "$received" \
            > "$receiver_log" 2> "$receiver_protocol" &
        receiver_pid=$!
        wait_for 'the GTK receiver window' window_center "$target_title" >/dev/null
    else
        received="$destination/${staged##*/}"
        first_trace_line=$(( $(wc -l < "$receiver_protocol") + 1 ))
    fi
    WAYLAND_DEBUG=client "$application" "$output/fixture.txt" "$staged" "$uri" \
        > "$source_log" 2> "$output/$case_name-source-protocol.log" &
    source_pid=$!
    wait_for 'the first committed Winit frame' grep -qs '^ready$' "$source_log"
    read -r source_x source_y < <(window_center 'ArcForge drag source')
    read -r target_x target_y < <(window_center "$target_title")
    [[ "$source_x $source_y" != "$target_x $target_y" ]]
    xdotool mousemove --sync "$source_x" "$source_y" mousedown 1
    wait_for 'the real press starting the drag' grep -qs '^started-serial=' "$source_log"
    xdotool mousemove --sync "$target_x" "$target_y"
    if [[ "$mode" == gtk ]]; then
        wait_for 'entry into the independent receiver' grep -qs '^target-enter$' "$receiver_log"
    else
        wait_for 'Nautilus accepting the offered URI format' \
            receiver_saw 'wl_data_offer[@#][0-9]+\.accept\([^)]*"text/uri-list"\)'
    fi
    [[ ! -e "$staged" && ! -e "$received" ]]
    printf '%s: receiver hovered, no staged file\n' "$case_name"
    if [[ "$case_name" == canceled ]]; then
        xdotool mousemove --sync "$source_x" "$source_y"
        if [[ "$mode" == gtk ]]; then
            wait_for 'leaving the receiver before release' grep -qs '^target-leave$' "$receiver_log"
        else
            wait_for 'leaving Nautilus before release' \
                receiver_saw 'wl_data_device[@#][0-9]+\.leave\('
        fi
    fi
    xdotool mouseup 1
    if [[ "$case_name" == canceled ]]; then
        wait_for 'compositor cancellation' grep -qs '^canceled-by-compositor$' "$source_log"
        [[ ! -e "$staged" && ! -e "$received" ]]
        printf '%s: no file was staged or received\n' "$case_name"
    else
        if [[ "$mode" == gtk ]]; then
            wait_for 'the GTK receiver reading the actual file' grep -qs '^target-read-file$' "$receiver_log"
        else
            wait_for 'Nautilus copying the actual file into the shown folder' \
                cmp -s "$output/fixture.txt" "$received"
        fi
        wait_for 'the source observing finish' grep -qs '^finished-by-receiver$' "$source_log"
        cmp "$output/fixture.txt" "$received"
        awk '/^released-by-compositor$/ { released = 1 }
             /^staged-after-release$/ { staged = released }
             END { exit !staged }' "$source_log"
        printf '%s: exact fixture bytes delivered after release\n' "$case_name"
    fi
    wait "$source_pid"
    source_pid=
    if [[ "$mode" == nautilus ]]; then nautilus --quit; else kill "$receiver_pid"; fi
    wait "$receiver_pid" || true
    receiver_pid=
done
