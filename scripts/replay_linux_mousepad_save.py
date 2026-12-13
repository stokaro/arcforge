"""Save the handed-off ZIP fixture in Mousepad on the isolated X11 desktop."""

import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import time

import pyatspi
from gi.repository import GLib
from Xlib import display, error

from check_wayland_archive_go import keys, walk
from check_x11_archive_open_scroll import xdotool


def wait_for(description, deadline, probe):
    while time.monotonic() < deadline:
        try:
            if result := probe():
                return result
        except (FileNotFoundError, GLib.Error, LookupError, RuntimeError, subprocess.CalledProcessError):
            pass
        time.sleep(0.1)
    raise SystemExit(f"Timed out waiting for {description}.")


def focused_window(name):
    window = xdotool("getactivewindow")
    pid = xdotool("getwindowpid", window)
    if Path(f"/proc/{pid}/comm").read_text().strip() != "mousepad":
        return None
    if name not in xdotool("getwindowname", window):
        return None
    return window, pid


def editor_nodes(pid):
    for application in pyatspi.Registry.getDesktop(0):
        if application is not None and application.get_process_id() == int(pid):
            for node in walk(application):
                if (
                    node.getRoleName() in ("entry", "text")
                    and node.getState().contains(pyatspi.STATE_EDITABLE)
                ):
                    yield node


def document_matches(name, expected):
    before = focused_window(name)
    if before is None:
        return None
    for node in editor_nodes(before[1]):
        if not node.getState().contains(pyatspi.STATE_FOCUSED):
            continue
        try:
            if node.queryText().getText(0, -1) == expected and focused_window(name) == before:
                return before, node
        except NotImplementedError:
            continue
    return None


def document_closed(window, editor_node):
    connection = display.Display()
    try:
        try:
            connection.create_resource_object("window", int(window)).get_attributes()
        except error.BadWindow:
            return True
        return editor_node.getState().contains(pyatspi.STATE_DEFUNCT)
    finally:
        connection.close()


def workspace_window(pid):
    windows = xdotool(
        "search", "--all", "--onlyvisible", "--pid", pid, "--name", "ArcForge"
    ).splitlines()
    if len(windows) == 1 and xdotool("getwindowpid", windows[0]) == pid:
        return windows[0]
    return None


def replay(path, suffix, guide_tag, workspace_pid):
    if os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11") != "1" or not os.environ.get("DISPLAY"):
        raise SystemExit("The Mousepad replay requires the isolated X11 capture session.")
    original = f"ZIP acceptance guide.\nReplay {guide_tag}.\n"
    expected = original + suffix
    original_bytes = original.encode()
    expected_bytes = expected.encode()
    original_stat = path.lstat()
    if not stat.S_ISREG(original_stat.st_mode) or path.read_bytes() != original_bytes:
        raise SystemExit("The handed-off file does not have the original text of this replay.")

    deadline = time.monotonic() + 24
    name = path.name
    editor, editor_node = wait_for(
        "Mousepad to show the unique guide", deadline, lambda: document_matches(name, original)
    )
    workspace = wait_for("the ArcForge workspace", deadline, lambda: workspace_window(workspace_pid))

    def assert_focus():
        if (
            focused_window(name) != editor
            or not editor_node.getState().contains(pyatspi.STATE_FOCUSED)
        ):
            raise SystemExit("Mousepad lost the verified document before keyboard input.")

    assert_focus()
    keys("ctrl+End")
    for index, line in enumerate(suffix.split("\n")):
        if index:
            assert_focus()
            keys("Return")
        if line:
            assert_focus()
            xdotool("type", "--clearmodifiers", line)
    wait_for(
        "the complete edited text",
        deadline,
        lambda: document_matches(name, expected) == (editor, editor_node),
    )
    if path.read_bytes() != original_bytes:
        raise SystemExit("The handed-off file changed before the explicit Mousepad save.")
    assert_focus()
    keys("ctrl+s")
    wait_for("Mousepad to save the expected bytes", deadline, lambda: path.read_bytes() == expected_bytes)
    saved = path.lstat()
    if not stat.S_ISREG(saved.st_mode):
        raise SystemExit("Mousepad did not save a regular file.")

    assert_focus()
    keys("ctrl+w")
    wait_for("the saved guide to close", deadline, lambda: document_closed(editor[0], editor_node))
    # Retain the verified window across Ctrl+W. A fresh tree walk can see the
    # disappearing Mousepad window and fail with BadWindow.
    if xdotool("getwindowpid", workspace) != workspace_pid:
        raise SystemExit("The ArcForge workspace changed while the editor was open.")
    xdotool("windowactivate", "--sync", workspace)
    wait_for("the ArcForge workspace to regain focus", deadline,
             lambda: xdotool("getactivewindow") == workspace)
    return {
        "status": "saved",
        "application": "Mousepad",
        "native_document_title_and_text_matched": True,
        "saved_copy_path_verified": True,
        "saved_bytes": len(expected_bytes),
        "replacement_observed": (saved.st_dev, saved.st_ino) != (original_stat.st_dev, original_stat.st_ino),
    }


if __name__ == "__main__":
    print(json.dumps(replay(Path(sys.argv[1]), *sys.argv[2:])))
