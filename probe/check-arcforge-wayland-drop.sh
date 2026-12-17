#!/usr/bin/env bash
# Drive the actual ArcForge workspace and the same Nautilus (GTK 4) or Thunar
# (GTK 3) folder three times.
set -euo pipefail

application=$1
output=$2
mode=${3:-nautilus}
[[ "$mode" == editor || "$mode" == restart || "$mode" == closed || "$mode" == nautilus || "$mode" == thunar || "$mode" == directory || "$mode" == mixed || "$mode" == stop ]]
receiver_name=Nautilus
if [[ "$mode" == thunar ]]; then receiver_name=Thunar; fi
mkdir -p "$output"
output=$(realpath "$output")
export XDG_RUNTIME_DIR="$output/runtime" TMPDIR="$output/private"
export ARCFORGE_PORTABLE_HOME="$output/profile" ARCFORGE_PROBE_WAYLAND_DRAG=1
export WLR_BACKENDS=x11 WLR_RENDERER=pixman GDK_BACKEND=wayland GSK_RENDERER=cairo
export GSETTINGS_BACKEND=memory LIBGL_ALWAYS_SOFTWARE=1
mkdir -m 700 "$XDG_RUNTIME_DIR" "$TMPDIR" "$ARCFORGE_PORTABLE_HOME"
unset WAYLAND_DISPLAY SWAYSOCK
source_pid=
receiver_pid=
compositor_pid=
cleanup() {
    xdotool mouseup 1 || true
    if [[ -n ${WAYLAND_DISPLAY:-} ]]; then
        grim "$output/final.png" 2>/dev/null || true
    fi
    for pid in "$source_pid" "$receiver_pid" "$compositor_pid"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    done
}
trap cleanup EXIT

