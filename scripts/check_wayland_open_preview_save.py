"""Drive one ZIP through native Open, Preview, and Save As on Wayland.

The same run opens the split ZIP in a compact Inspector, dismisses the
incomplete ZIP alert, then opens that ZIP again and chooses Scan for Entries.
It then saves an archive that changed on disk, extracts over existing files,
and opens an encrypted RAR after one wrong password.
"""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
import zipfile
import zlib

import pyatspi

from check_wayland_archive_close import Observation, active_helper, click
import check_wayland_archive_go
from check_wayland_archive_go import editor_values, find, keys, snapshot, walk
from check_wayland_detached_preview import clipboard
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool


ARCHIVE = "Desktop smoke.zip"
GUIDE = "Guide.txt"
NOTES = "Notes.txt"
CONTENTS = {GUIDE: b"ArcForge native desktop smoke test.\n", NOTES: b"Remove this staged entry.\n"}


def field_volumes(fixture):
    parts = {name: [] for name in ("Field.z01", "Field.z02", "Field.zip")}
    selected = None
    for line in fixture.read_text().splitlines():
        if line.startswith("Field."):
            selected = parts[line]
        elif "." in line:
            selected = None
        elif selected is not None:
            selected.append(line)
    return {name: zlib.decompress(bytes.fromhex("".join(data)), -15)
            for name, data in parts.items()}


def wait(description, predicate):
    """Wait as the other drivers do. A node can go away while its tree is read."""
    def attempt():
        try:
            return predicate()
        except RuntimeError:  # GLib.Error from AT-SPI
            return None

    return check_wayland_archive_go.wait(description, attempt)


def write_zip(path, contents):
    with zipfile.ZipFile(path, "x") as archive:
        for name, payload in contents.items():
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), payload)


