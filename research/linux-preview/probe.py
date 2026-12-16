"""Observe unmodified Files and Sushi in the throwaway session from run.sh."""

from pathlib import Path
import os
import shutil
import subprocess
import sys
import time

import pyatspi as at
from gi.repository import GLib

from test_preview import TITLE, archive


WORK, OUT = map(Path, sys.argv[1:3])
SCENE = sys.argv[3]
FIXTURES = WORK / "fixtures"
DOCUMENTS = WORK / "home/Documents"
HOST = "org.gnome.NautilusPreviewer"
BUS = ["--session", "--dest", HOST, "--object-path", "/org/gnome/NautilusPreviewer"]


def run(*args, check=True):
    return subprocess.run(args, check=check, stdout=subprocess.PIPE, text=True, timeout=10).stdout.strip()


def wait(description, read, seconds=7):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            value = read()
            if value:
                return value
        except GLib.Error:  # AT-SPI can retire a row between two reads.
            pass
        time.sleep(0.08)
    raise RuntimeError(f"Timed out waiting for {description}")


def window(pattern="NautilusPreviewer$"):
    windows = run("xdotool", "search", "--onlyvisible", "--class", pattern, check=False)
    return windows.splitlines()[0] if windows else None


def key(name):
    run("xdotool", "key", name)


def show(path):
    run("gdbus", "call", *BUS, "--method", HOST + "2.ShowFile", path.as_uri(), "", "false", "")
    return wait(path.name, lambda: window() if window() and run(
        "xdotool", "getwindowname", window()) == path.name else None)


def find(node, name, role):
    if node.name == name and node.getRoleName() == role:
        return node
    for child in node:
        match = find(child, name, role)
        if match is not None:
            return match
    return None


def control(name, role="label"):
    for app in at.Registry.getDesktop(0):
        if app.name == HOST:
            return find(app, name, role)
    return None


def expect(name, role="label"):
    return wait(name, lambda: control(name, role) is not None)


def selected(name):
    node = control(name)
    while node is not None and node.getRoleName() != "table row":
        node = node.parent
    return node is not None and node.getState().contains(at.STATE_SELECTED)


def capture(name):
    time.sleep(0.5)
    run("import", "-window", wait("preview window", window), OUT / f"{name}.png")
    print("CAPTURE", name, flush=True)


def click(x, y):
    # The reference viewport is 956 by 634 at (169, 132) in the Xvfb screen.
    run("xdotool", "mousemove", str(169 + x), str(132 + y), "sleep", "0.25", "click", "1")


def study(preview):
    expect("6 entries · 1 hidden")
    run("xdotool", "windowsize", preview, "956", "634", "windowmove", preview, "169", "132")
    run("xdotool", "windowactivate", "--sync", preview)
    capture("01-folders")
    click(36, 197)
    expect("Archive", "button")
    click(56, 287)
    expect("Report.pdf")
    expect("#2")
    expect("#5")
    if control("._hidden") is not None:
        raise RuntimeError("The hidden row was shown before the request")
    click(132, 377)
    wait("select the second duplicate", lambda: selected("#5"))
    click(835, 75)
    expect("._hidden")
    expect("Report.pdf")
    wait("preserve the second duplicate", lambda: selected("#5"), seconds=2)
    capture("02-nested")
    click(880, 601)
    wait("collapse", lambda: control("Report.pdf") is None)
    expect("Expand all", "button")
    click(880, 601)
    expect("Report.pdf")
    key("Right")
    expect("February", "button")
    if control("Report.pdf") is not None:
        raise RuntimeError("The old archive is still visible")
    # Give the native resize and page transition time to finish.
    time.sleep(0.6)
    capture("03-next")
    show(FIXTURES / "Lookalikes.zip")
    for marker in ("A  ·  #1", "#1", "#2", "#3"):
        expect(marker)
    capture("lookalikes")
    for number, (name, label) in enumerate((
        ("Names", "Invalid path"), ("Encrypted flag", "Encrypted file"),
        ("Unknown codec", "Field notes.txt"), ("Partial", "Partial list · 256 of 260 entries"),
        ("Empty", "Empty archive"), ("Damaged", "The archive index is damaged."),
        ("Too many", "The archive exceeds the preview limit."),
    ), 4):
        show(FIXTURES / f"{name}.zip")
        expect(label)
        capture(f"{number:02}-{name.lower().replace(' ', '-')}")
    # A lossy UTF-8 conversion would select a different, valid neighbor.
    raw = WORK / os.fsdecode(b"Raw % \xff.zip")
    raw.write_bytes(archive(["Only this file.txt"]))
    (WORK / "Raw % �.zip").write_bytes(archive(["Wrong file.txt"]))
    run("gdbus", "call", *BUS, "--method", HOST + "2.ShowFile", raw.as_uri(), "", "false", "")
    expect("Only this file.txt")
    if control("Wrong file.txt") is not None:
        raise RuntimeError("The host opened a lookalike instead of the selected file")
    capture("byte-path")
    changed = WORK / "Replace.zip"
    shutil.copyfile(DOCUMENTS / TITLE, changed)
    show(changed)
    expect("Notes.txt")
    replacement = WORK / "New.zip"
    shutil.copyfile(DOCUMENTS / "Two.zip", replacement)
    replacement.replace(changed)
    expect("The file changed. Close the preview and open it again.")
    if control("Notes.txt") is not None:
        raise RuntimeError("The changed source still has rows")
    capture("11-changed")
    show(DOCUMENTS / TITLE)
    expect("Notes.txt")
    show(changed)
    expect("February", "button")
    print("Replaced source reopened")


