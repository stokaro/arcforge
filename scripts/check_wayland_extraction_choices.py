"""Verify extraction scope, placement, conflicts, and metadata on Wayland."""

from contextlib import suppress
import json
import os
from pathlib import Path
import sys

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, pointer_position
from check_wayland_archive_go import keys, walk
from check_wayland_open_preview_save import wait
from check_wayland_pane_replay import App, Desktop, center, ocr
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from verify_extraction_choices import ARCHIVE_NAME, CASES, paths, prepare, sha256, verify

BUTTONS = {"button", "push button"}
MENU_ITEMS = {"menu item", "check menu item", "radio menu item", "menu"}
CHOICES = {"ask": "Ask", "replace": "Replace", "newer": "Replace if newer",
           "both": "Keep both", "skip": "Skip", "merge": "Merge"}


def matches(node, label):
    return (node.name or "").casefold().rstrip(".…") == label.casefold().rstrip(".…")


def visible(root):
    return (node for node in walk(root) if node.getState().contains(pyatspi.STATE_SHOWING))


def enabled(node):
    return node.getState().contains(pyatspi.STATE_SENSITIVE)


def activate_native(node):
    actions = node.queryAction()
    for index in range(actions.nActions):
        if actions.getName(index).casefold() in {"click", "press", "activate"}:
            assert actions.doAction(index), node.name
            return
    assert node.getState().contains(pyatspi.STATE_DEFAULT), node.name
    keys("Return")


class Flow:
    def __init__(self, desktop, app, accessibility, session):
        self.desktop = desktop
        self.app = app
        self.accessibility = accessibility
        self.session = session
        self.surface = wait("the extraction fixture to take keyboard focus", self.focused)["surface"]
        anchor = pointer_position(desktop, app, self.surface, ORIGIN_PROBE)
        self.origin = tuple(value - coordinate for value, coordinate in zip(ORIGIN_PROBE, anchor))

    def focused(self):
        return next((state for title, state in window_state(self.app.trace).items()
                     if ARCHIVE_NAME in title and state.get("surface") and state.get("keyboard_focus")), None)

    def workspace(self):
        self.app.alive()
        return next((root for root in self.accessibility if root.name == "arcforge"), None)

    def find(self, predicate):
        root = self.workspace()
        return next((node for node in visible(root) if predicate(node)), None) if root is not None else None

    def click(self, node):
        bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
        screen = tuple(value + offset for value, offset in zip(point, self.origin))
        visited = pointer_position(self.desktop, self.app, self.surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, visited)), (point, visited)
        xdotool("click", "1")

    def press(self, label, roles=BUTTONS):
        self.click(wait(f"the enabled {label} control", lambda: self.find(
            lambda node: matches(node, label) and node.getRoleName() in roles and enabled(node))))

    def native_nodes(self):
        return (node for root in self.accessibility if root.name != "arcforge" for node in visible(root))

    def native_press(self, label):
        button = wait(f"the native {label} button", lambda: next(
            (node for node in self.native_nodes()
             if matches(node, label) and node.getRoleName() in BUTTONS and enabled(node)), None))
        activate_native(button)

    def choose_destination(self, directory):
        def picker():
            return next((node for node in self.native_nodes() if matches(node, "Choose a folder for extraction")
                         and node.getRoleName() in {"file chooser", "dialog", "frame"}), None)

        wait("the OS extraction folder picker", picker)

        if self.session == "gnome":
            keys("ctrl+l")
            xdotool("type", "--clearmodifiers", str(directory))
            self.native_press("Select")
        else:
            def location_field():
                frame = self.desktop.frame()
                words = ocr(frame)
                footer = next((word for word in words if word["y"] > frame.height / 2
                               and word["text"].strip(".…").casefold() == "cancel"), None)
                if footer is None:
                    return None
                path = max((word for word in words if "/" in word["text"]
                            and 15 <= footer["y"] - word["y"] <= 80),
                           key=lambda word: word["w"], default=None)
                return center(path) if path is not None else None

            # Qt exposes the directory tree but its editable location may
            # have no AT-SPI text interface. Click the text shown above its footer.
            self.desktop.click(wait("the rendered KDE directory location", location_field))
            keys("ctrl+a")
            xdotool("type", "--clearmodifiers", "--delay", "8", str(directory))
            keys("Return")

            def confirmation():
                if picker() is None:
                    return (True, None)
                words = ocr(self.desktop.frame())
                for cancel in words:
                    if cancel["text"].casefold() != "cancel":
                        continue
                    ok = next((word for word in words if 25 <= cancel["x"] - word["x"] <= 145
                               and abs(cancel["y"] - word["y"]) <= 6
                               and word["text"].casefold().replace("0", "o") == "ok"), None)
                    if ok:
                        return (False, center(ok))
                return None

            # Return commits the typed location to the directory tree.
            # The dialog may still need an explicit click on OK.
            closed, point = wait("the rendered KDE directory confirmation", confirmation)
            if not closed:
                self.desktop.click(point)
        wait("the OS extraction folder picker to close", lambda: picker() is None)
        wait("keyboard focus back after the folder picker", self.focused)

    def submit_conflict_review(self):
        def bottom_extract():
            root = self.workspace()
            if root is None:
                return None
            actions = (node for node in visible(root) if matches(node, "Extract")
                       and node.getRoleName() in BUTTONS and enabled(node))
            action = max(actions, default=None,
                         key=lambda node: node.queryComponent().getExtents(pyatspi.WINDOW_COORDS).y)
            if action is None:
                return None
            bounds = action.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            return action if bounds.y > 150 else None

        self.click(wait("the Extract button in the conflict review", bottom_extract))

    def set_choice(self, name, value):
        def combo(existing_value=None):
            return self.find(lambda node: (node.name or "").casefold().startswith(name.casefold())
                             and node.getRoleName() == "combo box" and enabled(node)
                             and (existing_value is None or existing_value.casefold() in (node.name or "").casefold()
                                  or (node.description or "").casefold() == existing_value.casefold()))

        self.click(wait(f"the {name} popup button", combo))
        self.press(value, MENU_ITEMS)

    def screenshot(self, path, words=()):
        def painted():
            frame = self.desktop.frame()
            if not words:
                return frame
            found = {word["text"].casefold() for word in ocr(frame)}
            return frame if set(words).issubset(found) else None

        wait(f"the rendered {path.stem} frame", painted).save(path)


