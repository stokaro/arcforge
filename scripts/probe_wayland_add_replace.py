"""Replay a native file-picker replacement with reviewed ZIP metadata."""

import json
import os
import platform
import subprocess
from datetime import datetime, timezone
from struct import pack, unpack_from
from zipfile import ZipFile, ZipInfo

import pyatspi
from gi.repository import GLib

from check_wayland_archive_close import active_helper, click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, client_origin, rect, showing,
)


ARCHIVE = "Replacement Review.zip"
DESTINATION = "Replacement Review edited.zip"
ENTRY = "Agenda.txt"
RETAINED = "Notes.txt"
NEW_BODY = b"New synthetic agenda from disk.\n"
SOURCE_TIME = 1_700_000_000


def create_fixture(archive_path, input_path):
    with ZipFile(archive_path, "x") as archive:
        entry = ZipInfo(ENTRY, (2020, 9, 13, 12, 26, 40))
        entry.create_system = 0
        entry.external_attr = 0x20
        entry.comment = b"Keep this entry comment"
        entry.extra = pack("<HHBI", 0x5455, 5, 1, 1_600_000_000)
        entry.extra += bytes([0x75, 0x78, 5, 0, 1, 1, 100, 1, 101])
        archive.writestr(entry, b"Old agenda.\n")
        archive.writestr(ZipInfo(RETAINED, entry.date_time), b"Retained notes.\n")
    input_path.parent.mkdir()
    input_path.write_bytes(NEW_BODY)
    input_path.chmod(0o444)
    os.utime(input_path, (SOURCE_TIME, SOURCE_TIME))


def check_timestamp_extra(extra):
    offset = 0
    timestamp = None
    while offset < len(extra):
        tag, size = unpack_from("<HH", extra, offset)
        start = offset + 4
        offset = start + size
        assert offset <= len(extra) and tag != 0x7875
        if tag == 0x5455:
            assert size >= 5 and extra[start] & 1
            timestamp = unpack_from("<I", extra, start + 1)[0]
    assert timestamp == SOURCE_TIME


def verify_copy(original, destination):
    with ZipFile(original) as before, ZipFile(destination) as after:
        assert after.testzip() is None
        assert after.namelist() == before.namelist()
        entry = after.getinfo(ENTRY)
        assert after.read(entry) == NEW_BODY
        assert after.read(RETAINED) == before.read(RETAINED)
        assert entry.comment == before.getinfo(ENTRY).comment
        assert entry.create_system == 0 and entry.external_attr == 0x21
        assert int(datetime(*entry.date_time, tzinfo=timezone.utc).timestamp()) == SOURCE_TIME
        check_timestamp_extra(entry.extra)
        with destination.open("rb") as copy:
            copy.seek(entry.header_offset)
            header = copy.read(30)
            name_size, extra_size = unpack_from("<HH", header, 26)
            assert copy.read(name_size) == ENTRY.encode()
            check_timestamp_extra(copy.read(extra_size))


def native_frame(scene):
    subprocess.run(["import", "-window", "root", str(OUTPUT / f"{scene}.png")],
                   check=True, timeout=8)


