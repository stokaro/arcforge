"""Map outer XTEST input to the actual ArcForge client via received Wayland motion."""

import re
import time
from check_x11_archive_open_scroll import xdotool

EVENT = re.compile(r"wl_pointer[@#](\d+)\.(enter|leave|motion)\((.*)\)$")


def pointer_position(text, target):
    entered = {}
    latest = None
    for line in text.splitlines():
        if not (event := EVENT.search(line)):
            continue
        pointer, command, args = event.groups()
        values = args.split(", ")
        if command == "leave":
            if entered.get(pointer, False):
                latest = None
            entered.pop(pointer, None)
        elif command == "enter":
            entered[pointer] = values[1].removeprefix("wl_surface").lstrip("@#") == target
            if entered[pointer]:
                latest = tuple(float(value) for value in values[-2:])
        elif entered.get(pointer, False):
            latest = tuple(float(value) for value in values[-2:])
    return latest


def origin(trace, target):
    offsets = set()
    xdotool("mousemove", "35", "35")
    time.sleep(0.20)

    for x, y in ((699, 414), (726, 434), (570, 360), (740, 580), (639, 511)):
        previous = trace.stat().st_size
        xdotool("mousemove", str(x), str(y))
        deadline = time.monotonic() + 2.0
        while time.monotonic() < deadline:
            with trace.open("rb") as stream:
                before = stream.read(previous).decode(errors="replace")
                after = stream.read().decode(errors="replace")
            if any(EVENT.search(line) for line in after.splitlines()):
                local = pointer_position(before + after, target)
                if local is not None:
                    offset = (round(x - local[0]), round(y - local[1]))
                    if offset in offsets:
                        return offset
                    offsets.add(offset)
                break
            time.sleep(0.05)
    raise AssertionError(f"Unable to calibrate the Wayland client origin: {sorted(offsets)}")
