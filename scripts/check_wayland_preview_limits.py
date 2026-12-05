"""Replay the preview limits and PDF scrolling in a real Wayland workspace."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time
from zipfile import ZipFile

from PIL import Image, ImageChops
import pyatspi

from check_wayland_archive_go import click, find, locate, walk
from check_wayland_window_captions import key, wait, window_state
from make_native_preview_limits_fixture import (
    AT_LIMIT, MIB, OVER_LIMIT, PAGE_COLORS, PDF, TAIL, TOO_LARGE, write_fixture,
)


def screenshot(path):
    subprocess.run(["import", "-window", "root", str(path)], check=True, timeout=8)


def page_bounds(path, color, region=None, minimum_width=0):
    with Image.open(path) as source:
        image = source.crop(region) if region else source
        channels = image.convert("RGB").split()
    red, green, blue = (
        band.point([255 if abs(value - expected) <= 6 else 0 for value in range(256)])
        for expected, band in zip(color, channels, strict=True)
    )
    match = ImageChops.multiply(ImageChops.multiply(red, green), blue)
    if match.histogram()[255] <= 600 or not (bounds := match.getbbox()):
        return None
    if bounds[2] - bounds[0] < minimum_width:
        return None
    x_offset, y_offset = region[:2] if region else (0, 0)
    left, top, right, bottom = bounds
    return left + x_offset, top + y_offset, right + x_offset, bottom + y_offset


def move_to(x, y):
    subprocess.run(
        ["xdotool", "mousemove", str(x), str(y), "sleep", "0.15",
         "mousemove_relative", "--", "1", "0", "sleep", "0.15"],
        check=True, timeout=6,
    )


def drag_gnome_scrollbar(frame, bounds):
    left, top, right, _ = bounds
    detached = right - left >= 500
    if detached:
        move_to(right + 7, top + 16)
        screenshot(frame.with_name("detached-scroll-rail.png"))
        frame = frame.with_name("detached-scroll-rail.png")
    with Image.open(frame) as source:
        image = source.convert("RGB")
    thumb = []
    for x in range(right + 3, right + 11):
        matches = [y for y in range(top - 30, top + 32)
                   if image.getpixel((x, y)) == (230, 230, 230)]
        if len(matches) > len(thumb):
            thumb = matches
            thumb_x = x
    if len(thumb) >= 12 and thumb[-1] - thumb[0] + 1 == len(thumb):
        thumb_y = thumb[len(thumb) // 2]
    elif detached:
        # The detached window matches the light track color before interaction.
        # Probe the expected rail beside the independently located first page.
        thumb_x, thumb_y = right + 8, top + 17
    else:
        raise AssertionError((bounds, thumb))
    move_to(thumb_x - 1, thumb_y)
    distance = 505 if detached else 160
    subprocess.run(
        ["xdotool", "mousedown", "1", "sleep", "0.12",
         "mousemove", str(thumb_x), str(thumb_y + distance // 2), "sleep", "0.15",
         "mousemove", str(thumb_x), str(thumb_y + distance), "sleep", "0.15", "mouseup", "1"],
        check=True, timeout=7,
    )


def scroll_at(frame, bounds, trace, desktop):
    left, top, right, bottom = bounds
    move_to((left + right) // 2, (top + bottom) // 2)
    offset = trace.stat().st_size
    if desktop == "GNOME":
        drag_gnome_scrollbar(frame, bounds)
        pattern = rb"wl_pointer[@#]\d+\.button\(\d+, \d+, 272, 1\)"
    else:
        subprocess.run(["xdotool", "click", "--repeat", "110", "--delay", "30", "5"],
                       check=True, timeout=8)
        pattern = rb"wl_pointer[@#]\d+\.(axis|axis_discrete|axis_value120)\("

    def scroll_input_delivered():
        with trace.open("rb") as events:
            events.seek(offset)
            return re.search(pattern, events.read())

    wait("scrollbar drag or wheel input delivered to ArcForge", scroll_input_delivered)


def run(args):
    output = args.output.resolve()
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": args.appearance,
        "favorites_visible": True,
        "inspector_visible": True,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 185, "inspector": 300},
    }) + "\n")
    fixture = output / "Preview Limits.zip"
    write_fixture(fixture)
    original = fixture.read_bytes()
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    trace = output / "wayland-client.log"
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable),
           "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {
        "source_commit": args.source,
        "desktop": env["XDG_CURRENT_DESKTOP"],
        "architecture": platform.machine(),
        "appearance": args.appearance,
        "requested_workspace_points": [900, 660],
        "status": "failed",
    }
    process = None

    def root():
        return next((app for app in desktop if find(app, AT_LIMIT, "table row")), None)

    def workspace():
        return next((state for title, state in window_state(trace).items()
                     if fixture.name in title and state["keyboard_focus"]), None)

    def selected(name):
        tree = root()
        row = find(tree, name, "table row") if tree else None
        return row is not None and row.getState().contains(pyatspi.STATE_SELECTED)

    def named(name):
        tree = root()
        return find(tree, name) if tree else None

    def select_next(name):
        key("Down")
        wait(f"{name} selected", lambda: selected(name))

    def verify_text(size):
        label = f"{size} bytes · CRC32 verified"
        wait(label, lambda: named(label))

    def pdf_frame(name, color, region=None, minimum_width=0):
        path = output / f"{name}.png"

        def page_is_visible():
            screenshot(path)
            return page_bounds(path, color, region, minimum_width)

        return wait(f"{name} PDF marker in the composed desktop", page_is_visible)

    def preview_toplevel(entry):
        title = f"{entry} — Preview"
        return window_state(trace).get(title)

    def activate(name):
        def enabled_button():
            control = named(name)
            if control and control.getState().contains(pyatspi.STATE_ENABLED):
                return control
            return None

        control = wait(f"enabled {name}", enabled_button)
        actions = control.queryAction()
        click = next(index for index in range(actions.nActions) if actions.getName(index) == "click")
        assert actions.doAction(click), name

    def detached(entry):
        activate("Open Preview Window (Space)")
        state = wait(f"focused {entry} Preview", lambda: (
            value if (value := preview_toplevel(entry)) and value["keyboard_focus"] else None
        ))
        assert state["surface"] != report["workspace"]["surface"]
        return state

    def close_detached(entry):
        key("Escape")
        wait("Escape restores the same archive with its selection", lambda: (
            preview_toplevel(entry) is None and (again := workspace()) is not None
            and again["surface"] == report["workspace"]["surface"] and selected(entry)
        ))

    try:
        with trace.open("wb") as stream:
            process = subprocess.Popen([args.application, fixture], env=env, stdout=stream, stderr=stream)
        report["workspace"] = wait("focused archive workspace", workspace)
        wait("archive table", root)

        select_next(AT_LIMIT)
        verify_text(25 * MIB)
        screenshot(output / "01-automatic-preview.png")

        select_next(OVER_LIMIT)
        wait("the Load Full Preview button", lambda: named("Load Full Preview"))
        assert named("Load this large file on demand.")
        assert named(f"{25 * MIB + 1} bytes · CRC32 verified") is None
        screenshot(output / "02-load-full-preview.png")
        activate("Load Full Preview")
        verify_text(25 * MIB + 1)
        screenshot(output / "03-verified-full-preview.png")

        detached(OVER_LIMIT)
        wait("detached text preview tabs", lambda: named("Text (UTF-8)"))
        key("ctrl+a")
        key("ctrl+c")
        with ZipFile(fixture) as archive:
            expected = archive.read(OVER_LIMIT)

        def clipboard_matches():
            value = subprocess.run(
                ["wl-paste", "--no-newline"], stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL, check=False, timeout=8,
            )
            return value.returncode == 0 and value.stdout == expected and value.stdout.endswith(TAIL)

        wait("detached clipboard equals every byte in the large ZIP member", clipboard_matches)
        report["copied_bytes"] = len(expected)
        report["copied_sha256"] = hashlib.sha256(expected).hexdigest()
        close_detached(OVER_LIMIT)

        select_next(PDF)
        inline = pdf_frame("04-inspector-pdf-first", PAGE_COLORS[0])
        scroll_at(output / "04-inspector-pdf-first.png", inline, trace, report["desktop"])
        fourth_inline = pdf_frame("05-inspector-pdf-fourth", PAGE_COLORS[3])
        assert fourth_inline[0] >= inline[0] - 4
        report["inspector_pdf_fourth"] = fourth_inline
        assert selected(PDF)

        report["detached_pdf"] = detached(PDF)
        separate = pdf_frame("06-detached-pdf-first", PAGE_COLORS[0], minimum_width=500)
        scroll_at(output / "06-detached-pdf-first.png", separate, trace, report["desktop"])
        with Image.open(output / "06-detached-pdf-first.png") as screen:
            region = (separate[0], 0, separate[2], screen.height)
        # Exclude any exposed portion of the Inspector behind the child window.
        report["detached_pdf_fourth"] = pdf_frame(
            "07-detached-pdf-fourth", PAGE_COLORS[3], region, minimum_width=500,
        )
        close_detached(PDF)

        # The Inspector has keyboard focus after opening through its button.
        # Locate the visible archive row so this stage is independent of it.
        click(wait("the over-limit archive row", lambda: locate(output, "Too", (465, 300, 620, 420))))
        wait("the over-limit row selected", lambda: selected(TOO_LARGE))
        wait("unavailable preview over the explicit limit", lambda: named("This file is too large to preview."))
        assert named("Load Full Preview") is None
        screenshot(output / "08-preview-unavailable.png")
        report["archive_unchanged"] = fixture.read_bytes() == original
        assert report["archive_unchanged"]
        report["status"] = "passed"
    except Exception as error:
        report["failure"] = str(error) or type(error).__name__
        screenshot(output / "failure.png")
        if tree := root():
            report["accessible_nodes"] = [(node.getRoleName(), node.name) for node in walk(tree)]
        raise
    finally:
        if process and process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        if process:
            report["archive_unchanged_after_exit"] = fixture.read_bytes() == original
        (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--appearance", choices=("light", "dark"), default="light")
    run(parser.parse_args())