def activate(control):
    action = control.queryAction()
    assert next((action.doAction(index) for index in range(action.nActions)
                 if action.getName(index) in ("click", "press")), False)


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("XDG_SESSION_TYPE") == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    scratch = OUTPUT / "temp"
    scratch.mkdir()
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290},
    }) + "\n")

    fixture = OUTPUT / ARCHIVE
    source = OUTPUT / "disk" / ENTRY
    destination = OUTPUT / DESTINATION
    create_fixture(fixture, source)
    original = fixture.read_bytes()
    trace = OUTPUT / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "TMPDIR": str(scratch),
           "WAYLAND_DEBUG": "client", "TZ": "UTC"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine()}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)

    try:
        initial = wait("archive surface", lambda: window_state(trace).get(title))

        def workspace():
            return next(((name, item) for name, item in window_state(trace).items()
                         if item["surface"] == initial["surface"]), (None, {}))

        def focused():
            return workspace()[1].get("keyboard_focus", False)

        if not focused():
            click((720 * SCALE, 135 * SCALE))
        wait("archive keyboard focus", focused)
        root = wait("archive rows", lambda: next(
            (program for program in desktop if showing(program, ENTRY, "table row")
             and showing(program, RETAINED, "table row")), None))
        header = wait("Name header", lambda: showing(root, "Name", "column header"))
        unit = rect(header)[3] / 27
        origin = client_origin(trace, initial["surface"])

        def click_control(control):
            x, y, width, height = rect(control)
            assert width > 0 and height > 0
            click((round((origin[0] + (x + width / 2) / unit) * SCALE),
                   round((origin[1] + (y + height / 2) / unit) * SCALE)))

        def chooser(heading):
            if focused():
                return None
            for program in desktop:
                if not program.name.startswith(("xdg-desktop-portal-gtk", "xdg-desktop-portal-kde")):
                    continue
                dialog = (showing(program, heading, "file chooser") or
                          showing(program, heading, "dialog") or showing(program, heading, "frame"))
                if dialog and (dialog.getState().contains(pyatspi.STATE_ACTIVE) or
                               any(node.getState().contains(pyatspi.STATE_FOCUSED) for node in walk(dialog))):
                    return program.name, dialog
            return None

        def focused_filename(dialog, expected=None):
            for node in walk(dialog):
                try:
                    if node.getRoleName() not in ("entry", "text", "combo box"):
                        continue
                    state = node.getState()
                    if not all(state.contains(flag) for flag in (
                            pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING, pyatspi.STATE_EDITABLE)):
                        continue
                    value = node.queryText()
                    if expected is None or value.getText(0, value.characterCount) == expected:
                        return node
                except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
                    continue
            return None

        def review(heading, text, label):
            if focused():
                return None
            pids = {active_helper(app, helper) for helper in ("arcforge-alert-gtk", "arcforge-alert-kde")}
            for program in desktop:
                if program.get_process_id() not in pids or not showing(program, heading):
                    continue
                content = "\n".join(node.name for node in walk(program) if node.name)
                if all(value in content for value in text):
                    return showing(program, label, "button") or showing(program, label, "push button")
            return None

        def open_replacement():
            key("alt+f")
            command = wait("the File menu Add files command", lambda: next(
                (node for node in walk(root) if node.name and node.name.casefold() in ("add files…", "add files… ctrl+d")
                 and node.getRoleName() == "menu item" and node.getState().contains(pyatspi.STATE_SHOWING)
                 and node.getState().contains(pyatspi.STATE_ENABLED)), None))
            click_control(command)
            name, dialog = wait("the focused system Add Files picker", lambda: chooser("Add Files"))
            report["open_portal"] = name
            if name == "xdg-desktop-portal-kde":
                field = wait("the KDE Name field", lambda: showing(dialog, "Name:", "combo box"))
                if not field.queryComponent().grabFocus():
                    key("alt+n")
                input_scope = field
            else:
                key("ctrl+l")
                input_scope = dialog
            wait("an editable chooser location field", lambda: focused_filename(input_scope))
            key("ctrl+a")
            subprocess.run(["xdotool", "type", "--clearmodifiers", "--", str(source)],
                           check=True, timeout=5)
            wait("the exact input path in the chooser", lambda: focused_filename(input_scope, str(source)))
            key("Return")
            return wait("the owned review of the collision and replacement metadata", lambda: review(
                "Add and Replace", ("Archive folder · Archive root", "0 added, 1 replaced",
                                    "Replace · Agenda.txt", "2023-11-14"), "Stage Changes"))

        open_replacement()
        native_frame("01-replacement-review")
        key("Escape")
        wait("Cancel restores the clean source and keyboard focus", lambda: focused() and workspace()[0] == title)
        assert fixture.read_bytes() == original
        capture(OUTPUT, "02-canceled")
        report["cancel_preserved_source"] = True

        activate(open_replacement())
        wait("one replacement stages in the original window", lambda: focused() and workspace()[0] == f"*{title}")
        assert fixture.read_bytes() == original
        capture(OUTPUT, "03-staged")
        key("ctrl+z")
        wait("Undo restores the clean source", lambda: focused() and workspace()[0] == title)
        key("ctrl+shift+z")
        wait("Redo restores the staged replacement", lambda: focused() and workspace()[0] == f"*{title}")
        report["replacement_undo_redo"] = True

        key("ctrl+shift+s")
        name, dialog = wait("the focused system Save ZIP As dialog", lambda: chooser("Save ZIP As"))
        wait("the suggested destination filename", lambda: focused_filename(dialog, DESTINATION))
        report["save_portal"] = name
        native_frame("04-save-as")
        key("Return")

        def saved():
            return destination.is_file() and focused() and workspace()[0] == f"{DESTINATION} — ArcForge"

        accept = wait("the staged replacement Save Copy review", lambda:
                      review("Save this ZIP copy?", (f"Destination\n{destination}", ENTRY), "Save Copy"))
        assert not destination.exists()
        native_frame("05-save-copy-review")
        activate(accept)
        wait("the verified copy reopens on the original surface", saved)
        verify_copy(fixture, destination)
        assert fixture.read_bytes() == original and source.read_bytes() == NEW_BODY
        capture(OUTPUT, "06-saved")
        report.update(status="verified", source_unchanged=True, saved_replacement_verified=True)
    except Exception as error:
        report["failure"] = str(error)
        report["window_state"] = window_state(trace)
        report["accessible_nodes"] = [
            (program.name, node.getRoleName(), node.name)
            for program in desktop for node in walk(program) if node.name
        ]
        if app.poll() is None:
            native_frame("failure")
        raise
    finally:
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)


if __name__ == "__main__":
    run()
