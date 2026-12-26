"""Open a ZIP and add a file through GTK drag-and-drop on isolated X11."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
from zipfile import ZipFile


SOURCE_TITLE = "ArcForge file drop fixture"
SCRIPTS = Path(__file__).resolve().parent


def show_drag_source(path):
    import gi

    gi.require_version("Gdk", "4.0")
    gi.require_version("Gtk", "4.0")
    from gi.repository import Gdk, GLib, Gtk

    def activate(application):
        window = Gtk.ApplicationWindow(
            application=application, title=SOURCE_TITLE, decorated=False,
            default_width=235, default_height=112,
        )
        label = Gtk.Label(label=path.name)
        window.set_child(label)
        source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
        uri = GLib.Bytes.new((path.as_uri() + "\r\n").encode("ascii"))
        source.set_content(Gdk.ContentProvider.new_for_bytes("text/uri-list", uri))

        def began(_source, drag):
            print("began", flush=True)

            def action_changed(drag, _property):
                if drag.get_selected_action() == Gdk.DragAction.COPY:
                    print("accepted-copy", flush=True)

            drag.connect("notify::selected-action", action_changed)

        def ended(_source, drag, _delete_data):
            if drag.get_selected_action() == Gdk.DragAction.COPY:
                print("ended-copy", flush=True)

        source.connect("drag-begin", began)
        source.connect("drag-end", ended)
        source.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        window.add_controller(source)
        window.present()

    application = Gtk.Application()
    application.connect("activate", activate)
    return application.run([sys.argv[0]])


@contextmanager
def running(command, log_path, env=None):
    with log_path.open("xb") as log:
        process = subprocess.Popen(
            command, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            yield process
        finally:
            # The native Add review is a child process. Clean up the replay's
            # process group even if ArcForge failed and exited before yielding.
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait(timeout=5)


def xdotool(*args):
    return subprocess.check_output(
        ["xdotool", *(str(arg) for arg in args)], encoding="utf-8", timeout=5,
    ).strip()


def wait_for(description, ready, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := ready():
            return result
        time.sleep(0.05)
    raise RuntimeError(f"Timed out waiting for {description}")


def visible_window(process, title):
    def find():
        if process.poll() is not None:
            raise RuntimeError(f"Process exited with {process.returncode} before showing {title}")
        windows = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
            capture_output=True, encoding="utf-8", timeout=5, check=False,
        )
        if windows.returncode not in (0, 1):
            raise RuntimeError(windows.stderr)
        return next((window for window in windows.stdout.splitlines()
                     if xdotool("getwindowname", window) == title), None)

    return wait_for(f"the {title} window", find)


def begin_drag(window, began):
    """Press and move until GTK starts the drag.

    A new window can be visible before GTK handles its input, and the press is
    lost then. A drag that began is never repeated.
    """
    attempts = 4
    for attempt in range(1, attempts + 1):
        xdotool("mousemove", "--sync", "--window", window, 95, 55)
        # Hold the press before crossing GTK's drag threshold.
        xdotool("mousedown", 1, "sleep", 0.25)
        xdotool("mousemove", "--sync", "--window", window, 135, 55)
        try:
            wait_for("the GTK drag to begin", began, seconds=5)
            return
        except RuntimeError:
            if attempt == attempts:
                raise
            xdotool("mouseup", 1)
            print(f"The GTK drag did not begin in attempt {attempt}", file=sys.stderr)


def native_drop(path, target, output):
    log = output / f"{path.suffix[1:]}-drag-source.log"

    def source_reported(event):
        return event in log.read_text(encoding="utf-8", errors="replace").splitlines()

    with running([sys.executable, __file__, "--source", path], log) as source:
        window = visible_window(source, SOURCE_TITLE)
        xdotool("windowmove", window, 28, 180)
        xdotool("windowactivate", "--sync", window)
        try:
            begin_drag(window, lambda: source_reported("began"))
            xdotool("mousemove", "--sync", "--window", target, 390, 350)
            wait_for("the X11 target to accept the file", lambda: source_reported("accepted-copy"))
        finally:
            xdotool("mouseup", 1)
        wait_for("the GTK drag to finish with Copy", lambda: source_reported("ended-copy"))


def run(application, output):
    if os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11") != "1":
        raise RuntimeError("The file drop replay requires the isolated X11 capture session")
    output.mkdir()
    settings = output / "settings"
    settings.mkdir()
    archive = output / "Dragged ZIP 日本語.zip"
    payload = b"Original entry.\n"
    with ZipFile(archive, "x") as fixture:
        fixture.writestr("Guide.txt", payload)
    initial = archive.read_bytes()
    incoming = output / "Agenda 日本語.txt"
    added = b"Added through native drag and drop.\n"
    incoming.write_bytes(added)

    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings)}
    with running([application], output / "app.log", environment) as app:
        empty = visible_window(app, "ArcForge")
        xdotool("windowmove", empty, 310, 80)
        xdotool("windowsize", empty, 900, 690)
        native_drop(archive, empty, output)
        title = f"{archive.name} — ArcForge"
        opened = visible_window(app, title)
        if opened != empty or archive.read_bytes() != initial:
            raise RuntimeError("Opening the dropped ZIP changed the window or the source ZIP")

        native_drop(incoming, opened, output)
        reviewed = subprocess.run(
            [sys.executable, SCRIPTS / "capture_linux_dialog.py", "--app-pid", str(app.pid),
             "--title", "ArcForge", "--kind", "message-box", "--stage-changes",
             "--output", output / "add-review.png"],
            check=False, capture_output=True, encoding="utf-8", timeout=35,
        )
        if reviewed.returncode:
            raise RuntimeError(f"The native Add review failed: {reviewed.stderr.strip()}")
        review = json.loads(reviewed.stdout)
        if review["status"] != "captured" or not review["ownership_verified"]:
            raise RuntimeError("The dropped file did not reach the native Add review")
        visible_window(app, f"*{title}")
        if archive.read_bytes() != initial:
            raise RuntimeError("Staging the dropped file wrote the ZIP before Save")

        xdotool("windowactivate", "--sync", opened)
        xdotool("key", "ctrl+s")
        visible_window(app, title)
        with ZipFile(archive) as saved:
            if sorted(saved.namelist()) != sorted(["Guide.txt", incoming.name]):
                raise RuntimeError("Save did not publish exactly the original and dropped files")
            if saved.read("Guide.txt") != payload or saved.read(incoming.name) != added:
                raise RuntimeError("Save changed the original or dropped payload")
        if incoming.read_bytes() != added:
            raise RuntimeError("The native Copy action changed its input file")
        xdotool("windowactivate", "--sync", opened)
        xdotool("key", "alt+F4")
        if app.wait(timeout=8):
            raise RuntimeError("ArcForge did not exit normally after the file drop replay")
    return {
        "status": "passed",
        "display": "X11",
        "input": "GTK file drag with XTEST pointer events",
        "opened_archive": archive.name,
        "dropped_file": incoming.name,
        "open_and_stage_kept_original_zip": True,
        "saved_payloads_verified_with": "Python zipfile",
        "add_review": review,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path)
    parser.add_argument("--application", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.source is not None:
        return show_drag_source(args.source.resolve())
    if args.application is None or args.output is None:
        parser.error("--application and --output are required for the replay")
    output = args.output.resolve()
    evidence = run(args.application.resolve(strict=True), output)
    with (output / "replay.json").open("x", encoding="utf-8") as report:
        json.dump(evidence, report, indent=2)
        report.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
