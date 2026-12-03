"""Verify that AT-SPI can operate the separate ArcForge Settings window."""

import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time

from gi.repository import GLib
import pyatspi


STARTUP_PROMPT = "Drop an archive here to open"


def walk(node, depth=0):
    yield node
    if depth < 12:
        for index in range(min(node.childCount, 200)):
            try:
                child = node.getChildAtIndex(index)
                if child is not None:
                    yield from walk(child, depth + 1)
            except (GLib.Error, LookupError, RuntimeError):
                continue


def find(root, name):
    return next((node for node in walk(root) if node.name == name), None)


def wait(description, predicate):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            result = predicate()
            if result:
                return result
        except (GLib.Error, LookupError, RuntimeError):
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def key(chord):
    subprocess.run(["xdotool", "key", "--clearmodifiers", chord], check=True, timeout=5)


def window_id():
    return subprocess.check_output(["xdotool", "getactivewindow"], text=True, timeout=5).strip()


def push(node, name):
    action = node.queryAction()
    actions = [action.getName(index) for index in range(action.nActions)]
    assert actions and action.doAction(0), (name, actions)
    return actions


def write_capture(output, name):
    subprocess.run(
        ["import", "-window", window_id(), "-frame", str(output / f"{name}.png")],
        check=True, timeout=8,
    )


def run(application, output):
    output.mkdir()
    home = output / "portable"
    home.mkdir()
    preferences = home / "settings.json"
    preferences.write_text('{"appearance":"light","window":{"width":1040,"height":700}}\n')
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(home)}
    env.pop("WAYLAND_DISPLAY", None)
    report = {"source": env["SOURCE"], "architecture": platform.machine(), "status": "failed"}
    proc = None
    desktop = pyatspi.Registry.getDesktop(0)
    try:
        with (output / "application.log").open("xb") as log:
            proc = subprocess.Popen([str(application.resolve())], env=env, stdout=log, stderr=log)
            app = wait(
                "the root ArcForge AT-SPI tree",
                lambda: next((app for app in desktop if find(app, STARTUP_PROMPT)), None),
            )
            root_id = window_id()
            write_capture(output, "01-workspace")
            key("ctrl+comma")
            settings_id = wait("Settings to gain focus", lambda: window_id() if window_id() != root_id else None)
            toolbar = wait("Toolbar in the Settings AT-SPI tree", lambda: find(app, "Toolbar"))
            report["toolbar_actions"] = push(toolbar, "Toolbar")
            controls = {}
            for name in ("Text only", "Show Files", "Restore defaults"):
                node = wait(f"{name} in the Settings AT-SPI tree", lambda: find(app, name))
                controls[name] = node.getRoleName()
            report["settings_roles"] = controls
            write_capture(output, "02-settings")
            text = find(app, "Text only")
            report["label_actions"] = push(text, "Text only")
            wait("Text only in the saved preferences", lambda: (
                json.loads(preferences.read_text()).get("desktop_toolbar", {}).get("labels") == "text"
            ))
            key("Escape")
            wait("workspace focus and accessibility after Settings closes", lambda: (
                window_id() == root_id and find(app, STARTUP_PROMPT) and find(app, "Restore defaults") is None
            ))
            write_capture(output, "03-workspace-after-settings")
            key("ctrl+comma")
            toolbar = wait("Toolbar in the recreated Settings tree", lambda: find(app, "Toolbar"))
            assert window_id() != settings_id, "Settings reopened in the old native window"
            report["reopened_toolbar_actions"] = push(toolbar, "Toolbar")
            restore = wait("Restore defaults in the recreated Settings tree", lambda: find(app, "Restore defaults"))
            report["restore_actions"] = push(restore, "Restore defaults")
            wait("Automatic in the saved preferences", lambda: (
                json.loads(preferences.read_text()).get("desktop_toolbar", {}).get("labels") == "automatic"
            ))
            write_capture(output, "04-recreated-settings")
            key("Escape")
            wait("workspace focus after the second close", lambda: (
                window_id() == root_id and find(app, STARTUP_PROMPT) and find(app, "Restore defaults") is None
            ))
            key("alt+F4")
            assert proc.wait(timeout=8) == 0
        report["status"] = "passed"
    except Exception as error:
        report["reason"] = str(error)
        try:
            write_capture(output, "failure")
        except Exception:
            pass
        raise
    finally:
        if proc and proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]))
