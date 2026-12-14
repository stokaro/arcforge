"""Verify that a Wayland file launch focuses the window already holding the archive."""

import json
import os
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile

from check_wayland_window_captions import capture, key, wait, window_state


NORTH_TITLE = "Northern.zip — ArcForge"
SOUTH_TITLE = "Southern.zip — ArcForge"


def launch_on_key(desktop_file, archive, ready):
    import gi

    gi.require_version("Gtk", "4.0")
    from gi.repository import Gio, GLib, Gtk

    Gtk.init()
    window = Gtk.Window(title="Open archive from file manager")
    window.set_default_size(360, 140)
    window.set_child(Gtk.Label(label="Press Enter to open the archive"))
    loop = GLib.MainLoop()
    controller = Gtk.EventControllerKey()
    app = Gio.DesktopAppInfo.new_from_filename(str(desktop_file))
    assert app is not None, "The probe's desktop entry did not load"

    def launch(controller, _keyval, _keycode, _state):
        context = window.get_display().get_app_launch_context()
        context.set_timestamp(controller.get_current_event_time())
        assert app.launch([Gio.File.new_for_path(str(archive))], context)
        return True

    def mark_active(widget, _property):
        if widget.is_active():
            ready.touch()
        else:
            ready.unlink(missing_ok=True)

    controller.connect("key-pressed", launch)
    window.add_controller(controller)
    window.connect("notify::is-active", mark_active)
    window.present()
    loop.run()


def check(application, output, source):
    assert os.environ["ARCFORGE_REPLAY_SESSION"] in ("gnome", "plasma")
    output.mkdir()
    settings = output / "settings"
    settings.mkdir()
    archives = [output / name for name in ("Northern.zip", "Southern.zip")]
    for path in archives:
        with ZipFile(path, "x") as archive:
            archive.writestr("Notes.txt", path.name)
    original = [path.read_bytes() for path in archives]
    alias = output / "-Northern hard link.zip"
    os.link(archives[0], alias)
    token_received = output / "launcher-token-present"
    ready = output / "launcher-focused"
    wrapper = output / "arcforge"
    wrapper.write_text(
        '#!/bin/sh\n'
        'if test -n "${XDG_ACTIVATION_TOKEN:-}"; then touch "$ARCFORGE_REPLAY_TOKEN_MARKER"; fi\n'
        'exec "$ARCFORGE_REPLAY_APPLICATION" "$@"\n'
    )
    wrapper.chmod(0o700)
    entry = output / "org.stokaro.arcforge.desktop"
    shipped = Path(__file__).resolve().parents[1] / "assets/brand/org.stokaro.arcforge.desktop"
    desktop = shipped.read_text()
    if "StartupNotify=true" not in desktop.splitlines():
        # A red run can exercise a capable launcher before the product
        # advertises startup notification in its installed desktop entry.
        desktop += "\nStartupNotify=true\n"
    entry.write_text(desktop)
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings),
           "ARCFORGE_REPLAY_APPLICATION": str(application),
           "ARCFORGE_REPLAY_TOKEN_MARKER": str(token_received),
           "PATH": f"{output}{os.pathsep}{os.environ['PATH']}",
           "GDK_BACKEND": "wayland", "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    env.pop("XDG_ACTIVATION_TOKEN", None)
    trace = output / "arcforge-wayland.log"
    helper = output / "launcher.log"
    report = {"source_commit": source, "desktop": env["XDG_CURRENT_DESKTOP"], "status": "failed"}
    with trace.open("wb") as browser_log, helper.open("wb") as launcher_log:
        with subprocess.Popen([application, "--", *archives], env=env,
                              stdout=browser_log, stderr=browser_log) as browser:
            try:
                before = wait("both ArcForge documents", lambda: (
                    windows if set(windows := window_state(trace)) == {NORTH_TITLE, SOUTH_TITLE} else None
                ))
                command = [sys.executable, "-B", __file__, "--launcher", entry, alias, ready]
                with subprocess.Popen(command, env=env, stdout=launcher_log, stderr=launcher_log) as launcher:
                    try:
                        wait("the file manager launcher to gain keyboard focus", lambda: ready.exists() and
                             all(not item["keyboard_focus"] for item in window_state(trace).values()))
                        key("Return")
                        wait("the desktop launch to receive XDG_ACTIVATION_TOKEN", token_received.exists)
                        report["launcher_sent_token"] = True
                        after = wait("the original Northern archive to gain keyboard focus", lambda: (
                            windows if (windows := window_state(trace)).get(NORTH_TITLE, {}).get("keyboard_focus") else None
                        ))
                        assert set(after) == set(before), after
                        assert after[NORTH_TITLE]["surface"] == before[NORTH_TITLE]["surface"], after
                        assert not after[SOUTH_TITLE]["keyboard_focus"], after
                        assert [path.read_bytes() for path in archives] == original
                        assert alias.read_bytes() == original[0]
                        report["status"] = "passed"
                    finally:
                        launcher.terminate()
            except Exception as error:
                report["error"] = str(error)
                report["windows"] = window_state(trace)
                raise
            finally:
                (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
                try:
                    capture(output, "document-activation")
                finally:
                    browser.terminate()


if __name__ == "__main__":
    if sys.argv[1] == "--launcher":
        launch_on_key(*(Path(value) for value in sys.argv[2:]))
    else:
        check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
