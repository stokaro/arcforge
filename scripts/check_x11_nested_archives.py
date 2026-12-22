"""Enter a nested ZIP and copy the original in two disposable X11 desktops."""

import io
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zipfile

from check_wayland_archive_go import keys, wait
from check_wayland_window_captions import capture
from check_x11_archive_open_scroll import active_window, xdotool
from verify_linux_archive_mount import mounted, require, require_exit


def fixture(outer):
    child = io.BytesIO()
    with zipfile.ZipFile(child, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Budget.csv", b"Region,Amount\nNorth,420\n")
        archive.writestr("Welcome.txt", b"Welcome to the field guide.\n")
    with zipfile.ZipFile(outer, "x", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Library/Atlas.zip", child.getvalue())
    return child.getvalue()


def navigate(path):
    keys("ctrl+l")
    time.sleep(0.20)
    keys("ctrl+a")
    # Slow key events can accept an inline completion partway through a path.
    xdotool("type", "--clearmodifiers", "--delay", "0", "--", str(path))
    keys("Return")


def visit(manager, point, output, inner):
    library = point / "Library"
    destination = output / f"Copy-{manager}"
    destination.mkdir()
    with (output / f"{manager}.log").open("w") as log:
        proc = subprocess.Popen([manager, str(library)], stdout=log, stderr=log)
        try:
            def active(title):
                window = active_window()
                if not window:
                    return None
                try:
                    name = xdotool("getwindowname", window, stderr=subprocess.PIPE)
                except subprocess.CalledProcessError as error:
                    # The prior window may have disappeared after getactivewindow.
                    if "BadWindow" in (error.stderr or "") and active_window() != window:
                        return None
                    raise
                return window if title in name else None

            window = wait(f"{manager} showing Library", lambda: active("Library"))
            xdotool("windowsize", "--sync", window, "1100", "710")
            xdotool("windowmove", "--sync", window, "96", "60")
            xdotool("mousemove", "20", "20")

            def visible(title, marker):
                if active(title) != window:
                    return False
                screen = output / f"{manager}-current.png"
                subprocess.run(["import", "-window", window, str(screen)], check=True, timeout=8)
                text = subprocess.check_output(
                    ["tesseract", str(screen), "stdout", "--psm", "11"],
                    timeout=10, text=True)
                (output / f"{manager}.txt").write_text(text)
                return marker in "".join(text.lower().split())

            def stage(name, title, marker):
                wait(f"{manager} showing {marker} in {title}", lambda: visible(title, marker))
                capture(output, f"{manager}-{name}")

            stage("01-member", "Library", "atlas")
            navigate(library / "Atlas.zip!")
            stage("02-inside", "Atlas.zip!", "welcome")
            require((library / "Atlas.zip!" / "Budget.csv").read_bytes()
                    == b"Region,Amount\nNorth,420\n", "wrong budget")
            keys("alt+Left")
            stage("03-back", "Library", "atlas")
            keys("ctrl+a")
            keys("ctrl+c")
            time.sleep(0.25)
            navigate(destination)
            wait("copy destination", lambda: active(destination.name) == window)
            keys("ctrl+v")
            copied = destination / "Atlas.zip"
            wait("regular ZIP copied", lambda: copied.is_file() and copied.read_bytes() == inner)
            stage("04-copy", destination.name, "atlas")
            require(list(destination.iterdir()) == [copied], "copied an extra directory")
            keys("ctrl+w")
            wait("closed file manager window", lambda: active_window() != window)
        except Exception:
            subprocess.run(["import", "-window", "root", str(output / f"{manager}-failure.png")],
                           timeout=7, check=False)
            raise
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


def run(program, output, source):
    root = output.parent
    require(os.getenv("ARCFORGE_REPLAY_SESSION") == "x11"
            and Path(os.environ["XDG_RUNTIME_DIR"]) == root / "runtime"
            and Path(os.environ["XDG_DATA_HOME"]) == root / "data",
            "Use run_linux_desktop_replay.sh in a disposable X11 session")
    output.mkdir()
    (root / "private").mkdir(mode=0o700)
    cli = program.with_name("afc")
    outer = output / "Field Guide.zip"
    inner = fixture(outer)
    before = outer.read_bytes()
    report = {"source": source, "bytes": len(inner), "sessions": {}}
    for manager in ("nautilus", "dolphin"):
        try:
            with mounted(cli, root, outer, idle=120) as (point, child):
                visit(manager, point, output, inner)
                require(outer.read_bytes() == before, "outer ZIP changed")
                subprocess.run(["fusermount3", "-u", point], check=True, timeout=15)
                require_exit(child, {0})
            report["sessions"][manager] = "passed"
        except Exception as error:
            report["sessions"][manager] = str(error)
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    require(all(v == "passed" for v in report["sessions"].values()), report)


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
