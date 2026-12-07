"""Replay inline rename with physical XTEST input and the Mozc XIM server."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

from gi.repository import GLib
import pyatspi
from Xlib import X, display, error


def run(*arguments):
    return subprocess.check_output(arguments, text=True, timeout=8).strip()


def wait(description, read):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            value = read()
            if value is not None and value is not False:
                return value
        except (GLib.Error, LookupError, RuntimeError):
            pass
        time.sleep(0.13)
    raise RuntimeError(f"Timed out while waiting for {description}")


def nodes(pid):
    stack = [
        app for app in pyatspi.Registry.getDesktop(0)
        if app.get_process_id() == pid
    ]
    while stack:
        node = stack.pop()
        yield node
        stack.extend(node)


def named(pid, name):
    return next((node for node in nodes(pid) if node.name == name), None)


def focused_text(pid):
    for node in nodes(pid):
        if node.getRoleName() in ("entry", "text") and node.getState().contains(pyatspi.STATE_FOCUSED):
            text = node.queryText()
            return text.getText(0, text.characterCount)
    return None


def click(node):
    bounds = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    if bounds.width < 1 or bounds.height < 1:
        raise RuntimeError(f"Accessible row {node.name!r} has no visible bounds")
    run("xdotool", "mousemove", str(bounds.x + bounds.width // 2),
        str(bounds.y + bounds.height // 2), "click", "1")


def keys(*names):
    run("xdotool", "key", "--clearmodifiers", "--delay", "130", *names)


def isolated_ibus_address():
    try:
        address = run("ibus", "address")
    except subprocess.CalledProcessError:
        return None
    return address if address.startswith(("unix:", "tcp:")) else None


def mapped_popup_windows():
    connection = display.Display()
    try:
        windows = set()
        for window in connection.screen().root.query_tree().children:
            try:
                geometry = window.get_geometry()
                if (window.get_attributes().map_state == X.IsViewable
                        and 60 <= geometry.width <= 500 and 20 <= geometry.height <= 400):
                    windows.add(window.id)
            except (error.BadWindow, error.BadDrawable):
                # The input method can destroy the popup between the two requests.
                continue
        return windows
    finally:
        connection.close()


def main(executable, output, source):
    settings = output / "settings"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "favorites_visible": False, "inspector_visible": True,
        "window": {"width": 900, "height": 660},
    }))
    archive = output / "RenameDemo.zip"
    with ZipFile(archive, "x") as zip_file:
        for name in ("notes.txt", "other.txt"):
            zip_file.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), b"Synthetic editor fixture.\n")
    original = archive.read_bytes()
    bus = ("gdbus", "call", "--session", "--dest", "org.a11y.Bus",
           "--object-path", "/org/a11y/bus")
    run(*bus, "--method", "org.freedesktop.DBus.Properties.Set", "org.a11y.Status",
        "IsEnabled", "<true>")
    report = {"status": "failed", "source_commit": source, "display": "X11/Xvfb with Openbox",
              "input_method": "IBus Mozc", "input": "XTEST key and mouse events", "frames": []}

    def capture(name):
        run("import", "-window", "root", str(output / f"{name}.png"))
        report["frames"].append(name)

    with (output / "application.log").open("wb") as log:
        process = subprocess.Popen(
            [executable, archive], stdout=log, stderr=subprocess.STDOUT,
            env={**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings)},
        )
        try:
            pid = process.pid
            window = run("xdotool", "search", "--sync", "--onlyvisible",
                         "--name", "RenameDemo.zip").splitlines()[0]
            run("xdotool", "windowactivate", "--sync", window)
            row = wait("notes.txt in the accessibility tree", lambda: named(pid, "notes.txt"))

            def open_rename(target):
                click(target)
                keys("F2")
                wait("notes.txt in the focused rename field", lambda: focused_text(pid) == "notes.txt")

            def compose(stage):
                report["stage"] = stage
                keys("k", "a", "n", "a")
                wait(f"the actual Mozc candidate in {stage}", lambda: focused_text(pid) == "かな.txt")

            open_rename(row)
            report["ibus_engine_lines"] = [
                line.strip() for line in run("ibus", "list-engine").splitlines()
                if "Japanese" in line or "mozc" in line
            ]
            wait("Mozc registration in IBus", lambda: "mozc-jp" in run("ibus", "list-engine"))
            run("ibus", "engine", "mozc-jp")
            wait("Mozc as active engine", lambda: run("ibus", "engine") == "mozc-jp")
            before = mapped_popup_windows()
            compose("first composition")
            popups = wait("the mapped native candidate popup", lambda: mapped_popup_windows() - before or None)
            capture("01-pending-candidate")

            report["click_away_unix_ns"] = time.time_ns()
            click(wait("other.txt", lambda: named(pid, "other.txt")))
            wait("preserved notes.txt after click-away",
                 lambda: focused_text(pid) is None and named(pid, "notes.txt"))
            report["stage"] = "dismiss the candidate"
            wait("the native candidate popup to close without further input",
                 lambda: popups.isdisjoint(mapped_popup_windows()))
            capture("02-click-away")
            open_rename(wait("notes.txt again", lambda: named(pid, "notes.txt")))
            compose("second composition")
            keys("Return")
            wait("the exact confirmed name in the field", lambda: focused_text(pid) == "かな.txt")
            capture("03-confirmed-candidate")
            keys("Return")
            wait("a staged Japanese name in the archive accessibility tree",
                 lambda: focused_text(pid) is None and named(pid, "かな.txt"))
            capture("04-staged-name")
            if archive.read_bytes() != original:
                raise RuntimeError("Inline rename changed the source ZIP")
            report.update(status="passed", click_away_preserved_original_name=True, popup_dismissed=True,
                          staged_name="かな.txt", archive_unchanged=True)
        finally:
            try:
                if report["status"] != "passed" and process.poll() is None:
                    capture("unverified")
                    try:
                        report["last_focused_text"] = focused_text(process.pid)
                        report["desktop_applications"] = [
                            [app.get_process_id(), app.name] for app in pyatspi.Registry.getDesktop(0)
                        ]
                        report["workspace_accessibles"] = [
                            [node.getRoleName(), node.name] for node in list(nodes(process.pid))[:80]
                        ]
                    except (GLib.Error, LookupError, RuntimeError) as error:
                        report["accessibility_diagnostic"] = str(error)
            finally:
                process.terminate()
                process.wait(timeout=8)
                (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    output = Path(sys.argv[2])
    with (output / "openbox.log").open("wb") as wm_log, (output / "ibus.log").open("wb") as ime_log:
        wm = subprocess.Popen(["openbox"], stdout=wm_log, stderr=subprocess.STDOUT)
        try:
            subprocess.run(
                ["ibus-daemon", "--xim", "--daemonize", "--panel", "disable"],
                stdout=ime_log, stderr=subprocess.STDOUT, check=True, timeout=8,
            )
            address = wait("the isolated IBus address", isolated_ibus_address)
            with (output / "ibus-input-context.log").open("wb") as bus_log:
                monitor = subprocess.Popen(
                    ["dbus-monitor", "--profile", "--address", address,
                     "type='method_call',interface='org.freedesktop.IBus.InputContext'",
                     "type='method_call',interface='org.freedesktop.IBus.Service'"],
                    stdout=bus_log, stderr=subprocess.STDOUT,
                )
                try:
                    main(sys.argv[1], output, sys.argv[3])
                finally:
                    if monitor.poll() is None:
                        monitor.terminate()
                    monitor.wait(timeout=8)
        finally:
            subprocess.run(["ibus", "exit"], timeout=8, stdout=ime_log, stderr=subprocess.STDOUT)
            wm.terminate()
            wm.wait(timeout=8)