def run_case(application, directory, desktop, accessibility, session, name, report):
    manifest = prepare(directory, name)
    scope, location, file_policy, folder_policy, metadata = CASES[name]
    archive, destination = paths(directory, location)
    output = directory / "evidence"
    output.mkdir()
    app = App(application, directory / "application", desktop, archive)
    report["fixture"] = manifest
    try:
        report["stage"] = "load and select the archive scope"
        flow = Flow(desktop, app, accessibility, session)
        row = lambda label: flow.find(lambda node: node.getRoleName() == "table row"
                                      and (node.name or "").split(", ", 1)[0] == label)
        wait("the Reports folder in the archive", lambda: row("Reports"))
        if scope == "selected":
            flow.click(row("Reports"))
            wait("only the Reports folder selected", lambda: row("Reports").getState().contains(pyatspi.STATE_SELECTED)
                 and not row("Cover.txt").getState().contains(pyatspi.STATE_SELECTED))

        def open_extract():
            flow.press("Extract")
            flow.press(f"Extract {scope}", MENU_ITEMS)
            flow.choose_destination(destination)
            # Multiple roots propose a new directory. This fixture has a
            # collision in the explicitly chosen existing directory.
            if scope == "all":
                flow.press(f"Directly in “{destination.name}”", {"radio button"})
            if file_policy != "ask":
                flow.set_choice("If a file exists", CHOICES[file_policy])
            if folder_policy != "merge":
                flow.set_choice("If a folder exists", CHOICES[folder_policy])
            flow.screenshot(output / "01-extraction-options.png")
            flow.press("Continue")
            if metadata:
                flow.native_press("Review Metadata")
            else:
                flow.native_press("Extract")

        report["stage"] = "choose placement and conflict policies"
        open_extract()
        if name == "all-here-ask":
            report["stage"] = "dismiss the first conflict review"
            wait("the first conflict review", lambda: flow.find(
                lambda node: "items already exist" in (node.name or "")))
            report["before_review_acceptance"] = verify(
                directory, name, manifest["archive_sha256"], canceled_review=True)
            flow.press("Cancel")
            wait("focus back after canceling the conflict review", flow.focused)
            report["canceled_review"] = verify(directory, name, manifest["archive_sha256"], canceled_review=True)
            open_extract()
        if name in {"all-here-ask", "all-here-folder-ask"}:
            report["stage"] = "resolve the preflight conflict review"
            wait("the conflict review rows", lambda: flow.find(
                lambda node: (node.name or "").startswith("Action for Reports")))
            verify(directory, name, manifest["archive_sha256"], canceled_review=True)
            if folder_policy == "ask":
                flow.set_choice("Action for Reports,", "Merge")
                flow.screenshot(output / "02-folder-conflict-review.png")
                flow.submit_conflict_review()
                wait("the file decisions after choosing Merge for the folder", lambda: flow.find(
                    lambda node: (node.name or "").startswith("Action for Reports/Older.txt")))
                report["before_file_decisions"] = verify(
                    directory, name, manifest["archive_sha256"], canceled_review=True)
            flow.set_choice("Action for Reports/Older.txt", "Replace")
            flow.set_choice("Action for Reports/Newer.txt", "Keep both")
            flow.screenshot(output / "02-conflict-review.png")
            flow.submit_conflict_review()
        if metadata:
            report["stage"] = "inspect and accept the native metadata review"
            flow.screenshot(output / "02-metadata-review.png", ("metadata", "restore"))
            flow.native_press("Extract with Metadata")

        report["stage"] = "verify the completion report and persisted output"
        flow.screenshot(output / "03-extraction-report.png", ("extraction", "complete", "done"))
        report["observed"] = verify(directory, name, manifest["archive_sha256"])
        flow.native_press("Done")
        wait("keyboard focus back after the extraction report", flow.focused)
        report["workspace_focused_after_report"] = True
        report.pop("stage")
    except Exception:
        with suppress(Exception):
            desktop.frame().save(output / "failure.png")
        raise
    finally:
        app.close()


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source": source, "desktop": session, "app_sha256": sha256(application), "cases": {}}
    try:
        for name in CASES:
            step = report["cases"][name] = {}
            try:
                run_case(application, output / name, desktop, accessibility, session, name, step)
            except Exception as error:
                step["error"] = str(error)
        if any("error" in step for step in report["cases"].values()):
            raise AssertionError("One or more extraction choices failed. See replay.json.")
        report["status"] = "passed"
    finally:
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