wait_for() {
    local label=$1
    shift
    for _ in {1..160}; do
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
gaps inner 20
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

if [[ "$mode" == stop ]]; then
    # Ask for the AT-SPI tree before ArcForge creates the workspace.
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
fi

archive_title='Archive Drag.zip'
target_title='ArcForge Drop Target'
filename='Guide café.txt'
standalone='Release notes.txt'
folder_drag=false
if [[ "$mode" == directory || "$mode" == mixed || "$mode" == stop ]]; then
    filename='Project café'
    folder_drag=true
fi
part_bytes=${ARCFORGE_STOP_PART_BYTES:-268435456}
destination="$output/$target_title"
archive="$output/$archive_title"
mkdir "$destination"
printf 'ArcForge synthetic fixture.\n' > "$output/fixture.txt"
python3 - "$archive" "$output/fixture.txt" "$filename" "$mode" "$standalone" "$part_bytes" <<'PY'
from pathlib import Path
import sys
import zipfile

archive, fixture, name, mode, standalone, part_bytes = sys.argv[1:]
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as writer:
    contents = Path(fixture).read_bytes()
    if mode == "stop":
        # Parts of zeros: a small ZIP whose drop takes seconds to write.
        block = bytes(8 << 20)
        for part in range(1, 5):
            with writer.open(f"{name}/Part {part}.bin", "w") as entry:
                for _ in range(int(part_bytes) // len(block)):
                    entry.write(block)
        writer.writestr(standalone, contents)
    elif mode in {"directory", "mixed"}:
        writer.writestr(f"{name}/Guide.txt", contents)
        writer.writestr(f"{name}/Nested/bytes.bin", bytes(range(256)))
        writer.writestr(f"{name}/Empty/", b"")
        writer.writestr("Unselected/Leave this out.txt", b"Do not copy this folder.")
        if mode == "mixed":
            writer.writestr(standalone, contents)
    else:
        writer.writestr(name, contents)
        writer.writestr("Keep.txt", b"Leave this member unchanged.\n")
PY
cp "$archive" "$output/original-archive.zip"
receiver_log="$output/receiver-protocol.log"
if [[ "$mode" == editor || "$mode" == restart || "$mode" == closed ]]; then
    target_title='Mousepad'
    WAYLAND_DEBUG=client mousepad > "$output/receiver.log" 2> "$receiver_log" &
elif [[ "$mode" == thunar ]]; then
    WAYLAND_DEBUG=client thunar "$destination" > "$output/receiver.log" 2> "$receiver_log" &
else
    WAYLAND_DEBUG=client nautilus --new-window "$destination" \
        > "$output/receiver.log" 2> "$receiver_log" &
fi
receiver_pid=$!

bounds() {
    swaymsg -t get_tree -r | jq -er --arg name "$1" '
        recurse(.nodes[]?, .floating_nodes[]?) | select(.app_id != null and ((.name // "" | startswith($name)) or
            ($name == "Mousepad" and ((.app_id | ascii_downcase | endswith("mousepad")) or
            (.name // "" | endswith("Mousepad")))))) |
        .rect | select(.width > 0 and .height > 0) | [.x, .y, .width, .height] | @tsv'
}
wait_for 'the receiver window' bounds "$target_title" >/dev/null
WAYLAND_DEBUG=client "$application" "$archive" > "$output/arcforge.log" 2> "$output/arcforge-protocol.log" &
source_pid=$!
wait_for 'the ArcForge window' bounds "$archive_title" >/dev/null
wait_for 'the selectable archive row' grep -Fqs "wayland archive drag: fixture row $filename"$'\t' "$output/arcforge-protocol.log"
swaymsg -t get_tree -r > "$output/layout.json"

private_copies() {
    find "$TMPDIR" -type d \( -name 'copy-*' -o -name 'work-*' \) -print | wc -l
}
private_copy_matches() {
    local expected=$1
    [[ $(private_copies) -eq "$expected" ]] &&
        [[ $(find "$TMPDIR" -type f -name "$filename" -exec cmp -s "$output/fixture.txt" {} \; -print | wc -l) -eq "$expected" ]]
}
fixture_point() {
    awk -v row="$1" 'index($0, "wayland archive drag: fixture row " row "\t") {
        print int($(NF-1)), int($NF); exit
    }' "$output/arcforge-protocol.log"
}
read -r arc_x arc_y arc_width arc_height < <(bounds "$archive_title")
read -r target_x target_y target_width target_height < <(bounds "$target_title")
read -r local_x local_y < <(fixture_point "$filename")
start_x=$((arc_x + local_x))
start_y=$((arc_y + local_y))
drop_x=$((target_x + target_width * 3 / 4))
drop_y=$((target_y + target_height / 2))
if (( arc_x < target_x )); then
    gap_x=$(((arc_x + arc_width + target_x) / 2))
else
    gap_x=$(((target_x + target_width + arc_x) / 2))
fi
printf 'Source %d,%d for %dx%d window. Target %d,%d. Cancellation at %d.\n' \
    "$start_x" "$start_y" "$arc_width" "$arc_height" "$drop_x" "$drop_y" "$gap_x"

fresh_lines() {
    tail -n "+$2" "$1" | grep -E "$3" >/dev/null
}

accessibility_node() {
    timeout 6s /usr/bin/python3 - "$@" <<'PY'
import re
import sys

import pyatspi

found = False

for application in pyatspi.Registry.getDesktop(0):
    try:
        if application is None or sys.argv[1] not in application.name.lower():
            continue
        pending = [application]
        while pending:
            node = pending.pop()
            if node is None:
                continue
            if node.getState().contains(pyatspi.STATE_SHOWING):
                if sys.argv[2] == "text":
                    try:
                        if sys.argv[3] in node.queryText().getText(0, -1):
                            sys.exit(0)
                    except (NotImplementedError, AttributeError):
                        pass
                elif sys.argv[2] == "match":
                    if re.fullmatch(sys.argv[3], node.name or ""):
                        print(node.name)
                        found = True
                elif node.name == sys.argv[3]:
                    if sys.argv[2] == "click" and not node.queryAction().doAction(0):
                        sys.exit(1)
                    sys.exit(0)
            pending.extend(node)
    except (RuntimeError, LookupError):
        continue
sys.exit(0 if found else 1)
PY
}

saved_editor_bytes() {
    /usr/bin/python3 - "$archive" "$filename" "$private_file" <<'PY'
from pathlib import Path
import sys
import zipfile

archive, edited_name, editor_copy = sys.argv[1:]
try:
    with zipfile.ZipFile(archive) as reader:
        assert set(reader.namelist()) == {edited_name, "Keep.txt"}
        assert reader.read(edited_name) == Path(editor_copy).read_bytes()
        assert reader.read("Keep.txt") == b"Leave this member unchanged.\n"
except (AssertionError, KeyError, OSError, zipfile.BadZipFile):
    sys.exit(1)
PY
}

saved_recovery_recorded() {
    /usr/bin/python3 - "$private_file" <<'PYCODE'
from hashlib import sha256
from pathlib import Path
import json
import sys

path = Path(sys.argv[1])
try:
    record = json.loads((path.parents[1] / "copy.json").read_bytes())
    assert record["saved_recovery"]["written"]["sha256"] == sha256(path.read_bytes()).hexdigest()
except (AssertionError, KeyError, OSError, ValueError):
    sys.exit(1)
PYCODE
}

quit_arcforge() {
    swaymsg '[title=".*Archive Drag[.]zip.*"] focus' >/dev/null
    xdotool key --clearmodifiers ctrl+q
    wait_for 'ArcForge to quit normally' process_ended "$source_pid"
    wait "$source_pid"
    source_pid=
}

process_ended() {
    ! kill -0 "$1" 2>/dev/null
}

start_again() {
    local scene=$1
    shift
    WAYLAND_DEBUG=client "$application" "$@" > "$output/$scene.log" 2>&1 &
    source_pid=$!
}

directory_matches() {
    /usr/bin/python3 - "$1" "$output/fixture.txt" <<'PY'
from pathlib import Path
import sys

folder, fixture = map(Path, sys.argv[1:])
try:
    assert {str(item.relative_to(folder)) for item in folder.rglob("*")} == {
        "Guide.txt", "Nested", "Nested/bytes.bin", "Empty"
    }
    assert (folder / "Guide.txt").read_bytes() == fixture.read_bytes()
    assert (folder / "Nested" / "bytes.bin").read_bytes() == bytes(range(256))
    assert (folder / "Empty").is_dir()
except (AssertionError, OSError):
    sys.exit(1)
PY
}

# Drop a folder of large parts into Nautilus, press Stop in ArcForge's status
# row while the parts are still written, and record what each side keeps.
stop_during_write() {
    local src_line dst_line reading status finished
    wait_for 'the ArcForge accessibility tree' accessibility_node arcforge name 'Archive contents'
    src_line=$(( $(wc -l < "$output/arcforge-protocol.log") + 1 ))
    dst_line=$(( $(wc -l < "$receiver_log") + 1 ))
    xdotool mousemove --sync "$start_x" "$start_y" mousedown 1
    for step in {1..15}; do
        xdotool mousemove --sync \
            "$((start_x + (drop_x - start_x) * step / 15))" \
            "$((start_y + (drop_y - start_y) * step / 15))"
        sleep 0.03
    done
    wait_for 'ArcForge beginning the native drag' fresh_lines "$output/arcforge-protocol.log" \
        "$src_line" 'wayland archive drag: offer '
    wait_for 'the receiver accepting the offered URI format' fresh_lines "$receiver_log" \
        "$dst_line" 'wl_data_offer[@#][0-9]+\.accept\([^)]*"text/uri-list"\)'
    [[ $(private_copies) -eq 0 ]]
    xdotool mouseup 1
    reading=
    for _ in {1..300}; do
        # Stop once a part is complete and the next one is still written.
        reading=$(accessibility_node arcforge match 'Extracting dropped items · [1-3] of 4' | head -n 1) || true
        if [[ -n "$reading" ]]; then break; fi
        sleep 0.1
    done
    if [[ -z "$reading" ]]; then
        grim "$output/stop-not-reached.png" || true
        printf 'ArcForge did not show the drop writing its second part\n' >&2
        return 1
    fi
    grim "$output/stop-writing.png"
    accessibility_node arcforge click 'Stop'
    printf 'stop: pressed Stop while the status row read "%s"\n' "$reading"
    wait_for 'the transfer ending after Stop' fresh_lines "$output/arcforge-protocol.log" \
        "$src_line" 'wayland archive drag: finished '
    finished=$(tail -n "+$src_line" "$output/arcforge-protocol.log" | grep -Eo 'wayland archive drag: finished Ok\((true|false)\)')
    printf 'stop: %s\n' "$finished"
    [[ "$finished" == 'wayland archive drag: finished Ok(false)' ]]
    copies_gone() { [[ $(private_copies) -eq 0 ]]; }
    wait_for 'the stopped drop removing its private copy' copies_gone
    progress_gone() { ! accessibility_node arcforge match 'Extracting dropped items · .*' >/dev/null; }
    wait_for 'the status row ending after Stop' progress_gone
    sleep 2
    status=$(accessibility_node arcforge match '.*([Dd]rop|[Ss]top|[Cc]ancel|[Ee]xtract).*' | sort -u | paste -sd '|' -) || true
    printf 'stop: status after Stop: %s\n' "$status"
    kill -0 "$receiver_pid" || { echo 'Nautilus exited after Stop' >&2; return 1; }
    bounds "$target_title" >/dev/null
    (cd "$destination" && find . -mindepth 1 -printf 'stop: kept %P %s\n')
    grim "$output/after-stop.png"
    cmp "$output/original-archive.zip" "$archive"
    /usr/bin/python3 - "$destination" "$filename" "$part_bytes" "$reading" "$status" "$finished" \
        > "$output/stop-inventory.json" <<'PY'
from pathlib import Path
import json
import sys

destination, root, part_bytes, reading, status, finished = sys.argv[1:]
kept = []
for item in sorted(Path(destination).rglob("*")):
    relative = str(item.relative_to(destination))
    assert relative == root or relative.startswith(root + "/"), f"Stop left {relative}"
    size = None if item.is_dir() else item.stat().st_size
    assert size is None or size <= int(part_bytes), f"Stop left an oversized {relative}"
    kept.append({"path": relative, "size": size})
assert "Canceled the drop" in status.split("|"), f"No confirmation of Stop: {status}"
assert not kept, f"Nautilus received files before the drop was ready: {kept}"
json.dump({
    "part_bytes": int(part_bytes),
    "status_row_before_stop": reading,
    "status_after_stop": [text for text in status.split("|") if text],
    "transfer": finished,
    "kept": kept,
}, sys.stdout, indent=2, ensure_ascii=False)
PY

    # The workspace stays usable: a second, small drop still arrives.
    dst_line=$(( $(wc -l < "$receiver_log") + 1 ))
    src_line=$(( $(wc -l < "$output/arcforge-protocol.log") + 1 ))
    xdotool mousemove --sync "$((arc_x + standalone_x))" "$((arc_y + standalone_y))" mousedown 1
    for step in {1..15}; do
        xdotool mousemove --sync \
            "$((arc_x + standalone_x + (drop_x - arc_x - standalone_x) * step / 15))" \
            "$((arc_y + standalone_y + (drop_y - arc_y - standalone_y) * step / 15))"
        sleep 0.03
    done
    wait_for 'ArcForge beginning the second drag' fresh_lines "$output/arcforge-protocol.log" \
        "$src_line" 'wayland archive drag: offer '
    wait_for 'Nautilus accepting the next file' fresh_lines "$receiver_log" \
        "$dst_line" 'wl_data_offer[@#][0-9]+\.accept\([^)]*"text/uri-list"\)'
    xdotool mouseup 1
    wait_for 'the small drop after Stop' cmp -s "$output/fixture.txt" "$destination/$standalone"
    wait_for 'the second transfer finishing' fresh_lines "$output/arcforge-protocol.log" \
        "$src_line" 'wayland archive drag: finished Ok\(true\)'
    cmp "$output/original-archive.zip" "$archive"
    grim "$output/after-second-drop.png"
    /usr/bin/python3 - "$destination" "$standalone" "$output/stop-inventory.json" > "$output/stop-result.json" <<'PY'
from pathlib import Path
import json
import sys

destination, standalone, inventory = sys.argv[1:]
arrived = sorted(str(item.relative_to(destination)) for item in Path(destination).rglob("*"))
assert arrived == [standalone], f"Unexpected destination after the second drop: {arrived}"
report = json.loads(Path(inventory).read_text())
report["after_second_drop"] = arrived
json.dump(report, sys.stdout, indent=2, ensure_ascii=False)
PY
    printf 'stop: Stop ended the write, the ZIP is unchanged, and a second drop delivered %s\n' "$standalone"
}

if [[ "$mode" == stop ]]; then
    wait_for 'the separately selectable file row' grep -Fqs "wayland archive drag: fixture row $standalone"$'\t' "$output/arcforge-protocol.log"
    read -r standalone_x standalone_y < <(fixture_point "$standalone")
    stop_during_write
    exit 0
fi

matches=0
copies_per_drop=1
if [[ "$mode" == mixed ]]; then
    wait_for 'the separately selectable file row' grep -Fqs "wayland archive drag: fixture row $standalone"$'\t' "$output/arcforge-protocol.log"
    read -r standalone_x standalone_y < <(fixture_point "$standalone")
    copies_per_drop=2
fi
scenes=(accepted canceled accepted-again)
if [[ "$mode" == editor || "$mode" == restart || "$mode" == closed ]]; then scenes=("$mode"); fi
for scene in "${scenes[@]}"; do
    existing=$(private_copies)
    src_line=$(( $(wc -l < "$output/arcforge-protocol.log") + 1 ))
    dst_line=$(( $(wc -l < "$receiver_log") + 1 ))
    if [[ "$mode" == mixed ]]; then
        xdotool mousemove --sync "$start_x" "$start_y" click 1
        xdotool mousemove --sync "$((arc_x + standalone_x))" "$((arc_y + standalone_y))" \
            keydown Control_L click 1 keyup Control_L
    fi
    xdotool mousemove --sync "$start_x" "$start_y" mousedown 1
    for step in {1..15}; do
        xdotool mousemove --sync \
            "$((start_x + (drop_x - start_x) * step / 15))" \
            "$((start_y + (drop_y - start_y) * step / 15))"
        sleep 0.03
    done
    wait_for 'ArcForge beginning the native drag' fresh_lines "$output/arcforge-protocol.log" \
        "$src_line" 'wayland archive drag: offer '
    wait_for 'the receiver accepting the offered URI format' fresh_lines "$receiver_log" \
        "$dst_line" 'wl_data_offer[@#][0-9]+\.accept\([^)]*"text/uri-list"\)'
    # Thunar requires the list during hover. Nautilus can prefetch the list
    # too, so use the receiver's request to distinguish its two paths.
    if [[ "$mode" == thunar ]] || { [[ "$mode" == nautilus ]] &&
        fresh_lines "$receiver_log" "$dst_line" 'wl_data_offer[@#][0-9]+\.receive\("text/uri-list"'; }; then
        wait_for "the exact private copy for $receiver_name's hover request" private_copy_matches "$((existing + 1))"
        printf '%s: %s requested the list during hover and ArcForge prepared the exact private copy\n' "$scene" "$receiver_name"
    else
        if [[ $(private_copies) -ne "$existing" ]]; then
            printf '%s: unexpected private copy during hover over %s\n' "$scene" "$receiver_name" >&2
            exit 1
        fi
        printf '%s: hovered over the receiver without creating another private copy\n' "$scene"
    fi
    [[ ! -e "$destination/$filename" && ! -e "$destination/$standalone" ]]
    if [[ "$scene" == canceled ]]; then
        xdotool mousemove --sync "$gap_x" "$drop_y"
        wait_for "the pointer leaving $receiver_name" fresh_lines "$receiver_log" \
            "$dst_line" 'wl_data_device[@#][0-9]+\.leave\('
    fi
    xdotool mouseup 1
    if [[ "$scene" == editor || "$scene" == restart || "$scene" == closed ]]; then
        wait_for 'Mousepad opening the exact archive contents' \
            accessibility_node mousepad text 'ArcForge synthetic fixture.'
        wait_for 'the native transfer finishing' fresh_lines "$output/arcforge-protocol.log" \
            "$src_line" 'wayland archive drag: finished Ok\(true\)'
        [[ $(private_copies) -eq 1 ]]
        private_file=$(find "$TMPDIR" -type f -name "$filename")
        cmp "$output/fixture.txt" "$private_file"
        grim "$output/editor-open.png"
        if [[ "$scene" == closed ]]; then
            swaymsg '[title=".*Archive Drag[.]zip.*"] focus' >/dev/null
            xdotool key --clearmodifiers ctrl+w
            wait_for 'the original ArcForge window with no archive' bounds ArcForge >/dev/null
            kill -0 "$source_pid"
            cmp "$output/fixture.txt" "$private_file"
            cmp "$output/original-archive.zip" "$archive"
        fi
        if [[ "$scene" == restart ]]; then
            quit_arcforge
            cmp "$output/fixture.txt" "$private_file"
            start_again grace "$archive"
            wait_for 'the restarted ArcForge window' bounds "$archive_title" >/dev/null
            cmp "$output/fixture.txt" "$private_file"
            quit_arcforge
            swaymsg '[app_id="(?i).*mousepad"] focus' >/dev/null
            xdotool mousemove --sync "$drop_x" "$drop_y" click 1
            xdotool key --clearmodifiers ctrl+a
            xdotool type --clearmodifiers 'Changed after ArcForge quit.'
            xdotool key --clearmodifiers ctrl+s
            wait_for 'Mousepad saving while ArcForge is closed' grep -Fxqs 'Changed after ArcForge quit.' "$private_file"
            start_again recover
            wait_for 'Update in Archive in the native recovery alert' \
                accessibility_node "" name 'Update in Archive'
            grim "$output/editor-recover.png"
            cmp "$output/original-archive.zip" "$archive"
            grep -Fxq 'Changed after ArcForge quit.' "$private_file"
            accessibility_node "" click 'Update in Archive'
            wait_for 'the reopened archive with the staged recovery edit' bounds "*$archive_title" >/dev/null
            grim "$output/editor-recovery-staged.png"
            cmp "$output/original-archive.zip" "$archive"
            swaymsg '[title=".*Archive Drag[.]zip.*"] focus' >/dev/null
            xdotool key --clearmodifiers ctrl+s
            wait_for 'Save publishing only the recovered member' saved_editor_bytes
            printf 'restart: the original ZIP reopened, staged the offline edit, and Save preserved the sibling\n'
            wait_for 'the verified Save acknowledging the recovered version' saved_recovery_recorded
            quit_arcforge
            start_again after-save "$archive"
            wait_for 'the subsequent scan finding no recovery copies to offer' grep -Fqs \
                'wayland archive drag: startup scan found 0 recoverable copies' "$output/after-save.log"
            if accessibility_node "" name 'Recover…'; then
                printf 'Startup offered another recovery for the saved edit\n' >&2
                exit 1
            fi
            grep -Fxq 'Changed after ArcForge quit.' "$private_file"
            quit_arcforge
            swaymsg '[app_id="(?i).*mousepad"] focus' >/dev/null
            xdotool mousemove --sync "$drop_x" "$drop_y" click 1
            xdotool key --clearmodifiers ctrl+a
            xdotool type --clearmodifiers 'Newer save after recovery.'
            xdotool key --clearmodifiers ctrl+s
            wait_for 'Mousepad saving a newer change' grep -Fxqs 'Newer save after recovery.' "$private_file"
            start_again newer
            wait_for 'a new file recovery offer for the newer edit' accessibility_node "" name 'Recover…'
            grim "$output/newer-editor-recovery.png"
            printf 'restart: Save acknowledged only the published version; a newer real edit still appeared in recovery\n'
            break
        fi
        swaymsg '[app_id="(?i).*mousepad"] focus' >/dev/null
        xdotool mousemove --sync "$drop_x" "$drop_y" click 1
        xdotool key --clearmodifiers ctrl+a
        xdotool type --clearmodifiers 'Changed by Mousepad.'
        xdotool key --clearmodifiers ctrl+s
        wait_for 'Mousepad writing the edit into the private file' grep -Fxqs 'Changed by Mousepad.' "$private_file"
        wait_for 'ArcForge asking to import the settled editor save' accessibility_node "" name "Update"
        grim "$output/editor-update.png"
        accessibility_node "" click "Update"
        wait_for 'the archive showing a staged replacement' bounds "*$archive_title" >/dev/null
        cmp "$output/original-archive.zip" "$archive"
        if [[ "$scene" == closed ]]; then
            kill -0 "$source_pid"
            grim "$output/reopened-editor-update.png"
            printf 'closed: Update reopened the original ZIP in the running process before Save\n'
        fi
        printf '%s: Mousepad opened the exact archive bytes and the real save staged a replacement\n' "$scene"
        swaymsg '[title=".*Archive Drag[.]zip.*"] focus' >/dev/null
        xdotool key --clearmodifiers ctrl+s
        wait_for 'Save publishing only the exact edited member' saved_editor_bytes
        printf '%s: the independent ZIP reader found the saved bytes and the unchanged sibling\n' "$scene"
        if [[ "$scene" == closed ]]; then
            wait_for 'the verified Save acknowledging the live editor version' saved_recovery_recorded
            cp "$archive" "$output/published.zip"
            quit_arcforge
            start_again after-live-save "$archive"
            wait_for 'startup finishing with no duplicate recovery' grep -Fqs \
                'wayland archive drag: startup scan found 0 recoverable copies' "$output/after-live-save.log"
            if accessibility_node "" name 'Recover…'; then
                printf 'Startup offered another recovery for the saved edit\n' >&2
                exit 1
            fi
            grep -Fxq 'Changed by Mousepad.' "$private_file"
            quit_arcforge

            swaymsg '[app_id="(?i).*mousepad"] focus' >/dev/null
            xdotool mousemove --sync "$drop_x" "$drop_y" click 1
            xdotool key --clearmodifiers ctrl+a
            xdotool type --clearmodifiers 'Newer save after the live update.'
            xdotool key --clearmodifiers ctrl+s
            wait_for 'Mousepad saving a newer change' grep -Fxqs 'Newer save after the live update.' "$private_file"
            start_again live-newer
            wait_for 'the newer live edit in startup recovery' accessibility_node "" name 'Recover…'
            cmp "$output/published.zip" "$archive"
            grim "$output/newer-live-editor-recovery.png"
            printf 'closed: quit and startup skipped the published version and recovered a later Mousepad save\n'
        fi
        break
    elif [[ "$scene" == canceled ]]; then
        wait_for 'the compositor cancelling the transfer' fresh_lines "$output/arcforge-protocol.log" \
            "$src_line" 'wayland archive drag: finished Ok\(false\)'
        # A copy written for an early list goes when the drag is canceled.
        copies_back() { [[ $(private_copies) -eq "$existing" ]]; }
        wait_for 'the canceled drag removing its copies' copies_back
        [[ ! -e "$destination/$filename" && ! -e "$destination/$standalone" ]]
        printf '%s: cancellation left no new private copy or destination output\n' "$scene"
    else
        if [[ "$folder_drag" == true ]]; then
            wait_for "the exact directory tree in $receiver_name" directory_matches "$destination/$filename"
            [[ ! -e "$destination/Unselected" ]]
        else
            wait_for "the exact file bytes in $receiver_name" cmp -s "$output/fixture.txt" "$destination/$filename"
        fi
        if [[ "$mode" == mixed ]]; then
            wait_for 'the separately selected file bytes in Nautilus' cmp -s "$output/fixture.txt" "$destination/$standalone"
            wait_for 'Nautilus showing the separately selected file' accessibility_node nautilus name "$standalone"
        fi
        wait_for 'the native transfer finishing' fresh_lines "$output/arcforge-protocol.log" \
            "$src_line" 'wayland archive drag: finished Ok\(true\)'
        ((matches += copies_per_drop))
        [[ $(private_copies) -eq "$matches" ]]
        # Thunar's icon view exposes no item names to accessibility.
        if [[ "$mode" != thunar ]]; then
            wait_for 'Nautilus showing the copied file' accessibility_node nautilus name "$filename"
        fi
        grim "$output/$scene.png"
        if [[ "$folder_drag" == true ]]; then
            mv "$destination/$filename" "$output/$scene-directory"
        else
            mv "$destination/$filename" "$output/$scene.txt"
        fi
        if [[ "$mode" == mixed ]]; then
            mv "$destination/$standalone" "$output/$scene-standalone.txt"
        fi
        printf '%s: exact fixture contents copied after release\n' "$scene"
    fi
    cmp "$output/original-archive.zip" "$archive"
done

if [[ "$folder_drag" == true ]]; then
    mapfile -d '' trees < <(find "$TMPDIR" -type d -name "$filename" -print0)
    [[ ${#trees[@]} -eq 2 ]]
    quit_arcforge
    start_again after-directory "$archive"
    wait_for 'startup finishing after directory handoff' grep -Fqs \
        'wayland archive drag: startup scan found 0 recoverable copies' "$output/after-directory.log"
    for tree in "${trees[@]}"; do directory_matches "$tree"; done
    printf 'directory: both complete staging trees survived a normal quit and the next startup\n'
    if [[ "$mode" == mixed ]]; then
        mapfile -d '' copies < <(find "$TMPDIR" -type f -name "$standalone" -print0)
        [[ ${#copies[@]} -eq 2 ]]
        for copy in "${copies[@]}"; do cmp "$output/fixture.txt" "$copy"; done
        printf 'mixed: the separately selected files also survived a normal quit and the next startup\n'
    fi
fi
