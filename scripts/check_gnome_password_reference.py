"""Compare stock GTK password input with a revealed private text-purpose control."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time


def child(mode, report):
    import gi
    gi.require_version("Gtk", "4.0")
    from gi.repository import GLib, Gtk

    app = Gtk.Application(application_id="org.stokaro.arcforge.PasswordReference")

    def activate(application):
        window = Gtk.ApplicationWindow(application=application, title=f"GTK reference: {mode}")
        window.set_default_size(420, 120)
        entry = Gtk.PasswordEntry(show_peek_icon=True)
        delegate = entry.get_delegate()
        if mode != "hidden":
            delegate.set_visibility(True)
        if mode == "revealed-private":
            delegate.set_input_purpose(Gtk.InputPurpose.FREE_FORM)
            delegate.set_input_hints(Gtk.InputHints.PRIVATE | Gtk.InputHints.NO_SPELLCHECK)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12,
                      margin_start=22, margin_end=22, margin_top=18, margin_bottom=18)
        box.append(Gtk.Label(label=f"Disposable synthetic password · {mode}", xalign=0))
        box.append(entry)
        window.set_child(box)
        window.present()
        entry.grab_focus()

        def sample():
            snapshot = {
                "purpose": delegate.get_input_purpose().value_nick,
                "hints": delegate.get_input_hints().value_nicks,
                "visible": delegate.get_visibility(),
                "synthetic_value": entry.get_text(),
            }
            pending = report.with_suffix(".pending")
            pending.write_text(json.dumps(snapshot, ensure_ascii=False))
            pending.replace(report)
            return True

        GLib.timeout_add(100, sample)

    app.connect("activate", activate)
    app.run([sys.argv[0]])


def run(output):
    import pyatspi
    from check_wayland_archive_go import keys, walk
    from check_wayland_pane_replay import Desktop
    from check_x11_archive_open_scroll import xdotool
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") == "gnome"
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    output.mkdir()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"driver_commit": os.environ.get("GITHUB_SHA"), "cases": {}}

    def engine():
        return subprocess.run(["ibus", "engine"], capture_output=True, text=True, timeout=5).stdout.strip()

    def focused(pid):
        for root in accessibility:
            if root.get_process_id() == pid:
                return any(node.getState().contains(pyatspi.STATE_FOCUSED)
                           and node.getState().contains(pyatspi.STATE_EDITABLE) for node in walk(root))
        return False

    for mode in ("hidden", "revealed-stock", "revealed-private"):
        state = output / f"{mode}.json"
        native = subprocess.Popen([sys.executable, "-B", __file__, "--child", mode, state],
                                  env={k: v for k, v in os.environ.items() if k != "DISPLAY"})
        row = {}
        report["cases"][mode] = row
        try:
            until = time.monotonic() + 16
            while time.monotonic() < until and not (state.exists() and focused(native.pid)):
                assert native.poll() is None, f"Reference window exited for {mode}"
                time.sleep(0.1)
            assert state.exists() and focused(native.pid), f"No native editable focus for {mode}"
            row["engine_at_focus"] = engine()
            for _ in range(2):
                if engine() == "mozc-jp":
                    break
                keys("Super_L+space")
                time.sleep(0.7)
            row["engine_after_shortcut"] = engine()
            if row["engine_after_shortcut"] == "mozc-jp":
                xdotool("key", "--delay", "120", "n", "i", "h", "o", "n", "n")
                keys("space")
                time.sleep(0.7)
                desktop.frame().save(output / f"{mode}-composition.png")
                keys("Return")
            else:
                xdotool("key", "a", "b", "c")
            time.sleep(0.6)
            row.update(json.loads(state.read_text()))
            desktop.frame().save(output / f"{mode}-committed.png")
        finally:
            native.terminate()
            native.wait(timeout=8)
            (output / "reference.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")

    assert report["cases"]["hidden"]["synthetic_value"] == "abc", report
    assert report["cases"]["revealed-stock"]["purpose"] == "password", report
    assert report["cases"]["revealed-private"]["engine_after_shortcut"] == "mozc-jp", report
    assert any(ord(char) > 127 for char in report["cases"]["revealed-private"]["synthetic_value"]), report


if __name__ == "__main__":
    if sys.argv[1] == "--child":
        child(sys.argv[2], Path(sys.argv[3]))
    else:
        run(Path(sys.argv[2]).resolve())
