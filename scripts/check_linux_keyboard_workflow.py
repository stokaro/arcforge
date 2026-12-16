"""Replay the primary archive workflow from the keyboard on Linux.

Run it through run_linux_desktop_replay.sh, which starts an Openbox X11,
GNOME Shell Wayland or Plasma Wayland session. XTEST key events reach the
application through the X server or the nested compositor. AT-SPI, the
X11 window manager or the Wayland client trace observe each step.

The workflow itself uses keys only. Between its steps the replay also checks
what a screen reader or a mouse starts: AT-SPI focus requests on an archive
row, a menu heading and a toolbar button, and pointer clicks on a row and on a
Files folder, which must take the keyboard from another pane. It also presses
keys with Alt, Ctrl+Alt or Super that must do nothing.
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

import pyatspi

from check_wayland_archive_close import active_helper
from check_wayland_archive_go import editor_values, find, keys, wait, walk
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool
from linux_accessibility_audit import INTERACTIVE, audit, describe
from linux_menu_bar import go_round_trip, menu_bar


ARCHIVE = "Desktop smoke.zip"
GUIDE = "Guide.txt"
NOTES = "Notes.txt"
RENAMED = "Renamed notes.txt"
# at-spi2-core 2.60 (Ubuntu 26.04) names the GTK 4 button role "button".
BUTTONS = ("push button", "button")
HEADERS = ("column header", "table column header", "row header")
DESKTOPS = os.environ.get("XDG_CURRENT_DESKTOP", "")
HEADINGS = [name for _, name in menu_bar(DESKTOPS)]
# The Files pane lists HOME: a folder without archives, a folder with one, and
# an archive beside them.
EMPTY_FOLDER = "Empty shelf"
FOLDER = "Replay shelf"
FILES_ARCHIVE = "Files pane.zip"
FILES_ENTRY = "From Files.txt"
FILES_FOLDER = "Papers"
FILES_INNER = "Inside.txt"
FOOTER = ["Unpin Folder", "Rename Pinned Folder", "Move Location Up", "Move Location Down"]
LAST_ARCHIVE = "Side archive.zip"
SHORTCUT = re.compile(r" (?:(?:Ctrl|Shift|Alt)\+.+|F\d+|Space|Delete)$")
# xdotool on Ubuntu 26.04 finds the function keys on a level of the keymap that
# needs Alt, and sends Alt+F2 for F2. The X key code has no level.
FUNCTION_KEYS = {"F2": "68", "F10": "76"}
# A place on the outer screen beside the ArcForge window of both Wayland desktops.
BESIDE = 1430, 450
POINTER = re.compile(r"wl_pointer[@#]\d+\.enter\(\d+, wl_surface[@#](\d+), (-?[\d.]+), (-?[\d.]+)\)")
MODIFIERS = re.compile(r"wl_keyboard[@#]\d+\.modifiers\(\d+, (\d+), ")
# Keys that ArcForge must leave alone (#729): the Linux input event code and the
# modifier bits, where Control is 4, Alt is 8 and Super is 64.
UNUSED_KEYS = {
    "alt+F2": (60, 8), "alt+Delete": (111, 8), "super+F2": (60, 64), "super+Delete": (111, 64),
    "ctrl+alt+s": (31, 12), "alt+Return": (28, 8),
}
CONTENTS = {GUIDE: b"ArcForge native desktop smoke test.\n", NOTES: b"Rename this entry from the keyboard.\n"}


def run(application, output, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    wayland = session != "x11"
    is_plasma = session == "plasma"
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    (home / EMPTY_FOLDER).mkdir(parents=True)
    (home / FOLDER).mkdir()
    for path in (home / FOLDER / FILES_ARCHIVE, home / LAST_ARCHIVE):
        with zipfile.ZipFile(path, "x") as archive:
            for name in (FILES_ENTRY, f"{FILES_FOLDER}/{FILES_INNER}"):
                archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), b"Opened from the Files pane.\n")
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
              "platform": platform.platform(),
              "input": "XTEST keyboard events; AT-SPI focus requests and pointer clicks where a step says so",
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
        keys(*("+".join(FUNCTION_KEYS.get(key, key) for key in chord.split("+")) for chord in chords))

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
        names = [[name for _, name in stop["focused"]] for stop in stops]
        tree = [index for index, stop in enumerate(stops) if any(role == "tree item" for role, _ in stop["focused"])]
        # The Files tree is one stop after the sidebar's own controls (#707),
        # and the menu headings and the notice "No archives" are none (#710).
        checks["files_tree_stops"] = [stops[index]["focused"] for index in tree]
        checks["files_tree_follows_its_controls"] = len(tree) == 1 and names[max(tree[0] - 3, 0):tree[0]] == [
            ["Search Files"], ["Refresh folder"], ["Pin Folder to Sidebar"]]
        checks["files_tree_enters_at_home"] = len(tree) == 1 and stops[tree[0]]["focused"] == [["tree item", "Home"]]
        checks["no_menu_heading_stops"] = not any(
            role in ("menu item", "menu") for stop in stops for role, _ in stop["focused"])
        checks["no_notice_stops"] = not any("No archives" in stop for stop in names)
        for name in ("started_in_list", "first_tab_leaves_list", "returned_to_list", "list_follows_archive_name",
                     "files_tree_follows_its_controls", "files_tree_enters_at_home", "no_menu_heading_stops",
                     "no_notice_stops"):
            if not checks[name]:
                findings.append(f"Tab trail: {name} failed; stops: {[stop['focused'] for stop in stops]}")
        if checks["row_stops"] or checks["header_stops"] or checks["list_stops"] != 1:
            findings.append(f"Tab trail: rows or headers are Tab stops: {checks}")

    def expect(step, predicate, timeout=6):
        """Wait for a condition. A miss is a finding with its own frame, and the replay goes on."""
        until = time.monotonic() + timeout
        while time.monotonic() < until:
            pump_events()
            try:
                if result := predicate():
                    return result
            except (LookupError, RuntimeError):
                pass
            time.sleep(0.10)
        frame = f"miss-{len(findings) + 1:02}"
        mark(frame, settle=False)
        findings.append(f"{step}: not reached; focused: {focused_nodes()}; frame: {frame}.png")
        return None

    def named(name, roles=None):
        app = workspace()
        return [node for node in walk(app) if node.name == name and (roles is None or node.getRoleName() in roles)
                ] if app else []

    def grab_focus(node, label):
        """Ask for the focus as Orca does, with the AT-SPI Component interface."""
        report["steps"].append({"AT-SPI grab_focus": label})
        node.queryComponent().grabFocus()

    def check_list_names():
        """One element is the archive list: it has the name and holds the rows (#703, #712)."""
        lists = named("Archive contents")
        rows = [describe(node) for node in walk(lists[0]) if node.getRoleName() == "table row"] if lists else []
        report["archive_list"] = {"elements": [describe(node) for node in lists], "rows": rows}
        if [node.getRoleName() for node in lists] != ["tree table"] or sorted(row["name"] for row in rows) != [GUIDE, NOTES]:
            findings.append(f"expected one tree table named Archive contents with both rows: {report['archive_list']}")
        # The bridge shows a node's Focus action as the state focusable.
        if not all({"focusable", "focused"} & set(row["states"]) for row in rows):
            findings.append(f"an archive row cannot take the focus: {rows}")

    def extents(node):
        box = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        return [box.x, box.y, box.width, box.height]

    def check_hit_test(step, required):
        """The element at the center of each control is that control or a part of it (#738).

        A screen reader that follows the pointer asks for it this way. Window
        coordinates work on every desktop: a Wayland client does not know its
        place on the screen, and the AT-SPI bridge then counts from the window.
        The controls in `required`, as pairs of name and roles, have to be there.
        """
        window = next(node for node in workspace() if node.getRoleName() in ("frame", "window"))

        def is_part_of(node, control):
            for _ in range(20):
                if node is None or node.isEqual(control):
                    return node is not None
                node = node.parent
            return False

        record = {"coordinates": "window", "lists": {
            name: [extents(node) for node in named(name, roles)]
            for name, roles in (("Files", ("tree",)), ("Archive contents", ("tree table",)))},
            "under_a_scroll_bar": [], "too_small": [], "controls": []}
        report.setdefault("hit_test", {})[step] = record
        for control in list(walk(window)):
            node = describe(control)
            if node["role"] not in INTERACTIVE and node["role"] not in HEADERS:
                continue
            if not node["actions"] and not {"focusable", "focused"} & set(node["states"]):
                continue
            x, y, width, height = extents(control)
            label = [node["role"], node["name"]]
            # A row scrolled out of view keeps a line of one point at the edge.
            if width <= 2 or height <= 2:
                record["too_small"].append({"control": label, "extents": [x, y, width, height]})
                continue
            point = x + width // 2, y + height // 2
            found = window.queryComponent().getAccessibleAtPoint(*point, pyatspi.WINDOW_COORDS)
            result = {
                "control": label, "extents": [x, y, width, height], "point": point,
                "found": found and [found.getRoleName(), found.name, extents(found)],
                "is_control": is_part_of(found, control),
            }
            record["controls"].append(result)
            if result["is_control"]:
                continue
            # A scroll bar is drawn over the rows at the edge of their list.
            if found and found.getRoleName() == "scroll bar":
                record["under_a_scroll_bar"].append(label)
            else:
                findings.append(f"{step}: another element is at the center of {label}: {result}")
        reached = [result["control"] for result in record["controls"] if result["is_control"]]
        for name, roles in required:
            if not any(name == found and role in roles for role, found in reached):
                findings.append(f"{step}: the hit test did not reach a {roles[0]} named {name}")

    def check_direct_parents(step):
        """A row is directly in the list and an item directly in the tree (#698, #738).

        The application has plain containers between them, which AT-SPI leaves out.
        """
        record = report.setdefault("direct_parents", {})[step] = {}
        for name, container, role in (("Archive contents", "tree table", "table row"), ("Files", "tree", "tree item")):
            parents = [[node.name, node.parent.getRoleName(), node.parent.name]
                       for node in walk(workspace()) if node.getRoleName() == role]
            children = [[child.getRoleName(), child.name] for node in named(name, (container,)) for child in node]
            record[name] = {"parents": parents, "children": children}
            direct = [child for kind, child in children if kind == role]
            if not parents or direct != [item for item, *_ in parents] or any(
                    parent != [container, name] for _, *parent in parents):
                findings.append(f"{step}: not every {role} is directly in the {container} {name}: {record[name]}")

    def check_empty_selection(step):
        """The list has the focus while nothing in it is selected (#728)."""
        def list_focused():
            return (focused_nodes() == [["tree table", "Archive contents"]]
                    and not selected(GUIDE) and not selected(NOTES))

        reached = expect(f"{step} the focus is on the list and nothing is selected", list_focused)
        time.sleep(0.5)
        report.setdefault("empty_selection", {})[step] = {
            "focused": focused_nodes(), "selected": [name for name in (GUIDE, NOTES) if selected(name)]}
        if reached and not list_focused():
            findings.append(f"{step} the focus or the selection changed: {report['empty_selection'][step]}")

    def key_is_free(code, held):
        """Whether no X11 client, such as the window manager, has taken the key for itself."""
        from Xlib import X, display, error

        connection = display.Display()
        try:
            root = connection.screen().root
            denied = error.CatchError(error.BadAccess)
            # An X key code is the input event code plus 8.
            root.grab_key(code + 8, held, True, X.GrabModeAsync, X.GrabModeAsync, onerror=denied)
            connection.sync()
            root.ungrab_key(code + 8, held)
            connection.sync()
            return denied.get_error() is None
        finally:
            connection.close()

    def press_unused(chord):
        """Press a key that must do nothing, and check that the desktop let ArcForge have it."""
        code, held = UNUSED_KEYS[chord]
        reached = wayland or key_is_free(code, held)
        offset = trace.stat().st_size
        press(chord)
        time.sleep(1)
        if wayland:
            with trace.open(errors="replace") as events:
                events.seek(offset)
                received = events.read()
            # GNOME Shell sets a virtual modifier beside Alt, so compare the bits.
            reached = bool(re.search(rf"wl_keyboard[@#]\d+\.key\(\d+, \d+, {code}, 1\)", received)) and any(
                int(bits) & held == held for bits in MODIFIERS.findall(received))
        if not reached:
            findings.append(f"{chord} did not reach ArcForge, so this run shows nothing about it")
        record = {"keys": chord, "reached_arcforge": reached}
        report.setdefault("unused_keys", []).append(record)
        return record

    def check_keys_with_modifiers():
        """F2 and Delete act on the selected Notes.txt only without Alt and Super (#729)."""
        # GNOME Shell and KWin keep Super for themselves, so X11 alone shows ArcForge's part.
        for chord in ("alt+F2", "alt+Delete") if wayland else ("alt+F2", "alt+Delete", "super+F2", "super+Delete"):
            record = press_unused(chord)
            record.update(editor=focused_editor(), focused=focused_nodes(), archive_unchanged=bool(state(ARCHIVE)))
            if (record["editor"], record["focused"], record["archive_unchanged"]) != (
                    None, [["table row", NOTES]], True):
                findings.append(f"{chord} on the selected {NOTES} did something: {record}")
            if record["editor"] is not None:
                press("Escape")
            if state(ARCHIVE, staged=True):
                press("ctrl+z")
        if wayland:
            return
        # Super is up again, so the next Delete is a plain one.
        press("super+Delete", "Delete")
        deleted = expect("a plain Delete right after Super stages the deletion",
                         lambda: state(ARCHIVE, staged=True) and not row(NOTES))
        report["delete_after_super"] = {"staged": bool(deleted)}
        press("ctrl+z")
        expect("Undo brings Notes.txt back", lambda: state(ARCHIVE) and row(NOTES))
        if not selected(NOTES):
            grab_focus(wait("the Notes.txt row", lambda: row(NOTES)), NOTES)
        expect("Notes.txt is selected again", lambda: selected(NOTES) and not selected(GUIDE))
        report["delete_after_super"]["undone"] = bool(state(ARCHIVE) and selected(NOTES))

    def check_ctrl_alt_s():
        """Ctrl+Alt+S types a letter on some layouts and saves nothing (#729)."""
        record = press_unused("ctrl+alt+s")
        record.update(still_staged=bool(state(ARCHIVE, staged=True)), file_unchanged=fixture.read_bytes() == original)
        if not (record["still_staged"] and record["file_unchanged"]):
            findings.append(f"Ctrl+Alt+S with a staged rename did something: {record}")

    def check_open_folder():
        """The button that opens a folder is over its row, and a reader's focus keeps several rows selected.

        The first is a part of #738. The second is #733.
        """
        record = report["open_folder"] = {}
        rows = [FILES_ENTRY, FILES_FOLDER, FILES_INNER]

        def check_disclosure(step, title, names):
            button, entry = extents(named(title, BUTTONS)[0]), extents(row(FILES_FOLDER))
            record[step] = {"button": [title, button], "row": entry}
            x, y = button[0] + button[2] // 2, button[1] + button[3] // 2
            if not (entry[0] <= x < entry[0] + entry[2] and entry[1] <= y < entry[1] + entry[3]):
                findings.append(f"the button {title} is not over the row {FILES_FOLDER}: {record[step]}")
            check_hit_test(step, [(title, BUTTONS), *((name, ("table row",)) for name in names)])
            check_direct_parents(step)

        def all_selected_with(name):
            return focused_rows() == [name] and all(selected(other) for other in rows)

        grab_focus(wait(f"the {FILES_FOLDER} row", lambda: row(FILES_FOLDER)), FILES_FOLDER)
        expect(f"AT-SPI focus selects the folder {FILES_FOLDER}",
               lambda: selected(FILES_FOLDER) and focused_rows() == [FILES_FOLDER])
        check_disclosure("closed folder", f"Expand {FILES_FOLDER}", rows[:2])
        press("Right")
        wait(f"{FILES_INNER} in the open folder", lambda: (
            row(FILES_INNER) and named(f"Collapse {FILES_FOLDER}", BUTTONS)))
        check_disclosure("open folder", f"Collapse {FILES_FOLDER}", rows)
        record["rows"] = [node.name for node in walk(workspace()) if node.getRoleName() == "table row"]
        if record["rows"] != rows:
            findings.append(f"the rows of {FILES_ARCHIVE} are {record['rows']}, not {rows}")
        press("ctrl+a")
        expect("Ctrl+A selects the three rows", lambda: all(selected(name) for name in rows))
        requests = record["several_rows_selected"] = [{"step": "Ctrl+A", "focused": focused_nodes()}]
        # The first row is last, so that Down from there shows where the keyboard is.
        for name in reversed(rows):
            grab_focus(row(name), name)
            expect(f"AT-SPI focus on the selected {name} makes it the keyboard's row and keeps the selection",
                   lambda: all_selected_with(name))
            # A late change of the selection has time to show.
            time.sleep(0.5)
            after = {"step": f"AT-SPI focus on {name}", "focused": focused_nodes(),
                     "selected": [other for other in rows if selected(other)]}
            requests.append(after)
            if after["focused"] != [["table row", name]] or after["selected"] != rows:
                findings.append(f"AT-SPI focus on one of several selected rows: {after}")
            if name == FILES_FOLDER:
                mark("12-several-rows-selected")
        press("Down")
        expect(f"Down from {FILES_ENTRY} selects only {FILES_FOLDER}", lambda: (
            focused_rows() == [FILES_FOLDER] and [name for name in rows if selected(name)] == [FILES_FOLDER]))
        requests.append({"step": "Down", "focused": focused_nodes(),
                         "selected": [name for name in rows if selected(name)]})
        time.sleep(0.5)
        press("Left")
        expect(f"Left closes {FILES_FOLDER}", lambda: focused_rows() == [FILES_FOLDER] and not row(FILES_INNER))

    def check_folder_history():
        """Alt with the arrows still goes through the folders of an archive (#729)."""
        record = report["folder_history"] = []
        grab_focus(wait(f"the {FILES_FOLDER} row", lambda: row(FILES_FOLDER)), FILES_FOLDER)
        expect(f"AT-SPI focus selects the folder {FILES_FOLDER}",
               lambda: selected(FILES_FOLDER) and focused_rows() == [FILES_FOLDER])
        for key, inside in (("Return", True), ("alt+Up", False), ("alt+Left", True), ("alt+Right", False)):
            press(key)
            expect(f"{key} goes {'into' if inside else 'out of'} the folder {FILES_FOLDER}",
                   lambda: bool(row(FILES_INNER)) == inside and bool(row(FILES_FOLDER)) != inside)
            record.append({"keys": key, "inside_folder": bool(row(FILES_INNER)), "at_root": bool(row(FILES_FOLDER))})

    def enter_window(surface, point):
        """Move the pointer into the ArcForge window and return its place there.

        AT-SPI knows no window position on Wayland, but the client trace gives
        the pointer's place in the window. The nested GNOME Shell can leave out
        a motion within the window, and then a click would go to the old place.
        Entering the window always reports the place, so come from outside.
        """
        for _ in range(6):
            xdotool("mousemove", *map(str, BESIDE))
            time.sleep(0.4)
            offset = trace.stat().st_size
            xdotool("mousemove", *map(str, point))
            until = time.monotonic() + 1.5
            while time.monotonic() < until:
                with trace.open(errors="replace") as events:
                    events.seek(offset)
                    entered = POINTER.findall(events.read())
                if entered and entered[-1][0] == surface:
                    return tuple(float(value) for value in entered[-1][1:])
                time.sleep(0.10)
        raise AssertionError(f"the pointer did not enter the ArcForge window at {point}")

    def click(node, archive):
        """Click a row of the list or of Files with the pointer and put the pointer back."""
        name, surface = node.name, state(archive)["surface"]
        box = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        x, y = box.x + min(60, box.width // 2), box.y + box.height // 2
        parked = re.match(r"x:(\d+) y:(\d+)", xdotool("getmouselocation")).groups()
        if wayland:
            probe = 720, 450
            left, top = enter_window(surface, probe)
            place = enter_window(surface, (probe[0] + x - round(left), probe[1] + y - round(top)))
            assert abs(place[0] - x) <= 1 and abs(place[1] - y) <= 1, f"the pointer is at {place}, not on {name} at {x}, {y}"
        else:
            xdotool("mousemove", "--window", surface, str(x), str(y))
        xdotool("click", "1")
        report["steps"].append({"pointer click": name, "window_x": x, "window_y": y})
        report["pointer_clicks"] = report.get("pointer_clicks", 0) + 1
        expect(f"a click on {name} selects it and gives it the focus", lambda: (
            {"selected", "focused"} <= set(describe(node)["states"])))
        xdotool("mousemove", *parked)

    def focus_list():
        """Give the list the focus again, whatever the checks before left focused."""
        # The tree can change under a single lookup, as while the Files pane slides open.
        grab_focus(wait("the Guide.txt row", lambda: row(GUIDE)), GUIDE)
        if expect("AT-SPI focus on Guide.txt reaches the list", lambda: focused_rows() == [GUIDE] and selected(GUIDE)):
            return
        for _ in range(40):
            if list_stop(focused_nodes()):
                return
            press("Tab")
            time.sleep(0.25)
        raise AssertionError(f"Tab did not reach the archive list; focused: {focused_nodes()}")

    def check_row_focus():
        """A click on a row takes the keyboard from another pane (#720), and so does AT-SPI (#712)."""
        record = report["row_requests"] = {}

        def from_inspector():
            grab_focus(named("File", ("page tab",))[0], "the Inspector's File tab")
            expect("AT-SPI focus reaches the Inspector's File tab", lambda: ["page tab", "File"] in focused_nodes())

        from_inspector()
        click(row(NOTES), ARCHIVE)
        record["after_click"] = focused_nodes()
        browse("Up", GUIDE, NOTES)
        from_inspector()
        click(row(NOTES), ARCHIVE)
        press("shift+Tab")
        # The list is entered from the archive name, so one Shift+Tab goes back to it.
        expect("one Shift+Tab after a click on a row focuses the archive name",
               lambda: any(role in BUTTONS and name == ARCHIVE for role, name in focused_nodes()))
        record["after_shift_tab"] = focused_nodes()
        if selected(GUIDE):
            findings.append("Guide.txt is selected before the AT-SPI focus request")
        grab_focus(row(GUIDE), GUIDE)
        if expect("AT-SPI focus on the unselected Guide.txt selects it and focuses the list",
                  lambda: selected(GUIDE) and not selected(NOTES) and focused_rows() == [GUIDE]):
            record["after_grab_focus"] = focused_nodes()
            browse("Down", NOTES, GUIDE)
            browse("Up", GUIDE, NOTES)

    def heading(name):
        bar = next((node for node in walk(workspace()) if node.getRoleName() == "menu bar"), None)
        return next((node for node in bar if node.name == name), None) if bar else None

    def open_menu(name):
        """The open menu with this title and the titles of its own items."""
        app = workspace()
        menu = find(app, name, "menu") if app else None
        if menu is None:
            return None
        return [SHORTCUT.sub("", node.name) for node in menu if "menu item" in node.getRoleName()]

    def any_menu():
        return any(node.getRoleName() == "menu" and node.name for node in walk(workspace()))

    def check_menu_bar():
        """Tab passes over the menu headings, and F10 and AT-SPI still reach them (#710).

        Left and Right then belong to the menu bar and not to the list (#721).
        """
        def list_unchanged():
            return selected(GUIDE) and not selected(NOTES)

        bar = next((node for node in walk(workspace()) if node.getRoleName() == "menu bar"), None)
        headings = [describe(node) for node in bar] if bar else []
        record = report["menu_headings"] = {"headings": headings, "focused": []}
        if [item["name"] for item in headings] != HEADINGS or not all("focusable" in item["states"] for item in headings):
            findings.append(f"the menu bar's headings are not {HEADINGS} with a focus action: {headings}")
        for key, name in (("F10", "File"), ("Right", "Edit"), ("Left", "File"), ("Left", "Help")):
            press(key)
            expect(f"{key} opens the {name} menu from its focused heading",
                   lambda: open_menu(name) and ["menu item", name] in focused_nodes() and list_unchanged())
            record["focused"].append({"key": key, "focused": focused_nodes()})
            if key == "F10":
                mark("02-f10-file-menu")
        press("Escape")
        expect("Escape closes the menu", lambda: not any_menu())
        record["after_escape"] = focused_nodes()
        grab_focus(heading("Go"), "Go")
        expect("AT-SPI focus reaches the heading Go", lambda: ["menu item", "Go"] in focused_nodes())
        record["after_grab_focus"] = focused_nodes()
        record["arrow_keys"] = []
        for key, name in go_round_trip(DESKTOPS):
            press(key)
            expect(f"{key} moves the focus to the closed heading {name} and not in the list",
                   lambda: focused_nodes() == [["menu item", name]] and not any_menu() and list_unchanged())
            record["arrow_keys"].append({"key": key, "focused": focused_nodes(), "menu_open": any_menu(),
                                         "list_unchanged": list_unchanged()})
        mark("02-menu-bar-arrow-keys")
        press("Down")
        expect("Down opens the menu of the focused heading Go",
               lambda: open_menu("Go") and focused_nodes() == [["menu item", "Go"]] and list_unchanged())
        record["after_down"] = {"focused": focused_nodes(), "menu": open_menu("Go")}
        press("Escape")
        expect("Escape closes that menu and returns to the heading Go",
               lambda: not any_menu() and focused_nodes() == [["menu item", "Go"]])
        record["after_down_and_escape"] = focused_nodes()
        focus_list()

    def choose_inspector_tab(name, frame=None, key="Return"):
        """View > Inspector Tab selects a page without Tab (#705, #708)."""
        press("alt+v")
        titles = expect("Alt+V opens the View menu", lambda: open_menu("View"))
        report["view_menu"] = titles
        for title in ("Columns", "Visible Columns", "Inspector Tab"):
            if (titles or []).count(title) != 1:
                findings.append(f"the View menu has {(titles or []).count(title)} items titled {title}: {titles}")
        activate(workspace, {"inspector tab"}, navigation="Down", confirmation="Right")
        pages = expect("Right opens the Inspector Tab submenu", lambda: open_menu("Inspector Tab"))
        if pages != ["File", "Info", "Hex"]:
            findings.append(f"the Inspector Tab submenu lists {pages}")
        focus_choice(workspace, {name.casefold()}, navigation="Down")
        if frame:
            mark(frame)
        press(key)
        expect(f"{key} shows the {name} tab of the Inspector", lambda: any(
            node.getState().contains(pyatspi.STATE_SELECTED) for node in named(name, ("page tab",))))

    def check_menu_item_key():
        """The key that chooses a menu item does not also press the focused button (#724)."""
        record = report["menu_item_key"] = []
        button = ["check box", "Files"]
        for key, page in (("Return", "Info"), ("space", "File")):
            grab_focus(named("Files", ("check box",))[0], "the toolbar's Files button")
            expect("AT-SPI focus reaches the toolbar's Files button", lambda: focused_nodes() == [button])
            choose_inspector_tab(page, key=key)
            expect(f"after {key} in the menu the toolbar's Files button has the focus again",
                   lambda: not any_menu() and focused_nodes() == [button])
            # The button would hide the Files pane. Give a late press time to show.
            time.sleep(0.5)
            after = {
                "key": key, "item": page, "focused": focused_nodes(),
                "files_button": describe(named("Files", ("check box",))[0]),
                "files_pane_shown": bool(named("Files", ("tree",))),
                "archive_window_focused": bool(state(ARCHIVE)), "open_dialog": bool(chooser(open_title)),
            }
            record.append(after)
            if not (after["focused"] == [button] and "checked" in after["files_button"]["states"]
                    and after["files_pane_shown"] and after["archive_window_focused"] and not after["open_dialog"]):
                findings.append(f"{key} on a View menu item did more than choose it: {after}")
            if key == "Return":
                mark("02-menu-item-key")

        def files_button():
            """Whether the button is on and whether the pane that it controls is shown."""
            return ("checked" in describe(named("Files", ("check box",))[0])["states"], bool(named("Files", ("tree",))))

        # With Alt, Return leaves the button alone (#729). A plain Return presses it.
        after = press_unused("alt+Return")
        after.update(files_button_on=files_button()[0], files_pane_shown=files_button()[1], focused=focused_nodes())
        if files_button() != (True, True) or after["focused"] != [button]:
            findings.append(f"Alt+Return on the toolbar's Files button did something: {after}")
        for shown in (False, True):
            press("Return")
            expect(f"Return on the Files button {'shows' if shown else 'hides'} the Files pane",
                   lambda: files_button() == (shown, shown) and focused_nodes() == [button])

    def files_item():
        """The focused item of the Files tree."""
        app = workspace()
        tree = find(app, "Files", "tree") if app else None
        for node in walk(tree) if tree else ():
            if node.getRoleName() == "tree item" and node.getState().contains(pyatspi.STATE_FOCUSED):
                return describe(node)
        return None

    def files_selected():
        app = workspace()
        tree = find(app, "Files", "tree") if app else None
        return [node.name for node in walk(tree) if node.getRoleName() == "tree item"
                and node.getState().contains(pyatspi.STATE_SELECTED)] if tree else []

    def files_item_is(name, description, position, size):
        """The focused item when it is this one and the only selected one (#727)."""
        item = files_item()
        return item if item and files_selected() == [name] and (
            item["name"], item["description"], item.get("posinset"), item.get("setsize")
        ) == (name, description, str(position), str(size)) else None

    def check_files_tree(open_archive):
        """The Files pane is a tree that one Tab stop enters and the arrow keys walk (#707)."""
        record = report["files_tree"] = {"walk": []}
        panes = named("Files", ("tree", "tree table", "table", "list", "list box", "panel"))
        items = [describe(node) for node in walk(panes[0]) if node.getRoleName() == "tree item"] if panes else []
        record["pane"] = [describe(node) for node in panes]
        record["items"] = items
        if [node.getRoleName() for node in panes] != ["tree"]:
            findings.append(f"expected one tree named Files: {record['pane']}")
        # A folder says whether it is open. An archive is a leaf and gives its path.
        inner, last = str(home / FOLDER / FILES_ARCHIVE), str(home / LAST_ARCHIVE)
        wanted = [("Home", "Expanded"), (EMPTY_FOLDER, "Collapsed"), (FOLDER, "Collapsed"), (LAST_ARCHIVE, last)]
        if [(item["name"], item["description"]) for item in items] != wanted:
            findings.append(f"the Files tree does not list {wanted}: {items}")
        for index, item in enumerate(items, 1):
            place = item.get("posinset"), item.get("setsize")
            if place != (str(index), str(len(wanted))) or not {"focusable", "focused"} & set(item["states"]):
                findings.append(f"Files item {index} has no place of {len(wanted)} or no focus action: {item}")

        # A click opens a folder and leaves the keyboard on it (#719).
        click(next(node for node in walk(panes[0]) if node.name == EMPTY_FOLDER), open_archive)
        expect(f"the clicked {EMPTY_FOLDER} is open and has the keyboard",
               lambda: files_item_is(EMPTY_FOLDER, "Expanded", 2, 4))
        record["after_click"] = files_item()
        for key, name, description, position in (("Left", EMPTY_FOLDER, "Collapsed", 2), ("Up", "Home", "Expanded", 1)):
            press(key)
            expect(f"{key} after the click reaches {name} ({description})",
                   lambda: files_item_is(name, description, position, 4))
            if key == "Left":
                # The click hid the focus ring, and the first key shows it (#725).
                mark("12-files-key-after-click")
        press("shift+Tab")
        expect("Shift+Tab leaves the Files tree", lambda: files_item() is None)
        for _ in range(40):
            if files_item():
                break
            press("Tab")
            time.sleep(0.25)
        if not expect("Tab enters the Files tree at Home", lambda: files_item_is("Home", "Expanded", 1, 4)):
            return
        # Escape in Search Files goes to the tree that the field filters (#728).
        press("ctrl+shift+f")
        expect("Ctrl+Shift+F focuses Search Files", lambda: focused_nodes() == [["entry", "Search Files"]])
        press("Escape")
        expect("Escape in Search Files goes to the Files tree", lambda: files_item_is("Home", "Expanded", 1, 4))
        record["after_escape_in_search_files"] = files_item()
        for key, name, description, position, size in (
            ("End", LAST_ARCHIVE, last, 4, 4),
            ("Home", "Home", "Expanded", 1, 4),
            ("Down", EMPTY_FOLDER, "Collapsed", 2, 4),
            ("Right", EMPTY_FOLDER, "Expanded", 2, 4),
            ("Down", FOLDER, "Collapsed", 3, 4),
            ("Up", EMPTY_FOLDER, "Expanded", 2, 4),
            ("Left", EMPTY_FOLDER, "Collapsed", 2, 4),
            ("Left", "Home", "Expanded", 1, 4),
            ("Down", EMPTY_FOLDER, "Collapsed", 2, 4),
            ("Down", FOLDER, "Collapsed", 3, 4),
            ("Return", FOLDER, "Expanded", 3, 5),
            ("Right", FILES_ARCHIVE, inner, 4, 5),
            ("Left", FOLDER, "Expanded", 3, 5),
            ("Right", FILES_ARCHIVE, inner, 4, 5),
        ):
            press(key)
            step = f"{key} in the Files tree reaches {name} ({description}), {position} of {size}"
            reached = expect(step, lambda: files_item_is(name, description, position, size))
            # Moving onto a folder selects it and lists nothing, also a moment later.
            time.sleep(0.5)
            if reached and not files_item_is(name, description, position, size):
                findings.append(f"{step}: did not stay; now {files_item()}, selected: {files_selected()}")
            record["walk"].append({"key": key, "item": files_item(), "selected": files_selected()})
            if key == "End":
                # These commands change a pinned folder, and an archive is selected (#727).
                buttons = record["pinned_folder_buttons"] = [
                    describe(node) for title in FOOTER for node in named(title, BUTTONS)]
                if [(item["name"], item["description"], "enabled" in item["states"]) for item in buttons] != [
                        (title, "Select a pinned folder first.", False) for title in FOOTER]:
                    findings.append(f"the pinned folder buttons are not off with their reason: {buttons}")
            if key == "Right" and name == EMPTY_FOLDER:
                # The notice is text below the folder: no item, no stop, no action.
                expect("the empty folder shows No archives", lambda: named("No archives"))
                notices = record["notice"] = [
                    {**describe(node), "interfaces": pyatspi.listInterfaces(node)} for node in named("No archives")]
                if [item["role"] for item in notices] != ["label"] or notices[0]["actions"] or (
                        "focusable" in notices[0]["states"]):
                    findings.append(f"the notice No archives is not one plain label: {notices}")
                # It once told screen readers to click it, and they cannot (#729).
                if any("click" in item["description"].casefold() for item in notices):
                    findings.append(f"the notice No archives describes an action that it does not have: {notices}")
                mark("12-files-empty-folder")
        mark("12-files-tree")
        record_tree("Files tree with an open folder", workspace())
        guarded(check_direct_parents, "Files tree with an open folder")
        guarded(check_hit_test, "Files tree with an open folder", [
            *((title, BUTTONS) for title in FOOTER),
            *((title, ("tree item",)) for title in ("Home", EMPTY_FOLDER, FOLDER, FILES_ARCHIVE, LAST_ARCHIVE)),
        ])
        press("shift+F10")
        shown = expect("Shift+F10 opens the menu of the archive item", lambda: [
            SHORTCUT.sub("", node.name) for node in walk(workspace()) if "menu item" in node.getRoleName()
            and node.name not in HEADINGS])
        record["item_menu"] = shown
        if not {"open archive", "show in file manager"} <= {title.casefold() for title in shown or []}:
            findings.append(f"Shift+F10 on {FILES_ARCHIVE} opened a menu with {shown}")
        mark("12-files-item-menu")
        press("Escape")
        expect("Escape returns from the item menu to its item", lambda: files_item_is(FILES_ARCHIVE, inner, 4, 5))
        if not state(open_archive):
            findings.append("moving in the Files tree changed the open archive")
        press("Return")
        opened = expect(f"Return opens {FILES_ARCHIVE}", lambda: state(FILES_ARCHIVE) and row(FILES_ENTRY), timeout=15)
        record["opened"] = bool(opened)
        here = "Open in this window"
        expect(f"the open {FILES_ARCHIVE} says so and is the only selected item, without its folder",
               lambda: files_item_is(FILES_ARCHIVE, here, 4, 5))
        record["selected_after_open"] = files_selected()
        record["focused_after_open"] = focused_nodes()
        mark("12-files-opened")
        press("Up")
        expect(f"Up from the open archive selects only {FOLDER}", lambda: files_item_is(FOLDER, "Expanded", 3, 5))
        left = record["open_archive_after_up"] = [describe(node) for node in named(FILES_ARCHIVE, ("tree item",))]
        if [(item["description"], "selected" in item["states"]) for item in left] != [(here, False)]:
            findings.append(f"the open archive without the keyboard is not only marked as open: {left}")
        mark("12-files-open-archive-mark")

    def guarded(check, *arguments):
        """Run one of the extra checks. An error in it is a finding, and the workflow goes on."""
        try:
            check(*arguments)
        except Exception as error:
            frame = f"miss-{len(findings) + 1:02}"
            mark(frame, settle=False)
            findings.append(f"{check.__name__}: {type(error).__name__}: {error}; "
                            f"focused: {focused_nodes()}; frame: {frame}.png")
            press("Escape")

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
        """A shown node of one of these roles whose name starts with this text, in any case."""
        if root is None:
            return False
        roles = (roles,) if isinstance(roles, str) else roles
        return any(node.getRoleName() in roles and node.name.casefold().startswith(prefix.casefold())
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
            guarded(check_empty_selection, "after Open")

            # Browse
            browse("Down", GUIDE, NOTES)
            browse("Down", NOTES, GUIDE)
            browse("Up", GUIDE, NOTES)
            mark("02-keyboard-browse")
            record_tree("main window with the Inspector", workspace())
            guarded(check_list_names)
            guarded(check_direct_parents, "main window")
            guarded(check_hit_test, "main window", [
                ("Search Files", ("entry",)),
                *((title, BUTTONS) for title in ("Refresh folder", "Pin Folder to Sidebar", *FOOTER)),
                *((title, BUTTONS) for title in ("Back", "Forward", ARCHIVE)),
                *((title, ("page tab",)) for title in ("File", "Info", "Hex")),
                *((title, ("tree item",)) for title in ("Home", EMPTY_FOLDER, FOLDER, LAST_ARCHIVE)),
                *((title, ("table row",)) for title in (GUIDE, NOTES)),
            ])
            tab_trail()
            guarded(check_row_focus)
            guarded(check_menu_bar)
            guarded(choose_inspector_tab, "Info", "02-inspector-tab-menu")
            guarded(choose_inspector_tab, "File")
            guarded(check_menu_item_key)
            focus_list()

            # Search
            press("ctrl+f")
            wait("archive search entry has focus", lambda: focused_editor() == "")
            type_text("notes", "archive search")

            def search_is_filtered():
                return focused_editor() == "notes" and row(NOTES) and not row(GUIDE)

            wait("focused archive search and the filtered Notes.txt row", search_is_filtered)
            mark("03-search", settle=False)
            assert search_is_filtered(), "Search text, focus, or results changed during capture"
            press("Escape")
            wait("search entry released keyboard focus", lambda: focused_editor() is None)
            guarded(check_empty_selection, "after Escape in Search")
            assert row(NOTES) and not row(GUIDE), "Escape in Search changed the results"
            mark("03-list-after-search")
            press("ctrl+f")
            wait("the search text is still in the focused field", search_is_filtered)
            press("ctrl+a", "BackSpace")
            wait("both rows restored after clearing search", lambda: row(GUIDE) and row(NOTES))
            press("Return")
            wait("search entry released keyboard focus again", lambda: focused_editor() is None)
            guarded(check_empty_selection, "after Return in Search")

            # Rename
            for _ in range(3):
                if selected(NOTES) and not selected(GUIDE):
                    break
                previous = selected(GUIDE), selected(NOTES)
                press("Down")
                wait("a changed archive row selection", lambda: (selected(GUIDE), selected(NOTES)) != previous)
            assert selected(NOTES) and not selected(GUIDE), "Expected only Notes.txt before renaming"
            guarded(check_keys_with_modifiers)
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
            guarded(check_ctrl_alt_s)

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

            # Files pane
            guarded(check_files_tree, target.name)
            guarded(check_open_folder)
            guarded(check_folder_history)

            # Close
            press("ctrl+w")
            closed = wait("empty workspace with the archive closed", lambda: (
                state() if not row(GUIDE) and not row(FILES_ENTRY) else None
            ))
            assert closed["surface"] == opened["surface"]
            assert extracted() == layout, "Files in the destination changed after extraction"
            assert fixture.read_bytes() == original and target.read_bytes() == saved_bytes
            mark("13-closed")
            report.update(status="passed", source_unchanged=True, saved_copy_verified=True,
                          saved_entries=[GUIDE, RENAMED],
                          extracted_verified_bytes=sum(len(value) for value in CONTENTS.values()),
                          archive_closed=True)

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