def delayed():
    marker = WORK / "run/waiting"
    for case in ("reselect", "close", "replace", "timeout"):
        archive = WORK / f"Wait-{case}.zip"
        shutil.copyfile(DOCUMENTS / TITLE, archive)
        view = show(archive)
        wait("delayed reader", lambda: marker.exists() and marker.read_text())
        child = Path("/proc") / marker.read_text()
        if not child.is_dir():
            raise RuntimeError("The reader never started")
        expect("Reading archive…")
        if case == "reselect":
            show(DOCUMENTS / "Two.zip")
            expect("February", "button")
        elif case == "close":
            run("xdotool", "windowactivate", "--sync", view)
            key("Escape")
            wait("preview dismissed", lambda: not window())
        elif case == "replace":
            archive.unlink()
            expect("The file changed. Close the preview and open it again.")
        else:
            capture("loading")
            expect("The preview timed out.")
            capture("timeout")
        wait("reader terminated", lambda: not child.exists(), seconds=2)
        marker.unlink()
        if control("Notes.txt") is not None:
            raise RuntimeError("Late rows from a retired file")
        print("Stopped delayed reader", case, flush=True)


def coexistence():
    # The JAR contains only text. It has a ZIP signature and its own MIME type.
    jar = WORK / "Example.jar"
    jar.write_bytes(archive(["Text only.txt"]))
    if SCENE == "existing":
        show(DOCUMENTS / TITLE)
        expect("Existing ZIP viewer")
        capture("explicit-handler")
    elif SCENE == "other-first":
        show(jar)
        expect("Java archive")
        capture("jar-first")
        show(DOCUMENTS / TITLE)
        expect("Notes.txt")
    else:
        show(DOCUMENTS / TITLE)
        expect("Notes.txt")
        show(jar)
        marker = wait("stock or guarded subtype", lambda: next((text for text in
            ("Java archive", "This viewer lists ZIP archives only.", "Text only.txt")
            if control(text) is not None), None))
        if marker == "Text only.txt":
            raise RuntimeError("The ZIP study listed an unrelated type")
        print("JAR after ZIP:", marker)
        capture("jar-after-zip")


def observe():
    run("gdbus", "introspect", *BUS)
    run("gdbus", "call", "--session", "--dest", "org.a11y.Bus",
        "--object-path", "/org/a11y/bus", "--method", "org.freedesktop.DBus.Properties.Set",
        "org.a11y.Status", "IsEnabled", "<true>")
    (OUT / f"{SCENE}.mime").write_text(run("xdg-mime", "query", "default", "application/zip"))
    if SCENE == "delay":
        delayed()
    elif SCENE in ("existing", "other-first", "zip-first"):
        coexistence()
    else:
        files = subprocess.Popen(["nautilus", "--select", (DOCUMENTS / TITLE).as_uri()])
        main = wait("Files", lambda: window("[Nn]autilus$"))
        run("xdotool", "windowactivate", "--sync", main)
        time.sleep(1)
        key("space")
        preview = wait("Space in Files", window)
        if SCENE == "study":
            study(preview)
        else:
            expect(TITLE)
            expect("Zip archive")
            if control("Notes.txt") is not None or control("Show hidden", "check box") is not None:
                raise RuntimeError("Unexpected ZIP renderer")
            capture(SCENE)
        files.poll()
    run("gdbus", "call", *BUS, "--method", HOST + "2.Close")


if __name__ == "__main__":
    if not (WORK / "home").samefile(Path.home()) or not (DOCUMENTS / TITLE).is_file():
        raise RuntimeError("Run through run.sh with a private test home")
    original = {p: p.read_bytes() for directory in (FIXTURES, DOCUMENTS) for p in directory.iterdir()}
    wm = subprocess.Popen(["openbox"])
    try:
        time.sleep(0.7)
        observe()
        for path, data in original.items():
            if path.read_bytes() != data:
                raise RuntimeError("The preview modified an archive")
        print("PASS", SCENE, flush=True)
    finally:
        wm.terminate()
        wm.wait(timeout=5)
