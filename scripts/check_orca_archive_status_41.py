"""Verify that Orca presents native chooser errors and archive close."""

import hashlib
import html
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import zipfile

from gi.repository import GLib
import pyatspi


ANNOUNCEMENT = "Archive closed."
ORCA_READY = "ORCA: Starting Atspi main event loop"
PICKER_FAILURE = "Could not open the file chooser:"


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
    speech_record = out / "speech-dispatcher.jsonl"
    speech_record.touch()
    (diagnostics / "sitecustomize.py").write_text("""\
import faulthandler
import json
import os
import speechd

faulthandler.dump_traceback_later(10, repeat=True)
send = speechd.SSIPClient.speak


def observe_speak(client, text, *args, **kwargs):
    message_id = send(client, text, *args, **kwargs)
    with open(os.environ["ARCFORGE_SPEECH_RECORD"], "a") as log:
        print(json.dumps({"text": text, "message_id": message_id}), file=log, flush=True)
    return message_id


speechd.SSIPClient.speak = observe_speak
""")
    reader_env = {
        **os.environ, "PYTHONPATH": str(diagnostics), "ARCFORGE_SPEECH_RECORD": str(speech_record),
    }
    with (out / "orca-process.log").open("w") as orca_log, (out / "application.log").open("w") as app_log:
        reader = subprocess.Popen(
            ["orca", "--debug", f"--debug-file={orca_debug}", "-e", "speech", "-d", "braille"],
            env=reader_env, stdout=orca_log, stderr=subprocess.STDOUT,
        )
        try:
            wait_for(lambda: ORCA_READY in orca_debug.read_text(errors="replace"), reader, "Orca readiness")
            report["orca_ready"] = True
            tools = out / "empty-path"
            tools.mkdir()
            env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(out / "portable"), "PATH": str(tools)}
            app = subprocess.Popen([app_path, str(fixture)], env=env, stdout=app_log, stderr=subprocess.STDOUT)
            try:
                replay_archive(app, fixture.name, reader, orca_debug, speech_record, report, out)
            finally:
                stop(app)
                report["fixture_unchanged"] = hashlib.sha256(fixture.read_bytes()).digest() == expected
        finally:
            stop(reader)
    if not report["fixture_unchanged"]:
        raise RuntimeError("The archive changed during the replay")


def replay_archive(app, fixture_name, reader, orca_debug, speech_record, report, out):
    def archive_window():
        try:
            window = run_xdotool("search", "--onlyvisible", "--all", "--pid", str(app.pid), "--name", fixture_name)
        except subprocess.CalledProcessError:
            return None
        return window.splitlines()[0]

    window = wait_for(archive_window, app, "the native archive window")
    run_xdotool("windowactivate", "--sync", window)
    report["loaded_title"] = run_xdotool("getwindowname", window)
    cases = (
        ("picker-unavailable", "ctrl+o", PICKER_FAILURE, 2),
        ("picker-retry", "ctrl+o", PICKER_FAILURE, 2),
        ("close", "ctrl+w", ANNOUNCEMENT, 1),
    )
    for name, shortcut, phrase, priority in cases:
        observation = {"input": shortcut, "events": []}
        report["observations"][name] = observation
        observe_command(window, shortcut, phrase, priority, orca_debug, speech_record, observation,
                        out / f"orca-after-{name}.log")
        observation["title_after"] = run_xdotool("getwindowname", window)
        if reader.poll() is not None:
            raise RuntimeError(f"Orca exited during {name}")
        if (fixture_name in observation["title_after"]) != (name != "close"):
            raise RuntimeError(f"The archive window was in an unexpected state after {name}")
        if run_xdotool("getactivewindow") != window:
            raise RuntimeError(f"The archive window did not retain focus after {name}")
    first, retry = (report["observations"][name]["announcement"] for name in
                    ("picker-unavailable", "picker-retry"))
    if first != retry or "arcforge-alert-gtk executable is missing" not in first:
        raise RuntimeError("The two native chooser attempts did not announce the same backend failure")
    messages = [item["dispatcher_message_id"] for item in report["observations"].values()]
    if len(set(messages)) != len(cases):
        raise RuntimeError("Speech Dispatcher reused a message across distinct native commands")


def observe_command(window, shortcut, phrase, priority, orca_debug, speech_record, observation, log_path):
    focus = run_xdotool("getactivewindow")
    observation["focused_window"] = focus
    if focus != window:
        raise RuntimeError(f"The archive window was unfocused before {shortcut}")
    loop = GLib.MainLoop()

    def announcement(event):
        source_app = event.source.getApplication()
        observation["events"].append({
            "type": str(event.type),
            "message": str(event.any_data),
            "priority": event.detail1,
            "source": source_app.name if source_app is not None else None,
        })

    def press():
        run_xdotool("key", "--clearmodifiers", shortcut)
        return GLib.SOURCE_REMOVE

    def confirm(event):
        source = (event["source"] or "").casefold()
        return (event["message"].startswith(phrase) and event["priority"] == priority
                and source == "arcforge")

    def poll():
        events = [event for event in observation["events"] if confirm(event)]
        if not events:
            return GLib.SOURCE_CONTINUE
        backend = speech_record.read_text(errors="replace")[speech_offset:]
        accepted = [json.loads(line) for line in backend.splitlines(keepends=True)
                    if line.endswith("\n")]
        observation["accepted_by_speech_dispatcher"] = accepted
        messages = {event["message"] for event in events}
        for item in accepted:
            # Remove Orca's SSML word marks before comparing with the event.
            text = html.unescape(re.sub(r"<[^>]*>", "", item["text"]))
            code, _, ids = item["message_id"]
            if text in messages and code == 225 and len(ids) == 1:
                observation["announcement"] = text
                observation["dispatcher_message_id"] = ids[0]
                loop.quit()
                break
        return GLib.SOURCE_CONTINUE

    def stop_observer():
        loop.quit()
        return GLib.SOURCE_CONTINUE

    orca_offset = len(orca_debug.read_text(errors="replace"))
    speech_offset = len(speech_record.read_text(errors="replace"))
    pyatspi.Registry.registerEventListener(announcement, "object:announcement")
    GLib.timeout_add(200, press)
    polling = GLib.timeout_add(100, poll)
    deadline = GLib.timeout_add_seconds(20, stop_observer)
    try:
        loop.run()
    finally:
        GLib.source_remove(polling)
        GLib.source_remove(deadline)
        pyatspi.Registry.deregisterEventListener(announcement, "object:announcement")
        log_path.write_text(orca_debug.read_text(errors="replace")[orca_offset:])
    if "dispatcher_message_id" not in observation:
        raise RuntimeError(f"Missing ArcForge announcement or matching Orca speech for {shortcut}: {phrase}")
    print(f"ArcForge AT-SPI and Orca both observed: {observation['announcement']}")


def main():
    app_path, output = sys.argv[1:]
    out = Path(output)
    report = {"result": "failed", "session": os.environ["XDG_SESSION_TYPE"], "observations": {}}
    try:
        observe(app_path, out, report)
        report["result"] = "passed"
    finally:
        (out / "archive-status.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
