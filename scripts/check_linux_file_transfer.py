"""Copy, paste and drop files between ArcForge, Files (Nautilus) and a second
ArcForge window with real input in a disposable Linux desktop (#55).

Run it through run_linux_desktop_replay.sh, as `DRIVER APP OUTPUT SOURCE`.
GNOME tiles ArcForge, whose minimum width is 900 points, into half of the
output, so set ARCFORGE_REPLAY_MODE=1920x1080 and ARCFORGE_REPLAY_SCREEN=
2000x1160 there (3840x2160 and 3920x2240 at scale 2).

In the Openbox X11 session:

1. Files copies a file; Ctrl+V in an archive window stages it as Add does
   (the review is the native GTK alert), and the save writes it.
2. Ctrl+C in an archive window puts no files on the clipboard until Files
   comes to the front; then Ctrl+V in Files pastes the folder.
3. Ctrl+X in one ArcForge window and Ctrl+V in a second: Escape in the
   review stages nothing; once the second window saves, the first stages the
   removal and its own save writes it.
4. An archive ArcForge cannot change (a TAR) refuses the paste.

In the GNOME Shell Wayland session, where ArcForge runs as a Wayland client
without an X server:

5. A file dragged from Files onto ArcForge stages Add, and the save writes it.
6. Escape during the drag cancels it, and nothing is staged.
7. Ctrl+C in ArcForge says that copying files needs an X server.
"""

import csv
import ctypes
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile

HELPER = "arcforge-alert-gtk"


def keys(*names):
    subprocess.run(["xdotool", "key", "--clearmodifiers", *names], check=True, timeout=5)


def select_all_then(shortcut):
    """Select All, then Cut or Copy as a person does, a moment apart: Files
    applies Select All after the key, so a Copy right after it copies the
    selection as it was, often nothing."""
    keys("ctrl+a")
    time.sleep(0.4)
    keys(shortcut)


class Pointer:
    """XTEST on the outer X server; a nested compositor takes it as its own."""

    def __init__(self):
        self.x11 = ctypes.CDLL("libX11.so.6")
        self.xtest = ctypes.CDLL("libXtst.so.6")
        self.x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x11.XOpenDisplay.restype = ctypes.c_void_p
        self.x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        self.x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        self.xtest.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
        self.xtest.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]

    def _send(self, actions):
        display = self.x11.XOpenDisplay(None)
        assert display, "Unable to open the outer X11 display"
        try:
            for action, value, pause in actions:
                if action == "move":
                    assert self.xtest.XTestFakeMotionEvent(display, -1, *value, 0)
                else:
                    assert self.xtest.XTestFakeButtonEvent(display, 1, value, 0)
                self.x11.XSync(display, False)
                time.sleep(pause)
        finally:
            self.x11.XCloseDisplay(display)

    def click(self, point):
        self._send([("move", point, 0.15), ("button", True, 0.08), ("button", False, 0.2)])

    def move(self, point):
        self._send([("move", point, 0.6)])

    def press_and_move(self, start, end, steps=24):
        """Press on start and move to end in steps, holding the button."""
        actions = [("move", start, 0.2), ("button", True, 0.3)]
        # A first small move starts the drag, as a hand does.
        actions.append(("move", (start[0] + 8, start[1] + 4), 0.2))
        for step in range(1, steps + 1):
            x = start[0] + (end[0] - start[0]) * step // steps
            y = start[1] + (end[1] - start[1]) * step // steps
            actions.append(("move", (x, y), 0.06))
        actions.append(("move", end, 0.6))
        self._send(actions)

    def release(self, rest):
        self._send([("button", False, 0.4), ("move", rest, 0.2)])


