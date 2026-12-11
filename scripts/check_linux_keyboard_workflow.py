"""Replay the primary archive workflow with only the keyboard on Linux.

Run it through run_linux_desktop_replay.sh, which starts an Openbox X11,
GNOME Shell Wayland or Plasma Wayland session. XTEST key events reach the
application through the X server or the nested compositor. AT-SPI, the
X11 window manager or the Wayland client trace observe each step. The
driver sends no pointer input.
"""

import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_close import active_helper
from check_wayland_archive_go import editor_values, find, keys, wait, walk
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool
from linux_accessibility_audit import audit


ARCHIVE = "Desktop smoke.zip"
GUIDE = "Guide.txt"
NOTES = "Notes.txt"
RENAMED = "Renamed notes.txt"
# at-spi2-core 2.60 (Ubuntu 26.04) names the GTK 4 button role "button".
BUTTONS = ("push button", "button")
HEADERS = ("column header", "table column header", "row header")
CONTENTS = {GUIDE: b"ArcForge native desktop smoke test.\n", NOTES: b"Rename this entry from the keyboard.\n"}


def run(application, output, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    wayland = session != "x11"
    is_plasma = session == "plasma"
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    home.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light",
        "window": {"width": 1040, "height": 700},
        "pane_sizes": {"favorites": 180, "inspector": 300},
    }) + "\n")
    fixture_parent = output if is_plasma else output / "Archive fixtures"
    fixture_parent.mkdir(exist_ok=True)
    if not is_plasma:
        # The GTK chooser opens the fixture folder from its first bookmark.
        config = Path(os.environ["XDG_CONFIG_HOME"])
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
    trace = output / ("wayland-client.log" if wayland else "application.log")
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable)}
    if wayland:
        env["WAYLAND_DEBUG"] = "client"
        env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "session": session, "desktop": env.get("XDG_CURRENT_DESKTOP"),
              "platform": platform.platform(), "input": "XTEST keyboard events only",
              "status": "failed", "steps": [], "frames": []}
    trees = []
    # Contract misses are recorded and fail the run after the last step, so
    # one miss still leaves the later frames and trees as evidence.
    findings = report["contract_findings"] = []

    # Record the focus events a screen reader such as Orca would follow.
    focus_events = report["focus_events"] = []
    try:
        from gi.repository import Atspi, GLib

        def on_focus(event):
            try:
                if event.type.startswith("object:state-changed:focused") and not event.detail1:
                    return
                focus_events.append({"event": event.type, "role": event.source.get_role_name(),
                                     "name": event.source.get_name()})
            except Exception:
                pass

        focus_listener = Atspi.EventListener.new(on_focus)
        focus_listener.register("object:state-changed:focused")
        focus_listener.register("object:active-descendant-changed")

        def pump_events():
            context = GLib.MainContext.default()
            while context.iteration(False):
                pass
    except Exception as error:
        report["focus_event_error"] = f"{type(error).__name__}: {error}"

        def pump_events():
            pass

    def press(*chords):
        report["steps"].append({"keys": chords})
        keys(*chords)

    def type_text(value, label):
        report["steps"].append({"type": label})
        xdotool("type", "--clearmodifiers", "--delay", "18", str(value))

    def workspace():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def state(archive=None, *, staged=False):
        """The ArcForge window with this title, when it has keyboard focus."""
        title = "ArcForge"
        if archive is not None:
            title = f"{'*' if staged else ''}{archive} — ArcForge"
        if wayland:
            window = window_state(trace).get(title)
            return window if window and window["keyboard_focus"] else None
        try:
            active = xdotool("getactivewindow")
            if xdotool("getwindowpid", active) != str(process.pid):
                return None
            name = xdotool("getwindowname", active)
        except subprocess.CalledProcessError:
            return None
        return {"surface": active, "keyboard_focus": True} if name == title else None

    def row(name):
        app = workspace()
        return find(app, name, "table row") if app else None

    def row_starting(prefix):
        app = workspace()
        if not app:
            return None
        return next((node for node in walk(app) if node.getRoleName() == "table row"
                     and node.name.startswith(prefix)), None)

    def selected(name):
        entry = row(name)
        return bool(entry and entry.getState().contains(pyatspi.STATE_SELECTED))

    def focused_rows():
        app = workspace()
        if not app:
            return []
        return [node.name for node in walk(app) if node.getRoleName() == "table row"
                and node.getState().contains(pyatspi.STATE_FOCUSED)]

    def browse(key, name, other):
        """Move the selection and check that the accessibility focus follows it."""
        pump_events()
        first_event = len(focus_events)
        press(key)
        wait(f"{name} selected", lambda: selected(name) and not selected(other))
        until = time.monotonic() + 4
        while not (focused := focused_rows() == [name]) and time.monotonic() < until:
            pump_events()
            time.sleep(0.10)
        pump_events()
        events = [event for event in focus_events[first_event:] if event["role"] == "table row"]
        report.setdefault("row_focus", []).append({
            "key": key, "selected": name, "focused_rows": focused_rows(),
            "row_focus_events": events,
        })
        if not focused:
            findings.append(f"after {key} the selected row {name} did not take the accessibility focus; "
                            f"focused rows: {focused_rows()}")

    def focused_nodes():
        app = workspace()
        nodes = []
        for node in walk(app) if app else ():
            try:
                if node.getState().contains(pyatspi.STATE_FOCUSED):
                    nodes.append([node.getRoleName(), node.name])
            except (RuntimeError, LookupError):
                continue
        return nodes

    def list_stop(nodes):
        """The list's Tab stop: its pane, or the selected row it reports as active descendant."""
        return any(role == "table row" or (name == "Archive contents" and role not in HEADERS)
                   for role, name in nodes)

    def tab_trail(limit=60):
        """Walk the whole Tab order from the list back to it (#703)."""
        trail = report["tab_trail"] = {"start": focused_nodes(), "stops": []}
        stops = trail["stops"]
        for _ in range(limit):
            pump_events()
            first = len(focus_events)
            before = focused_nodes()
            press("Tab")
            until = time.monotonic() + 2
            while (nodes := focused_nodes()) == before and time.monotonic() < until:
                pump_events()
                time.sleep(0.10)
            time.sleep(0.15)
            pump_events()
            nodes = focused_nodes()
            stops.append({"focused": nodes, "events": [[event["event"].split(":")[-1], event["role"], event["name"]]
                                                       for event in focus_events[first:]]})
            if list_stop(nodes):
                break
        before_list = stops[-2]["focused"] if len(stops) > 1 else []
        trail["checks"] = checks = {
            "started_in_list": list_stop(trail["start"]),
            "first_tab_leaves_list": bool(stops) and not list_stop(stops[0]["focused"]),
            "returned_to_list": bool(stops) and list_stop(stops[-1]["focused"]),
            "list_stops": sum(list_stop(stop["focused"]) for stop in stops),
            "list_follows_archive_name": any(role in BUTTONS and name == ARCHIVE for role, name in before_list),
            "row_stops": [stop["focused"] for stop in stops[:-1] if any(role == "table row" for role, _ in stop["focused"])],
            "header_stops": [stop["focused"] for stop in stops if any(role in HEADERS for role, _ in stop["focused"])],
            "list_focus": stops[-1]["focused"] if stops else [],
        }
        for name in ("started_in_list", "first_tab_leaves_list", "returned_to_list", "list_follows_archive_name"):
            if not checks[name]:
                findings.append(f"Tab trail: {name} failed; stops: {[stop['focused'] for stop in stops]}")
        if checks["row_stops"] or checks["header_stops"] or checks["list_stops"] != 1:
            findings.append(f"Tab trail: rows or headers are Tab stops: {checks}")

    def focused_editor():
        app = workspace()
        values = list(editor_values(app, focused_only=True)) if app else []
        return values[0] if values else None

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

    def showing(root, roles, prefix):
        """A shown node of one of these roles whose name starts with this text."""
        if root is None:
            return False
        roles = (roles,) if isinstance(roles, str) else roles
        return any(node.getRoleName() in roles and node.name.startswith(prefix)
                   and node.getState().contains(pyatspi.STATE_SHOWING) for node in walk(root))

    def scene(name, words, accessible):
        """Wait until AT-SPI shows the scene, or Tesseract reads its words.

        Tesseract misreads a highlighted menu item or a heading over the
        list behind it now and then; the accessibility tree is exact.
        """
        image = output / "last-frame.png"
        until = time.monotonic() + 22
        text = ""
        while time.monotonic() < until:
            try:
                if accessible():
                    report.setdefault("scene_evidence", {})[name] = "AT-SPI"
                    return
            except (LookupError, RuntimeError):
                pass
            subprocess.run(["import", "-window", "root", str(image)], check=True, timeout=6)
            text = " ".join(subprocess.check_output(
                ["tesseract", str(image), "stdout", "--psm", "11"],
                text=True, stderr=subprocess.DEVNULL, timeout=8,
            ).casefold().split())
            if all(word in text for word in words):
                report.setdefault("scene_evidence", {})[name] = "OCR"
                return
            time.sleep(0.12)
        report["last_text"] = text
        raise AssertionError(f"Missing expected scene {name!r}: wanted {words}")

    def chooser_has_x11_focus():
        dialog = chooser(save_title, whole_app=True)
        try:
            active = xdotool("getactivewindow")
            return dialog is not None and xdotool("getwindowpid", active) == str(dialog.get_process_id())
        except subprocess.CalledProcessError:
            return False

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

    def record_tree(scope, root):
        """Record the interactive accessibility nodes shown at this step."""
        try:
            if root is None:
                raise LookupError("no accessible root")
            trees.append(audit(scope, root))
        except Exception as error:  # Findings never stop the replay.
            trees.append({"scope": scope, "error": f"{type(error).__name__}: {error}"})

    def mark(name, *, settle=True):
        if settle:
            capture(output, name)
        else:
            # A focused text field blinks its caret, so the frame never settles.
            subprocess.run(["import", "-window", "root", str(output / f"{name}.png")], check=True, timeout=8)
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
            # KDE's folder-only portal presents an expandable directory tree.
            # Qt exposes the current tree row outside the dialog's AT-SPI
            # subtree, so observe the whole portal application.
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
        try:
            empty = wait("focused empty workspace", lambda: state() and workspace() and state())
            mark("00-fresh-start")

            # Open
            press("ctrl+o")
            wait("the native Open archive chooser", lambda: chooser(open_title))
            mark("01-system-open")
            enter_path(fixture, "original ZIP path", open_title)
            opened = wait("both archive rows with keyboard focus", lambda: (
                state(ARCHIVE) if row(GUIDE) and row(NOTES) else None
            ))
            assert opened["surface"] == empty["surface"], "Open replaced the workspace window"

            # Browse
            browse("Down", GUIDE, NOTES)
            browse("Down", NOTES, GUIDE)
            browse("Up", GUIDE, NOTES)
            mark("02-keyboard-browse")
            record_tree("main window with the Inspector", workspace())
            tab_trail()

            # Search
            press("ctrl+f")
            wait("archive search entry has focus", lambda: focused_editor() == "")
            type_text("notes", "archive search")

            def search_is_filtered():
                return focused_editor() == "notes" and row(NOTES) and not row(GUIDE)

            wait("focused archive search and the filtered Notes.txt row", search_is_filtered)
            mark("03-search", settle=False)
            assert search_is_filtered(), "Search text, focus, or results changed during capture"
            press("ctrl+a", "BackSpace")
            wait("both rows restored after clearing search", lambda: row(GUIDE) and row(NOTES))
            press("Escape")
            wait("search entry released keyboard focus", lambda: focused_editor() is None)

            # Rename
            for _ in range(3):
                if selected(NOTES) and not selected(GUIDE):
                    break
                previous = selected(GUIDE), selected(NOTES)
                press("Down")
                wait("a changed archive row selection", lambda: (selected(GUIDE), selected(NOTES)) != previous)
            assert selected(NOTES) and not selected(GUIDE), "Expected only Notes.txt before renaming"
            press("F2")
            wait("the focused Notes.txt rename editor", lambda: focused_editor() == NOTES)
            # The editor selects the stem, so typing replaces Notes and keeps .txt.
            type_text("Renamed notes", "new name stem")
            wait("the Renamed notes.txt draft", lambda: focused_editor() == RENAMED)
            assert row(NOTES) and not row_starting(RENAMED), "The draft staged a rename before Return"
            mark("04-rename-draft", settle=False)
            press("Return")
            staged = wait("the staged rename in the archive view", lambda: (
                state(ARCHIVE, staged=True) if focused_editor() is None
                and not row(NOTES) and row_starting(RENAMED) else None
            ))
            report["staged_row_name"] = row_starting(RENAMED).name
            assert row_starting(RENAMED).getState().contains(pyatspi.STATE_SELECTED), "Renamed row lost selection"
            assert staged["surface"] == opened["surface"]
            assert fixture.read_bytes() == original
            mark("05-staged-rename")

            # Save As a copy
            press("ctrl+shift+s")
            wait("the native Save As chooser", lambda: chooser(save_title))
            if wayland:
                mark("06-system-save-as")
                activate(lambda: chooser(save_title), {"save"})
            else:
                # The X11 GTK dialog focuses the prefilled name field, which
                # reports no named focus; Return is the dialog's default Save.
                wait("the proposed copy name in the GTK Save As field", lambda: (
                    (dialog := chooser(save_title)) and target.name in tuple(editor_values(dialog))
                ))
                wait("the Save As dialog with X11 keyboard focus", chooser_has_x11_focus)
                mark("06-system-save-as")
                press("Return")
            saved = wait("the saved copy open and focused", lambda: target.is_file() and state(target.name))
            assert saved["surface"] == opened["surface"]
            with zipfile.ZipFile(target) as copy:
                assert sorted(copy.namelist()) == [GUIDE, RENAMED], copy.namelist()
                assert copy.testzip() is None
                assert copy.read(GUIDE) == CONTENTS[GUIDE]
                assert copy.read(RENAMED) == CONTENTS[NOTES]
            assert fixture.read_bytes() == original
            saved_bytes = target.read_bytes()
            wait("the renamed row in the saved copy", lambda: row(RENAMED) and row(GUIDE))
            mark("07-saved-copy")

            # Extract All from the File menu
            press("alt+f")
            scene("File menu", ("open archive", "extract"),
                  lambda: showing(workspace(), "menu item", "Open archive"))
            activate(workspace, {"extract"}, navigation="Down", confirmation="Right")
            scene("Extract submenu", ("extract all",),
                  lambda: showing(workspace(), "menu item", "Extract all"))
            mark("08-file-extract-menu")
            record_tree("File menu with the Extract submenu", workspace())
            activate(workspace, {"extract all"}, navigation="Down")
            wait("the native extraction folder chooser", lambda: chooser(folder_title))
            mark("09-extraction-chooser")
            enter_path(destination, "extraction destination path", folder_title)
            wait("Continue available in the extraction options", lambda: (
                state(target.name) and any(
                    node.name.rstrip(".…").casefold() == "continue"
                    for node in walk(workspace())
                )
            ))
            focus_choice(workspace, {"continue"})
            mark("10-extraction-options")
            record_tree("drawn Extract window", workspace())
            press("Return")
            wait("the native metadata confirmation helper", gtk_alert)
            scene("Native Extract confirmation", ("extract archive entries",),
                  lambda: showing(gtk_alert(), BUTTONS, "Review Metadata"))
            mark("11-native-extract-confirmation")
            record_tree("native Extract confirmation (GTK helper)", gtk_alert())
            activate(gtk_alert, {"extract"})
            def extracted():
                found = {path.relative_to(destination).as_posix(): path
                         for path in destination.rglob("*") if path.is_file() and not path.is_symlink()}
                names = {Path(relative).name for relative in found}
                return found if names == {GUIDE, RENAMED} and len(found) == 2 else None

            layout = wait("selected folder contains both extracted files", extracted)
            report["extracted_paths"] = sorted(layout)
            assert len({Path(relative).parent for relative in layout}) == 1, layout
            written = {path.name: path for path in layout.values()}
            assert written[GUIDE].read_bytes() == CONTENTS[GUIDE]
            assert written[RENAMED].read_bytes() == CONTENTS[NOTES]
            wait("the native extraction report helper", gtk_alert)
            scene("Extraction report", ("extraction complete",),
                  lambda: showing(gtk_alert(), BUTTONS, "Copy Destination"))
            mark("12-extraction-complete")
            record_tree("native extraction report (GTK helper)", gtk_alert())
            activate(gtk_alert, {"done"})
            wait("same archive focused after closing the extraction report", lambda: state(target.name))

            # Close
            press("ctrl+w")
            closed = wait("empty workspace with the archive closed", lambda: (
                state() if not row(GUIDE) else None
            ))
            assert closed["surface"] == opened["surface"]
            assert extracted() == layout, "Files in the destination changed after extraction"
            assert fixture.read_bytes() == original and target.read_bytes() == saved_bytes
            mark("13-closed")
            report.update(status="passed", source_unchanged=True, saved_copy_verified=True,
                          saved_entries=[GUIDE, RENAMED],
                          extracted_verified_bytes=sum(len(value) for value in CONTENTS.values()),
                          archive_closed=True, pointer_events=0)

            # Settings, after the workflow passed: a failure here is a finding.
            try:
                def settings_frame():
                    # Settings is a second window, which can be its own
                    # AT-SPI application root.
                    for app in desktop:
                        try:
                            if app.name != "arcforge" and app.get_process_id() != process.pid:
                                continue
                            for node in app:
                                # The window may carry no name; its Settings
                                # tab list (General, Toolbar) identifies it.
                                if node.getRoleName() in ("frame", "window") and (
                                        "settings" in node.name.casefold()
                                        or find(node, "Settings", "page tab list")):
                                    return node
                        except (LookupError, RuntimeError):
                            continue
                    return None

                press("ctrl+comma")
                record_tree("Settings window", wait("the Settings window", settings_frame))
                mark("14-settings")
                press("Escape")
                try:
                    wait("Settings closed with Escape", lambda: settings_frame() is None)
                except AssertionError:
                    press("ctrl+w")
                    wait("Settings closed with Ctrl+W", lambda: settings_frame() is None)
                report["settings_closed"] = True
            except Exception as error:
                report["settings_audit_error"] = f"{type(error).__name__}: {error}"
                roots = []
                for app in desktop:
                    try:
                        roots.append({"application": app.name, "pid": app.get_process_id(),
                                      "children": [[node.getRoleName(), node.name] for node in app]})
                    except (LookupError, RuntimeError):
                        continue
                report["settings_accessible_roots"] = roots
            if findings:
                report["status"] = "failed"
                raise AssertionError(f"contract findings: {findings}")
        except Exception as error:
            report["reason"] = f"{type(error).__name__}: {error}"
            report["focus_by_application"] = {
                app.name: names for app in desktop if (names := focused_names(app))
            }
            if wayland:
                report["visible_windows"] = window_state(trace)
            else:
                try:
                    active = xdotool("getactivewindow")
                    report["x11_active_window"] = [xdotool("getwindowname", active),
                                                   xdotool("getwindowpid", active)]
                except subprocess.CalledProcessError as failure:
                    report["x11_active_window"] = str(failure)
            try:
                mark("failure", settle=False)
            except Exception:
                pass
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
            (output / "accessibility-tree.json").write_text(json.dumps({
                "source_commit": source, "session": session,
                "findings": sum(len(tree.get("findings", [])) for tree in trees),
                "scopes": trees,
            }, indent=2, ensure_ascii=False) + "\n")
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted", "Run only on a disposable hosted runner"
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") in ("x11", "gnome", "plasma")
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