def run(application, output, source):
    output.mkdir()
    portable = output / "settings"
    portable.mkdir()
    home = output / "home"
    home.mkdir()
    inspector_width = 300
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light",
        "window": {"width": 1040, "height": 700},
        "pane_sizes": {"favorites": 180, "inspector": inspector_width},
    }) + "\n")
    fixture = output / ARCHIVE
    write_zip(fixture, CONTENTS)
    source_bytes = fixture.read_bytes()
    target = fixture.with_name("Desktop smoke edited.zip")
    incomplete = output / "Download.zip"
    incomplete_bytes = source_bytes[:source_bytes.index(b"PK\x01\x02")]
    incomplete.write_bytes(incomplete_bytes)
    volumes = field_volumes(Path(os.environ["ARCFORGE_SPLIT_ZIP_FIXTURE"]))
    for name, contents in volumes.items():
        (output / name).write_bytes(contents)
    # ArcForge opens the first; the second stands for another application's save.
    shared = output / "Shared notes.zip"
    write_zip(shared, CONTENTS)
    replacement = output / "replacement"
    write_zip(replacement, {**CONTENTS, NOTES: b"Another application saved this.\n"})
    replacement_bytes = replacement.read_bytes()
    # Extracted next to itself, where its folder already exists.
    destination = output / "Trip"
    (destination / "Field trip").mkdir(parents=True)
    trip = destination / "Field trip.zip"
    write_zip(trip, {f"Field trip/{name}": payload for name, payload in CONTENTS.items()})
    existing = {name: f"Earlier {name}\n".encode() for name in CONTENTS}
    for name, payload in existing.items():
        (destination / "Field trip" / name).write_bytes(payload)
    locked = output / "Locked.rar"
    locked_bytes = Path(os.environ["ARCFORGE_LOCKED_RAR_FIXTURE"]).read_bytes()
    locked.write_bytes(locked_bytes)
    trace = output / "wayland-client.log"
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    is_plasma = env["XDG_CURRENT_DESKTOP"] == "KDE"
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "desktop": env["XDG_CURRENT_DESKTOP"],
              "platform": platform.platform(), "status": "failed", "steps": {}, "frames": []}
    steps = report["steps"]

    def workspace():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def state(title):
        return next((window for name, window in window_state(trace).items()
                     if title in name and window["keyboard_focus"]), None)

    def row(name):
        return find(workspace(), name, "table row")

    def selected(name):
        entry = row(name)
        return bool(entry and entry.getState().contains(pyatspi.STATE_SELECTED))

    def chooser_nodes(title):
        for app in desktop:
            if app.name == "arcforge":
                continue
            for node in walk(app):
                if node.getRoleName() in ("file chooser", "dialog", "frame") and title(node.name.casefold()):
                    if node.getState().contains(pyatspi.STATE_SHOWING):
                        yield app, node

    def chooser_node(title):
        return next(chooser_nodes(title), None)

    def chooser(title):
        result = chooser_node(title)
        if result is None:
            return None
        app, node = result
        return {"provider": app.name, "caption": node.name, "role": node.getRoleName()}

    def accept_chooser(title, labels):
        def available_button():
            # KDE lists its folder dialog twice, and only one has the buttons.
            return next((node for _, dialog in chooser_nodes(title) for node in walk(dialog)
                         if node.name in labels and node.getRoleName() in ("push button", "button")
                         and node.getState().contains(pyatspi.STATE_SHOWING)
                         and node.getState().contains(pyatspi.STATE_SENSITIVE)), None)

        button = wait(f"the existing native dialog button {labels}", available_button)
        actions = button.queryAction()
        names = [actions.getName(index) for index in range(actions.nActions)]
        # The dialog is gone as soon as the button acts.
        label = button.name
        interaction = {"button": label, "offered_actions": names}
        steps.setdefault("chooser_confirmations", []).append(interaction)
        for index, name in enumerate(names):
            if name.casefold() in ("click", "press", "activate"):
                assert actions.doAction(index), interaction
                interaction["input"] = f"AT-SPI {name}"
                return label
        if is_plasma and button.getState().contains(pyatspi.STATE_DEFAULT):
            keys("Return")
            interaction["input"] = "Return on the native default button"
            return label
        raise AssertionError(f"The native chooser did not expose an actionable default button: {interaction}")

    open_title = lambda title: title == "open archive"
    folder_title = lambda title: title == "choose a folder for extraction"

    def type_text(text):
        xdotool("type", "--clearmodifiers", "--delay", "12", text)

    def open_path(path=fixture):
        keys("alt+n" if is_plasma else "ctrl+l")
        type_text(str(path))
        return accept_chooser(open_title, ("Open", "Select"))

    def open_next(path):
        keys("ctrl+o")
        wait(f"the OS Open chooser for {path.name}", lambda: chooser(open_title))
        open_path(path)

    def choose_folder(path):
        wait("the OS folder chooser", lambda: chooser(folder_title))
        if not is_plasma:
            keys("ctrl+l")
            type_text(str(path))
        # KDE has a dialog of its own for folders. It starts in the archive's
        # folder, which is the one to choose.
        return accept_chooser(folder_title, ("Open", "Select", "OK"))

    def control(*names):
        """The last enabled control with the name: a sheet comes after the workspace."""
        found = None
        for node in walk(workspace()):
            node_state = node.getState()
            if (node.name in names and node_state.contains(pyatspi.STATE_SENSITIVE)
                    and node_state.contains(pyatspi.STATE_SHOWING)):
                try:
                    actions = node.queryAction()
                except NotImplementedError:
                    continue
                if "click" in [actions.getName(index) for index in range(actions.nActions)]:
                    found = node
        return found

    def press(description, *names):
        target = wait(description, lambda: control(*names))
        actions = target.queryAction()
        offered = [actions.getName(index) for index in range(actions.nActions)]
        assert actions.doAction(offered.index("click")), f"Could not press {description}"

    def shown(text):
        """The text of ArcForge or its alert that contains `text`."""
        return next((node.name for app in desktop if "arcforge" in app.name
                     for node in walk(app) if node.name and text in node.name), None)

    def record(name, text, alert=None, caret=False):
        """Wait for the text, then capture what is on the screen."""
        found = wait(f"{text!r} for {name}", lambda: (
            (alert is None or active_helper(process, alert)) and shown(text)
        ))
        # The accessibility tree can be a frame ahead of the window.
        time.sleep(0.6)
        if caret:
            # A blinking caret never gives two equal frames in a row.
            snapshot(output / f"{name}.png")
        else:
            capture(output, name)
        report["frames"].append(name)
        return found

    with trace.open("wb") as log:
        process = subprocess.Popen([application], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            wait("ArcForge in the accessibility tree", workspace)
            initial = wait("focus in the empty ArcForge workspace", lambda: state("ArcForge"))
            screen = Observation(process, output, report)
            capture(output, "00-fresh-start")
            keys("alt+f")
            screen.wait("01-file-menu", ("open archive", "open by path"), capture=True)
            keys("Escape")
            wait("workspace focus after closing the File menu", lambda: state("ArcForge"))
            keys("ctrl+o")
            steps["file_menu"] = {
                "command": "Open archive",
                "input": "Alt+F and Escape to inspect the menu, Ctrl+O to open",
            }

            steps["open_picker"] = wait("the visible OS Open archive chooser", lambda: chooser(open_title))
            assert ("kde" if is_plasma else "gtk") in steps["open_picker"]["provider"].casefold(), steps["open_picker"]
            capture(output, "02-system-open")
            steps["open_picker_button"] = open_path()
            loaded = wait("focus in the opened archive", lambda: state(ARCHIVE))
            assert loaded["surface"] == initial["surface"], (initial, loaded)
            wait("both archived files", lambda: row(GUIDE) and row(NOTES))
            keys("Down")
            wait("keyboard selection on Guide.txt", lambda: selected(GUIDE))
            assert not selected(NOTES)

            keys("space")
            preview = wait("focus in detached Preview", lambda: state(f"{GUIDE} — Preview"))
            assert preview["surface"] != loaded["surface"]
            keys("ctrl+a", "ctrl+c")
            wait("clipboard contents match Guide.txt", lambda: clipboard() == CONTENTS[GUIDE])
            capture(output, "03-detached-preview")
            steps["preview_clipboard_bytes"] = len(CONTENTS[GUIDE])
            keys("Escape")
            restored = wait("focus back in the same archive with Guide.txt selected", lambda: (
                state(ARCHIVE) if selected(GUIDE) and not selected(NOTES) else None
            ))
            assert restored["surface"] == loaded["surface"]
            capture(output, "04-workspace-focus")
            steps["preview_focus_and_selection_restored"] = True

            keys("Down")
            wait("keyboard selection on Notes.txt", lambda: selected(NOTES))
            keys("Delete")
            wait("Notes.txt removed from the staged workspace", lambda: row(GUIDE) and not row(NOTES))

            def save_title(title):
                return title.startswith("save ") and title.endswith(" as")

            keys("ctrl+shift+s")
            steps["save_picker"] = wait("the visible OS Save As chooser", lambda: chooser(save_title))
            assert ("kde" if is_plasma else "gtk") in steps["save_picker"]["provider"].casefold(), steps["save_picker"]
            capture(output, "05-system-save-as")
            keys("Escape")
            wait("Cancel restores archive focus", lambda: state(ARCHIVE) and not chooser(save_title))
            assert row(GUIDE) and not row(NOTES), "Cancel discarded the staged edit"
            assert fixture.read_bytes() == source_bytes and not target.exists()
            capture(output, "06-save-cancel-preserves-stage")
            steps["cancel_preserved_edit_and_source"] = True

            keys("ctrl+shift+s")
            wait("the OS Save As chooser on retry", lambda: chooser(save_title))
            steps["save_picker_button"] = accept_chooser(save_title, ("Save",))
            saved = wait("the saved copy open and focused", lambda: target.is_file() and state(target.name))
            assert saved["surface"] == loaded["surface"]
            with zipfile.ZipFile(target) as copy:
                assert copy.namelist() == [GUIDE] and copy.testzip() is None
                assert copy.read(GUIDE) == CONTENTS[GUIDE]
            assert fixture.read_bytes() == source_bytes
            assert not list(output.glob(".arcforge-save-*"))
            capture(output, "07-saved-copy")
            steps["saved_verified_entry_bytes"] = len(CONTENTS[GUIDE])

            keys("ctrl+o")
            wait("the OS Open chooser for the filter fixture", lambda: chooser(open_title))
            open_path()
            wait("both original rows before filtering", lambda: state(ARCHIVE) and row(GUIDE) and row(NOTES))
            keys("ctrl+f")
            xdotool("type", "--clearmodifiers", "--delay", "12", "notes")
            wait("the focused query and only Notes.txt", lambda: (
                "notes" in tuple(editor_values(workspace(), focused_only=True))
                and row(NOTES) and not row(GUIDE)
            ))
            capture(output, "08-filtered-outline")
            keys("ctrl+a", "BackSpace")
            wait("the cleared search and both rows", lambda: (
                "" in tuple(editor_values(workspace(), focused_only=True))
                and row(GUIDE) and row(NOTES)
            ))
            capture(output, "09-filter-cleared")
            steps["query"] = "notes"
            steps["filtered_rows"] = [NOTES]
            steps["restored_rows"] = [GUIDE, NOTES]
            assert fixture.read_bytes() == source_bytes
            steps["source_unchanged"] = True

            keys("Escape", "ctrl+o")
            wait("the OS Open chooser for the split ZIP fixture", lambda: chooser(open_title))
            open_path(output / "Field.z01")
            split = wait("the same workspace focused with the split ZIP", lambda: state("Field."))
            assert split["surface"] == loaded["surface"]
            wait("the Field Notes folder in the archive outline", lambda: row("Field Notes"))
            tabs = screen.wait("the Inspector tabs over the open split ZIP", ("archive info",))
            # The recovered ZIP below opens in the same window and layout.
            info_tab = screen.label("info", tabs, (950, 175, 1120, 259))
            click(info_tab)
            wait("the split ZIP Info properties", lambda: all(
                find(workspace(), name) is not None
                for name in ("Volume files", "Size of all volumes", "Opened from")
            ))
            capture(output, "10-split-zip-read-only")
            report["frames"].append("10-split-zip-read-only")
            volume_labels = " ".join(node.name for node in walk(workspace()) if node.name)
            assert all(name in volume_labels for name in volumes), "Missing a split-ZIP volume label"
            assert all(label in volume_labels.casefold() for label in ("save copy", "unavailable"))
            steps["split_zip_opened_from_first_volume"] = True
            fixture_sizes = [len(contents) for contents in volumes.values()]
            expected_sizes = [*fixture_sizes, sum(fixture_sizes)]
            inspector_pixels = subprocess.check_output(
                ["convert", str(output / "10-split-zip-read-only.png"),
                 "-crop", "304x405+936+270", "+repage", "-resize", "235%", "png:-"],
                timeout=6,
            )
            inspector_text = subprocess.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6"], input=inspector_pixels,
                stderr=subprocess.DEVNULL, timeout=6,
            ).decode()
            digits = re.sub(r"(?<=\d)[, .]+(?=\d{3}\b)", "", inspector_text)
            steps["split_zip_visible_inspector_text"] = inspector_text
            steps["split_zip_configured_inspector_width"] = inspector_width
            assert all(re.search(rf"\b{size}\b", digits) for size in expected_sizes), (
                "The compact Inspector did not visibly show every exact byte count"
            )
            steps["split_zip_visible_exact_bytes"] = expected_sizes

            keys("ctrl+o")
            wait("the OS Open chooser for the incomplete ZIP fixture", lambda: chooser(open_title))
            open_path(incomplete)
            # The portable Linux archive ships the GTK helper. Plasma can use
            # the optional KDE companion when installed by the system.
            helper_names = ("arcforge-alert-kde", "arcforge-alert-gtk") if is_plasma else ("arcforge-alert-gtk",)
            helper = wait("the native incomplete archive alert process", lambda: next(
                (name for name in helper_names if active_helper(process, name)), None
            ))
            screen.wait("11-incomplete-zip-alert", ("download.zip", "is incomplete", "scan"), capture=True)
            steps["incomplete_zip_alert_provider"] = helper
            keys("Escape")
            returned = wait("focus back in the empty workspace after dismissing the alert", lambda: (
                state("ArcForge") if not active_helper(process, helper) and not row("Field Notes") else None
            ))
            assert returned["surface"] == split["surface"]
            steps["incomplete_zip_dismissal_restored_workspace_focus"] = True

            # Scan for Entries is the alert's default button, so Return
            # chooses it, as a keyboard user would.
            keys("ctrl+o")
            wait("the OS Open chooser to recover the incomplete ZIP", lambda: chooser(open_title))
            open_path(incomplete)
            wait("the incomplete archive alert again", lambda: active_helper(process, helper))
            screen.wait("the alert offering Scan for Entries", ("download.zip", "scan"))
            keys("Return")
            recovered = wait("both recovered entries in the same focused workspace", lambda: (
                state(incomplete.name)
                if not active_helper(process, helper) and row(GUIDE) and row(NOTES) else None
            ))
            assert recovered["surface"] == split["surface"]
            # A hovered tab can hide its label from recognition, so this
            # clicks where Info was found over the split ZIP.
            screen.wait("the Inspector over the recovered ZIP", ("archive info",))
            click(info_tab)

            def saving_reason():
                return next((node.name for node in walk(workspace())
                             if node.name and "does not support saving" in node.name), None)

            steps["recovered_zip_saving_reason"] = wait("the recovered ZIP Info saving reason", saving_reason)
            # Recognition splits the small gray "Unavailable"; the saving
            # reason above is checked through accessibility instead.
            screen.wait("12-recovered-entries", ("recovered", "archive metadata", "save copy"), capture=True)
            steps["recovered_zip_entries"] = [GUIDE, NOTES]
            assert incomplete.read_bytes() == incomplete_bytes and fixture.read_bytes() == source_bytes
            assert all((output / name).read_bytes() == data for name, data in volumes.items())
            steps["split_zip_and_incomplete_sources_unchanged"] = True
            steps["recovery_kept_incomplete_source"] = True

            # Another application replaces the archive while a change is staged.
            open_next(shared)
            wait("the shared archive in focus", lambda: state(shared.name) and row(GUIDE) and row(NOTES))
            # The click on Info moved the keyboard there, so this clicks the row.
            rows = screen.wait("the rows of the shared archive", (NOTES.casefold(),))
            click(screen.label(NOTES, rows, (260, 270, 640, 380)))
            wait("the shared Notes.txt selected", lambda: selected(NOTES))
            keys("Delete")
            wait("the staged deletion", lambda: row(GUIDE) and not row(NOTES))
            replacement.replace(shared)
            keys("ctrl+s")

            steps["source_changed_notice"] = record("13-source-changed", "The archive changed on disk")
            assert control("Reopen"), "The changed archive offers no Reopen button"
            assert row(GUIDE) and not row(NOTES), "The conflict discarded the staged deletion"
            assert shared.read_bytes() == replacement_bytes, "Save overwrote the other application's file"
            steps["source_conflict_kept_both_versions"] = True
            keys("ctrl+z")
            wait("Undo returns Notes.txt", lambda: row(GUIDE) and row(NOTES))

            # Extract over a folder that already holds both files.
            open_next(trip)
            wait("the Field trip folder in focus", lambda: state(trip.name) and row("Field trip"))
            press("the Extract menu", "Extract")
            press("the Extract All command", "Extract all…", "Extract All…")
            steps["folder_picker_button"] = choose_folder(destination)
            record("14-extract-options", "Continue…")
            press("the extraction form's Continue button", "Continue…")
            wait("the extraction confirmation", lambda: (
                active_helper(process, helper) and shown("Extract archive entries")
            ))
            time.sleep(0.6)
            keys("Return")
            steps["extraction_conflict"] = record("15-extract-conflicts", "2 items already exist")
            folder = destination / "Field trip"
            assert {path.name: path.read_bytes() for path in folder.iterdir()} == existing
            press("Keep both for every item", "Keep both")
            press("the enabled Extract button of the list", "Extract")
            wait("both extracted copies", lambda: len(list(folder.iterdir())) == 2 * len(CONTENTS))
            record("16-extraction-kept-both", "Extraction complete", helper)
            found = {path.name: path.read_bytes() for path in folder.iterdir()}
            assert all(found.pop(name) == payload for name, payload in existing.items()), found
            assert sorted(found.values()) == sorted(CONTENTS.values()), found
            steps["extraction_kept_both"] = sorted(found)
            keys("Return")
            wait("workspace focus after the extraction report", lambda: (
                state(trip.name) if not active_helper(process, helper) else None
            ))

            # The report names neither password.
            open_next(locked)
            steps["password_question"] = record("17-password-prompt", "Enter the password for", helper, caret=True)
            type_text("not-this-one")
            keys("Return")
            steps["password_retry"] = record("18-wrong-password-retry", "The password is not correct", helper, caret=True)
            assert not state(locked.name), "The archive opened with a wrong password"
            type_text("password")
            keys("Return")
            wait("the encrypted archive in focus", lambda: (
                state(locked.name) if not active_helper(process, helper) else None
            ))
            capture(output, "19-encrypted-archive")
            report["frames"].append("19-encrypted-archive")
            assert locked.read_bytes() == locked_bytes
            steps["encrypted_archive_opened_after_retry"] = True
            report["status"] = "passed"
        except Exception as error:
            report["reason"] = str(error)
            report["visible_windows"] = window_state(trace)
            report["accessible_windows"] = [
                [app.name, node.getRoleName(), node.name]
                for app in desktop for node in walk(app)
                if node.getRoleName() in ("file chooser", "dialog", "frame") and node.name
            ]
            report["open_choosers"] = [
                [node.getRoleName(), node.name] for title in (open_title, folder_title)
                for _, dialog in chooser_nodes(title) for node in walk(dialog) if node.name
            ][:80]
            capture(output, "failure")
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") in ("arcforge-test", "arcforge-plasma")
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
