"""Drive the ordinary checksum inspector from an isolated X11 input session."""

from pathlib import Path
import subprocess
import sys

from check_wayland_archive_close import Observation, click
from check_x11_archive_open_scroll import xdotool


app_path, output_path = map(Path, sys.argv[1:])
output = output_path.resolve()
with (output / "application.log").open("wb") as log:
    app = subprocess.Popen([app_path, output / "checksum-demo.zip"], stdout=log, stderr=subprocess.STDOUT)
    report = {"frames": []}
    screen = Observation(app, output, report)
    try:
        shown = screen.wait("outline", ("checksum.txt", "archive info"))
        click(screen.label("checksum.txt", shown, (250, 125, 820, 420)))
        selected = screen.wait("selection", ("checksum.txt", "plain text", "crc32 verified"))
        click(screen.label("info", selected, (740, 100, 1450, 340)))
        inspector = screen.wait("checksum control", ("crc32", "archive metadata"))
        click(screen.label("crc32", inspector, (740, 190, 1450, 900)))
        menu = screen.wait("algorithm choices", ("crc32", "sha-256"), capture=False)
        click(screen.label("sha256", menu, (740, 185, 1450, 940)))
        ready = screen.wait("sha256 control", ("compute", "sha-256"))
        x, y = screen.label("compute", ready, (740, 190, 1450, 950))
        click((x, y))
        digest = screen.wait("digest", ("ba7816bf", "20015ad"))
        for line in digest:
            for word in line:
                if word["text"].lower().startswith("ba7816bf"):
                    assert int(word["left"]) > 740
        # The copy action is right-aligned on the same row as Compute.
        window = xdotool("search", "--onlyvisible", "--pid", str(app.pid)).splitlines()[0]
        geometry = dict(line.split("=", 1) for line in xdotool("getwindowgeometry", "--shell", window).splitlines())
        panel_right = int(geometry["X"]) + int(geometry["WIDTH"])
        expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        for x_pos in (panel_right - 12, panel_right - 20, panel_right - 28, panel_right - 35):
            click((x_pos, y))
            copied = subprocess.run(["xclip", "-selection", "clipboard", "-out"], text=True,
                                    capture_output=True, timeout=3).stdout
            if copied == expected:
                break
        else:
            raise AssertionError("The SHA-256 clipboard value did not match the fixture")
        xdotool("mousemove", "1505", "130")
        screen.wait("01-inspector-sha256", ("sha-256", "ba7816bf", "20015ad"), capture=True)
        print(expected, flush=True)
    finally:
        app.terminate()
        app.wait(timeout=10)
