"""Move the ArcForge window between GNOME monitors with different scales.

Run it through run_linux_desktop_replay.sh gnome with two nested monitors,
for example ARCFORGE_REPLAY_MONITORS=2 ARCFORGE_REPLAY_MONITOR_SCALES=1,2.
Super+Shift+Right and Super+Shift+Left move the focused window. The
Wayland client trace shows which output the surface entered and which
scale the compositor asked for. AT-SPI and keyboard selection check that
the workspace stays usable on each monitor.
"""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_go import keys, walk
from check_wayland_window_captions import capture, window_state


ARCHIVE = "Monitor scale.zip"
NAMES = ("Guide.txt", "Notes.txt", "Readme.txt")
EVENT = re.compile(
    r"(?P<request>-> )?(?P<interface>wl_surface|wl_output|wp_fractional_scale_v1|wp_viewport)[@#](?P<id>\d+)\."
    r"(?P<message>enter|leave|scale|name|geometry|mode|preferred_buffer_scale|preferred_scale|"
    r"set_buffer_scale|set_destination)\((?P<args>[^)]*)\)"
)


def wait(description, predicate, timeout=20):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        try:
            if result := predicate():
                return result
        except (LookupError, RuntimeError):
            pass
        time.sleep(0.15)
    raise AssertionError(f"Timed out waiting for {description}")


def protocol(trace):
    """Output names and scales, plus the scale-related events for each surface."""
    outputs = {}
    events = []
    for match in EVENT.finditer(trace.read_text(errors="replace")):
        interface, ident, message, args = match["interface"], match["id"], match["message"], match["args"]
        if interface == "wl_output" and not match["request"]:
            output = outputs.setdefault(ident, {})
            if message == "scale":
                output["scale"] = int(args)
            elif message == "name":
                output["name"] = args.strip('"')
            elif message == "mode":
                output["mode"] = args
            continue
        events.append({"request": bool(match["request"]), "interface": interface, "id": ident,
                       "message": message, "args": args})
    return outputs, events


def run(application, output, source):
    output.mkdir()
    portable = output / "settings"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 760, "height": 520},
        "pane_sizes": {"favorites": 150, "inspector": 220},
    }) + "\n")
    fixture = output / ARCHIVE
    with zipfile.ZipFile(fixture, "x") as archive:
        for name in NAMES:
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"{name}\n".encode())
    original = fixture.read_bytes()
    trace = output / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"source_commit": source, "session": "gnome", "platform": platform.platform(),
              "input": "XTEST keyboard events only",
              "monitors": os.environ.get("MUTTER_DEBUG_NUM_DUMMY_MONITORS"),
              "monitor_scales": os.environ.get("MUTTER_DEBUG_DUMMY_MONITOR_SCALES"),
              "monitor_mode": os.environ.get("MUTTER_DEBUG_DUMMY_MODE_SPECS"),
              "status": "failed", "stages": [], "frames": []}

    def workspace():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def row(name):
        app = workspace()
        return next((node for node in walk(app) if node.getRoleName() == "table row" and node.name == name),
                    None) if app else None

    def selected(name):
        node = row(name)
        return bool(node and node.getState().contains(pyatspi.STATE_SELECTED))

    def focused():
        window = window_state(trace).get(title)
        return window if window and window["keyboard_focus"] else None

    def surface_scale(surface):
        """The output the surface last entered and the latest scale requested for it."""
        outputs, events = protocol(trace)
        entered, preferred, fractional = None, None, None
        fractional_ids = set()
        for event in events:
            if event["interface"] == "wl_surface" and event["id"] == surface:
                if event["message"] == "enter":
                    entered = re.search(r"wl_output[@#](\d+)", event["args"])[1]
                elif event["message"] == "preferred_buffer_scale":
                    preferred = int(event["args"])
            elif event["interface"] == "wp_fractional_scale_v1" and event["message"] == "preferred_scale":
                fractional_ids.add(event["id"])
                fractional = int(event["args"]) / 120
        return {
            "output": entered,
            "output_name": outputs.get(entered, {}).get("name"),
            "output_scale": outputs.get(entered, {}).get("scale"),
            "preferred_buffer_scale": preferred,
            "fractional_scale": fractional,
        }

    def extents():
        app = workspace()
        frame = next((node for node in app if node.getRoleName() in ("frame", "window")), None) if app else None
        if not frame:
            return None
        box = frame.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        return [box.x, box.y, box.width, box.height]

    def usable(stage):
        """The rows are present and keyboard selection still moves."""
        for name in NAMES:
            wait(f"{name} in the archive table on {stage}", lambda name=name: row(name))
        start = next((name for name in NAMES if selected(name)), None)
        keys("Down")
        wait(f"a changed keyboard selection on {stage}",
             lambda: next((name for name in NAMES if selected(name)), None) not in (None, start))
        return next(name for name in NAMES if selected(name))

    def stage(name, scale):
        window = wait(f"the focused archive window for {name}", focused)
        surface = window["surface"]
        state = wait(f"scale {scale} for the archive surface", lambda: (
            current if (current := surface_scale(surface))["output_scale"] == scale
            and (current["fractional_scale"] in (None, scale))
            and (current["preferred_buffer_scale"] in (None, scale)) else None
        ))
        # Let the client redraw at the new scale before capturing it.
        time.sleep(1.0)
        selection = usable(name)
        capture(output, name)
        record = {"stage": name, "expected_scale": scale, **state, "selected": selection,
                  "accessible_frame": extents()}
        report["stages"].append(record)
        report["frames"].append(name)
        return record

    with trace.open("wb") as stream:
        process = subprocess.Popen([application, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)
        try:
            outputs = wait("two Wayland outputs", lambda: (
                o if len(o := protocol(trace)[0]) >= 2 and all("scale" in v for v in o.values()) else None
            ))
            report["outputs"] = outputs
            scales = sorted({value["scale"] for value in outputs.values()})
            assert scales == [1, 2], f"Expected outputs at scales 1 and 2, found {outputs}"
            first = stage("01-scale-1-monitor", 1)
            keys("super+shift+Right")
            second = stage("02-scale-2-monitor", 2)
            assert second["output"] != first["output"], "The window did not move to the other monitor"
            keys("super+shift+Left")
            third = stage("03-back-on-scale-1-monitor", 1)
            assert third["output"] == first["output"], "The window did not return to the first monitor"
            assert fixture.read_bytes() == original
            client = [event for event in protocol(trace)[1] if event["request"]]
            report["client_scale_requests"] = [
                f"{event['interface']}.{event['message']}({event['args']})" for event in client
                if event["message"] in ("set_buffer_scale", "set_destination")
            ][-12:]
            report.update(status="passed", source_unchanged=True, pointer_events=0)
        except Exception as error:
            report["reason"] = f"{type(error).__name__}: {error}"
            report["outputs_seen"] = protocol(trace)[0]
            report["windows"] = window_state(trace)
            try:
                subprocess.run(["import", "-window", "root", str(output / "failure.png")], check=True, timeout=8)
            except Exception:
                pass
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted", "Run only on a disposable hosted runner"
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") == "gnome"
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
