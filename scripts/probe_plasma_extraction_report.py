"""Exercise the installed KDE extraction report with real Wayland input."""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi
from gi.repository import GLib

from check_wayland_archive_go import click, walk
from check_wayland_detached_preview import activate, clipboard
from check_wayland_window_captions import capture, key, wait, window_state
from window_origin import origin


ARCHIVE = "Extraction report.zip"
HELPER = Path("/usr/libexec/arcforge/arcforge-alert-kde")
FILES = {"Docs/Guide.txt": b"A nested ArcForge test document.\n", "Root.txt": b"A second file at ZIP root.\n"}
DONE = ("Done",)
COPY = ("Copy Destination", "Copy destination")


def nodes(desktop, pid):
    try:
        return [node for app in desktop if app.get_process_id() == pid for node in walk(app)]
    except (GLib.Error, LookupError, RuntimeError):
        return []


def matching(desktop, pid, names, *flags):
    for node in nodes(desktop, pid):
        try:
            if node.name in names and all(node.getState().contains(flag) for flag in flags):
                return node
        except (GLib.Error, LookupError, RuntimeError):
            continue
    return None


def installed_helper_children(parent):
    children = subprocess.run(["ps", "--no-headers", "--ppid", str(parent), "-o", "pid="],
                              capture_output=True, text=True, timeout=5).stdout.split()
    for pid in map(int, children):
        try:
            if Path(f"/proc/{pid}/exe").resolve(strict=True) == HELPER:
                yield pid
        except FileNotFoundError:
            continue


def reach(desktop, pid, names):
    for _ in range(32):
        focused = matching(desktop, pid, names, pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING)
        if focused is not None:
            return focused
        key("Down")
        time.sleep(0.10)
    raise AssertionError(f"Keyboard did not reach {names!r}")


def press_button(desktop, pid, names):
    for _ in range(8):
        if matching(desktop, pid, names, pyatspi.STATE_FOCUSED):
            key("space")
            return
        key("Tab")
        time.sleep(0.10)
    raise AssertionError(f"Tab did not reach {names!r} in the native dialog")


