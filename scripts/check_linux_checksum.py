"""Drive the ordinary checksum inspector from an isolated X11 input session."""

from pathlib import Path
import json
import os
import subprocess
import sys
import time

from check_wayland_archive_close import Observation, click
from check_x11_archive_open_scroll import xdotool


app_path, output_path = map(Path, sys.argv[1:])
output = output_path.resolve()
fixture_home = output / "home"
for folder in ("Desktop", "Documents", "Downloads"):
    (fixture_home / folder).mkdir(parents=True)
environment = {**os.environ, "HOME": str(fixture_home)}
with (output / "application.log").open("wb") as log:
    app = subprocess.Popen([app_path, output / "checksum-demo.zip"], env=environment,
                           stdout=log, stderr=subprocess.STDOUT)
    report = {"frames": []}
    screen = Observation(app, output, report)
    try:
        shown = screen.wait("outline", ("checksum.txt", "archive info"))
        click(screen.label("checksum.txt", shown, (250, 125, 820, 420)))
        selected = screen.wait("selection", ("checksum.txt", "abc"))
        click(screen.label("info", selected, (740, 100, 1450, 340)))
        inspector = screen.wait("checksum control", ("crc32", "archive metadata"))
        click(screen.label("crc32", inspector, (740, 190, 1450, 900)))
        menu = screen.wait("algorithm choices", ("crc32", "sha-256"), capture=False)
        click(screen.label("sha256", menu, (740, 185, 1450, 940)))
        ready = screen.wait("sha256 control", ("compute", "sha-256"))
        x, y = screen.label("compute", ready, (740, 190, 1450, 950))
        click((x, y))
        # The copy action is right-aligned on the same row as Compute.
        window = xdotool("search", "--onlyvisible", "--pid", str(app.pid)).splitlines()[0]
        geometry = dict(line.split("=", 1) for line in xdotool("getwindowgeometry", "--shell", window).splitlines())
        panel_right = int(geometry["X"]) + int(geometry["WIDTH"])
        expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        deadline = time.monotonic() + 8
        copied = ""
        while copied != expected and time.monotonic() < deadline:
            for x_pos in (panel_right - 18, panel_right - 26, panel_right - 33):
                click((x_pos, y))
                copied = subprocess.run(["xclip", "-selection", "clipboard", "-out"], text=True,
                                        capture_output=True, timeout=3).stdout
                if copied == expected:
                    break
            time.sleep(0.15)
        assert copied == expected, "The SHA-256 clipboard value did not match the fixture"
        xdotool("mousemove", "1505", "130")
        screen.wait("computed checksum", ("checksum.txt", "sha-256"))
        subprocess.run(["import", "-window", window, "-frame", "-screen",
                        str(output / "01-inspector-sha256.png")], check=True, timeout=7)
        (output / "capture.json").write_text(json.dumps({
            "archive": "checksum-demo.zip", "entry": "Checksum.txt", "desktop": "Openbox X11",
            "client_pixels": [int(geometry["WIDTH"]), int(geometry["HEIGHT"])],
            "dpi": 96, "appearance": "Light", "clipboard_sha256_verified": True,
        }, indent=2) + "\n")
        print(expected, flush=True)
    finally:
        app.terminate()
        app.wait(timeout=10)
