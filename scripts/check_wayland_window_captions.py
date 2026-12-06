"""Capture archive, Settings, and empty-window captions through Wayland."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time
from zipfile import ZipFile, ZipInfo


ARCHIVE = "caption-demo.zip"
SETTINGS = "ArcForge Settings"
ROOT = "ArcForge"
OBJECT = re.compile(r"(xdg_surface|xdg_toplevel|wl_surface)[@#](\d+)")
REQUEST = re.compile(
    r'(xdg_wm_base|xdg_surface|xdg_toplevel|wl_keyboard|zxdg_decoration_manager_v1|zxdg_toplevel_decoration_v1)[@#](\d+)\.'
    r'(get_xdg_surface|get_toplevel|set_title|set_window_geometry|destroy|enter|leave|get_toplevel_decoration|configure)\((.*)\)'
)


def window_state(trace):
    surfaces = {}
    toplevels = {}
    titles = {}
    focused = {}
    decorations = {}
    modes = {}
    geometry = {}
    surface_of_toplevel = {}
    for kind, ident, event, args in REQUEST.findall(trace.read_text(errors="replace")):
        objects = dict(OBJECT.findall(args))
        if event == "get_xdg_surface":
            surfaces[objects["xdg_surface"]] = objects["wl_surface"]
        elif event == "get_toplevel":
            toplevel = objects["xdg_toplevel"]
            toplevels[toplevel] = surfaces[ident]
            surface_of_toplevel[toplevel] = ident
        elif kind == "xdg_surface" and event == "set_window_geometry":
            _, _, width, height = (int(value) for value in args.split(","))
            geometry[ident] = [width, height]
        elif kind == "xdg_surface" and event == "destroy":
            geometry.pop(ident, None)
        elif event == "set_title":
            titles[ident] = args.strip('"')
        elif kind == "xdg_toplevel" and event == "destroy":
            titles.pop(ident, None)
            toplevels.pop(ident, None)
            modes.pop(ident, None)
            surface_of_toplevel.pop(ident, None)
        elif kind == "wl_keyboard" and event == "enter":
            focused[ident] = objects["wl_surface"]
        elif kind == "wl_keyboard" and event in ("leave", "destroy"):
            focused.pop(ident, None)
        elif event == "get_toplevel_decoration":
            decoration = re.search(r'zxdg_toplevel_decoration_v1[@#](\d+)', args)
            decorations[decoration[1]] = objects["xdg_toplevel"]
        elif kind == "zxdg_toplevel_decoration_v1" and event == "configure":
            modes[decorations[ident]] = int(args)
    return {
        title: {
            "surface": toplevels[ident],
            "keyboard_focus": toplevels[ident] in focused.values(),
            "decoration_mode": modes.get(ident),
            "window_geometry": geometry.get(surface_of_toplevel[ident]),
        }
        for ident, title in titles.items()
    }


def wait(description, predicate):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if result := predicate():
            return result
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def key(chord):
    subprocess.run(["xdotool", "key", "--clearmodifiers", chord], check=True, timeout=5)


def capture(output, name):
    frame = output / f"{name}.png"
    previous = None
    for _ in range(10):
        subprocess.run(["import", "-window", "root", str(frame)], check=True, timeout=8)
        pixels = subprocess.check_output(["convert", str(frame), "-depth", "8", "rgb:-"], timeout=8)
        if pixels == previous:
            return
        previous = pixels
        time.sleep(0.15)
    raise AssertionError(f"Compositor frame did not settle for {name}")


def run(args):
    output = args.output.resolve()
    output.mkdir()
    home = output / "portable"
    home.mkdir()
    (home / "settings.json").write_text(
        json.dumps({"appearance": args.appearance, "window": {"width": 1040, "height": 700}}) + "\n"
    )
    fixture = output / ARCHIVE
    with ZipFile(fixture, "w") as archive:
        archive.writestr(ZipInfo("Guide.txt", (2026, 1, 15, 10, 30, 0)), "ArcForge window caption fixture\n")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    report = {
        "source": args.source,
        "architecture": platform.machine(),
        "desktop": env["XDG_CURRENT_DESKTOP"],
        "wayland_display": env["WAYLAND_DISPLAY"],
        "appearance": args.appearance,
        "flattened_desktop_pixels": [1600, 1000],
        "status": "failed",
    }
    proc = None

    def focused_title(predicate):
        live = window_state(trace)
        return next(((title, state) for title, state in live.items()
                     if predicate(title) and state["keyboard_focus"]), None)

    try:
        with trace.open("xb") as log:
            proc = subprocess.Popen([str(args.application.resolve()), str(fixture)], env=env, stdout=log, stderr=log)
            title, archive = wait("opening the named archive with keyboard focus", lambda: focused_title(
                lambda value: ARCHIVE in value and ROOT in value
            ))
            report["archive"] = {"title": title, **archive}
            capture(output, "01-archive")
            key("ctrl+comma")
            title, settings = wait("opening Settings with keyboard focus", lambda: focused_title(
                lambda value: value == SETTINGS
            ))
            assert settings["surface"] != archive["surface"]
            report["settings"] = {"title": title, **settings}
            capture(output, "02-settings")
            if args.settings_close_at is None:
                key("Escape")
            else:
                trace_offset = trace.stat().st_size
                x, y = map(str, args.settings_close_at)
                subprocess.run(["xdotool", "mousemove", x, y, "click", "1"], check=True, timeout=5)
            wait("destroying Settings and refocusing archive", lambda: (
                SETTINGS not in window_state(trace) and focused_title(lambda title: ARCHIVE in title)
            ))
            if args.settings_close_at is not None:
                with trace.open("rb") as events:
                    events.seek(trace_offset)
                    assert re.search(rb"wl_pointer[@#]\d+\.button\([^,]+, [^,]+, 272, 0\)", events.read())
                report["settings_closed_with_caption"] = True
            key("ctrl+w")
            title, empty = wait("restoring the empty workspace caption", lambda: focused_title(
                lambda value: value == ROOT
            ))
            assert empty["surface"] == archive["surface"]
            report["empty_workspace"] = {"title": title, **empty}
            capture(output, "03-empty-workspace")
            if report["desktop"] == "KDE":
                assert all(scene["decoration_mode"] == 2 for scene in (archive, settings, empty))
            report["status"] = "passed"
    except Exception as error:
        report["reason"] = str(error)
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
    parser.add_argument("--appearance", choices=("light", "dark"), default="light")
    parser.add_argument("--settings-close-at", type=int, nargs=2, metavar=("X", "Y"))
    run(parser.parse_args())
