"""Use run_linux_desktop_replay.sh x11 and a clean stage from check_zstd_dialogs.py."""

import os
from pathlib import Path
import subprocess
import sys
import time

from check_plasma_alerts import buttons, target, wait, xdotool


def run(app):
    stage = app.parent
    answers = stage / "answers.jsonl"
    observed = []

    def prompt(pid):
        active = xdotool("getactivewindow")
        owner = int(xdotool("getwindowpid", active))
        if owner == pid or owner in observed:
            return None
        try:
            if Path(f"/proc/{owner}/exe").resolve(strict=True) == stage / "arcforge-alert-gtk":
                return owner
        except FileNotFoundError:
            pass
        return None

    def frame(name):
        subprocess.run(["import", "-window", "root", str(stage / (name + ".png"))],
                       check=True, timeout=15)

    with (stage / "desktop.log").open("xb") as log:
        proc = subprocess.Popen([app, "--show-alerts", stage / "shown.jsonl", answers, "--",
                                 stage / "Workshop.zip"], stdout=log, stderr=log)
        try:
            wait("a visible ArcForge row", lambda: target(proc.pid, "Meeting notes.txt"), 40)
            main = xdotool("search", "--onlyvisible", "--pid", proc.pid).splitlines()[-1]
            xdotool("windowactivate", "--sync", main)
            # Use window coordinates on the X11 desktop.
            xdotool("mousemove", "--window", main, 372, 210, "click", 1)
            for name in ("01-level", "02-dictionary"):
                for key in ("Return", "Escape"):
                    pid = wait(name, lambda: prompt(proc.pid))
                    labels = wait(name + " actions", lambda: buttons(pid))
                    print(name, key, labels, flush=True)
                    time.sleep(0.5)
                    if key == "Return":
                        frame(name)
                    if prompt(proc.pid) != pid:
                        raise AssertionError("The GTK dialog lost focus before the key.")
                    observed.append(pid)
                    xdotool("key", key)
                    wait("the chosen action", lambda: answers.exists() and
                         len(answers.read_bytes().splitlines()) == len(observed))
            if proc.wait(timeout=20):
                raise RuntimeError("The alert replay failed.")
        except Exception:
            frame("failure")
            raise
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    if os.environ.get("ARCFORGE_REPLAY_SESSION") != "x11":
        raise SystemExit("Use the disposable X11 replay desktop.")
    run(Path(sys.argv[1]).resolve())
