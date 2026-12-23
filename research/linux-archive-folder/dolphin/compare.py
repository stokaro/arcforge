"""Drive one Dolphin session for compare.sh and record what it shows.

    compare.py true|false OUTPUT

`true` goes into the archives in place. `false` opens them as folders with
ArcForge. Every step is one JSON line in OUTPUT/observations.jsonl.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

IN_PLACE = sys.argv[1] == "true"
OUT = Path(sys.argv[2])
MODE = "in-place" if IN_PLACE else "arcforge"
HOME = Path(os.environ["HOME"])
ARCHIVES = HOME / "Archives"
PROGRAMS = ("dolphin", "arcforge", "mousepad")


def run(*command, timeout=60):
    return subprocess.run(command, capture_output=True, text=True, timeout=timeout)


def start(*command):
    with open(OUT / f"{MODE}-programs.log", "a") as log:
        subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT)


def title(window):
    return run("xdotool", "getwindowname", window).stdout.strip()


def windows():
    ids = run("xdotool", "search", "--onlyvisible", "--name", ".").stdout.split()
    names = {window: title(window) for window in ids}
    return {window: name for window, name in names.items() if name and not name.startswith("Openbox")}


def wait(condition, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if result := condition():
            return result
        time.sleep(0.05)
    return None


def activate(window):
    run("xdotool", "windowactivate", "--sync", window)


def key(name):
    run("xdotool", "key", "--clearmodifiers", name)
    time.sleep(0.3)


def select(name):
    """Dolphin selects the first name that starts with the typed text."""
    key("Escape")
    run("xdotool", "type", "--delay", "40", name)
    time.sleep(0.5)


def picture(name):
    run("import", "-window", "root", str(OUT / f"{MODE}-{name}.png"))


def note(**step):
    line = json.dumps({"mode": MODE, **step}, ensure_ascii=False)
    print(line, flush=True)
    with open(OUT / "observations.jsonl", "a") as log:
        log.write(line + "\n")


def clipboard(kind):
    try:
        return run("xclip", "-selection", "clipboard", "-o", "-t", kind, timeout=5).stdout.strip()
    except subprocess.TimeoutExpired:
        return None


def dolphin(folder):
    before = set(windows())
    start("dolphin", "--new-window", str(folder))
    window = wait(lambda: next((w for w, name in windows().items()
                                if w not in before and "Dolphin" in name), None), 30)
    time.sleep(2)
    activate(window)
    return window


def stop():
    for program in PROGRAMS:
        run("pkill", "-x", program)
    time.sleep(1)


def enter(archive):
    """Show the archive as a folder. Returns its window, the seconds and success."""
    window = dolphin(ARCHIVES)
    outside = title(window)
    select(archive)
    begun = time.monotonic()
    if IN_PLACE:
        key("Return")
        wait(lambda: title(window) != outside or len(windows()) > 1, 60)
        return window, time.monotonic() - begun, title(window) != outside
    known = set(windows())
    start("arcforge", "--open-as-folder", "--", str(ARCHIVES / archive))
    folder = wait(lambda: next((w for w, name in windows().items()
                                if w not in known and "/arcforge/" in name), None), 30)
    if folder:
        activate(folder)
    return folder or window, time.monotonic() - begun, bool(folder)


def use(archive, folder):
    """Open, copy and paste Notes.txt, then go back."""
    inside = title(folder)
    known = set(windows())
    select("Notes.txt")
    begun = time.monotonic()
    key("Return")
    opened = wait(lambda: [name for w, name in windows().items() if w not in known], 20)
    seconds = round(time.monotonic() - begun, 1)
    time.sleep(1.5)
    picture(f"{archive}-open")
    note(step="open in another program", archive=archive, location=inside,
         window=opened, seconds=seconds if opened else None)
    run("pkill", "-x", "mousepad")
    time.sleep(1)

    activate(folder)
    select("Notes.txt")
    key("ctrl+c")
    time.sleep(1)
    address = clipboard("text/uri-list")
    copied = run("gio", "copy", address or "", str(HOME / "Out/copied-by-gio.txt"))
    note(step="copy", archive=archive, address=address,
         gio="copied" if copied.returncode == 0 else copied.stderr.strip())

    known = set(windows())
    target = HOME / f"Out/{archive}"
    target.mkdir()
    other = dolphin(target)
    key("ctrl+v")
    pasted = target / "Notes.txt"
    done = wait(pasted.is_file, 10)
    time.sleep(1)
    picture(f"{archive}-paste")
    note(step="paste in Dolphin", archive=archive,
         sha256=hashlib.sha256(pasted.read_bytes()).hexdigest()[:16] if done else None,
         dialogs=[name for w, name in windows().items() if w not in known and w != other])

    activate(folder)
    before = title(folder)
    key("alt+Left")
    time.sleep(1.5)
    note(step="back", archive=archive, before=before, after=title(folder))


def main():
    versions = run("dpkg-query", "-W", "dolphin", "kio-extras", "kio6", "libkf6archive6",
                   "kio-fuse", "fuse3", "ark").stdout.split("\n")
    note(step="versions", packages=[re.sub(r"\s+", " ", row) for row in versions if row],
         arcforge=run("arcforge", "--version").stdout.strip())
    for archive in ("Project.zip", "Project.7z", "Lzma.zip", "Locked.zip", "Project.rar",
                    "Large.tar.zst"):
        folder, seconds, shown = enter(archive)
        time.sleep(3)
        picture(f"{archive}-enter")
        note(step="enter", archive=archive, shown_as_folder=shown, seconds=round(seconds, 1),
             windows=list(windows().values()))
        if shown:
            use(archive, folder)
        stop()


main()
