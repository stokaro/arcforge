"""Capture the same archive folder before and after selection in Plasma."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state


def archive_folder(desktop):
    return next((node for node in walk(desktop)
                 if node.name == "Data" and node.getRole() == pyatspi.ROLE_TABLE_ROW), None)


def run(app, fixture, output, source):
    output.mkdir()
    settings = output / "portable"
    settings.mkdir()
    appearance = os.environ["ARCFORGE_INVENTORY_APPEARANCE"]
    theme = os.environ["ARCFORGE_PROBE_ICON_THEME"]
    symbolic = theme == "hicolor"
    (settings / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 1080, "height": 700},
        "favorites_visible": False,
        "inspector_visible": True,
    }))
    gtk = Path(os.environ["XDG_CONFIG_HOME"]) / "gtk-4.0"
    gtk.mkdir(exist_ok=True)
    (gtk / "settings.ini").write_text(f"[Settings]\ngtk-icon-theme-name={theme}\n")
    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings),
                   "WAYLAND_DEBUG": "client", "GSETTINGS_BACKEND": "memory"}
    if symbolic:
        environment["GDK_BACKEND"] = "wayland"
        environment.pop("DISPLAY", None)
    else:
        # The portal supplies the Wayland GTK theme. Use the isolated X11
        # display for the control so GTK honors the requested settings.ini.
        environment.update(GDK_BACKEND="x11", GDK_DEBUG="no-portals")
    helper = app.with_name("arcforge-alert-gtk")
    result = subprocess.run([helper, "--file-type-icon", "40"], env=environment,
                            capture_output=True, check=True, timeout=10).stdout
    assert len(result) == 1 + 40 * 40 * 4 and result[0] == symbolic, (theme, result[:1])
    original = fixture.read_bytes()
    trace = output / "wayland-client.log"
    with trace.open("wb") as log:
        process = subprocess.Popen([app, fixture], env=environment, stdout=log, stderr=subprocess.STDOUT)
        try:
            wait("a focused ArcForge Wayland window", lambda: any(
                fixture.name in title and state["keyboard_focus"]
                for title, state in window_state(trace).items()))
            desktop = pyatspi.Registry.getDesktop(0)
            folder = wait("the Data folder", lambda: archive_folder(desktop))
            assert not folder.getState().contains(pyatspi.STATE_SELECTED)
            time.sleep(2)
            capture(output, "01-folder")
            assert folder.queryAction().doAction(0)
            wait("the selected Data folder", lambda: archive_folder(desktop).getState().contains(
                pyatspi.STATE_SELECTED))
            capture(output, "02-selected-folder")
            assert fixture.read_bytes() == original
            (output / "probe.json").write_text(json.dumps({
                "source": source, "desktop": "Plasma Wayland", "appearance": appearance,
                "gtk_icon_theme": theme, "gtk_folder_is_symbolic": symbolic,
                "gtk_icon_backend": environment["GDK_BACKEND"],
                "selected_row": "Data", "archive_unchanged": True,
            }, indent=2) + "\n")
        finally:
            process.terminate()
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=8)


run(*(Path(value) for value in sys.argv[1:4]), sys.argv[4])
