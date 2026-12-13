"""Verify native preparation and cleanup of a paged preview on GNOME Wayland."""

import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import time

import pyatspi

from check_wayland_archive_go import find, snapshot, walk
from check_wayland_detached_preview import activate
from check_wayland_window_captions import key, window_state
from probe_preview_spool import digest


PREPARE = "Prepare Paged Preview"
CANCELLED = "Preview canceled."
MODES = ("stop", "switch", "replace", "gzip")


def wait(description, predicate, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if observation := predicate():
            return observation
        time.sleep(0.08)
    raise AssertionError(f"Timed out waiting for {description}")


def run_case(application, fixtures, output, mode, evidence):
    name = "Unknown.txt.gz" if mode == "gzip" else "Solid.7z"
    entry = "Unknown.txt" if mode == "gzip" else "Preview.txt"
    title = f"{entry} — Preview"
    archive = output / name
    scratch = output / "scratch"
    portable = output / "portable"
    home = output / "home"
    for directory in (scratch, portable, home):
        directory.mkdir(parents=True)
    shutil.copyfile(fixtures / name, archive)
    original = digest(archive)
    replacement = output / "Replacement.7z"
    if mode == "replace":
        shutil.copyfile(archive, replacement)
    (portable / "settings.json").write_text(
        '{"appearance":"light","window":{"width":1040,"height":700}}\n'
    )
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "HOME": str(home),
           "TMPDIR": str(scratch), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    trace = output / "wayland-client.log"

    def state(caption):
        return next((value for label, value in window_state(trace).items()
                     if label == caption or (caption == name and name in label)), None)

    def focused(caption):
        return (value := state(caption)) and value["keyboard_focus"] and value

    def window(caption):
        return next((frame for app in desktop for frame in app if frame.name == caption
                     or (caption == name and name in frame.name)), None)

    def control(caption, label, role=None):
        return (root := window(caption)) and find(root, label, role)

    def selected(row_name):
        row = control(name, row_name, "table row")
        return bool(row and row.getState().contains(pyatspi.STATE_SELECTED))

    def copies():
        return list(scratch.glob("arcforge-*/session-*/work-*/preview"))

    def progress():
        files = copies()
        root = window(title)
        if len(files) != 1 or root is None:
            return None
        try:
            size = files[0].stat().st_size
        except FileNotFoundError:
            return None
        if mode == "gzip":
            return next((node.name for node in walk(root) if size > 0
                         and node.name.startswith("Reading preview") and " of " not in node.name), None)
        return next((node.name for node in walk(root) if size == 0
                     and node.name.startswith("Reaching the file") and node.name.endswith(" decoded")), None)

    def closed_and_clean(folder):
        return state(title) is None and not folder.exists() and not copies()

    with trace.open("xb") as log:
        process = subprocess.Popen([application, archive], env=env, stdout=log, stderr=log)
        try:
            workspace = wait("the archive workspace", lambda: focused(name), seconds=75)
            wait("the target archive row", lambda: control(name, entry, "table row"))
            key("Down")
            if mode != "gzip":
                wait("the first solid member selected", lambda: selected("Earlier.txt"))
                key("Down")
            wait("the preview target selected", lambda: selected(entry))
            key("space")
            wait("the separate native preview focused", lambda: focused(title))
            prepare = wait("the explicit preparation action", lambda: control(title, PREPARE))
            assert not copies(), "opening the preview prepared a copy automatically"
            if mode == "gzip":
                assert control(title, "File size: Unknown"), "unknown gzip size was not shown"
            snapshot(output / "01-prepare.png")
            activate(prepare)
            evidence["progress"] = wait("real decoded byte progress", progress)
            snapshot(output / "02-progress.png")
            if mode != "gzip":
                assert progress(), "the target started writing before the action"
                (spool,) = copies()
                directory = spool.parent

            if mode == "switch":
                key("alt+Escape")
                wait("focus returned to the original archive window",
                     lambda: focused(name) and focused(name)["surface"] == workspace["surface"])
                assert progress(), "the target started writing before the selection gesture"
                key("Up")
                wait("the earlier row selected and the preview copy removed",
                     lambda: selected("Earlier.txt") and closed_and_clean(directory))
                snapshot(output / "03-selection-changed.png")
            elif mode == "replace":
                replacement.replace(archive)
                wait("the stale preview closed and Reopen offered",
                     lambda: closed_and_clean(directory) and control(name, "Reopen"))
                snapshot(output / "03-source-replaced.png")
            elif mode == "stop":
                started = time.monotonic()
                activate(wait("Stop during real preparation", lambda: control(title, "Stop")))
                ready = wait("Stop to cancel preparation and remove the private copy",
                             lambda: control(name, CANCELLED) and not directory.exists()
                             and control(title, PREPARE))
                evidence["stop_cleanup_upper_bound_ms"] = (time.monotonic() - started) * 1000
                snapshot(output / "03-stopped.png")
                activate(ready)

            if mode in ("stop", "gzip"):
                wait("the verified original-byte page", lambda: control(title, "Data verified"), seconds=90)
                (spool,) = copies()
                evidence["bytes"] = spool.stat().st_size
                assert evidence["bytes"] == (192 if mode == "gzip" else 96) * 1024**2
                with spool.open("rb") as payload:
                    assert payload.read(11) == b"Block 0000\n"
                snapshot(output / "04-verified.png")
                assert focused(title), "the preview lost focus before Escape"
                key("Escape")
                wait("the preview closed and the private copy removed", lambda: closed_and_clean(spool.parent))
            assert not copies() and digest(archive) == original
            evidence["status"] = "passed"
        except Exception as error:
            evidence["reason"] = str(error)
            evidence["windows"] = window_state(trace)
            snapshot(output / "failed.png")
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("source")
    args = parser.parse_args()
    if os.environ.get("ARCFORGE_REPLAY_SESSION") != "gnome" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("run within the disposable GNOME desktop on a GitHub-hosted runner")
    fixtures = Path(os.environ["ARCFORGE_LARGE_PREVIEW_FIXTURES"])
    args.output.mkdir()
    subprocess.run(["gsettings", "set", "org.gnome.desktop.wm.keybindings", "cycle-windows",
                    "['<Alt>Escape']"], check=True, timeout=5)
    result = {"status": "failed", "source": args.source, "architecture": platform.machine(), "cases": {}}
    failures = []
    try:
        for mode in MODES:
            evidence = {"status": "failed"}
            result["cases"][mode] = evidence
            try:
                run_case(args.application, fixtures, args.output / mode, mode, evidence)
            except Exception as error:
                failures.append(f"{mode}: {error}")
        if failures:
            raise AssertionError("\n".join(failures))
        result["status"] = "passed"
    finally:
        (args.output / "replay.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
