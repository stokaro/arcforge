"""Observe the drawn Linux command catalog and menu choices in a disposable X11 session."""

import json
import os
from pathlib import Path
import subprocess
import sys

from check_wayland_archive_close import Observation, click
from check_x11_archive_open_scroll import xdotool


application, output = (Path(arg).resolve() for arg in sys.argv[1:])
fixture = output / "checksum-demo.zip"
original_archive = fixture.read_bytes()
fixture_home = output / "home"
for location in ("Desktop", "Documents", "Downloads"):
    (fixture_home / location).mkdir(parents=True)
env = dict(os.environ, HOME=str(fixture_home))
report = {"frames": [], "desktop": "Openbox X11", "dpi": 96, "appearance": "Light",
          "source": env["ARCFORGE_PROBE_SOURCE"]}
with (output / "application.log").open("wb") as log:
    app = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
    screen = Observation(app, output, report)
    try:
        shown = screen.wait("outline", ("checksum.txt", "archive info"))
        windows = xdotool("search", "--onlyvisible", "--pid", str(app.pid)).splitlines()
        assert len(windows) == 1, "Expected one visible ArcForge archive window"
        window = windows[0]
        geometry = dict(line.split("=", 1) for line in xdotool("getwindowgeometry", "--shell", window).splitlines())
        report["client_pixels"] = [int(geometry["WIDTH"]), int(geometry["HEIGHT"])]

        def confirm_foreground():
            assert int(xdotool("getactivewindow").strip(), 0) == int(window, 0), "ArcForge lost foreground focus"

        def capture(name):
            confirm_foreground()
            subprocess.run(["import", "-window", window, "-frame", "-screen", str(output / f"{name}.png")],
                           check=True, timeout=7)
            report["frames"].append(name)

        confirm_foreground()
        xdotool("key", "--clearmodifiers", "alt+v")
        view = screen.wait("View popup", ("appearance", "outline"))
        x, y = screen.label("appearance", view, (0, 0, 960, 720))
        xdotool("mousemove", str(x), str(y))
        screen.wait("Appearance submenu", ("system", "light", "dark"))
        capture("01-appearance-submenu")
        xdotool("key", "--clearmodifiers", "Escape", "Escape")

        shown = screen.wait("outline after Appearance", ("checksum.txt", "archive info"), exclude=("appearance",))
        file_position = screen.label("checksum.txt", shown, (250, 125, 820, 420))
        click(file_position)
        selected = screen.wait("selection", ("checksum.txt", "abc"))
        click(screen.label("info", selected, (740, 100, 1450, 340)))
        inspector = screen.wait("checksum control", ("crc32", "archive metadata"))
        click(screen.label("crc32", inspector, (740, 190, 1450, 900)))
        screen.wait("checksum algorithm choices", ("crc32", "sha-256"))
        capture("02-checksum-algorithm-popup")
        xdotool("key", "--clearmodifiers", "Escape")
        screen.wait("checksum popup closed", ("archive metadata",), exclude=("sha-256",))

        confirm_foreground()
        xdotool("key", "--clearmodifiers", "alt+h")
        help_menu = screen.wait("Help popup", ("command availability",))
        click(screen.label("command availability", help_menu, (0, 0, 960, 900)))
        catalog = screen.wait(
            "Command availability", ("command availability", "gui and cli", "available"),
            exclude=("zip entry bytes in the cli",),
        )
        capture("03-command-availability")
        x, y = screen.label("doctor", catalog, (0, 0, 1250, 930))
        confirm_foreground()
        xdotool("mousemove", str(x), str(y), "click", "--repeat", "16", "--delay", "25", "5")
        screen.wait("Command availability at bottom", ("command availability", "zip entry bytes in the cli"))
        capture("04-command-availability-scrolled")
        xdotool("key", "--clearmodifiers", "Escape")
        # The pointer is over the Files pane after dismissal. Avoid its tooltip
        # obscuring the selected row while observing the restored workspace.
        xdotool("mousemove", "1500", "950")
        screen.wait(
            "catalog dismissed and file still selected", ("previewed 3 bytes", "archive metadata"),
            exclude=("command availability", "zip entry bytes in the cli"),
        )
        # Sample the original file's row in the gap after the filename text.
        # The OCR engine can misread white text on the blue selection fill.
        x, y = file_position
        pixel = f"p{{{x + 80},{y}}}"
        channels = ",".join(f"%[fx:{pixel}.{channel}]" for channel in "rgb")
        rgb = subprocess.check_output(
            ["convert", str(screen.image), "-format", channels, "info:"], text=True, timeout=5,
        )
        red, green, blue = (float(channel) for channel in rgb.split(","))
        assert blue > red + 0.35 and blue > green + 0.2, "The original file lost its blue selection fill"
        report["selected_row_highlight_after_escape"] = True
        capture("05-command-availability-dismissed")
        report["command_catalog_scrolled_to_end"] = True
        report["command_catalog_dismissed_with_escape"] = True
        assert fixture.read_bytes() == original_archive, "The fixture archive changed"
        report["archive_unchanged"] = True
        report["status"] = "passed"
    except Exception as error:
        report["status"] = "failed"
        report["error"] = str(error)
        raise
    finally:
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=10)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)
