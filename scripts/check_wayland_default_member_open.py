"""Verify the default desktop handler, keyboard focus, and copy cleanup for an archive member."""

from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, pointer_position
from check_wayland_archive_go import keys, wait, walk
from check_wayland_pane_replay import App, Desktop, ocr
from check_wayland_window_captions import window_state

ARCHIVE = "Default handoff.zip"
MEMBER = "Handoff notes.txt"
CONTENTS = b"ArcForge delivered these exact bytes.\n"
COMMAND = "Open in Default App"
RECEIVER_TITLE = "Handoff notes.txt — Default viewer"
DESKTOP_ID = "org.stokaro.ArcForge.HandoffProbe.desktop"


def register_receiver(output, applications, desktop_config):
    receiver = output / "receive.py"
    receiver.write_text('''from pathlib import Path
import hashlib
import json
import os
import sys

output = Path(__file__).parent.resolve()
path = Path(sys.argv[1]).resolve(strict=True)
if not path.is_relative_to(output / "handoff") or path.name != "Handoff notes.txt":
    raise SystemExit("Rejected a file outside the disposable handoff directory.")
with path.open("rb") as stream:
    payload = stream.read(129)
if len(payload) > 128:
    raise SystemExit("Rejected a file larger than the fixture.")

os.environ["GDK_BACKEND"] = "wayland"
os.environ.pop("DISPLAY", None)
os.environ["WAYLAND_DEBUG"] = "client"
with (output / "receiver-wayland.log").open("xb", buffering=0) as trace:
    os.dup2(trace.fileno(), sys.stderr.fileno())

import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk

app = Gtk.Application(application_id="org.stokaro.ArcForge.HandoffProbe")


def show(application):
    close = Gio.SimpleAction.new("quit", None)
    close.connect("activate", lambda *_: application.quit())
    application.add_action(close)
    application.set_accels_for_action("app.quit", ["<Control>q"])
    window = Gtk.ApplicationWindow(application=application, title="Handoff notes.txt — Default viewer")
    window.set_default_size(360, 170)
    window.set_child(Gtk.Label(label=payload.decode("utf-8").strip()))
    window.present()
    pending = output / "receipt.pending"
    pending.write_text(json.dumps({
        "name": path.name,
        "relative_path": path.relative_to(output / "handoff").as_posix(),
        "size": len(payload),
        "sha256": hashlib.sha256(payload).hexdigest(),
        "activation_token": bool(os.environ.get("XDG_ACTIVATION_TOKEN")),
    }))
    pending.replace(output / "receipt.json")


app.connect("activate", show)
status = app.run([])
if status == 0:
    (output / "receiver-closed").touch(exist_ok=False)
raise SystemExit(status)
''')
    applications.mkdir(exist_ok=True)
    with (applications / DESKTOP_ID).open("x") as entry:
        entry.write("[Desktop Entry]\nType=Application\nName=Default viewer\n"
                    f'Exec="{sys.executable}" "{receiver}" %f\n'
                    "Terminal=false\nStartupNotify=true\nMimeType=text/plain;\n")
    with (desktop_config / "mimeapps.list").open("x") as defaults:
        defaults.write(f"[Default Applications]\ntext/plain={DESKTOP_ID};\n")
    subprocess.run(["update-desktop-database", applications], check=True, timeout=10)
    default = subprocess.check_output(["gio", "mime", "text/plain"], text=True, timeout=5).splitlines()[0]
    assert default.rsplit(": ", 1)[-1] == DESKTOP_ID, "The isolated desktop did not select the test default."


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    session_directory = output.parent
    profile = (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_RUNTIME_DIR", "runtime"))
    isolated = all(Path(os.environ.get(variable, "")).resolve() == session_directory / name
                   for variable, name in profile)
    if session not in {"gnome", "plasma"} or not isolated or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Use the disposable profile from run_linux_desktop_replay.sh.")

    output.mkdir()
    temp = output / "handoff"
    temp.mkdir(mode=0o700)
    fixture = output / ARCHIVE
    with ZipFile(fixture, "x") as archive:
        archive.writestr(ZipInfo(MEMBER, (2026, 1, 15, 10, 30, 0)), CONTENTS)
    original = fixture.read_bytes()
    os.environ["TMPDIR"] = str(temp)
    register_receiver(output, session_directory / "data" / "applications", session_directory / "config")
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    archive_title = f"{ARCHIVE} — ArcForge"
    receiver_trace = output / "receiver-wayland.log"
    receipt = output / "receipt.json"
    with application.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    report = {"source": source, "session": session, "default_handler": DESKTOP_ID,
              "binary_sha256": digest, "outer_pixels": desktop.size, "status": "failed", "steps": {}}
    app = None

    def archive_windows():
        app.alive()
        return window_state(app.trace)

    def receiving_windows():
        return window_state(receiver_trace) if receiver_trace.is_file() else {}

    def archive_focused():
        return archive_windows().get(archive_title, {}).get("keyboard_focus", False)

    def node(name, role):
        workspace = next((child for child in accessibility if child.name == "arcforge"), None)
        if workspace is None:
            return None
        return next((child for child in walk(workspace)
                     if child.name == name and child.getRoleName() == role
                     and child.getState().contains(pyatspi.STATE_SHOWING)), None)

    def capture(name, condition):
        desktop.frame().save(output / f"{name}.png")
        assert condition(), f"The visible state changed during {name}."

    try:
        app = App(application, output / "application", desktop, fixture)
        row = wait("the active archive's fixture row", lambda: node(MEMBER, "table row") if archive_focused() else None)
        surface = archive_windows()[archive_title]["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        bounds = row.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + min(60, bounds.width // 2), bounds.y + bounds.height // 2)
        screen_point = tuple(value + offset for value, offset in zip(point, origin))
        actual = pointer_position(desktop, app, surface, screen_point)
        assert all(abs(expected - observed) <= 1 for expected, observed in zip(point, actual)), (point, actual)
        desktop.click(screen_point)
        def fixture_selected():
            item = node(MEMBER, "table row")
            return item and item.getState().contains(pyatspi.STATE_SELECTED)

        wait("the selected fixture row", fixture_selected)
        keys("shift+76")  # The X keycode for F10 on both runner keymaps.
        wait("the default-app action in the open row menu", lambda: node(COMMAND, "menu item"))

        def command_focused():
            item = node(COMMAND, "menu item")
            return item and item.getState().contains(pyatspi.STATE_FOCUSED)

        for _ in range(18):
            if command_focused():
                break
            keys("Down")
            time.sleep(0.1)
        capture("01-default-app-command", command_focused)
        assert not receipt.exists()
        report["steps"]["command"] = COMMAND
        keys("Return")

        wait("the launched handler to acknowledge the fixture", receipt.is_file)
        value = json.loads(receipt.read_text())
        assert (value["name"], value["size"], value["sha256"]) == (
            MEMBER, len(CONTENTS), hashlib.sha256(CONTENTS).hexdigest())
        copies = list(temp.rglob(MEMBER))
        assert len(copies) == 1, "The recipient should hold one tracked recovery copy."
        copy = copies[0]
        assert copy == temp / value.pop("relative_path"), "The handler must open the tracked copy."
        report["steps"]["receipt"] = {**value, "opened_tracked_copy": True}
        record = copy.parent.parent / "copy.json"
        assert record.is_file() and copy.read_bytes() == CONTENTS
        assert stat.S_IMODE(copy.parent.parent.parent.stat().st_mode) == 0o700
        report["steps"]["live_private_copy"] = True

        def receiver_focused():
            return receiving_windows().get(RECEIVER_TITLE, {}).get("keyboard_focus") and not archive_focused()

        wait("keyboard focus to move to the default viewer", receiver_focused)
        capture("02-focused-default-viewer", receiver_focused)
        report["steps"]["focus_transferred"] = True
        keys("ctrl+q")
        wait("the receiver's event loop to exit and focus to return",
             lambda: (output / "receiver-closed").is_file() and archive_focused())
        assert copy.read_bytes() == CONTENTS and record.is_file()
        report["steps"]["copy_retained_after_viewer_close"] = True

        keys("ctrl+w")

        def parked_copy():
            return (archive_title not in archive_windows() and record.is_file()
                    and copy.is_file() and copy.read_bytes() == CONTENTS)

        def painted_empty_archive():
            if not parked_copy():
                return None
            frame = desktop.frame()
            words = " ".join(word["text"] for word in ocr(frame)).casefold()
            return frame if "drop an archive here" in words and "open archive" in words else None

        empty = wait("the empty workspace to paint while the ordinary copy remains on disk", painted_empty_archive)
        empty.save(output / "03-archive-closed-copy-retained.png")
        assert parked_copy()
        report["steps"]["copy_retained_after_archive_close"] = True
        keys("ctrl+q")
        assert app.process.wait(timeout=15) == 0, "ArcForge did not quit normally."
        assert not record.exists() and not any(temp.rglob(MEMBER)), "Quit left the unchanged copy on disk."
        assert fixture.read_bytes() == original
        report["steps"]["released_on_quit"] = True
        report["archive_unchanged"] = True
        report["wayland"] = app.scale_record()
        report["status"] = "passed"
    except (AssertionError, OSError, subprocess.SubprocessError) as error:
        report["failure"] = str(error)
        with suppress(Exception):
            desktop.frame().save(output / "failure.png")
        raise
    finally:
        try:
            if app is not None:
                app.close()
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
