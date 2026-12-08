"""Replay the primary archive workflow using only keyboard input on Wayland."""

import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_close import Observation, active_helper
from check_wayland_archive_go import editor_values, find, keys, wait, walk
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool


ARCHIVE = "Desktop smoke.zip"
GUIDE = "Guide.txt"
NOTES = "Notes.txt"
CONTENTS = {GUIDE: b"ArcForge native desktop smoke test.\n", NOTES: b"Remove this staged entry.\n"}


def run(application, output, source):
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    home.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light",
        "window": {"width": 1040, "height": 700},
        "pane_sizes": {"favorites": 180, "inspector": 300},
    }) + "\n")
    is_plasma = os.environ["XDG_CURRENT_DESKTOP"] == "KDE"
    fixture_parent = output if is_plasma else output / "Archive fixtures"
    fixture_parent.mkdir(exist_ok=True)
    if not is_plasma:
        config = Path(os.environ["XDG_CONFIG_HOME"]).resolve()
        assert config == output.parent.resolve() / "config", "Use only the disposable chooser profile"
        bookmarks = config / "gtk-3.0" / "bookmarks"
        bookmarks.parent.mkdir(exist_ok=True)
        bookmarks.write_text(f"{fixture_parent.resolve().as_uri()} Archive fixtures\n")
    fixture = fixture_parent / ARCHIVE
    with zipfile.ZipFile(fixture, "x") as archive:
        for name, payload in CONTENTS.items():
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), payload)
    original = fixture.read_bytes()
    target = fixture.with_name("Desktop smoke edited.zip")
    destination = fixture_parent / "Extracted"
    destination.mkdir()
    trace = output / "wayland-client.log"
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "desktop": env["XDG_CURRENT_DESKTOP"],
              "platform": platform.platform(), "status": "failed", "steps": [], "frames": []}

    def press(*chords):
        report["steps"].append({"keys": chords})
        keys(*chords)

    def type_text(value, label):
        report["steps"].append({"type": label})
        xdotool("type", "--clearmodifiers", "--delay", "18", str(value))

    def workspace():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def state(archive=None, *, staged=False):
        title = "ArcForge"
        if archive is not None:
            prefix = "*" if staged else ""
            title = f"{prefix}{archive} — ArcForge"
        window = window_state(trace).get(title)
        return window if window and window["keyboard_focus"] else None

    def row(name):
        app = workspace()
        return find(app, name, "table row") if app else None

    def selected(name):
        entry = row(name)
        return bool(entry and entry.getState().contains(pyatspi.STATE_SELECTED))

    def chooser(title, *, whole_app=False):
        for app in desktop:
            if ("kde" if is_plasma else "gtk") not in app.name.casefold():
                continue
            for node in walk(app):
                if (node.getRoleName() in ("file chooser", "dialog", "frame") and node.name
                        and title(node.name.casefold()) and node.getState().contains(pyatspi.STATE_SHOWING)):
                    return app if whole_app else node
        return None

    def focused_names(root):
        if not root:
            return []
        return [node.name for node in walk(root) if node.name
                and node.getState().contains(pyatspi.STATE_FOCUSED)]

    def gtk_alert():
        helper_pid = active_helper(process, "arcforge-alert-gtk")
        if not helper_pid:
            return None
        applications = list(desktop)
        owner = next((app for app in applications if app.get_process_id() == helper_pid), None)
        if owner is not None:
            return owner
        # The hosted Plasma tree can expose the GTK application ID in place
        # of its helper PID. The main workspace is the separate arcforge root.
        return next((app for app in applications if app.name == "org.stokaro.arcforge"), None)

    def focus_choice(scope, choices, *, navigation="Tab", maximum=30):
        for _ in range(maximum):
            current = focused_names(scope())
            if any(name.rstrip(".…").casefold() in choices for name in current):
                return
            press(navigation)
            # Keyboard focus events arrive after the compositor processes the key.
            deadline = time.monotonic() + 0.30
            while time.monotonic() < deadline and focused_names(scope()) == current:
                time.sleep(0.025)
        raise AssertionError(f"Could not reach {choices} using {navigation}; focused: {focused_names(scope())}")

    def activate(scope, choices, *, navigation="Tab", confirmation="Return", maximum=30):
        focus_choice(scope, choices, navigation=navigation, maximum=maximum)
        press(confirmation)

    def mark(name):
        capture(output, name)
        report["frames"].append(name)

    def choose_gtk_row(path, label, title):
        # Open the first fixture bookmark through GTK's keyboard shortcut.
        press("alt+1")

        def listed_file():
            dialog = chooser(title)
            return find(dialog, path.name) if dialog else None

        def file_ancestor(role_names):
            node = listed_file()
            while node and node.getRoleName() not in role_names:
                node = node.parent
            return node

        list_roles = ("table", "tree table", "tree", "list")
        wait(f"the GTK file list contains {label}", listed_file)

        def in_file_list():
            node = file_ancestor(list_roles)
            return bool(node and any(
                child.getState().contains(pyatspi.STATE_FOCUSED) for child in walk(node)
            ))

        def path_selected():
            node = listed_file()
            while node and node.getRoleName() not in list_roles:
                if node.getState().contains(pyatspi.STATE_SELECTED):
                    return True
                node = node.parent
            return False

        for _ in range(24):
            if in_file_list():
                break
            press("Tab")
            time.sleep(0.10)
        assert in_file_list(), "GTK chooser file list did not gain focus"
        for _ in range(4):
            if path_selected():
                break
            press("Down")
            time.sleep(0.10)
        assert path_selected(), f"GTK chooser did not select {label}"
        activate(lambda: chooser(title), {"open", "select"})

    def enter_path(path, label, title):
        if not is_plasma:
            choose_gtk_row(path, label, title)
            return

        def focused_values():
            dialog = chooser(title)
            return tuple(editor_values(dialog, focused_only=True)) if dialog else ()

        if title is folder_title:
            # KDE's folder-only portal presents an expandable directory tree,
            # while the file-open dialog exposes a separate Name entry.
            # Qt exposes the current tree row outside the dialog's AT-SPI
            # subtree. Keep observing the portal application that owns it.
            portal = lambda: chooser(title, whole_app=True)
            wait("the archive's parent focused in the KDE directory tree",
                 lambda: fixture_parent.name in focused_names(portal()))
            press("Right")
            wait("the destination appears under the expanded directory",
                 lambda: portal() and find(portal(), path.name))
            for _ in range(8):
                if path.name in focused_names(portal()):
                    break
                press("Down")
                time.sleep(0.10)
            assert path.name in focused_names(portal()), f"KDE did not focus {label}"
            activate(portal, {"ok"})
            return

        press("alt+n")
        type_text(path, label)
        wait(f"the native chooser path field contains {label}", lambda: str(path) in focused_values())
        press("Return")

    open_title = lambda title: title == "open archive"
    save_title = lambda title: title.startswith("save ") and title.endswith(" as")
    folder_title = lambda title: "folder for extraction" in title

    with trace.open("wb") as stream:
        process = subprocess.Popen([application], env=env, stdout=stream, stderr=subprocess.STDOUT)
        screen = Observation(process, output, report)
        try:
            wait("focused empty workspace", lambda: state() and workspace())
            mark("00-fresh-start")
            press("ctrl+o")
            wait("the native Open archive chooser", lambda: chooser(open_title))
            mark("01-system-open")
            enter_path(fixture, "original ZIP path", open_title)
            opened = wait("both archive rows with keyboard focus", lambda: (
                state(ARCHIVE) if row(GUIDE) and row(NOTES) else None
            ))
            press("Down")
            wait("Guide.txt selected", lambda: selected(GUIDE) and not selected(NOTES))
            press("Down")
            wait("Notes.txt selected", lambda: selected(NOTES) and not selected(GUIDE))
            press("Up")
            wait("Guide.txt reselected", lambda: selected(GUIDE) and not selected(NOTES))
            mark("02-keyboard-browse")

            press("ctrl+f")
            wait("archive search entry has focus", lambda: "" in tuple(editor_values(workspace(), focused_only=True)))
            type_text("notes", "archive search")
            def search_is_filtered():
                return ("notes" in tuple(editor_values(workspace(), focused_only=True))
                        and row(NOTES) and not row(GUIDE))

            wait("focused archive search and the filtered Notes.txt row", search_is_filtered)
            # The focused input caret blinks. Verify the observable search
            # state on both sides of one original compositor frame.
            search_frame = output / "03-search.png"
            subprocess.run(["import", "-window", "root", str(search_frame)], check=True, timeout=8)
            assert search_is_filtered(), "Search text, focus, or results changed during capture"
            report["frames"].append("03-search")
            press("ctrl+a", "BackSpace")
            wait("both rows restored after clearing search", lambda: row(GUIDE) and row(NOTES))
            press("Escape")
            wait("search entry released keyboard focus", lambda: not list(editor_values(workspace(), focused_only=True)))
            for _ in range(2):
                if selected(NOTES):
                    break
                previous = selected(GUIDE), selected(NOTES)
                press("Down")
                wait("a changed archive row selection", lambda: (selected(GUIDE), selected(NOTES)) != previous)
            assert selected(NOTES) and not selected(GUIDE), "Expected only Notes.txt before deleting"
            press("Delete")
            wait("deletion staged in the archive view", lambda: (
                state(ARCHIVE, staged=True) and row(GUIDE) and not row(NOTES)
            ))
            assert fixture.read_bytes() == original
            mark("04-staged-edit")

            press("ctrl+shift+s")
            wait("the native Save As chooser", lambda: chooser(save_title))
            mark("05-save-as-before-cancel")
            if is_plasma:
                press("Escape")
            else:
                activate(lambda: chooser(save_title), {"cancel"}, navigation="shift+Tab")
            cancelled = wait("archive focus and staged edit after cancelling Save As", lambda: (
                state(ARCHIVE, staged=True) if not row(NOTES) and not chooser(save_title) else None
            ))
            assert cancelled["surface"] == opened["surface"]
            assert fixture.read_bytes() == original and not target.exists()
            press("ctrl+shift+s")
            wait("the native Save As chooser on retry", lambda: chooser(save_title))
            mark("05-system-save-as-retry")
            activate(lambda: chooser(save_title), {"save"})
            saved = wait("the saved copy open and focused", lambda: target.is_file() and state(target.name))
            assert saved["surface"] == opened["surface"]
            with zipfile.ZipFile(target) as copy:
                assert copy.namelist() == [GUIDE] and copy.testzip() is None
                assert copy.read(GUIDE) == CONTENTS[GUIDE]
            saved_bytes = target.read_bytes()
            mark("06-saved-copy")

            press("alt+f")
            screen.wait("File menu", ("open archive", "extract"))
            activate(workspace, {"extract"}, navigation="Down", confirmation="Right")
            screen.wait("Extract submenu", ("extract all",))
            activate(workspace, {"extract all"}, navigation="Down")
            wait("the native extraction folder chooser", lambda: chooser(folder_title))
            mark("07-extraction-chooser")
            enter_path(destination, "extraction destination path", folder_title)
            wait("Continue available in the extraction options", lambda: (
                state(target.name) and any(
                    node.name.rstrip(".…").casefold() == "continue"
                    for node in walk(workspace())
                )
            ))
            focus_choice(workspace, {"continue"})
            before = focused_names(workspace())
            press("ctrl+o")
            # Leave time for an asynchronous portal response while observing the
            # same focused workspace and the absence of an Open chooser.
            until = time.monotonic() + 0.75
            while time.monotonic() < until:
                active = state(target.name)
                assert active and active["surface"] == opened["surface"], (
                    "Ctrl+O interrupted Extraction Options"
                )
                assert focused_names(workspace()) == before, "Ctrl+O moved focus off Continue"
                assert not chooser(open_title), "Ctrl+O opened a second system chooser"
                time.sleep(0.06)
            report["open_shortcut_blocked_during_extraction_options"] = True
            mark("08-extraction-options")
            press("Return")
            wait("the native metadata confirmation helper", gtk_alert)
            screen.wait("Native Extract confirmation", ("extract archive entries",))
            mark("09-native-extract-confirmation")
            activate(gtk_alert, {"extract"})
            written = destination / GUIDE
            wait("selected folder contains the exact extracted file", lambda: (
                written.is_file() and not written.is_symlink() and written.read_bytes() == CONTENTS[GUIDE]
            ))
            wait("the native extraction report helper", gtk_alert)
            screen.wait("Extraction report", ("extraction complete",))
            mark("10-extraction-complete")
            activate(gtk_alert, {"done"})
            wait("same archive focused after closing the extraction report", lambda: state(target.name))
            press("ctrl+w")
            closed = wait("empty workspace with the archive closed", lambda: (
                state() if not row(GUIDE) else None
            ))
            assert closed["surface"] == opened["surface"]
            assert list(destination.iterdir()) == [written]
            assert written.is_file() and not written.is_symlink() and written.read_bytes() == CONTENTS[GUIDE]
            assert fixture.read_bytes() == original and target.read_bytes() == saved_bytes
            mark("11-closed")
            report.update(status="passed", source_unchanged=True, saved_copy_verified=True,
                          extracted_verified_bytes=len(CONTENTS[GUIDE]), archive_closed=True)
        except Exception as error:
            report["reason"] = str(error)
            report["focus_by_application"] = {
                app.name: names for app in desktop if (names := focused_names(app))
            }
            report["focused"] = [
                name for names in report["focus_by_application"].values() for name in names
            ]
            report["visible_windows"] = window_state(trace)
            mark("failure")
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") in ("arcforge-test", "arcforge-plasma")
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
