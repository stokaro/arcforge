"""Exercise New Archive with real keys on the isolated X11 replay desktop."""

import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import zipfile

from gi.repository import GLib
import pyatspi
import Xlib.display
import Xlib.protocol.event
import Xlib.X

from check_wayland_archive_go import editor_values, keys, wait, walk
from check_wayland_window_captions import capture
from check_x11_archive_open_scroll import active_dialog, active_window, xdotool
from check_x11_document_windows import visible_windows


TITLE = "New Archive"
PASSWORD = "A password for the files"


def close_window(window):
    """Ask the window manager to close it, as a click on its close button does."""
    server = Xlib.display.Display()
    root = server.screen().root
    message = Xlib.protocol.event.ClientMessage(
        window=server.create_resource_object("window", int(window)),
        client_type=server.intern_atom("_NET_CLOSE_WINDOW"),
        data=(32, [Xlib.X.CurrentTime, 2, 0, 0, 0]),
    )
    root.send_event(message, event_mask=Xlib.X.SubstructureRedirectMask | Xlib.X.SubstructureNotifyMask)
    server.sync()
    server.close()


def run(application, output, source):
    output.mkdir()
    settings = output / "settings"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "favorites_visible": False, "inspector_visible": False,
        "window": {"width": 1000, "height": 680},
    }) + "\n")
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source_commit": source, "os": platform.platform(),
              "session": "x11", "input": "XTEST", "steps": []}
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WINIT_UNIX_BACKEND": "x11",
           "PATH": f"{application.parent}{os.pathsep}{os.environ['PATH']}"}
    log = (output / "application.log").open("wb")
    process = None

    def step(name):
        report["stage"] = name

    def passed():
        report["steps"].append(report["stage"])

    def folder(name):
        path = output / name
        path.mkdir()
        (path / "work.txt").write_bytes(b"synthetic work\n")
        return path

    def start(*arguments):
        nonlocal process
        process = subprocess.Popen([application, *arguments], env=env, stdout=log, stderr=log)

    def forward(*arguments):
        subprocess.run([application, *arguments], env=env, stdout=log, stderr=log, check=True, timeout=10)

    def ended():
        wait("ArcForge to end", lambda: process.poll() is not None)
        assert process.returncode == 0, process.returncode

    def windows():
        assert process.poll() is None, f"ArcForge ended: {process.returncode}"
        return visible_windows(process.pid)

    def named(text, role=None):
        app = next((app for app in desktop if app.name == "arcforge"), None)
        try:
            found = (node for node in walk(app) if node.name.startswith(text)) if app else ()
            # A pop-up button has the name of the label beside it.
            return next((node for node in found
                         if (node.getRoleName() == role if role else node.getRoleName() != "label")), None)
        except GLib.Error:
            # A frame replaced the tree while it was read.
            return None

    def press(text, role=None):
        wait(f"{text}", lambda: named(text, role)).queryAction().doAction(0)

    def only_new_archive():
        found = windows()
        assert len(found) <= 1, f"New Archive is not alone: {found}"
        return next((window for window, title in found.items() if title == TITLE), None)

    def button_box(title, minimum_height=1):
        try:
            control = named(title, "push button")
            if control is not None:
                box = control.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
                if box.height >= minimum_height and box.width > 0:
                    return box
        except GLib.Error:
            # The zoom step can replace the accessibility tree.
            return None

    def type_into(label, text):
        def bounds():
            field = named(label, "entry") or named(label, "text")
            box = field.queryComponent().getExtents(pyatspi.DESKTOP_COORDS) if field else None
            return box if box and box.width > 0 else None

        box = wait(f"the field {label}", bounds)
        xdotool("mousemove", str(box.x + box.width // 2), str(box.y + box.height // 2), "click", "1")
        keys("ctrl+a")
        xdotool("type", "--clearmodifiers", text)
        app = next(app for app in desktop if app.name == "arcforge")
        wait("the typed text", lambda: text in editor_values(app, focused_only=True))

    try:
        step("Without ArcForge, Compress shows New Archive and no other window")
        place = folder("cold")
        start("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", only_new_archive)
        wait("it to have the keyboard", lambda: active_window() == window)
        wait("the simple form", lambda: named("More Options"))
        time.sleep(1)
        assert windows() == {window: TITLE}
        capture(output, "01-only-new-archive")
        passed()

        step("Increase the text size without hiding More Options or Create")
        before = wait("the height of More Options", lambda: button_box("More Options")).height
        for _ in range(5):
            keys("ctrl+equal")
            time.sleep(0.2)
        more = wait("a larger More Options button", lambda: button_box("More Options", before * 1.35))
        create = wait("Create at the larger text size", lambda: button_box("Create"))
        report["more_options_heights"] = [before, more.height]
        capture(output, "01b-larger-text")
        geometry = dict(line.split("=", 1) for line in xdotool("getwindowgeometry", "--shell", window).splitlines())
        x, y, width, height = (int(geometry[key]) for key in ("X", "Y", "WIDTH", "HEIGHT"))
        for box in (more, create):
            assert x <= box.x and box.x + box.width <= x + width, "A button extends past the window horizontally"
            assert y <= box.y and box.y + box.height <= y + height, "A button extends past the window vertically"
        assert more.x + more.width <= create.x, "More Options overlaps Create"
        keys("ctrl+0")
        wait("the original size", lambda: (box := button_box("More Options")) and box.height == before)
        passed()

        step("Return in the field Name creates with the typed name, in the same window")
        type_into("Name", "Workshop.zip")
        keys("Return")
        wait("the new archive", (place / "Workshop.zip").exists)
        wait("the archive in the window", lambda: windows() == {window: "Workshop.zip — ArcForge"})
        assert not (place / "work.txt.zip").exists()
        capture(output, "02-the-archive-window")
        keys("alt+F4")
        ended()
        passed()

        step("Escape ends ArcForge that Compress has started")
        start("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", only_new_archive)
        wait("it to have the keyboard", lambda: active_window() == window)
        keys("Escape")
        ended()
        passed()

        step("Return in the size of a part keeps it, and Ctrl+Return creates from there")
        place = folder("parts")
        (place / "work.txt").write_bytes(os.urandom(150_000))
        start("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", only_new_archive)
        press("More Options")
        press("Parts, ", "page tab")
        press("Several parts")
        press("Size of a part")
        press("Another size")
        type_into("Another size", "100 KB")
        keys("Return")
        wait("the size at the side", lambda: named("Parts, Parts of 100 kB", "page tab"))
        press("Purpose, ", "page tab")
        keys("ctrl+Return")
        wait("the parts", lambda: (place / "work.txt.z01").exists() and (place / "work.txt.zip").exists())
        wait("the archive in the window", lambda: TITLE not in windows().values())
        keys("alt+F4")
        ended()
        passed()

        step("Beside an archive window, New Archive is in front and owns its question")
        place = folder("taken")
        taken = place / "work.txt.zip"
        taken.write_bytes(b"another archive")
        start()
        archive_window = wait("the empty archive window", lambda: next(iter(windows()), None))
        time.sleep(3)
        forward("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", lambda: next(
            (window for window, title in windows().items() if title == TITLE), None))
        wait("it to have the keyboard", lambda: active_window() == window)
        assert set(windows()) == {archive_window, window}
        # New Archive can be back before anybody sees the archive window active,
        # so nothing waits for that.
        xdotool("windowactivate", archive_window)
        time.sleep(1)
        wait("New Archive to come back to the front", lambda: active_window() == window)
        press("More Options")
        press("Protection, ", "page tab")
        wait("the page", lambda: named(PASSWORD))
        keys("ctrl+Return")
        question = wait("the question that belongs to New Archive", lambda: active_dialog(window))
        capture(output, "03-the-question")
        passed()

        step("Nothing changes the answers while the question is there")
        choice = named(PASSWORD)
        if choice is not None:
            try:
                choice.queryAction().doAction(0)
            except (GLib.Error, NotImplementedError):
                pass
        box = choice.queryComponent().getExtents(pyatspi.DESKTOP_COORDS) if choice else None
        if box:
            xdotool("mousemove", str(box.x + 8), str(box.y + box.height // 2), "click", "1")
        time.sleep(1)
        assert named("Protection, No password", "page tab"), "the page has another answer"
        assert question in windows() or active_dialog(window), "the question is gone"
        xdotool("windowactivate", "--sync", question)
        keys("Return")
        free = place / "work.txt (1).zip"
        wait("the archive with the free name", free.exists)
        wait("the archive in the window",
             lambda: set(windows().values()) == {"work.txt (1).zip — ArcForge"})
        assert taken.read_bytes() == b"another archive"
        with zipfile.ZipFile(free) as made:
            assert made.read("work.txt") == b"synthetic work\n"
        wait("no other file", lambda: set(place.iterdir()) == {place / "work.txt", taken, free})
        keys("alt+F4")
        ended()
        passed()

        step("Closing the archive window asks before the answers of a person are lost")
        place = folder("closing")
        start()
        archive_window = wait("the empty archive window", lambda: next(iter(windows()), None))
        time.sleep(3)
        forward("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", lambda: next(
            (window for window, title in windows().items() if title == TITLE), None))
        press("More Options")
        press("Compression, ", "page tab")
        press("Purpose, ", "page tab")
        press("As small as possible", "radio button")
        wait("the answer", lambda: named("Purpose, 7z", "page tab"))
        close_window(archive_window)
        wait("the question", lambda: active_dialog(window))
        capture(output, "04-closing-the-archive-window")
        keys("Escape")
        wait("New Archive again", lambda: active_window() == window)
        time.sleep(1)
        assert named("Purpose, 7z", "page tab"), "the answers are gone"
        close_window(archive_window)
        wait("the question", lambda: active_dialog(window))
        keys("alt+d")
        ended()
        assert set(place.iterdir()) == {place / "work.txt"}
        passed()

        step("Closing the window asks before it stops an archive that is written")
        place = folder("writing")
        (place / "work.txt").write_bytes(os.urandom(48_000_000))
        start("--compress", "--", place / "work.txt")
        window = wait("the window of New Archive", only_new_archive)
        press("More Options")
        wait("the chosen file", lambda: named("work.txt"))
        press("Purpose, ", "page tab")
        press("As small as possible", "radio button")
        wait("the answer", lambda: named("Purpose, 7z", "page tab"))
        keys("ctrl+Return")
        wait("the archive window", lambda: windows() == {window: "ArcForge"})
        close_window(window)
        wait("the question", lambda: active_dialog(window))
        # The progress under the question never settles.
        time.sleep(1)
        subprocess.run(["import", "-window", "root", output / "05-stop-writing.png"],
                       check=True, timeout=20)
        keys("Escape")
        wait("the archive window again", lambda: active_window() == window)
        time.sleep(1)
        assert process.poll() is None, "the writing was stopped"
        close_window(window)
        wait("the question", lambda: active_dialog(window))
        keys("alt+s")
        ended()
        assert set(place.iterdir()) == {place / "work.txt"}, "something is left"
        passed()
        report["status"] = "passed"
    except Exception as error:
        report["error"] = str(error)
        if process is not None:
            report["visible_windows"] = visible_windows(process.pid)
        capture(output, "failure")
        raise
    finally:
        if process is not None and process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        log.close()
        (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") == "x11", "Run on the isolated X11 replay desktop"
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
