"""Replay Open by Path with native input and dialogs on nested Wayland."""

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import time
from zipfile import ZipFile, ZipInfo

from gi.repository import GLib
import pyatspi

from check_wayland_archive_close import Observation, active_helper, click, keys


def create_archive(path, member):
    with ZipFile(path, "x") as archive:
        entry = ZipInfo(member, (2026, 1, 15, 10, 30, 0))
        archive.writestr(entry, b"ArcForge native path replay.\n")


def wait_for_path(app, helper, expected):
    """Validate focus and the entire native field, including clipped text."""
    deadline = time.monotonic() + 10
    observed = None
    while time.monotonic() < deadline:
        helper_pid = active_helper(app, helper)
        if helper_pid:
            try:
                desktop = pyatspi.Registry.getDesktop(0)
                nodes = [process for process in desktop if process.get_process_id() == helper_pid]
                while nodes:
                    node = nodes.pop()
                    if node.getRoleName() in ("text", "entry") and node.getState().contains(pyatspi.STATE_FOCUSED):
                        field = node.queryText()
                        observed = field.getText(0, field.characterCount)
                        if observed == str(expected):
                            return
                    nodes.extend(node)
            except (GLib.Error, LookupError, RuntimeError):
                # The accessibility tree can be rebuilt as the prompt maps.
                pass
        time.sleep(0.1)
    raise AssertionError(f"Expected focused {helper} field with {str(expected)!r}, observed {observed!r}")


def run(options):
    output = options.output.resolve()
    output.mkdir()
    settings = output / "portable"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 1040, "height": 700},
    }) + "\n")
    home = output / "home"
    for folder in ("Archives", "Projects"):
        (home / folder).mkdir(parents=True)

    original, replacement = output / "Original.zip", output / "Next.zip"
    create_archive(original, "OriginalRecord.txt")
    create_archive(replacement, "OpenedRecord.txt")
    archives = (original, replacement)
    starting_bytes = [archive.read_bytes() for archive in archives]
    report = {
        "status": "failed", "source_commit": options.source,
        "desktop": os.environ["XDG_CURRENT_DESKTOP"],
        "platform": f"{platform.system()} {platform.machine()}",
        "input": "XTEST to the nested compositor", "path_check": "AT-SPI",
        "alert_helper": options.helper, "frames": [],
    }
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(settings),
           "WAYLAND_DEBUG": "client", "OMP_THREAD_LIMIT": "1", "QT_LINUX_ACCESSIBILITY_ALWAYS_ON": "1"}
    env.pop("DISPLAY")
    trace_path = output / "wayland-client.log"

    with trace_path.open("wb") as trace:
        app = subprocess.Popen([options.application, original], env=env, stdout=trace, stderr=subprocess.STDOUT)
        screen = Observation(app, output, report)
        try:
            initial = screen.wait("01-original", ("original.zip", "archive info"), capture=True)
            file_heading = screen.label("File", initial, (0, 0, 660, 450))

            def open_path(frame, expected):
                keys("alt+f")
                menu = screen.wait("File menu", ("by path",))
                x, y = file_heading
                click(screen.label("by", menu, (x - 15, y + 30, x + 215, y + 130)))
                wait_for_path(app, options.helper, expected)
                subprocess.run(["import", "-window", "root", str(output / f"{frame}.png")],
                               check=True, timeout=6)
                report["frames"].append(frame)

            open_path("02-owned-prompt", original)
            keys("ctrl+a")
            subprocess.run(["xdotool", "type", "--clearmodifiers", str(replacement)], check=True, timeout=8)
            wait_for_path(app, options.helper, replacement)
            click(file_heading)
            # The parent menu contains New Archive. The modal should prevent it from opening.
            screen.wait("File menu blocked", ("original.zip",), ("new archive",))
            wait_for_path(app, options.helper, replacement)

            keys("Escape")
            screen.wait("03-cancelled", ("original.zip",), ("archive path", "next.zip"), capture=True)
            assert active_helper(app, options.helper) is None
            open_path("04-retained-draft", replacement)
            keys("Return")
            screen.wait("05-opened", ("next.zip",), ("archive path", "original.zip"), capture=True)
            assert active_helper(app, options.helper) is None
            assert starting_bytes == [archive.read_bytes() for archive in archives]
            protocol = trace_path.read_text(errors="replace")
            assert "zxdg_exporter_v2" in protocol and protocol.count(".export_toplevel(") >= 2
            assert 'set_title("Next.zip' in protocol
            report.update(status="verified", owner_blocked=True, escape_kept_archive=True,
                          draft_retained=True, return_opened_archive=True, source_unchanged=True)
            report.pop("last_stage", None)
            report.pop("last_text", None)
            print(f"Verified the native Wayland path prompt using {options.helper}", flush=True)
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(timeout=3)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path, help="New directory for the fixtures, frames, and report")
    parser.add_argument("--source", required=True, help="Commit used to build the application and helper")
    parser.add_argument("--helper", choices=("arcforge-alert-gtk", "arcforge-alert-kde"), required=True)
    if os.environ.get("XDG_SESSION_TYPE") != "wayland" or not all(
        os.environ.get(name) for name in ("DISPLAY", "WAYLAND_DISPLAY")
    ):
        parser.error("Use an isolated Wayland desktop nested in X11")
    run(parser.parse_args())
