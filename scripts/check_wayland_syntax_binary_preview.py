"""Verify source highlighting and the binary Hex action in a Wayland workspace."""

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
from zipfile import ZipFile

from PIL import Image
import pyatspi

from check_wayland_archive_go import find, snapshot, walk
from check_wayland_window_captions import capture, key, wait, window_state


COLORS = {
    "light": {"keyword": (114, 40, 164), "string": (23, 101, 59)},
    "dark": {"keyword": (215, 166, 245), "string": (155, 218, 170)},
}


def counts(path, appearance):
    with Image.open(path) as frame:
        width, height = frame.size
        region = frame.convert("RGB").crop((width // 3, 0, width, height // 2))
        histogram = region.getcolors(region.width * region.height)
    return {
        name: sum(n for n, rgb in histogram if all(abs(a - b) <= 18 for a, b in zip(rgb, target)))
        for name, target in COLORS[appearance].items()
    }


def run(args):
    output = args.output.resolve()
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": args.appearance, "favorites_visible": True, "inspector_visible": True,
        "window": {"width": 1180, "height": 680}, "pane_sizes": {"favorites": 200, "inspector": 420},
    }) + "\n")
    fixture = output / "Preview Samples.zip"
    with ZipFile(fixture, "x") as archive:
        archive.writestr("Sample.go", 'package preview\n\nfunc message() string {\n    return "ArcForge preview"\n}\n')
        archive.writestr("Payload.bin", bytes(range(128, 256)))
    initial = fixture.read_bytes()
    trace = output / "wayland-client.log"
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {
        "source_commit": args.source, "desktop": env["XDG_CURRENT_DESKTOP"], "architecture": platform.machine(),
        "appearance": args.appearance, "status": "failed", "stage": "launch",
    }
    process = None

    def root():
        return next((app for app in desktop if find(app, "Payload.bin", "table row")), None)

    def row_selected(name):
        node = find(tree, name, "table row")
        return node and node.getState().contains(pyatspi.STATE_SELECTED)

    def hex_observed():
        for node in walk(tree):
            if "80 81 82 83" in node.name.lower():
                return True
            if node.getRoleName() == "text":
                try:
                    if "80 81 82 83" in node.queryText().getText(0, -1).lower():
                        return True
                except NotImplementedError:
                    continue

    try:
        with trace.open("wb") as stream:
            process = subprocess.Popen([args.application, fixture], env=env, stdout=stream, stderr=stream)
        tree = wait("the archive table", root)
        report["workspace"] = wait("the focused Wayland archive", lambda: next((
            state for title, state in window_state(trace).items() if fixture.name in title and state["keyboard_focus"]
        ), None))
        before = output / "00-archive.png"
        snapshot(before)
        baseline = counts(before, args.appearance)
        report["stage"] = "syntax colors"
        for name in ("Payload.bin", "Sample.go"):
            key("Down")
            wait(f"the selected {name} row", lambda: row_selected(name))
        syntax = output / "01-syntax.png"

        def syntax_observed():
            snapshot(syntax)
            observed = counts(syntax, args.appearance)
            report["added_syntax_color_pixels"] = {key: value - baseline[key] for key, value in observed.items()}
            return min(report["added_syntax_color_pixels"].values()) >= 8

        wait("visible token colors", syntax_observed)
        report["stage"] = "unsupported file"
        key("Up")
        wait("the selected binary row", lambda: row_selected("Payload.bin"))
        wait("the unavailable preview message", lambda: find(tree, "Preview unavailable for this file."))
        action = wait("the View in Hex link", lambda: find(tree, "View in Hex"))
        capture(output, "02-unsupported-file")
        actions = action.queryAction()
        index = next(index for index in range(actions.nActions) if actions.getName(index) == "click")
        assert actions.doAction(index), "The accessible Hex action did not run"
        report["stage"] = "hex bytes"
        wait("the checked Hex bytes", hex_observed)
        capture(output, "03-hex")
        report["hex_matched_binary_fixture"] = True
        assert fixture.read_bytes() == initial, "The ZIP changed during preview"
        report["archive_unchanged"] = True
        report["status"] = "passed"
    except Exception as error:
        report["reason"] = str(error)
        snapshot(output / "failure.png")
        raise
    finally:
        if process and process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--appearance", choices=COLORS, required=True)
    run(parser.parse_args())
