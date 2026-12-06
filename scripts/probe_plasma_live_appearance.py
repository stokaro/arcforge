"""Verify live Plasma color changes in the same loaded, focused window."""

import json
import os
from pathlib import Path
import platform
import re
from statistics import median
import subprocess
import sys
from zipfile import ZipFile, ZipInfo

from PIL import Image
import pyatspi

from check_wayland_archive_go import click
from check_wayland_window_captions import capture, key, wait, window_state
from probe_plasma_extraction_report import matching, reach
from window_origin import origin


def portal_scheme():
    result = subprocess.run([
        "gdbus", "call", "--session", "--dest", "org.freedesktop.portal.Desktop",
        "--object-path", "/org/freedesktop/portal/desktop",
        "--method", "org.freedesktop.portal.Settings.Read", "org.freedesktop.appearance", "color-scheme",
    ], check=True, capture_output=True, text=True, timeout=5)
    return int(re.search(r"\buint32 ([012])\b", result.stdout)[1])


def apply_scheme(output, name):
    result = subprocess.run(["plasma-apply-colorscheme", name], check=True,
                            capture_output=True, text=True, timeout=10)
    with (output / "color-scheme.log").open("a") as log:
        log.write(f"{name}: {result.stdout}{result.stderr}")
    dark = name == "BreezeDark"
    return wait(f"the portal reports {name}", lambda: (
        {"scheme": value} if ((value := portal_scheme()) == 1) == dark else None
    ))["scheme"]


def sample_regions(left, top):
    return {
        "kwin_caption": (left + 88, top - 20, left + 144, top - 11),
        "archive_client": (left + 315, top + 400, left + 366, top + 430),
    }


def colors(image, regions):
    with Image.open(image) as screenshot:
        gray = screenshot.convert("L")
        for box in regions.values():
            left, top, right, bottom = box
            assert 0 <= left < right <= gray.width and 0 <= top < bottom <= gray.height, box
        return {name: round(median(gray.crop(box).getdata())) for name, box in regions.items()}


def looks_dark(level):
    if level <= 85:
        return True
    if level >= 165:
        return False
    return None


def run(app, output, source):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    settings = portable / "settings.json"
    settings.write_text(json.dumps({
        "appearance": "system", "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 200, "inspector": 300},
    }) + "\n")
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    archive_path = output / "Appearance replay.zip"
    with ZipFile(archive_path, "x") as archive:
        archive.writestr(ZipInfo("Selection.txt", (2026, 1, 15, 10, 30, 0)), b"ArcForge appearance replay.\n")
        archive.writestr(ZipInfo("Other.txt", (2026, 1, 15, 10, 30, 0)), b"A second unselected row.\n")
    original = archive_path.read_bytes()
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source": source, "architecture": platform.machine(), "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "status": "failed", "scenes": {}, "stage": "initial Breeze Light"}

    with trace.open("xb") as log:
        process = None
        try:
            light = apply_scheme(output, "BreezeLight")
            process = subprocess.Popen([app, archive_path], env=env, stdout=log, stderr=log)

            def window():
                return next((state for title, state in window_state(trace).items()
                             if archive_path.name in title and state["keyboard_focus"]), None)

            initial = wait("the focused native ArcForge window", window)
            assert initial["window_geometry"] == [900, 660] and initial["decoration_mode"] == 2, initial
            report["window"] = initial
            x, y = origin(trace, initial["surface"])
            regions = sample_regions(x, y)
            report["client_origin"] = [x, y]
            row = wait("the visible selection row", lambda: matching(
                desktop, process.pid, ("Selection.txt",), pyatspi.STATE_SHOWING,
            ))
            bounds = row.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            click((x + bounds.x + 32, y + bounds.y + bounds.height // 2))

            def selected():
                return matching(desktop, process.pid, ("Selection.txt",), pyatspi.STATE_SELECTED)

            wait("the same file selected", selected)

            def sample(name, scheme, dark_client, saved="system"):
                report["stage"] = name
                preview = output / "last-frame.png"

                def matching_tones():
                    subprocess.run(["import", "-window", "root", str(preview)], check=True, timeout=6)
                    measured = colors(preview, regions)
                    report["last_colors"] = measured
                    return (measured if looks_dark(measured["kwin_caption"]) == (scheme == 1)
                            and looks_dark(measured["archive_client"]) == dark_client else None)

                wait(f"the title bar and archive tones at {name}", matching_tones)
                assert window() == initial and selected(), "The transition did not retain the same window and selection"
                assert json.loads(settings.read_text()).get("appearance") == saved
                # Calibrate after the colors settle. Moving the pointer before
                # the assertion could repaint a client that missed the update.
                assert origin(trace, initial["surface"]) == (x, y), "The workspace moved outside the sample regions"
                capture(output, name)
                final = colors(output / f"{name}.png", regions)
                assert looks_dark(final["kwin_caption"]) == (scheme == 1)
                assert looks_dark(final["archive_client"]) == dark_client
                observed = portal_scheme()
                assert (observed == 1) == (scheme == 1), "The portal preference changed while capturing the window"
                # Plasma reads an omitted ColorScheme as BreezeLight.
                configured = subprocess.check_output([
                    "kreadconfig6", "--file", "kdeglobals", "--group", "General",
                    "--key", "ColorScheme", "--default", "BreezeLight",
                ], text=True, timeout=5).strip()
                expected = "BreezeDark" if scheme == 1 else "BreezeLight"
                assert configured == expected, f"Plasma configured {configured!r}, expected {expected}"
                report["scenes"][name] = {"portal_scheme": observed, "desktop_scheme": configured,
                                          "luminance": final, "regions": regions}

            def choose(visible_label, saved):
                report["stage"] = f"select {visible_label} in Appearance"
                key("alt+v")
                reach(desktop, process.pid, ("Appearance",))
                key("Right")
                reach(desktop, process.pid, (visible_label,))
                key("Return")
                wait(f"the saved {saved} preference", lambda: json.loads(settings.read_text()).get("appearance") == saved)

            sample("01-system-light", light, False)
            dark = apply_scheme(output, "BreezeDark")
            sample("02-system-dark", dark, True)
            choose("Light", "light")
            sample("03-light-override-under-dark", dark, False, "light")
            light = apply_scheme(output, "BreezeLight")
            sample("04-light-override-under-light", light, False, "light")
            dark = apply_scheme(output, "BreezeDark")
            sample("05-light-override-back-under-dark", dark, False, "light")
            choose("Follow System Style", "system")
            sample("06-system-dark-restored", dark, True)
            light = apply_scheme(output, "BreezeLight")
            sample("07-system-light-restored", light, False)
            assert archive_path.read_bytes() == original
            report.update(status="passed", archive_unchanged=True)
        except Exception as error:
            report["reason"] = str(error)
            print(f"{report['stage']}: {error}", file=sys.stderr)
            subprocess.run(["import", "-window", "root", str(output / "failure.png")],
                           check=False, timeout=8)
            raise
        finally:
            if process and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]).resolve(), sys.argv[3])