def wait(description, probe, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = probe()
        if value:
            return value
        time.sleep(0.15)
    raise AssertionError(f"Timed out waiting for {description}")


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def entries(path):
    with zipfile.ZipFile(path) as archive:
        assert archive.testzip() is None, f"{path.name} has a damaged member"
        return sorted(info.filename for info in archive.infolist())


def shared_drag_device(trace, drag_count):
    """The nested GNOME replay has one seat and uses one data device."""
    devices = []
    starts = []
    for line in trace:
        if created := re.search(r"wl_data_device_manager@\d+\.get_data_device\(new id (wl_data_device@\d+)", line):
            devices.append(created[1])
        if started := re.search(r"(wl_data_device@\d+)\.start_drag\(", line):
            starts.append(started[1])
    assert len(devices) == 1 and starts == devices * drag_count, (
        f"Expected a single clipboard data device to start the drag, got devices {devices} and starts {starts}"
    )
    return devices[0]


def helper_running(process):
    """Whether the ArcForge process has its native GTK alert open."""
    for task in Path(f"/proc/{process.pid}/task").glob("*/children"):
        try:
            children = task.read_text().split()
        except FileNotFoundError:
            continue
        for child in children:
            try:
                if Path(os.readlink(f"/proc/{child}/exe")).name == HELPER:
                    return True
            except (FileNotFoundError, PermissionError):
                continue
    return False


class Replay:
    def __init__(self, application, output, source):
        self.application = application
        self.output = output
        self.session = os.environ["ARCFORGE_REPLAY_SESSION"]
        self.report = {
            "status": "failed", "source_commit": source, "session": self.session,
            "desktop": os.environ.get("XDG_CURRENT_DESKTOP"), "platform": platform.platform(),
            "input": "XTEST keyboard and pointer events through xdotool and libXtst",
            "steps": [], "problems": [], "frames": [],
        }
        self.processes = []
        self.home = output / "portable"
        # The nested GNOME output in physical pixels; XTEST and the frames
        # use them, at every scale.
        mode = os.environ.get("ARCFORGE_REPLAY_MODE") or "1440x900"
        self.width, self.height = (int(value) for value in mode.split("x"))
        self.top = self.height // 30
        self.home.mkdir(parents=True)
        (self.home / "settings.json").write_text(json.dumps({
            "appearance": "light", "window": {"width": 700, "height": 560},
        }) + "\n")
        self.shelf = output / "Shelf"
        self.inbox = output / "Inbox"
        self.shelf.mkdir()
        self.inbox.mkdir()
        self.outside = self.shelf / "Outside.txt"
        self.outside.write_text("from Files\n")
        self.target = self.zip("Target.zip", {"target.txt": "target\n"})
        self.out = self.zip("Out.zip", {"Docs/guide.txt": "guide\n", "Docs/Images/logo.png": "logo\n"})
        self.move = self.zip("Move.zip", {"notes.txt": "notes\n"})
        self.locked = output / "Locked.tar"
        with tarfile.open(self.locked, "w") as archive:
            data = output / "kept.txt"
            data.write_text("kept\n")
            archive.add(data, arcname="kept.txt")

    def zip(self, name, members):
        path = self.output / name
        with zipfile.ZipFile(path, "x") as archive:
            for member, text in members.items():
                archive.writestr(zipfile.ZipInfo(member, (2026, 1, 15, 10, 30, 0)), text)
        return path

    def frame(self, name):
        path = self.output / f"{name}.png"
        subprocess.run(["import", "-window", "root", str(path)], check=True, timeout=10)
        self.report["frames"].append(path.name)

    def step(self, name, body):
        try:
            observed = body() or {}
            self.report["steps"].append({"step": name, "result": "passed", **observed})
        except Exception as error:  # noqa: BLE001 - every failure goes in the report
            self.report["problems"].append(f"{name}: {error}")
            self.report["steps"].append({"step": name, "result": "failed", "error": str(error)})
            try:
                self.frame(f"failed-{len(self.report['problems'])}")
            except Exception:  # noqa: BLE001
                pass

    def start(self, archive, wayland=False):
        self.forget_leftovers()
        env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(self.home)}
        if wayland:
            env.pop("DISPLAY", None)
            # The protocol trace shows what the compositor offered and what
            # ArcForge answered; finish() keeps its data device lines.
            env["WAYLAND_DEBUG"] = "1"
        log = (self.output / f"arcforge-{archive.stem}-{len(self.processes)}.log").open("wb")
        process = subprocess.Popen([str(self.application), str(archive)], env=env, stdout=log, stderr=subprocess.STDOUT)
        self.processes.append(process)
        return process

    def files(self, *arguments):
        """Files with a folder in a new window, or `--select FILE` in its folder."""
        if arguments[0] != "--select":
            arguments = ("--new-window", *arguments)
        log = (self.output / f"nautilus-{len(self.processes)}.log").open("wb")
        env = dict(os.environ)
        if self.session != "x11":
            env["WAYLAND_DEBUG"] = "1"
        process = subprocess.Popen(["nautilus", *arguments], env=env, stdout=log, stderr=subprocess.STDOUT)
        self.processes.append(process)
        return process

    def forget_leftovers(self):
        """Remove the temporary folders of an ArcForge that a failed step had
        to kill, so that the next start does not ask to recover them."""
        if any(process.poll() is None and process.args[0] == str(self.application)
               for process in self.processes):
            return
        root = Path(tempfile.gettempdir()).resolve() / f"arcforge-{os.getuid()}"
        for folder in sorted(root.glob("session-*")):
            shutil.rmtree(folder, ignore_errors=True)
            self.report.setdefault("removed_leftovers", []).append(folder.name)

    def quit(self, process, window):
        """Quit as a person does, so that ArcForge removes its own folders and
        takes its files off the clipboard."""
        if process.poll() is None:
            self.activate(window)
            keys("ctrl+q")
            try:
                self.report.setdefault("exits", []).append(process.wait(15))
            except subprocess.TimeoutExpired:
                self.report["problems"].append(f"ArcForge did not quit: {self.title(window)}")
        self.stop(process)

    def stop(self, process):
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(5)

    def finish(self):
        for process in reversed(self.processes):
            self.stop(process)
        for log in sorted([*self.output.glob("arcforge-*.log"), *self.output.glob("nautilus-*.log")]):
            with log.open("rb") as raw:
                data = [line for line in raw if b"wl_data_" in line]
            if data:
                (self.output / f"{log.stem}-data-device.txt").write_bytes(b"".join(data))
            if log.stat().st_size > 1 << 20:
                with log.open("rb") as raw, gzip.open(f"{log}.gz", "wb") as packed:
                    shutil.copyfileobj(raw, packed)
                log.unlink()
        subprocess.run(["nautilus", "--quit"], timeout=10, check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if not self.report["problems"]:
            self.report["status"] = "passed"
        (self.output / "report.json").write_text(json.dumps(self.report, indent=2) + "\n")
        print(json.dumps(self.report, indent=2))

    # X11

    def window(self, name):
        found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", name],
                               capture_output=True, text=True, timeout=10)
        ids = found.stdout.split()
        return ids[-1] if ids else None

    def title(self, window):
        return subprocess.run(["xdotool", "getwindowname", window], capture_output=True,
                              text=True, timeout=5).stdout.strip()

    def activate(self, window):
        subprocess.run(["xdotool", "windowactivate", "--sync", window], timeout=10, check=False)
        time.sleep(0.6)

    def focus_view(self, window):
        """Activate a Files window and click an empty part of its file view:
        activation alone left the view without the keyboard."""
        self.activate(window)
        shape = subprocess.run(["xdotool", "getwindowgeometry", "--shell", window],
                               capture_output=True, text=True, timeout=5).stdout
        values = dict(line.split("=", 1) for line in shape.split())
        x, y = int(values["X"]), int(values["Y"])
        width, height = int(values["WIDTH"]), int(values["HEIGHT"])
        Pointer().click((x + width * 3 // 4, y + height * 3 // 4))
        time.sleep(0.4)

    def archive_window(self, archive):
        return wait(f"the window of {archive.name}", lambda: self.window(archive.name))

    def staged(self, window):
        return self.title(window).startswith("*")

    def targets(self):
        result = subprocess.run(["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"],
                                capture_output=True, text=True, timeout=5)
        return result.stdout.split() if result.returncode == 0 else []

    def clipboard_files(self):
        if "text/uri-list" not in self.targets():
            return []
        result = subprocess.run(["xclip", "-selection", "clipboard", "-t", "text/uri-list", "-o"],
                                capture_output=True, text=True, timeout=5)
        return [line for line in result.stdout.splitlines() if line and not line.startswith("#")]

    def review(self, process, accept, title):
        wait(f"{title}: the native review", lambda: helper_running(process))
        time.sleep(0.8)
        self.frame(f"{title.lower().replace(' ', '-')}-review")
        keys("Return" if accept else "Escape")
        wait(f"{title}: the review to close", lambda: not helper_running(process), 15)

    def save(self, window, title):
        self.activate(window)
        keys("ctrl+s")
        wait(f"{title}: the save", lambda: not self.staged(window))

    def copy_in_files(self):
        # Shelf holds only Outside.txt. Select All gives the file view the
        # keyboard, which Ctrl+C needs.
        self.files(str(self.shelf))
        files = wait("the Files window of Shelf", lambda: self.window("Shelf"))
        self.focus_view(files)
        copied = lambda: [uri for uri in self.clipboard_files() if uri.endswith("/Outside.txt")]
        # Until Files has listed the folder, Select All and Ctrl+C find
        # nothing, so they are pressed again.
        for attempt in range(10):
            select_all_then("ctrl+c")
            if attempt == 0:
                time.sleep(0.5)
                self.frame("files-copy")
            try:
                return wait("Files to put Outside.txt on the clipboard", copied, 3)
            except AssertionError:
                self.focus_view(files)
        raise AssertionError(f"Files put no Outside.txt on the clipboard; it offers {self.targets()}")

    def x11_paste_from_files(self):
        copied = self.copy_in_files()
        app = self.start(self.target)
        window = self.archive_window(self.target)
        self.activate(window)
        keys("ctrl+v")
        self.review(app, True, "Paste")
        wait("the paste to be staged", lambda: self.staged(window))
        self.save(window, "Paste save")
        written = entries(self.target)
        assert written == ["Outside.txt", "target.txt"], f"Target.zip holds {written}"
        self.quit(app, window)
        return {"clipboard": copied, "targets": self.targets(), "archive": written}

    def x11_copy_to_files(self):
        app = self.start(self.out)
        window = self.archive_window(self.out)
        self.activate(window)
        select_all_then("ctrl+c")
        time.sleep(1.5)
        assert not self.clipboard_files(), "files went on the clipboard before Files came to the front"
        text_only = self.targets()
        self.files(str(self.inbox))
        files = wait("the Files window of Inbox", lambda: self.window("Inbox"))
        self.activate(files)
        offered = wait("ArcForge to put the files on the clipboard", self.clipboard_files)
        assert len(offered) == 1 and offered[0].endswith("/Docs"), f"the clipboard holds {offered}"
        keys("ctrl+v")
        pasted = self.inbox / "Docs"
        wait("Files to paste the folder", lambda: (pasted / "Images" / "logo.png").is_file()
             and (pasted / "Images" / "logo.png").read_text() == "logo\n")
        assert (pasted / "guide.txt").read_text() == "guide\n"
        # Files shows the folder once its monitor reports it, after the copy.
        wait("Files to show the pasted folder", lambda: "is empty" not in self.screen_text(), 15)
        self.frame("pasted-in-files")
        self.quit(app, window)
        # Quitting takes the files off the clipboard; the pasted copies stay.
        after_quit = self.clipboard_files()
        assert not after_quit, f"the clipboard still offers {after_quit}"
        assert (pasted / "guide.txt").read_text() == "guide\n"
        return {"before_focus_change": text_only, "clipboard": offered, "after_quit": after_quit}

    def x11_cut_between_windows(self):
        original = sha256(self.move)
        source = self.start(self.move)
        source_window = self.archive_window(self.move)
        self.activate(source_window)
        select_all_then("ctrl+x")
        other = self.start(self.target)
        other_window = self.archive_window(self.target)
        self.activate(other_window)
        wait("the cut files on the clipboard",
             lambda: [uri for uri in self.clipboard_files() if uri.endswith("/notes.txt")])
        keys("ctrl+v")
        self.review(other, False, "Cancel")
        assert not self.staged(other_window), "Escape staged the paste"
        self.activate(other_window)
        keys("ctrl+v")
        self.review(other, True, "Move")
        wait("the paste to be staged", lambda: self.staged(other_window))
        time.sleep(2)
        assert not self.staged(source_window), "the source staged the removal before the target saved"
        assert sha256(self.move) == original, "Move.zip changed"
        self.save(other_window, "Target save")
        assert "notes.txt" in entries(self.target), "Target.zip lacks notes.txt"
        wait("the source to stage the removal", lambda: self.staged(source_window))
        assert sha256(self.move) == original, "Move.zip changed before its own save"
        self.save(source_window, "Source save")
        left = entries(self.move)
        assert not left, f"Move.zip still holds {left}"
        self.frame("cut-removal-saved")
        self.quit(other, other_window)
        self.quit(source, source_window)
        return {"target": entries(self.target), "source": left}

    def x11_refuse(self):
        original = sha256(self.locked)
        self.copy_in_files()
        app = self.start(self.locked)
        window = self.archive_window(self.locked)
        self.activate(window)
        keys("ctrl+v")
        time.sleep(2.5)
        assert not helper_running(app) and not self.staged(window), "the TAR took the paste"
        assert sha256(self.locked) == original, "Locked.tar changed"
        self.frame("tar-refuses")
        self.quit(app, window)
        return {"title": self.title(window)}

    # Wayland

    def text_lines(self):
        image = self.output / "last-frame.png"
        subprocess.run(["import", "-window", "root", str(image)], check=True, timeout=10)
        result = subprocess.check_output(["tesseract", str(image), "stdout", "--psm", "11", "tsv"],
                                         text=True, stderr=subprocess.DEVNULL, timeout=15)
        lines = {}
        for row in csv.DictReader(result.splitlines(), delimiter="\t"):
            if row["text"].strip():
                key = tuple(row[name] for name in ("page_num", "block_num", "par_num", "line_num"))
                lines.setdefault(key, []).append(row)
        return list(lines.values())

    def locate(self, word, bounds, whole=False):
        """The center of the rendered word inside bounds, read with Tesseract.
        With whole, the word must stand alone: "Stage" is not "staged"."""
        left, top, right, bottom = bounds
        target = word.casefold()
        for line in self.text_lines():
            for row in line:
                text = row["text"].casefold()
                if (text.strip(".,:;") == target) if whole else (target in text):
                    x = int(row["left"]) + int(row["width"]) // 2
                    y = int(row["top"]) + int(row["height"]) // 2
                    if left <= x <= right and top <= y <= bottom:
                        return x, y
        return None

    def screen_text(self):
        return " ".join(row["text"] for line in self.text_lines() for row in line).casefold()

    def tile(self, side):
        keys(f"super+{side}")
        time.sleep(1.2)

    def wayland_windows(self):
        """Files on the left half and Target.zip on the right half."""
        whole = (0, 0, self.width, self.height)
        self.files("--select", str(self.outside))
        wait("Files to show Outside.txt", lambda: self.locate("Outside", whole), 40)
        # Halves of a 1920-point output are wider than ArcForge's minimum
        # width of 900 points, so GNOME can tile it.
        self.tile("Left")
        app = self.start(self.target, wayland=True)
        wait("ArcForge to show target.txt", lambda: self.locate("target.txt", whole), 40)
        pointer = Pointer()

        def tiled():
            if self.locate("target.txt", (self.width // 2, 0, self.width, self.height)):
                return True
            # GNOME does not focus a window that a script started: a click
            # on its title gives it the keyboard for Super+Right.
            title = self.locate("ArcForge", whole)
            if title:
                pointer.click(title)
                self.tile("Right")
            return False

        wait("ArcForge on the right half", tiled, 40)
        wait("Files on the left half",
             lambda: self.locate("Outside", (0, self.top, self.width // 2, self.height)), 20)
        right = (self.width // 2, self.top, self.width, self.height)
        row = self.locate("target.txt", right)
        status = wait("the status bar of ArcForge", lambda: self.locate("visible", right))
        # Below the row, inside the list, and on the status bar's text,
        # which takes a click without selecting a row.
        self.list_point = (row[0], (row[1] + status[1]) // 2)
        self.status_point = status
        self.report["points"] = {"row": row, "list": self.list_point, "status": status}
        self.frame("wayland-windows")
        return app

    def wayland_drop(self, app, pointer, file=None):
        file = file or self.outside
        expected = sorted([*entries(self.target), file.name])
        source = wait(f"{file.name} in Files", lambda: self.locate(file.stem, self.left_half()))
        original = sha256(self.target)
        pointer.press_and_move(source, self.over_arcforge())
        pointer.release(self.rest())
        wait("the native review after the drop", lambda: helper_running(app))
        time.sleep(1)
        self.frame("wayland-drop-review" if file == self.outside else "wayland-drop-review-after-outbound")
        button = wait("Stage Changes in the review",
                      lambda: self.locate("Stage", (0, self.top, self.width, self.height), whole=True))
        pointer.click(button)
        wait("the review to close", lambda: not helper_running(app), 15)
        pointer.click(self.status_bar())
        keys("ctrl+s")
        wait("the save to write Target.zip", lambda: sha256(self.target) != original)
        written = entries(self.target)
        assert written == expected, f"Target.zip holds {written}; expected {expected}"
        with zipfile.ZipFile(self.target) as archive:
            assert archive.read(file.name) == file.read_bytes(), "The inbound file changed"
        return {"source_point": source, "archive": written}

    def wayland_copy_out_and_drop_back(self, app, pointer):
        original = sha256(self.target)
        right_half = (self.width // 2, self.top, self.width, self.height)
        source = wait("target.txt in ArcForge", lambda: self.locate("target.txt", right_half))
        destination = (self.width * 3 // 8, self.height * 3 // 4)
        pointer.press_and_move(source, destination)
        pointer.release(self.rest())
        received = self.shelf / "target.txt"
        wait("target.txt copied into Files", lambda: received.is_file() and received.read_bytes() == b"target\n")
        assert sha256(self.target) == original, "The outbound drag changed Target.zip"
        self.frame("wayland-outbound-copy")
        trace, = self.output.glob("arcforge-Target-*.log")

        # A drag that has already gone to the compositor must not become an
        # Add when it returns to the same ArcForge window.
        pointer.press_and_move(source, destination)
        wait("a second outbound drag request", lambda: trace.read_text(errors="replace").count(".start_drag(") >= 2)
        pointer.move(self.over_arcforge())
        pointer.release(self.rest())
        for _ in range(10):
            assert app.poll() is None, "ArcForge exited on its own drop"
            assert not helper_running(app), "ArcForge offered to add its own exported item"
            time.sleep(0.25)
        assert sha256(self.target) == original, "Dropping back into ArcForge changed Target.zip"
        self.frame("wayland-own-drop-refused")

        after = self.shelf / "After.txt"
        after.write_text("second inbound drop\n")
        incoming = self.wayland_drop(app, pointer, after)
        with trace.open(errors="replace") as log:
            device = shared_drag_device(log, 2)
        return {**incoming, "wayland_data_device": device, "source_unchanged_after_copy": True,
                "own_drop_refused": True}

    def wayland_cancel(self, app, pointer):
        original = sha256(self.target)
        source = wait("Outside.txt in Files", lambda: self.locate("Outside", self.left_half()))
        pointer.press_and_move(source, self.over_arcforge())
        self.frame("wayland-drag-over")
        # Without --clearmodifiers: it would release the held button first,
        # which drops the file, and press it again after the key.
        subprocess.run(["xdotool", "key", "Escape"], check=True, timeout=5)
        time.sleep(0.6)
        pointer.release(self.rest())
        time.sleep(2.5)
        if helper_running(app):
            # Close it, so that the next step starts without it.
            keys("Escape")
            wait("the review to close", lambda: not helper_running(app), 15)
            raise AssertionError("the canceled drag opened the review")
        assert sha256(self.target) == original, "Target.zip changed"
        return {}

    def left_half(self):
        return (0, self.top, self.width // 2, self.height)

    def over_arcforge(self):
        return self.list_point

    def status_bar(self):
        return self.status_point

    def rest(self):
        return (self.width - 10, self.height - 10)

    def wayland_no_x_server(self, app, pointer):
        pointer.click(self.status_bar())
        select_all_then("ctrl+c")
        # The whole note, so that the status line shows it uncut. Tesseract
        # reads "Xwayland" at 1x as "Kayland", so any word stands for it.
        found = wait("the note that copying files needs an X server",
                     lambda: re.search(r"x server\W+\w+\W+runs", self.screen_text()), 15)
        self.frame("wayland-no-x-server")
        return {"note_seen": bool(found)}

    def run(self):
        try:
            if self.session == "x11":
                self.step("Files copies a file and ArcForge pastes it as Add", self.x11_paste_from_files)
                self.step("ArcForge copies a folder and Files pastes it", self.x11_copy_to_files)
                self.step("A cut moves between ArcForge windows only after the save", self.x11_cut_between_windows)
                self.step("An archive that cannot be changed refuses the paste", self.x11_refuse)
            else:
                pointer = Pointer()
                app = self.start_wayland()
                if app:
                    self.step("Escape cancels a drag from Files", lambda: self.wayland_cancel(app, pointer))
                    self.step("A file dragged from Files stages Add", lambda: self.wayland_drop(app, pointer))
                    if os.environ.get("ARCFORGE_REPLAY_ROUND_TRIP_DRAG") == "1":
                        self.step("The same Wayland device handles drag out and back",
                                  lambda: self.wayland_copy_out_and_drop_back(app, pointer))
                    self.step("Copy says it needs an X server", lambda: self.wayland_no_x_server(app, pointer))
        finally:
            self.finish()
        return not self.report["problems"]

    def start_wayland(self):
        holder = {}

        def body():
            holder["app"] = self.wayland_windows()
            return {}

        self.step("Files and ArcForge side by side", body)
        return holder.get("app")


def main():
    if len(sys.argv) != 4:
        sys.exit("Usage: check_linux_file_transfer.py APP OUTPUT SOURCE")
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        sys.exit("Run this only on a disposable GitHub-hosted runner")
    for tool in ("xdotool", "nautilus", "import", "tesseract", "xclip"):
        if not shutil.which(tool):
            sys.exit(f"{tool} is required")
    if os.environ.get("ARCFORGE_REPLAY_SESSION") == "gnome":
        mode = os.environ.get("ARCFORGE_REPLAY_MODE") or "1440x900"
        scale = int((os.environ.get("ARCFORGE_REPLAY_MONITOR_SCALES") or "1").split(",")[0])
        if int(mode.split("x")[0]) // scale < 1800:
            sys.exit(f"Half of a {mode} output at scale {scale} is narrower than ArcForge")
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True)
    replay = Replay(Path(sys.argv[1]).resolve(), output, sys.argv[3])
    sys.exit(0 if replay.run() else 1)


if __name__ == "__main__":
    main()
