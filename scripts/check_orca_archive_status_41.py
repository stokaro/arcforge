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

from check_wayland_window_captions import window_state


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
    app_trace = out / "application.log"
    orca_trace = out / "orca-process.log"
    wayland = os.environ["XDG_SESSION_TYPE"] == "wayland"
    if wayland:
        # Orca 46 reads the host XKB map through xkbcomp even with GDK on
        # Wayland. Only ArcForge must run without access to the X11 display.
        reader_env["WAYLAND_DEBUG"] = "client"
    reader_command = ["orca", "--debug", f"--debug-file={orca_debug}", "-e", "speech", "-d", "braille"]
    if wayland:
        # GNOME can start its own Orca when the session enables the screen reader.
        reader_command.append("--replace")
    with orca_trace.open("w") as orca_log, app_trace.open("w") as app_log:
        reader = subprocess.Popen(
            reader_command,
            env=reader_env, stdout=orca_log, stderr=subprocess.STDOUT,
        )
        try:
            wait_for(lambda: ORCA_READY in orca_debug.read_text(errors="replace"), reader, "Orca readiness")
            report["orca_ready"] = True
            if wayland:
                wait_for(lambda: "wl_compositor" in orca_trace.read_text(errors="replace"),
                         reader, "Orca connecting to the native Wayland compositor")
                report["orca_wayland_client"] = True
            tools = out / "empty-path"
            tools.mkdir()
            env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(out / "portable"), "PATH": str(tools)}
            if wayland:
                env.pop("DISPLAY", None)
                env["WAYLAND_DEBUG"] = "client"
            app = subprocess.Popen([app_path, str(fixture)], env=env, stdout=app_log, stderr=subprocess.STDOUT)
            try:
                replay_archive(app, fixture.name, reader, orca_debug, speech_record, report, out,
                               app_trace if wayland else None)
            finally:
                stop(app)
                report["fixture_unchanged"] = hashlib.sha256(fixture.read_bytes()).digest() == expected
        finally:
            stop(reader)
    if not report["fixture_unchanged"]:
        raise RuntimeError("The archive changed during the replay")


def find_active_window(app, fixture_name, app_trace):
    if app_trace is not None:
        def active_wayland():
            return next(((state["surface"], title) for title, state in window_state(app_trace).items()
                         if state["keyboard_focus"]), None)

        return active_wayland

    def archive_window():
        try:
            window = run_xdotool("search", "--onlyvisible", "--all", "--pid", str(app.pid), "--name", fixture_name)
        except subprocess.CalledProcessError:
            return None
        return window.splitlines()[0]

    window = wait_for(archive_window, app, "the native archive window")
    run_xdotool("windowactivate", "--sync", window)

    def active_x11():
        active = run_xdotool("getactivewindow")
        return active, run_xdotool("getwindowname", active)

    return active_x11


def replay_archive(app, fixture_name, reader, orca_debug, speech_record, report, out, app_trace):
    active_window = find_active_window(app, fixture_name, app_trace)
    window, title = wait_for(
        lambda: (current := active_window()) and fixture_name in current[1] and current,
        app, "the native archive window with keyboard focus",
    )
    report["loaded_title"] = title
    if app_trace is not None:
        report["arcforge_wayland_client"] = True
    cases = (
        ("picker-unavailable", "ctrl+o", PICKER_FAILURE, 2),
        ("picker-retry", "ctrl+o", PICKER_FAILURE, 2),
        ("close", "ctrl+w", ANNOUNCEMENT, 1),
    )
    for name, shortcut, phrase, priority in cases:
        observation = {"input": shortcut, "events": []}
        report["observations"][name] = observation
        observe_command(active_window, window, shortcut, phrase, priority, orca_debug, speech_record, observation,
                        out / f"orca-after-{name}.log")
        def expected_window():
            current = active_window()
            if current and current[0] == window and (fixture_name in current[1]) == (name != "close"):
                return current
            return None

        _, observation["title_after"] = wait_for(
            expected_window, app, f"the same focused window after {name}",
        )
        if reader.poll() is not None:
            raise RuntimeError(f"Orca exited during {name}")
    first, retry = (report["observations"][name]["announcement"] for name in
                    ("picker-unavailable", "picker-retry"))
    if first != retry or "arcforge-alert-gtk executable is missing" not in first:
        raise RuntimeError("The two native chooser attempts did not announce the same backend failure")
    messages = [item["dispatcher_message_id"] for item in report["observations"].values()]
    if len(set(messages)) != len(cases):
        raise RuntimeError("Speech Dispatcher reused a message across distinct native commands")


def observe_command(active_window, window, shortcut, phrase, priority, orca_debug, speech_record, observation, log_path):
    focused = active_window()
    if focused is None or focused[0] != window:
        raise RuntimeError(f"The archive window was unfocused before {shortcut}")
    observation["focused_window"] = focused[0]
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
