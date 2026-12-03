"""Operate ArcForge Settings through AT-SPI in a nested Wayland session."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time

from gi.repository import GLib
import pyatspi


PROMPT = "Drop an archive here to open"
SETTINGS = "ArcForge Settings"
ROOT = "ArcForge"
PROTOCOL = re.compile(
    r'(xdg_wm_base|xdg_surface|xdg_toplevel|wl_keyboard)[@#](\d+)\.'
    r'(get_xdg_surface|get_toplevel|set_title|destroy|enter|leave)\((.*)\)'
)
OBJECT = re.compile(r'(xdg_surface|xdg_toplevel|wl_surface)[@#](\d+)')


def find(node, name, depth=0):
    if node.name == name:
        return node
    if depth < 12:
        for index in range(min(node.childCount, 200)):
            try:
                child = node.getChildAtIndex(index)
                match = find(child, name, depth + 1) if child is not None else None
                if match is not None:
                    return match
            except (GLib.Error, LookupError, RuntimeError):
                continue
    return None


def wait(description, predicate):
    deadline = time.monotonic() + 16
    while time.monotonic() < deadline:
        try:
            result = predicate()
            if result is not None and result is not False:
                return result
        except (GLib.Error, LookupError, RuntimeError):
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def key(chord):
    subprocess.run(["xdotool", "key", "--clearmodifiers", chord], check=True, timeout=5)


def capture(output, name):
    subprocess.run(
        ["import", "-window", "root", str(output / f"{name}.png")],
        check=True,
        timeout=8,
    )


def activate(node):
    action = node.queryAction()
    names = [action.getName(index) for index in range(action.nActions)]
    assert "click" in names and action.doAction(names.index("click")), (node.name, names)
    return names


def window_state(log):
    surfaces = {}
    toplevels = {}
    titles = {}
    focused = {}
    created = []
    for kind, ident, event, args in PROTOCOL.findall(log.read_text(errors="replace")):
        objects = dict(OBJECT.findall(args))
        if event == "get_xdg_surface":
            surfaces[objects["xdg_surface"]] = objects["wl_surface"]
        elif event == "get_toplevel":
            toplevels[objects["xdg_toplevel"]] = surfaces[ident]
        elif event == "set_title":
            title = args.strip('"')
            if title == SETTINGS and ident not in titles:
                created.append({"toplevel": ident, "surface": toplevels[ident]})
            titles[ident] = title
        elif kind == "xdg_toplevel" and event == "destroy":
            titles.pop(ident, None)
            toplevels.pop(ident, None)
        elif kind == "wl_keyboard" and event == "enter":
            focused[ident] = objects["wl_surface"]
        elif kind == "wl_keyboard" and event in ("leave", "destroy"):
            focused.pop(ident, None)

    live = {title: toplevels[ident] for ident, title in titles.items()}
    active = {title for title, surface in live.items() if surface in focused.values()}
    return live, active, created


def run(args):
    output = args.output.resolve()
    output.mkdir()
    home = output / "portable"
    home.mkdir()
    preferences = home / "settings.json"
    preferences.write_text('{"appearance":"light","window":{"width":1040,"height":700}}\n')
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    report = {
        "source": args.source,
        "architecture": platform.machine(),
        "desktop": env["XDG_CURRENT_DESKTOP"],
        "wayland_display": env["WAYLAND_DISPLAY"],
        "status": "failed",
    }
    proc = None
    desktop = pyatspi.Registry.getDesktop(0)

    def verify_workspace():
        live, active, _ = window_state(trace)
        return (
            ROOT in active
            and SETTINGS not in live
            and find(app, PROMPT) is not None
            and find(app, "Text only") is None
        )

    def open_settings(count):
        key("ctrl+comma")
        _, _, creations = wait(
            "a newly focused Settings Wayland toplevel",
            lambda: (
                state if SETTINGS in (state := window_state(trace))[1]
                and len(state[2]) == count else None
            ),
        )
        report["settings_toplevels"] = creations

    def close_settings():
        key("Escape")
        wait("workspace focus after destroying Settings", verify_workspace)

    def labels_match(mode):
        return json.loads(preferences.read_text()).get("desktop_toolbar", {}).get("labels") == mode

    try:
        with trace.open("xb") as log:
            proc = subprocess.Popen([str(args.application.resolve())], env=env, stdout=log, stderr=log)
            app = wait(
                "the root ArcForge AT-SPI tree",
                lambda: next((node for node in desktop if find(node, PROMPT) is not None), None),
            )
            wait("workspace Wayland focus", verify_workspace)
            capture(output, "01-workspace")
            open_settings(1)
            if args.expect_missing:
                deadline = time.monotonic() + 3
                while time.monotonic() < deadline:
                    assert find(app, "Toolbar") is None, "Baseline already exposes Settings Toolbar"
                    time.sleep(0.1)
                capture(output, "02-settings-without-atspi-toolbar")
                report["missing_toolbar_observed"] = True
                close_settings()
                report["status"] = "control-confirmed"
                return

            toolbar = wait("Settings Toolbar in AT-SPI", lambda: find(app, "Toolbar"))
            report["toolbar_actions"] = activate(toolbar)
            controls = {}
            for name in ("Text only", "Show Files", "Restore defaults"):
                node = wait(f"{name} in the Settings AT-SPI tree", lambda: find(app, name))
                controls[name] = node.getRoleName()
            report["settings_roles"] = controls
            assert controls["Text only"] == "radio button", controls
            assert controls["Show Files"] == "check box", controls
            assert controls["Restore defaults"] in {"button", "push button"}, controls
            capture(output, "02-settings")
            report["label_actions"] = activate(find(app, "Text only"))
            wait("Text only saved through AT-SPI", lambda: labels_match("text"))
            close_settings()
            capture(output, "03-workspace-after-settings")
            open_settings(2)
            toolbar = wait("Toolbar in the recreated Settings tree", lambda: find(app, "Toolbar"))
            report["reopened_toolbar_actions"] = activate(toolbar)
            restore = wait("Restore defaults in the recreated tree", lambda: find(app, "Restore defaults"))
            report["restore_actions"] = activate(restore)
            wait("Automatic saved through AT-SPI", lambda: labels_match("automatic"))
            capture(output, "04-recreated-settings")
            close_settings()
            report["workspace_regained_keyboard_focus"] = True
            report["status"] = "passed"
    except Exception as error:
        report["reason"] = str(error)
        try:
            capture(output, "failure")
        except Exception:
            pass
        raise
    finally:
        if proc and proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--expect-missing", action="store_true")
    run(parser.parse_args())
