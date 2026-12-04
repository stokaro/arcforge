"""Check real compact command affordances on the disposable GNOME desktop."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool


TOOLBAR = {"Files", "Open", "Add files", "Extract", "Save changes", "Delete selected",
           "View", "Search archive", "Inspector"}
OVERFLOW = {"Add files", "Save changes", "Delete selected"}
OFF_AT_STARTUP = {"Add files", "Extract", "Save changes", "Delete selected", "Search archive"}
MENU_ROLES = {"menu item", "check menu item", "radio menu item", "menu"}
BUTTON_ROLES = {"push button", "check box", "toggle button"}


def nodes(root, roles, names):
    return {node.name: node for node in walk(root)
            if node.name in names and node.getRoleName() in roles}


def bounds(node, mode):
    rect = node.queryComponent().getExtents(mode)
    return [rect.x, rect.y, rect.width, rect.height]


def state(node):
    return {"enabled": not node.getState().contains(pyatspi.STATE_DEFUNCT)
            and node.getState().contains(pyatspi.STATE_SENSITIVE),
            "window_bounds": bounds(node, pyatspi.WINDOW_COORDS),
            "screen_bounds": bounds(node, pyatspi.DESKTOP_COORDS)}


def toolbar_observation(desktop):
    seen = []
    for application in desktop:
        controls = [{"name": node.name, "role": node.getRoleName()}
                    for node in walk(application)
                    if node.name in TOOLBAR | {"More commands"}]
        seen.append({"application": application.name, "controls": controls})
    return seen


def run(app, fixture, output, appearance, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    title = fixture.name if fixture else "ArcForge"
    args = [app, fixture] if fixture else [app]
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    with trace.open("wb") as log:
        process = subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            report["window"] = wait(f"keyboard focus in {title}", lambda: next((window
                for name, window in window_state(trace).items() if title in name and window["keyboard_focus"]), None))
            if fixture:
                # The shared archive opens in Outline. Select Photos/Color-study.png.
                xdotool("key", "--clearmodifiers", "--delay", "250", "Down", "Down", "Down", "Right", "Down")
            xdotool("mousemove", "1205", "430")
            capture(output, "01-compact-default-zoom")
            report["default_accessibility"] = toolbar_observation(desktop)
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            capture(output, "02-zoomed-command-strip")
            report["zoomed_accessibility"] = toolbar_observation(desktop)

            def application():
                return next(((root, more["More commands"]) for root in desktop
                    if (more := nodes(root, BUTTON_ROLES, {"More commands"}))), None)

            try:
                root, more = wait("the More commands control after zooming", application)
            except AssertionError:
                report["final_accessibility"] = toolbar_observation(desktop)
                raise

            names = nodes(root, BUTTON_ROLES, TOOLBAR - OVERFLOW)
            report["strip"] = {name: state(node) for name, node in names.items()}
            report["more"] = state(more)

            def click_control(node):
                # Wayland does not provide global client positions through AT-SPI.
                # The single 900-point client starts at (269, 124) inside the
                # centered, 35-point-tall Adwaita frame in this test session.
                x, y, width, height = bounds(node, pyatspi.WINDOW_COORDS)
                assert 0 < width <= 900 and 0 < height <= 660, (node.name, x, y, width, height)
                point = (269 + x + width // 2, 124 + y + height // 2)
                report.setdefault("clicks", []).append({"name": node.name, "desktop": point})
                click(point)

            click_control(more)
            entries = wait("the More commands popup", lambda: nodes(root, MENU_ROLES, OVERFLOW))
            report["overflow"] = {name: state(node) for name, node in entries.items()}
            capture(output, "03-overflow")
            assert set(report["strip"]) | set(entries) == TOOLBAR, report
            assert set(entries) == OVERFLOW, report
            for name in TOOLBAR:
                button = (report["strip"] | report["overflow"])[name]
                if fixture is None:
                    assert button["enabled"] == (name not in OFF_AT_STARTUP), (name, button)

            xdotool("key", "Escape")
            if fixture:
                for name, labels, frame in (
                    ("Extract", {"Extract selected…", "Extract all…"}, "04-extract"),
                    ("View", {"Outline", "Full paths", "Flat list", "Columns", "Icons"}, "05-view"),
                ):
                    # The menubar's View heading is above the command strip.
                    button = wait(f"{name} in the command strip", lambda: next((node for node in walk(root)
                        if node.name == name and node.getRoleName() in BUTTON_ROLES
                        and 55 <= bounds(node, pyatspi.WINDOW_COORDS)[1] <= 150), None))
                    click_control(button)
                    entries = wait(name + " submenu", lambda: nodes(root, MENU_ROLES, labels))
                    report[frame] = {label: state(entry) for label, entry in entries.items()}
                    capture(output, frame)
                    assert set(entries) == labels, report
                    assert all(value["enabled"] for value in report[frame].values()), report
                    if name == "Extract":
                        xdotool("key", "Escape")

                def visible_menu_row(label):
                    node = nodes(root, MENU_ROLES, {label}).get(label)
                    if node:
                        x, y, width, height = bounds(node, pyatspi.WINDOW_COORDS)
                        if 0 <= x < x + width <= 900 and 0 <= y < y + height <= 660:
                            return node
                    return None

                last = "Customize toolbar…"
                assert visible_menu_row(last) is None, "Tall popup unexpectedly fits without scrolling"
                outline = wait("the first View command", lambda: visible_menu_row("Outline"))
                outline_x, outline_y, outline_width, outline_height = bounds(outline, pyatspi.WINDOW_COORDS)

                def view_scrollbar():
                    for node in walk(root):
                        if node.getRoleName() == "scroll bar":
                            x, y, width, height = bounds(node, pyatspi.WINDOW_COORDS)
                            if (0 <= x - outline_x - outline_width <= 35 and abs(y - outline_y) <= 35
                                    and 0 < width <= 30 and height >= 4 * outline_height):
                                return [x, y, width, height]

                bar_x, bar_y, bar_width, bar_height = wait("the View popup scrollbar", view_scrollbar)
                click((269 + bar_x + bar_width // 2, 124 + bar_y + bar_height - 8))
                final_row = wait("the last View item after clicking the scroll track", lambda: visible_menu_row(last))
                report["pointer_scrolled_last"] = state(final_row)
                capture(output, "06-pointer-scrolled-bottom")

                x, y, width, height = bounds(final_row, pyatspi.WINDOW_COORDS)
                xdotool("mousemove", str(269 + x + width // 2), str(124 + y + height // 2))
                xdotool("key", "Down")
                wait("Down wraps focus from the last item to Outline", lambda: visible_menu_row("Outline"))
                xdotool("key", "Up")
                wait("Up returns focus to the last item", lambda: visible_menu_row(last))
                capture(output, "07-keyboard-revealed-last")
                xdotool("key", "Return")
                report["keyboard_dispatched_last"] = wait("the owned Settings window", lambda: next((window
                    for name, window in window_state(trace).items()
                    if name == "ArcForge Settings" and window["keyboard_focus"]), None))
                capture(output, "08-toolbar-settings-opened")
            native = trace.read_text(errors="replace")
            assert re.search(r"wl_keyboard[@#]\d+\.key\(", native), "No native Wayland keystrokes"
            assert re.search(r"wl_pointer[@#]\d+\.button\(", native), "No native Wayland pointer click"
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, fixture, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    original = fixture.read_bytes()
    output.mkdir()
    report = {"source": source, "appearance": appearance, "requested_client_size": [900, 660],
              "requested_ui_zoom": 2.4, "scenes": {}}
    try:
        for name, archive in (("empty", None), ("archive", fixture)):
            scene = report["scenes"][name] = {"passed": False}
            try:
                run(app, archive, output / name, appearance, scene)
                scene["passed"] = True
            except Exception as error:
                scene["error"] = str(error)
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"], "The original fixture changed"
    assert all(scene["passed"] for scene in report["scenes"].values()), report


if __name__ == "__main__":
    main()
