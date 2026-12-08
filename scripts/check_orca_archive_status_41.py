"""Verify what Orca presents after a real desktop archive close."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zipfile

from gi.repository import GLib
import pyatspi


ANNOUNCEMENT = "Archive closed."
ORCA_READY = "ORCA: Starting Atspi main event loop"
SPOKEN = f"SPEECH OUTPUT: '{ANNOUNCEMENT}'"


def run_xdotool(*args):
    return subprocess.check_output(["xdotool", *args], text=True, timeout=5).strip()


def wait_for(predicate, process, description):
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"{description}: process exited {process.returncode}")
        value = predicate()
        if value:
            return value
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {description}")


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def observe(app_path, out, report):
    fixture = out / "Orca Status.zip"
    with zipfile.ZipFile(fixture, "x") as archive:
        entry = zipfile.ZipInfo("Sample note.txt", (2026, 1, 15, 10, 30, 0))
        archive.writestr(entry, "Public synthetic fixture for ArcForge accessibility.\n")
    expected = hashlib.sha256(fixture.read_bytes()).digest()
    orca_debug = out / "orca-debug.log"
    orca_debug.touch()
    diagnostics = out / "orca-python"
    diagnostics.mkdir()
    (diagnostics / "sitecustomize.py").write_text(
        "import faulthandler\nfaulthandler.dump_traceback_later(10, repeat=True)\n"
    )
    reader_env = {**os.environ, "PYTHONPATH": str(diagnostics)}
    with (out / "orca-process.log").open("w") as orca_log, (out / "application.log").open("w") as app_log:
        reader = subprocess.Popen(
            ["orca", "--debug", f"--debug-file={orca_debug}", "-e", "speech", "-d", "braille"],
            env=reader_env, stdout=orca_log, stderr=subprocess.STDOUT,
        )
        try:
            wait_for(lambda: ORCA_READY in orca_debug.read_text(errors="replace"), reader, "Orca readiness")
            report["orca_ready"] = True
            env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(out / "portable")}
            app = subprocess.Popen([app_path, str(fixture)], env=env, stdout=app_log, stderr=subprocess.STDOUT)
            try:
                replay_close(app, fixture.name, reader, orca_debug, report, out)
            finally:
                stop(app)
                report["fixture_unchanged"] = hashlib.sha256(fixture.read_bytes()).digest() == expected
        finally:
            stop(reader)
    if not report["fixture_unchanged"]:
        raise RuntimeError("The archive changed during the close replay")


def replay_close(app, fixture_name, reader, orca_debug, report, out):
    def archive_window():
        try:
            window = run_xdotool("search", "--onlyvisible", "--all", "--pid", str(app.pid), "--name", fixture_name)
        except subprocess.CalledProcessError:
            return None
        return window.splitlines()[0]

    window = wait_for(archive_window, app, "the native archive window")
    run_xdotool("windowactivate", "--sync", window)
    report["loaded_title"] = run_xdotool("getwindowname", window)

    def announcement(event):
        source_app = event.source.getApplication()
        report["events"].append({
            "type": str(event.type),
            "message": str(event.any_data),
            "priority": event.detail1,
            "source": source_app.name if source_app is not None else None,
        })

    def press_close():
        report["focus_before_close"] = run_xdotool("getactivewindow")
        if report["focus_before_close"] == window:
            report["input"] = "Ctrl+W"
            run_xdotool("key", "--clearmodifiers", "ctrl+w")
        return GLib.SOURCE_REMOVE

    def close_observed():
        speech_log = orca_debug.read_text(errors="replace")[orca_offset:]
        if any(confirm(event) for event in report["events"]) and SPOKEN in speech_log:
            pyatspi.Registry.stop()
            return GLib.SOURCE_REMOVE
        return GLib.SOURCE_CONTINUE

    def stop_observer():
        pyatspi.Registry.stop()
        return GLib.SOURCE_REMOVE

    def confirm(event):
        source = (event["source"] or "").casefold()
        return event["message"] == ANNOUNCEMENT and source == "arcforge"

    orca_offset = len(orca_debug.read_text(errors="replace"))
    pyatspi.Registry.registerEventListener(announcement, "object:announcement")
    GLib.timeout_add(200, press_close)
    GLib.timeout_add(100, close_observed)
    GLib.timeout_add_seconds(35, stop_observer)
    pyatspi.Registry.start()
    pyatspi.Registry.deregisterEventListener(announcement, "object:announcement")

    report["orca_alive_after_close"] = reader.poll() is None
    report["title_after_close"] = run_xdotool("getwindowname", window)
    post_input = orca_debug.read_text(errors="replace")[orca_offset:]
    report["speech"] = [line.strip() for line in post_input.splitlines() if SPOKEN in line]
    (out / "orca-after-close.log").write_text(post_input)
    if report.get("input") != "Ctrl+W" or fixture_name in report["title_after_close"]:
        raise RuntimeError("The focused ArcForge window did not close the archive")
    if not any(confirm(event) for event in report["events"]):
        raise RuntimeError("AT-SPI did not observe the archive close announcement from ArcForge")
    if not report["orca_alive_after_close"] or not report["speech"]:
        raise RuntimeError("Orca did not present the archive close announcement as speech")
    print(f"ArcForge AT-SPI and Orca both observed: {ANNOUNCEMENT}")


def main():
    app_path, output = sys.argv[1:]
    out = Path(output)
    report = {"result": "failed", "session": os.environ["XDG_SESSION_TYPE"], "events": []}
    try:
        observe(app_path, out, report)
        report["result"] = "passed"
    finally:
        (out / "archive-status.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
