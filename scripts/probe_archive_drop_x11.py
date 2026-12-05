"""Send a file URI from a separate GTK window through Xdnd."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

sys.stdout.reconfigure(line_buffering=True)


def source():
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk, Gtk
    window = Gtk.Window(title="Disk File")
    window.set_default_size(165, 90)
    button = Gtk.Button(label=Path(sys.argv[2]).name)
    window.add(button)
    button.drag_source_set(
        Gdk.ModifierType.BUTTON1_MASK,
        [Gtk.TargetEntry.new("text/uri-list", 0, 0)],
        Gdk.DragAction.COPY,
    )
    button.connect("drag-data-get", lambda widget, context, data, info, stamp:
                   data.set_uris([Path(sys.argv[2]).as_uri()]))
    window.connect("destroy", Gtk.main_quit)
    window.show_all()
    Gtk.main()


if sys.argv[1] == "source":
    source()
    raise SystemExit


app_path, original_path, incoming_path, output_path = map(Path, sys.argv[1:])
out = output_path
out.mkdir(exist_ok=True)
original = original_path.read_bytes()
incoming = incoming_path.read_bytes()
settings = out / "settings"
settings.mkdir()
(settings / "settings.json").write_text(json.dumps({
    "appearance": "light",
    "window": {"width": 1010, "height": 700},
}))
report = {
    "product_commit": os.environ["ARCFORGE_PROBE_SOURCE"],
    "desktop": "Openbox X11",
    "architecture": os.uname().machine,
    "status": "failed",
}


def xdotool(*args):
    return subprocess.check_output(["xdotool", *(str(arg) for arg in args)], text=True).strip()


def wait(predicate, description):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        result = predicate()
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def window(name):
    try:
        return xdotool("search", "--onlyvisible", "--name", name).splitlines()[0]
    except (subprocess.CalledProcessError, IndexError):
        return None


def shot(file, labels=None, absent=()):
    target = out / file
    def capture():
        subprocess.run(["import", "-window", "root", str(target)], check=True, timeout=6)
        if labels is None:
            return True
        read = subprocess.check_output(
            ["tesseract", str(target), "stdout", "--psm", "11"],
            text=True, stderr=subprocess.DEVNULL, timeout=6,
        )
        normalized = re.sub(r"[^a-z0-9]", "", read.casefold())
        report["last_labels"] = read.splitlines()
        return all(label in normalized for label in labels) and not any(
            label in normalized for label in absent
        )
    wait(capture, file)


def drag(start, target):
    xdotool("mousemove", *start, "mousedown", 1)
    time.sleep(0.18)
    for step in range(1, 23):
        point = tuple(round(left + (right - left) * step / 22) for left, right in zip(start, target))
        xdotool("mousemove", *point)
        time.sleep(0.022)
    time.sleep(0.28)
    xdotool("mouseup", 1)


with (out / "arcforge.log").open("w") as log:
    app = subprocess.Popen(
        [app_path, original_path],
        env={**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings)},
        stdout=log, stderr=log,
    )
    sender = subprocess.Popen([sys.executable, __file__, "source", incoming_path])
    try:
        app_window = wait(lambda: window("Original.zip.*ArcForge"), "ArcForge archive window")
        source_window = wait(lambda: window("^Disk File$"), "GTK drag source")
        xdotool("windowmove", app_window, 250, 94)
        xdotool("windowmove", source_window, 34, 309)
        start = (113, 354)
        xdotool("windowactivate", "--sync", app_window)
        shot("workspace.png", ["guidetxt"])
        for name, target in [("01-xdnd-over-inspector.png", (1110, 400)),
                             ("02-xdnd-over-contents.png", (765, 420))]:
            drag(start, target)
            shot(name, ["incomingzip", "addtoarchive", "cancel"])
            if name.startswith("01"):
                xdotool("key", "Escape")
                shot("canceled.png", ["guidetxt"], absent=["addtoarchive"])
            else:
                xdotool("key", "Return")
                wait(lambda: window("Incoming.zip.*ArcForge"), "incoming archive title")
                shot("03-opened-incoming.png", ["replacement", "incomingzip"])
        assert original_path.read_bytes() == original and incoming_path.read_bytes() == incoming
        report.pop("last_labels", None)
        report["status"] = "passed"
        report["actions"] = ["escape-keeps-original", "return-opens-incoming"]
    except Exception as error:
        report["reason"] = str(error)
        raise
    finally:
        (out / "replay.json").write_text(json.dumps(report, indent=2))
        sender.terminate()
        app.terminate()
        sender.wait(timeout=10)
        app.wait(timeout=10)