def replay(application, output, source, appearance):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance, "window": {"width": 1080, "height": 700},
    }) + "\n")
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    fixture = output / ARCHIVE
    with ZipFile(fixture, "x") as archive:
        for path, data in FILES.items():
            archive.writestr(ZipInfo(path, (2026, 1, 15, 10, 30, 0)), data)
    original = fixture.read_bytes()
    destination = output / "Extraction report-extracted"
    result = {"source": source, "architecture": platform.machine(), "appearance": appearance,
              "desktop": os.environ["XDG_CURRENT_DESKTOP"], "status": "failed", "stage": "startup"}
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    server_trace = output.parent / "kwin.log"
    desktop = pyatspi.Registry.getDesktop(0)
    portal_pid = int(os.environ["ARCFORGE_KDE_CHOOSER_PID"])
    subprocess.run(["wl-copy", "--clear"], check=True, timeout=5)
    wait("an empty system clipboard", lambda: clipboard() is None)

    with trace.open("xb") as log:
        process = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=log)

        def focused_archive():
            return next((state for caption, state in window_state(trace).items()
                         if ARCHIVE in caption and state["keyboard_focus"]), None)

        def report_pid(excluded=None):
            return next((pid for pid in installed_helper_children(process.pid) if pid != excluded
                         and matching(desktop, pid, DONE, pyatspi.STATE_SHOWING)
                         and matching(desktop, pid, COPY, pyatspi.STATE_SHOWING)), None)

        try:
            window = wait("the active archive", focused_archive)
            assert window["decoration_mode"] == 2, window
            folder = wait("the loaded Docs folder", lambda: matching(desktop, process.pid, ("Docs",)))
            root_file = wait("the loaded root file", lambda: matching(desktop, process.pid, ("Root.txt",)))
            result["workspace"] = window

            def selected(name):
                return matching(desktop, process.pid, (name,), pyatspi.STATE_SELECTED)

            left, top = origin(trace, window["surface"])

            def row_point(row):
                bounds = row.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                assert bounds.width > 40 and bounds.height > 0, bounds
                return left + bounds.x + 28, top + bounds.y + bounds.height // 2

            folder_point = row_point(folder)
            click(folder_point)
            wait("the exposed folder responds to a pointer click", lambda: selected("Docs"))
            click(row_point(root_file))
            wait("the other row is selected before opening the report", lambda: selected("Root.txt"))
            result["stage"] = "destination chooser"
            key("alt+f")
            reach(desktop, process.pid, ("Extract",))
            key("Right")
            reach(desktop, process.pid, ("Extract all…", "Extract All…"))
            key("Return")
            wait("the KDE extraction folder chooser", lambda: matching(
                desktop, portal_pid, ("Choose a folder for extraction",), pyatspi.STATE_ACTIVE,
            ))
            result["chooser_pid"] = portal_pid
            # The picker opens in the archive's parent. Select the current
            # folder and verify that the report uses that exact destination.
            key("Return")
            result["stage"] = "extraction options"
            continuation = wait("the extraction Continue action", lambda: matching(
                desktop, process.pid, ("Continue…",), pyatspi.STATE_SHOWING, pyatspi.STATE_ENABLED,
            ))
            activate(continuation)
            result["stage"] = "native extraction confirmation"
            confirmation = wait("the installed KDE confirmation", lambda: next((
                pid for pid in installed_helper_children(process.pid)
                if matching(desktop, pid, ("Extract",), pyatspi.STATE_SHOWING, pyatspi.STATE_ENABLED)
            ), None))
            capture(output, "01-kde-extraction-confirmation")
            offset = server_trace.stat().st_size
            press_button(desktop, confirmation, ("Extract",))
            result["stage"] = "owned extraction report"
            first = wait("the report from the installed KDE companion", report_pid)
            assert not focused_archive(), "The archive retained keyboard focus behind the report"
            capture(output, "02-kde-extraction-report")
            assert selected("Root.txt") and not selected("Docs"), "The starting selection changed before the input test"
            click(folder_point)
            for _ in range(6):
                time.sleep(0.1)
                assert not focused_archive() and report_pid() == first
                assert selected("Root.txt") and not selected("Docs"), "The click changed the archive behind the report"
            result["modal_input_blocked"] = True

            result["stage"] = "copy destination and reopen"
            press_button(desktop, first, COPY)
            reopened = wait("the report reopened after Copy Destination", lambda: report_pid(first))
            copied = wait("a copied destination in the system clipboard", clipboard)
            assert copied == os.fsencode(destination), (os.fsdecode(copied), str(destination))
            capture(output, "03-kde-report-after-copy")
            result["report_processes"] = [first, reopened]
            result["copy_destination_verified"] = True

            result["stage"] = "default dismissal and archive focus"
            key("Return")
            returned = wait("the same archive surface after default Done", focused_archive)
            assert returned["surface"] == window["surface"] and report_pid() is None
            click(folder_point)
            wait("the same pointer click works after focus returns", lambda: selected("Docs"))
            capture(output, "04-archive-focus-restored")
            result["focus_restored"] = True
            with server_trace.open("rb") as events:
                events.seek(offset)
                protocol = events.read()
            parents = re.findall(rb"zxdg_imported_v[12][@#]\d+\.set_parent_of\(", protocol)
            assert len(parents) >= 2, "KWin did not observe the report windows attaching to their parent"
            result["wayland_parent_requests_observed"] = len(parents)
            files = {path.relative_to(destination).as_posix(): path.read_bytes()
                     for path in destination.rglob("*") if path.is_file()}
            assert files == FILES, files.keys()
            assert fixture.read_bytes() == original
            result.update(status="passed", archive_unchanged=True, extracted_files=sorted(files))
        except Exception as error:
            result["reason"] = str(error)
            print(f"{appearance}: {result['stage']}: {error}", file=sys.stderr)
            subprocess.run(["import", "-window", "root", str(output / "failure.png")],
                           check=False, timeout=8)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
            (output / "replay.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]), Path(sys.argv[2]).resolve(), *sys.argv[3:])
