"""Check the folder commands of the ArcForge window on macOS.

Run it in a disposable macOS machine with a desktop, in a folder with
ArcForge.app, use_macos_app.swift and check_macos_archive_volumes.py. It uses
the menus and the questions as a person would, keeps files of the volumes
open, and quits ArcForge. The other script checks the volumes themselves.
"""

import json
import subprocess
import sys
import threading
import time
import zipfile
from pathlib import Path

from check_macos_archive_volumes import noise, one_block_xz, tar_pieces

APP = Path("ArcForge.app").resolve()
SETTINGS = Path.home() / "Library/Application Support/ArcForge/settings.json"
COMMAND = "Open as Folder in Finder"
results = Path("results")


def event(text):
    print(text, flush=True)


def eventually(problem, find, seconds=30):
    end = time.monotonic() + seconds
    while True:
        if found := find():
            return found
        assert time.monotonic() < end, problem
        time.sleep(0.1)


def write_zip(path, **files):
    fresh = path.with_suffix(".new")
    with zipfile.ZipFile(fresh, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, text in files.items():
            archive.writestr(name.replace("_", "."), text)
    fresh.replace(path)


def write_late(path):
    """A TAR.XZ whose last file comes after everything else is decoded."""
    chunk = noise("late", 25_000_000).hex().encode()
    with open(path, "wb") as out:
        one_block_xz(out, tar_pieces(chunk, 40))


def write_long(path):
    """A ZIP with one compressed file of 3 GB. Its data is there from the start."""
    chunk = noise("long", 25_000_000).hex().encode()
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
        with archive.open("Long.txt", "w", force_zip64=True) as out:
            for _ in range(60):
                out.write(chunk)
    return 60 * len(chunk)


def volumes():
    """The mounted archives by name."""
    found = {}
    for line in subprocess.run(["mount"], capture_output=True, text=True).stdout.splitlines():
        device, _, rest = line.partition(" on ")
        where = Path(rest.rpartition(" (")[0])
        if "arcforge-volumes-" in str(where):
            found[where.name] = where
    return found


class Desktop:
    def __init__(self):
        self.pid = None

    def running(self):
        found = subprocess.run(["pgrep", "-f", f"^{APP}/Contents/MacOS/"], capture_output=True, text=True)
        rows = [int(row) for row in found.stdout.split()]
        # The helper is the same program.
        return [row for row in rows if "--archive-folder-helper" not in subprocess.run(
            ["ps", "-o", "command=", "-p", str(row)], capture_output=True, text=True).stdout]

    def open(self, path, seconds=30):
        subprocess.run(["open", "-a", APP, path], check=True)
        self.pid = eventually("ArcForge did not start", self.running)[0]
        self.find(path.name, seconds)
        # Away from the notifications about new extensions.
        self.use("move", "30", "60")

    def use(self, *arguments):
        return subprocess.run(["./use_macos_app", str(self.pid), *arguments], capture_output=True, text=True)

    def menu(self, *names):
        def chosen():
            done = self.use("menu", *names)
            self.problem = done.stderr
            return done.returncode == 0
        eventually(f"{names} cannot be chosen", chosen)

    def press(self, name):
        eventually(f"{name} cannot be pressed", lambda: self.use("press", name).returncode == 0)

    def shows(self, text):
        done = self.use("find", text)
        return done.stdout.strip() if done.returncode == 0 else None

    def find(self, text, seconds=30):
        try:
            return eventually(f"No text: {text}", lambda: self.shows(text), seconds)
        except AssertionError:
            event(self.use("texts").stdout)
            screenshot("problem")
            raise

    def folder(self, name):
        """Open the archive of the front window as a folder."""
        self.menu("File", COMMAND)
        view = eventually(f"{name} was not opened", lambda: volumes().get(name), 180)
        # The volume is there before the command has ended.
        self.wait_for("File", "Archive Folders", name, "Eject")
        return view

    def wait_for(self, *names):
        eventually(f"{names} is not available", lambda: self.use("available", *names).returncode == 0, 60)

    def eject(self, name):
        self.menu("File", "Archive Folders", name, "Eject")


def screenshot(name, front=None):
    """The desktop, with the application `front` before the others."""
    if front:
        subprocess.run(["osascript", "-e", f'tell application "{front}" to activate'], check=True)
    time.sleep(1.5)
    subprocess.run(["screencapture", "-x", results / f"{name}.png"], check=True)


def finder_windows():
    script = 'tell application "Finder" to get name of every Finder window'
    return subprocess.run(["osascript", "-e", script], capture_output=True, text=True).stdout


def gone(name):
    eventually(f"{name} is still there", lambda: name not in volumes())


def wait_for_ejection():
    # Finder removes the mount point before DiskImages2 detaches the
    # backing device. Observe both phases without ejecting it ourselves.
    def detached():
        info = subprocess.run(["hdiutil", "info"], capture_output=True, text=True, check=True).stdout
        return "arcforge-volumes-" not in info and not volumes()

    eventually("An ArcForge disk image remained attached after Eject", detached)


def check_open_and_eject(desktop):
    path = Path("Photos.zip").resolve()
    write_zip(path, One_txt="first", Two_txt="second")
    desktop.open(path)
    view = desktop.folder("Photos.zip")
    assert (view / "One.txt").read_text() == "first"
    eventually("Finder does not show it", lambda: "Photos.zip" in finder_windows())
    screenshot("opened", "Finder")
    # The command shows the folder that is there already.
    desktop.menu("File", COMMAND)
    desktop.menu("File", "Archive Folders", "Photos.zip", "Show in Finder")
    assert volumes() == {"Photos.zip": view}
    desktop.eject("Photos.zip")
    gone("Photos.zip")
    event("a folder opens in Finder and is ejected")


def check_thumbnails(desktop):
    """The system reads files of a new folder by itself. That is no use of it."""
    path = Path("Letters.zip").resolve()
    write_zip(path, **{f"Letter {n}_txt": f"Dear reader {n}\n" * 100_000 for n in range(80)})
    desktop.open(path)
    for wait in (0, 0.5, 1, 2):
        desktop.folder(path.name)
        time.sleep(wait)
        desktop.eject(path.name)

        def answered():
            question = desktop.shows("is using")
            assert not question, question
            return path.name not in volumes()

        eventually("Letters.zip is still there", answered)
    desktop.folder(path.name)
    desktop.menu("ArcForge", "Quit ArcForge")

    def ended():
        question = desktop.shows("Quitting ArcForge ejects it")
        assert not question, question
        return not desktop.running()

    eventually("ArcForge still runs", ended)
    gone(path.name)
    path.unlink()
    event("the thumbnails of a new folder keep nobody waiting")


def check_busy(desktop):
    view = desktop.folder("Photos.zip")
    reader = open(view / "One.txt")
    desktop.eject("Photos.zip")
    event(desktop.find("is using"))
    screenshot("busy", APP)
    desktop.press("Cancel")
    eventually("The question stays", lambda: not desktop.shows("is using"))
    assert "Photos.zip" in volumes()
    desktop.eject("Photos.zip")
    desktop.find("is using")
    desktop.press("Try Again")
    # Ejecting takes a moment. Then the question is there again.
    time.sleep(3)
    desktop.find("is using")
    assert "Photos.zip" in volumes()
    reader.close()
    desktop.press("Try Again")
    gone("Photos.zip")
    event("a folder in use stays until its file is closed")

    view = desktop.folder("Photos.zip")
    with open(view / "Two.txt") as reader:
        desktop.eject("Photos.zip")
        desktop.find("is using")
        desktop.press("Eject Anyway")
        gone("Photos.zip")
    event("a folder in use is ejected by force after a question")


def check_changed(desktop):
    path = Path("Photos.zip").resolve()
    view = desktop.folder("Photos.zip")
    write_zip(path, One_txt="other", New_txt="third")
    event(desktop.find("Its folder in Finder showed the old version"))
    screenshot("changed", APP)
    try:
        text = (view / "Two.txt").read_text()
    except OSError:
        pass
    else:
        raise AssertionError(f"Read {text!r} of an archive that is gone")
    gone("Photos.zip")
    desktop.press("Open New Version")
    view = eventually("The new version was not opened", lambda: volumes().get("Photos.zip"), 60)
    assert (view / "New.txt").read_text() == "third"
    assert (view / "One.txt").read_text() == "other"
    assert not desktop.shows("showed the old version")
    desktop.eject("Photos.zip")
    gone("Photos.zip")
    event("a replaced archive offers its new version")


def check_long_read(desktop):
    path = Path("Backup.tar.xz").resolve()
    write_late(path)
    # ArcForge decodes all of it for the listing, and again for the folder.
    desktop.open(path, 180)
    view = desktop.folder(path.name)
    outcome = []

    def read():
        try:
            outcome.append((view / "Late.txt").read_text())
        except OSError as error:
            outcome.append(error)

    reader = threading.Thread(target=read)
    reader.start()
    event(desktop.find("A program is waiting for “Late.txt”"))
    screenshot("waiting", APP)
    start = time.monotonic()
    desktop.press("Stop")
    reader.join(60)
    assert not reader.is_alive() and len(outcome) == 1 and isinstance(outcome[0], OSError), outcome
    event(f"a stopped read ends with an error after {time.monotonic() - start:.1f} s")
    eventually("The row stays", lambda: not desktop.shows("A program is waiting"), 60)
    desktop.eject(path.name)
    gone(path.name)


    # The other way out: ArcForge has no time limit. The program goes on.
    view = desktop.folder(path.name)
    outcome.clear()
    reader = threading.Thread(target=read)
    reader.start()
    event(desktop.find("A program is waiting for “Late.txt”"))
    assert reader.is_alive(), "The folder read finished before Extract"
    desktop.press("Extract…")
    desktop.find("Cancel", 60)
    assert reader.is_alive(), "The reader did not overlap the extraction sheet"
    screenshot("extract", APP)
    desktop.press("Cancel")
    reader.join(600)
    assert not reader.is_alive() and outcome == ["late"], outcome
    event("Canceling the extraction left the folder read intact. Late.txt matched its four bytes.")
    desktop.eject(path.name)
    gone(path.name)


def check_long_copy(desktop):
    """A copy that goes on is no wait, whatever its length."""
    path = Path("Movie.zip").resolve()
    size = write_long(path)
    desktop.open(path)
    view = desktop.folder(path.name)
    start = time.monotonic()
    copy = subprocess.Popen(["cp", view / "Long.txt", "Copy.txt"])
    while copy.poll() is None:
        assert not desktop.shows("A program is waiting"), f"after {time.monotonic() - start:.1f} s"
        time.sleep(0.3)
    assert copy.returncode == 0 and Path("Copy.txt").stat().st_size == size
    event(f"a copy of {size >> 20} MiB took {time.monotonic() - start:.1f} s and was not called a wait")
    Path("Copy.txt").unlink()
    desktop.eject(path.name)
    gone(path.name)
    path.unlink()


def check_quit(desktop):
    path = Path("Photos.zip").resolve()
    desktop.open(path)
    view = desktop.folder("Photos.zip")
    reader = open(view / "One.txt")
    desktop.menu("ArcForge", "Quit ArcForge")
    event(desktop.find("Quitting ArcForge ejects it"))
    screenshot("quit", APP)
    desktop.press("Cancel")
    time.sleep(3)
    assert desktop.running() and "Photos.zip" in volumes()
    assert reader.read() == "other"
    desktop.menu("ArcForge", "Quit ArcForge")
    desktop.find("Quitting ArcForge ejects it")
    desktop.press("Quit and Eject")
    eventually("ArcForge still runs", lambda: not desktop.running())
    gone("Photos.zip")
    reader.close()
    event("quitting asks when a folder is in use")

    desktop.open(path)
    desktop.folder("Photos.zip")
    start = time.monotonic()
    desktop.menu("ArcForge", "Quit ArcForge")
    eventually("ArcForge still runs", lambda: not desktop.running())
    gone("Photos.zip")
    event(f"quitting ejects an idle folder in {time.monotonic() - start:.1f} s")


def check_setting(desktop):
    path = Path("Photos.zip").resolve()

    def stored():
        return SETTINGS.exists() and json.loads(SETTINGS.read_text()).get("open_archives_as_folders")

    assert not stored()
    desktop.open(path)
    time.sleep(3)
    assert not volumes()
    desktop.menu("ArcForge", "Settings…")
    desktop.find("Show archives from Finder as folders")
    desktop.press("Show archives from Finder as folders")
    eventually("The setting was not saved", stored)
    screenshot("setting", APP)
    desktop.menu("ArcForge", "Quit ArcForge")
    eventually("ArcForge still runs", lambda: not desktop.running())
    desktop.open(path)
    view = eventually("The setting opened nothing", lambda: volumes().get("Photos.zip"), 60)
    assert (view / "One.txt").read_text() == "other"
    # Finder writes the time of each open into the file.
    desktop.wait_for("File", COMMAND)
    time.sleep(2)
    subprocess.run(["open", "-a", APP, path], check=True)
    time.sleep(3)
    desktop.menu("File", COMMAND)
    desktop.wait_for("File", COMMAND)
    assert len(volumes()) == 1 and not desktop.shows("changed"), desktop.shows("changed")
    second = Path("Letters.zip").resolve()
    write_zip(second, Dear_txt="reader")
    subprocess.run(["open", "-a", APP, second], check=True)
    eventually("The second archive opened nothing", lambda: len(volumes()) == 2, 60)
    desktop.menu("File", "Close Archive")
    time.sleep(3)
    assert len(volumes()) == 2
    desktop.menu("ArcForge", "Quit ArcForge")
    eventually("ArcForge still runs", lambda: not desktop.running())
    eventually("A volume is left", lambda: not volumes())
    event("the setting opens archives from Finder as folders")


def main():
    results.mkdir(exist_ok=True)
    subprocess.run(["swiftc", "-O", "use_macos_app.swift", "-o", "use_macos_app"], check=True)
    desktop = Desktop()
    checks = [
        check_thumbnails, check_open_and_eject, check_busy, check_changed, check_long_read,
        check_long_copy, check_quit, check_setting,
    ]
    for check in checks:
        if len(sys.argv) < 2 or check.__name__ in sys.argv:
            check(desktop)
    wait_for_ejection()
    event("everything passed")


if __name__ == "__main__":
    main()
