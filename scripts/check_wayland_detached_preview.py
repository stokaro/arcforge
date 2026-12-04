"""Verify native detached Preview focus, AT-SPI actions, and clipboard."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import find, walk
from check_wayland_window_captions import capture, key, wait, window_state


ARCHIVE = "PreviewDemo.zip"
GUIDE = "Guide.txt"
NOTES = "Notes.txt"
PAYLOAD = b"ArcForge detached preview guide.\nUse Space to open Preview.\n"


def activate(control):
    actions = control.queryAction()
    names = [actions.getName(index) for index in range(actions.nActions)]
    assert "click" in names and actions.doAction(names.index("click")), (control.name, names)
    return {"name": control.name, "role": control.getRoleName(), "action": "click"}


def clipboard():
    value = subprocess.run(
        ["wl-paste", "--no-newline"], stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, check=False, timeout=3,
    )
    return value.stdout if value.returncode == 0 else None


def resize_preview(trace, title, corner):
    toplevel = re.search(
        rf'xdg_toplevel([@#]\d+)\.set_title\("{re.escape(title)}"\)',
        trace.read_text(errors="replace"),
    )
    assert toplevel, title
    pattern = re.compile(rf'xdg_toplevel{re.escape(toplevel[1])}\.configure\((\d+), (\d+),')
    offset = trace.stat().st_size
    x, y = corner
    subprocess.run(
        ["xdotool", "mousemove", str(x), str(y), "sleep", "0.15", "mousedown", "1",
         "sleep", "0.15", "mousemove", str(x - 120), str(y - 90), "sleep", "0.15", "mouseup", "1"],
        check=True, timeout=5,
    )

    def compact_size():
        with trace.open("r", errors="replace") as events:
            events.seek(offset)
            sizes = pattern.findall(events.read())
        return next(([int(w), int(h)] for w, h in reversed(sizes)
                     if 630 <= int(w) <= 690 and 420 <= int(h) <= 485), None)

    return wait("the smaller Preview configure after the corner drag", compact_size)


def run(application, output, source, resize_corner):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(
        '{"appearance":"light","window":{"width":1040,"height":700}}\n'
    )
    home = output / "home"
    for label in ("Archives", "Projects"):
        (home / label).mkdir(parents=True)
    fixture = output / ARCHIVE
    with ZipFile(fixture, "x") as archive:
        archive.writestr(ZipInfo(GUIDE, (2026, 1, 15, 10, 30, 0)), PAYLOAD)
        archive.writestr(ZipInfo(NOTES, (2026, 1, 15, 10, 30, 0)), b"Next archive row.\n")
    original = fixture.read_bytes()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable),
           "HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    result = {"source": source, "desktop": env["XDG_CURRENT_DESKTOP"],
              "architecture": platform.machine(), "status": "failed"}
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{GUIDE} — Preview"

    def tree(name, role=None):
        return next((node for app in desktop if (node := find(app, name, role)) is not None), None)

    def state(name):
        return next((value for caption, value in window_state(trace).items()
                     if caption == name or (name == ARCHIVE and ARCHIVE in caption)), None)

    def focused(name):
        window = state(name)
        return window if window and window["keyboard_focus"] else None

    def selected(name):
        row = tree(name, "table row")
        return row is not None and row.getState().contains(pyatspi.STATE_SELECTED)

    def preview_controls():
        text = tree("Text (UTF-8)")
        if text is None:
            return None
        group = text.parent
        while group is not None and group.getRoleName() not in ("application", "desktop frame"):
            if hex_tab := find(group, "Hex"):
                return text, hex_tab
            group = group.parent
        return None

    with trace.open("xb") as log:
        process = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=log)
        try:
            workspace = wait("archive workspace focus", lambda: focused(ARCHIVE))
            wait("both archive rows", lambda: tree(GUIDE, "table row") and tree(NOTES, "table row"))
            key("Down")
            wait("Guide.txt selected", lambda: selected(GUIDE))
            assert not selected(NOTES)
            capture(output, "01-guide-selected")

            key("space")
            preview = wait("the focused Guide.txt Preview toplevel", lambda: focused(title))
            assert preview["surface"] != workspace["surface"]
            result["preview_title"] = title
            result["workspace"] = workspace
            result["preview"] = preview
            wait("the Preview Text and Hex controls in AT-SPI", preview_controls)
            capture(output, "02-detached-text")
            key("ctrl+a")
            key("ctrl+c")
            wait("copied preview text", lambda: clipboard() == PAYLOAD)
            assert focused(title) and selected(GUIDE) and not selected(NOTES)
            result["text_clipboard_bytes"] = len(PAYLOAD)

            if resize_corner:
                result["resize_corner"] = resize_corner
                result["resized_preview"] = resize_preview(trace, title, resize_corner)
                assert focused(title)["surface"] == preview["surface"]
            _, hex_tab = wait("the Preview controls before switching to Hex", preview_controls)
            result["hex_control"] = activate(hex_tab)
            capture(output, "03-detached-hex")
            key("ctrl+a")
            key("ctrl+c")

            def copied_hex():
                value = clipboard()
                if not value:
                    return False
                try:
                    return bytes.fromhex(b" ".join(line[10:58] for line in value.splitlines()).decode()) == PAYLOAD
                except (ValueError, UnicodeDecodeError):
                    return False

            wait("copied Hex decoding to the same entry bytes", copied_hex)
            assert focused(title) and selected(GUIDE) and not selected(NOTES)
            result["hex_clipboard_bytes"] = len(PAYLOAD)
            text, _ = wait("the Text control after switching to Hex", preview_controls)
            result["text_control"] = activate(text)

            key("Escape")
            wait("Escape destroys Preview and returns to the original archive", lambda: (
                state(title) is None and (again := focused(ARCHIVE)) is not None
                and again["surface"] == workspace["surface"]
            ))
            assert selected(GUIDE) and not selected(NOTES)
            key("Down")
            wait("Down selects Notes.txt in the workspace", lambda: selected(NOTES))
            assert not selected(GUIDE)
            capture(output, "04-workspace-focus-restored")
            result["selected_after_down"] = NOTES
            assert fixture.read_bytes() == original
            result["archive_unchanged"] = True
            result["status"] = "passed"
        except Exception as error:
            result["reason"] = str(error)
            capture(output, "failure")
            result["accessible_nodes"] = [(node.getRoleName(), node.name)
                                          for app in desktop for node in walk(app)]
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(result, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--resize-corner", type=int, nargs=2, metavar=("X", "Y"))
    options = parser.parse_args()
    run(options.application.resolve(), options.output.resolve(), options.source, options.resize_corner)
