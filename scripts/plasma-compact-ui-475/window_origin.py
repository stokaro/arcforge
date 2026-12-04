"""Map outer XTEST input to the actual ArcForge client via received Wayland motion."""

import re
from check_x11_archive_open_scroll import xdotool
from check_wayland_window_captions import wait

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
            entered.pop(pointer, None)
        elif command == "enter":
            entered[pointer] = values[1].removeprefix("wl_surface").lstrip("@#") == target
            if entered[pointer]:
                latest = tuple(float(value) for value in values[-2:])
        elif entered.get(pointer, False):
            latest = tuple(float(value) for value in values[-2:])
    return latest


def origin(trace, target):
    offsets = []
    def position():
        return pointer_position(trace.read_text(errors="replace"), target)

    for x, y in ((699, 414), (726, 434)):
        previous = position()
        xdotool("mousemove", str(x), str(y))
        local = wait("translated Wayland pointer motion", lambda: position() if position() != previous else None)
        offsets.append((round(x - local[0]), round(y - local[1])))
    assert offsets[0] == offsets[1], offsets
    return offsets[-1]
