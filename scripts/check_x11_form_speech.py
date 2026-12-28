"""Listen for the short and full New Archive controls on an isolated X11 desktop."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from xml.etree import ElementTree


def spoken_button(text, label):
    # Orca can send SSML with a <mark> before each word. Only the text
    # content reaches speech. Require the button role with the full label.
    if text.lstrip().startswith("<"):
        try:
            text = "".join(ElementTree.fromstring(text).itertext())
        except ElementTree.ParseError:
            return False
    phrase = " ".join(text.split()).casefold().rstrip(".")
    return phrase == f"{label} push button".casefold()


def stop(process):
    if process and process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def run(application, output, source):
    if (os.getenv("RUNNER_ENVIRONMENT") != "github-hosted" or os.getenv("ARCFORGE_REPLAY_SESSION") != "x11"
            or os.getenv("GITHUB_ACTIONS") != "true"):
        raise RuntimeError("Run on a disposable hosted X11 desktop.")
    import pyatspi
    from gi.repository import GLib

    from check_wayland_archive_go import keys, wait, walk
    from check_x11_archive_open_scroll import active_window
    from check_x11_document_windows import visible_windows

    output.mkdir()
    report = {"source_commit": source, "status": "failed", "steps": []}
    record = output / "speech.jsonl"
    record.touch()
    debug = output / "orca-debug.log"
    debug.touch()
    desktop = pyatspi.Registry.getDesktop(0)
    # The Orca status replay (#41) recorded the strings *after* the real
    # Speech Dispatcher call returned. Restrict this observer to Orca.
    observer = output / "observer"
    observer.mkdir()
    (observer / "sitecustomize.py").write_text("""
import json
import os
import speechd

speak = speechd.SSIPClient.speak

def observed(client, text, *args, **kwargs):
    result = speak(client, text, *args, **kwargs)
    with open(os.environ["ARCFORGE_SPEECH_RECORD"], "a") as stream:
        print(json.dumps({"text": text, "message_id": result}), file=stream)
    return result

speechd.SSIPClient.speak = observed
""")

    def focused():
        try:
            app = next((node for node in desktop if node.name == "arcforge"), None)
            if app:
                return next((node.name for node in walk(app)
                             if node.getState().contains(pyatspi.STATE_FOCUSED)), None)
        except GLib.Error:
            return None

    def listen(label):
        start = record.stat().st_size
        visited = []
        report["steps"].append({"control": label, "visited": visited})
        for _ in range(32):
            if active_window() != window:
                raise RuntimeError("New Archive lost the keyboard.")
            keys("Tab")
            time.sleep(0.35)
            name = focused()
            visited.append(name)
            if name == label:
                break
        else:
            raise RuntimeError(f"Tab did not reach {label}: {visited}")

        def spoken():
            with record.open() as stream:
                stream.seek(start)
                return any(spoken_button(json.loads(line)["text"], label)
                           for line in stream if line.endswith("\n"))

        wait(f"Orca to send {label} to Speech Dispatcher", spoken)
        report["steps"][-1]["spoken"] = True

    reader = process = None
    with tempfile.TemporaryDirectory(prefix="ArcForge.") as folder, (output / "replay.log").open("w") as log:
        try:
            reader = subprocess.Popen(
                ["orca", "--debug", f"--debug-file={debug}", "-e", "speech", "-d", "braille"],
                env={**os.environ, "PYTHONPATH": str(observer), "ARCFORGE_SPEECH_RECORD": str(record)},
                stdout=log, stderr=subprocess.STDOUT,
            )
            wait("Orca", lambda: "ORCA: Starting Atspi main event loop" in debug.read_text(errors="replace"))
            file = Path(folder) / "Notes.txt"
            file.write_text("Field notes\n")
            settings = output / "settings"
            settings.mkdir()
            process = subprocess.Popen(
                [application, "--compress", "--", file],
                env={**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WINIT_UNIX_BACKEND": "x11"},
                stdout=log, stderr=subprocess.STDOUT,
            )
            window = wait("New Archive", lambda: next((handle for handle, title in visible_windows(process.pid).items()
                                                       if title == "New Archive"), None))
            wait("focus on the name", lambda: active_window() == window and focused() == "Name")
            for title in ("More Options", "Fewer Options"):
                listen(title)
                keys("space")
                time.sleep(0.65)
            wait("the short form again", lambda: active_window() == window and focused() == "Name")
            keys("Escape")
            if process.wait(timeout=10) or list(Path(folder).iterdir()) != [file] or file.read_text() != "Field notes\n":
                raise RuntimeError("Cancel must leave only the original file.")
            report["status"] = "passed"
        finally:
            stop(process)
            stop(reader)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
