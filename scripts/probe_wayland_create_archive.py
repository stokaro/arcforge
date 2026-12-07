"""Replay New Archive with both native pickers and a typed TAR destination."""

import json
import os
import platform
import subprocess
from tarfile import open as open_tar
from zipfile import ZipFile, ZipInfo

import pyatspi
from gi.repository import GLib

from check_wayland_archive_close import active_helper, click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait as wait_visible, window_state
from probe_wayland_add_replace import activate, native_frame
from probe_wayland_column_settings import APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, showing


ARCHIVE = "Before Creation.zip"
INPUT = "Meeting.txt"
DESTINATION = "Meeting Pack.tar"
BODY = b"Synthetic meeting agenda.\n"
INPUT_TIME = 1_700_000_000



def wait(description, predicate):
    def live_attribute():
        try:
            return predicate()
        except GLib.Error:
            # The portal or alert helper can leave AT-SPI while it is inspected.
            return None

    return wait_visible(description, live_attribute)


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
    with ZipFile(fixture, "x") as archive:
        archive.writestr(ZipInfo("Keep.txt", (2026, 1, 15, 10, 30, 0)), b"Already open.\n")
    original = fixture.read_bytes()
    source = OUTPUT / INPUT
    source.write_bytes(BODY)
    os.utime(source, (INPUT_TIME, INPUT_TIME))
    destination = OUTPUT / DESTINATION
    trace = OUTPUT / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "TMPDIR": str(scratch),
           "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine()}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)

    try:
        initial = wait("original archive surface", lambda: window_state(trace).get(title))

        def workspace():
            return next(((name, item) for name, item in window_state(trace).items()
                         if item["surface"] == initial["surface"]), (None, {}))

        def focused():
            return workspace()[1].get("keyboard_focus", False)

        if not focused():
            click((720 * SCALE, 135 * SCALE))
        wait("original archive keyboard focus", focused)
        root = wait("original ZIP row", lambda: next(
            (program for program in desktop if showing(program, "Keep.txt", "table row")), None))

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

        def focused_text(dialog, expected=None):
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

        def type_text(text):
            key("ctrl+a")
            subprocess.run(["xdotool", "type", "--clearmodifiers", "--", str(text)],
                           check=True, timeout=5)

        def wanted_button(heading, text, label):
            if focused():
                return None
            pids = {active_helper(app, helper) for helper in ("arcforge-alert-gtk", "arcforge-alert-kde")}
            for program in desktop:
                if program.get_process_id() not in pids or not showing(program, heading):
                    continue
                contents = "\n".join(node.name for node in walk(program) if node.name)
                if all(value in contents for value in text):
                    return showing(program, label, "button") or showing(program, label, "push button")
            return None

        def alert(heading, text, label):
            return wait(f"{heading}: {label}", lambda: wanted_button(heading, text, label))

        def choose_destination(heading):
            activate(alert(heading, (INPUT,), "Choose Destination…"))
            return wait("the active Create Archive file chooser", lambda: chooser("Create Archive"))

        def check_untouched():
            assert fixture.read_bytes() == original and source.read_bytes() == BODY
            assert not destination.exists()
            assert not (OUTPUT / (DESTINATION + ".zip")).exists()
            assert not (OUTPUT / f"{INPUT}.zip").exists()
            assert workspace()[0] == title

        key("ctrl+n")
        activate(alert("New Archive", ("0 items selected",), "Add Files…"))
        name, dialog = wait("native input picker", lambda: chooser("Choose Files for New Archive"))
        report["input_portal"] = name
        if name == "xdg-desktop-portal-kde":
            field = wait("KDE Name field", lambda: showing(dialog, "Name:", "combo box"))
            if not field.queryComponent().grabFocus():
                key("alt+n")
            input_scope = field
        else:
            key("ctrl+l")
            input_scope = dialog
        wait("editable native input location", lambda: focused_text(input_scope))
        type_text(source)
        wait("the exact input path", lambda: focused_text(input_scope, str(source)))
        native_frame("01-input-picker")
        key("Return")
        activate(alert("New Archive", ("1 item selected",), "Review Contents…"))

        name, dialog = choose_destination("Review New ZIP Archive")
        report["destination_portal"] = name
        wait("the reviewed ZIP filename in the active name field", lambda:
             focused_text(dialog, f"{INPUT}.zip"))
        native_frame("02-zip-destination")
        key("Escape")
        alert("Review New ZIP Archive", (INPUT,), "Choose Destination…")
        check_untouched()
        native_frame("03-after-destination-cancel")
        report["cancel_preserved_review_and_source"] = True

        name, dialog = choose_destination("Review New ZIP Archive")
        wait("editable ZIP destination field", lambda: focused_text(dialog, f"{INPUT}.zip"))
        type_text(DESTINATION)
        wait("typed TAR name in the native ZIP Save panel", lambda: focused_text(dialog, DESTINATION))
        native_frame("04-typed-tar")
        key("Return")
        check_untouched()
        activate(alert("TAR Format", ("PAX keeps long names",), "PAX"))
        alert("Review New TAR Archive", (INPUT,), "Choose Destination…")
        check_untouched()
        native_frame("05-tar-review")

        name, dialog = choose_destination("Review New TAR Archive")
        wait("preserved TAR name in the native panel", lambda: focused_text(dialog, DESTINATION))
        native_frame("06-tar-destination")
        key("Return")
        wait("the new TAR opens in the original window", lambda: destination.is_file() and focused()
             and workspace()[0] == f"{DESTINATION} — ArcForge" and showing(root, INPUT, "table row"))
        with open_tar(destination, "r:") as archive:
            members = archive.getmembers()
            assert len(members) == 1 and members[0].name == INPUT and members[0].isfile()
            assert archive.extractfile(members[0]).read() == BODY
            assert float(members[0].pax_headers["mtime"]) == INPUT_TIME
        assert fixture.read_bytes() == original and source.read_bytes() == BODY
        assert sorted(path.name for path in OUTPUT.glob("Meeting Pack*")) == [DESTINATION]
        capture(OUTPUT, "07-created-tar")
        report.update(status="verified", typed_format_preserved=True, source_unchanged=True)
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
