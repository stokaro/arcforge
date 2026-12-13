"""Verify Formats changes the ZIP default in the isolated Plasma session."""

import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import zipfile

from gi.repository import GLib
import pyatspi

from check_wayland_archive_go import keys, walk
from check_wayland_window_captions import capture, window_state


APPLICATION = "org.stokaro.arcforge.desktop"
OTHER = "arcforge-replay-zip-reader.desktop"
ZIP = "application/zip"
SETTINGS = "ArcForge Settings"
BUTTON = "Always Open with ArcForge"


def wait(description, probe):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            if result := probe():
                return result
        except (GLib.Error, LookupError, RuntimeError):
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def run(application, output, source):
    session = output.parent
    isolated = all(
        Path(os.environ.get(variable, "")).resolve() == session / folder
        for variable, folder in (("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                                 ("XDG_RUNTIME_DIR", "runtime"))
    )
    if os.environ.get("ARCFORGE_REPLAY_SESSION") != "plasma" or not isolated:
        raise ValueError("This replay needs the isolated Plasma desktop and its fresh XDG profile.")
    output.mkdir()
    home = output / "settings"
    home.mkdir()
    (home / "settings.json").write_text(json.dumps({"appearance": "light"}) + "\n")
    fixture = output / "Default application.zip"
    with zipfile.ZipFile(fixture, "w") as archive:
        archive.writestr("Notes.txt", "ArcForge default application replay.\n")
    original = fixture.read_bytes()
    applications = session / "data" / "applications"
    if not (applications / APPLICATION).is_file():
        raise ValueError("Install the packaged desktop entry before the replay.")
    (applications / OTHER).write_text(
        "[Desktop Entry]\nType=Application\nName=Replay ZIP Reader\n"
        "Exec=/bin/true %f\nNoDisplay=true\nMimeType=application/zip;\n"
    )
    (session / "config" / "mimeapps.list").write_text(
        f"[Default Applications]\n{ZIP}={OTHER};\n"
    )
    subprocess.run(["update-desktop-database", str(applications)], check=True, timeout=10)

    log = output / "default-application.txt"

    def defaults():
        gio = subprocess.check_output(["gio", "mime", ZIP], text=True, timeout=5)
        xdg = subprocess.check_output(["xdg-mime", "query", "default", ZIP], text=True, timeout=5)
        return {
            "gio": gio.splitlines()[0].rsplit(": ", 1)[-1],
            "xdg_mime": xdg.strip(),
        }, gio

    def record_defaults(stage, values, gio):
        with log.open("a") as stream:
            if stream.tell():
                stream.write("\n")
            stream.write(f"{stage}\n$ gio mime {ZIP}\n{gio}"
                         f"$ xdg-mime query default {ZIP}\n{values['xdg_mime']}\n")

    before, gio = defaults()
    record_defaults("Before pressing the button", before, gio)
    if before != {"gio": OTHER, "xdg_mime": OTHER}:
        raise AssertionError(f"The isolated replay default did not settle: {before}")

    trace = output / "client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {
        "status": "failed", "source_commit": source, "architecture": platform.machine(),
        "application_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "session": "Plasma Wayland", "before": before,
    }
    with trace.open("wb") as stream:
        process = subprocess.Popen([str(application), str(fixture)], env=env, stdout=stream, stderr=stream)
        try:
            def window():
                for app in desktop:
                    if app is not None and app.get_process_id() == process.pid:
                        return next((child for child in app if child and child.name == SETTINGS), None)

            def find(name, role, *states):
                root = window()
                if root is not None:
                    return next(
                        (node for node in walk(root) if node.getRoleName() == role
                         and node.name.startswith(name)
                         and all(node.getState().contains(state) for state in states)),
                        None,
                    )

            def focused(title):
                return window_state(trace).get(title, {}).get("keyboard_focus", False)

            def advance(chord, description, probe, limit):
                for _ in range(limit):
                    if node := probe():
                        return node
                    if not focused(SETTINGS):
                        raise AssertionError("ArcForge Settings lost keyboard focus")
                    keys(chord)
                    time.sleep(0.15)
                return wait(description, probe)

            workspace_title = f"{fixture.name} — ArcForge"
            wait("the ZIP workspace to gain focus", lambda: focused(workspace_title))
            keys("ctrl+comma")
            wait("the native Settings window", lambda: focused(SETTINGS) and window())
            advance("Down", "the Formats page", lambda: find("Formats", "page tab", pyatspi.STATE_SELECTED), 12)
            advance("Tab", "the Formats list", lambda: find("Formats", "list box", pyatspi.STATE_FOCUSED), 12)
            advance("Down", "the selected ZIP row",
                    lambda: find("ZIP, .zip,", "list item", pyatspi.STATE_SELECTED), 2)
            advance("Tab", BUTTON, lambda: find(BUTTON, "button", pyatspi.STATE_FOCUSED, pyatspi.STATE_SENSITIVE), 8)
            capture(output, "01-zip-default-button")
            if not focused(SETTINGS) or not find(BUTTON, "button", pyatspi.STATE_FOCUSED, pyatspi.STATE_SENSITIVE):
                raise AssertionError("The verified button lost focus before the press.")
            keys("Return")

            def changed():
                values, raw = defaults()
                return (values, raw) if values == {"gio": APPLICATION, "xdg_mime": APPLICATION} else None

            def selected_zip_uses_arcforge():
                row = find("ZIP, .zip,", "list item", pyatspi.STATE_SELECTED)
                return row if row and row.name.endswith(", ArcForge") else None

            after, gio = wait("both tools to report ArcForge as ZIP default", changed)
            record_defaults("After pressing Return on Always Open with ArcForge", after, gio)
            row = wait("the Formats row to report ArcForge", selected_zip_uses_arcforge)
            report.update(after=after, activation="Return", button=BUTTON, formats_row=row.name)
            capture(output, "02-zip-default-arcforge")
            keys("Escape")
            wait("the ZIP workspace to regain focus", lambda: focused(workspace_title))
            keys("ctrl+q")
            if process.wait(timeout=15) != 0:
                raise AssertionError("ArcForge did not exit normally.")
            if fixture.read_bytes() != original:
                raise AssertionError("Changing the default application rewrote the ZIP.")
            report["archive_unchanged"] = True
            report["status"] = "passed"
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            report["failure"] = str(error)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
