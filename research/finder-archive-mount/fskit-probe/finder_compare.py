"""Time how Finder shows a folder and count what it asks for, on any volume.

    python3 -I finder_compare.py NAME FOLDER OUT [--archive ARCHIVE --at MOUNTPOINT]
                                 [--cancel SECONDS] [--limit SECONDS]

Opens FOLDER in a list view window. A text recognizer looks for the first
file names, dtrace counts the system calls of Finder, and for a mounted probe
archive its own counters show the requests that reach the module. With
--cancel the window closes after that time and the script waits until Finder
is quiet. Writes OUT/NAME.json and a screenshot. Needs System Integrity
Protection off, so run it only in a disposable VM.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import threading
import time

CALLS = """
#pragma D option quiet
syscall::getattrlistbulk:return /execname == "Finder"/ { @c["getattrlistbulk"] = count(); @e["entries"] = sum(arg0); }
syscall::getattrlist:entry, syscall::getattrlistat:entry, syscall::stat64:entry, syscall::lstat64:entry,
syscall::getxattr:entry, syscall::listxattr:entry, syscall::open:entry, syscall::openat:entry,
syscall::getdirentries64:entry /execname == "Finder"/ { @c[probefunc] = count(); }
tick-1s { printf("T %d\\n", (int)(walltimestamp / 1000000)); printa("%s %@d\\n", @c); printa("%s %@d\\n", @e); printf("E\\n"); }
"""


def osa(script):
    done = subprocess.run(["osascript", "-"], input=script, capture_output=True, text=True)
    return (done.stdout + done.stderr).strip()


def xattr(name, path):
    done = subprocess.run(["xattr", "-p", name, path], capture_output=True, text=True)
    return done.stdout if done.returncode == 0 else None


def counters(mountpoint):
    # The value can grow between the question for its size and the read.
    for _ in range(10):
        text = xattr("org.arcforge.probe.stats", mountpoint)
        if text:
            return json.loads(text)
        time.sleep(0.2)
    return None


def last_counters():
    """The counters that the module saved when its volume went away."""
    path = os.path.expanduser("~/Library/Containers/com.stokaro.arcforge.probe.mount.fs/Data/tmp/last-stats.json")
    done = subprocess.run(["sudo", "-n", "cat", path], capture_output=True, text=True)
    return json.loads(done.stdout) if done.returncode == 0 else None


class Calls:
    """The running totals of dtrace, second by second."""

    def __init__(self):
        self.process = subprocess.Popen(["sudo", "-n", "dtrace", "-n", CALLS], stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True)
        self.rows = []
        threading.Thread(target=self.follow, daemon=True).start()

    def follow(self):
        row = None
        for line in self.process.stdout:
            words = line.split()
            if len(words) == 2 and words[0] == "T":
                row = {"at": int(words[1]) / 1000}
            elif words == ["E"] and row:
                self.rows.append(row)
            elif len(words) == 2 and row is not None:
                row[words[0]] = int(words[1])

    def total(self):
        row = self.rows[-1] if self.rows else {}
        return {name: value for name, value in row.items() if name != "at"}

    def stop(self):
        subprocess.run(["sudo", "-n", "pkill", "-x", "dtrace"], capture_output=True)
        self.process.wait(timeout=20)


def trace(mountpoint):
    rows = []
    for page in range(200):
        text = xattr(f"org.arcforge.probe.trace.{page}", mountpoint)
        if not text:
            break
        rows += [line.split() for line in text.split("\n") if line]
    return [(float(t), int(d), int(c), int(n), int(a)) for t, d, c, n, a in rows]


def passes(rows):
    """Runs of requests over one folder that start at its beginning."""
    found = []
    for at, folder, cookie, packed, attributes in rows:
        if cookie <= 2 or not found or found[-1]["folder"] != folder:
            found.append({"at": round(at, 2), "folder": folder, "from": cookie, "calls": 0, "entries": 0,
                          "attributes": attributes})
        found[-1]["calls"] += 1
        found[-1]["entries"] += packed
        found[-1]["until"] = round(at, 2)
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("name")
    parser.add_argument("folder")
    parser.add_argument("out")
    parser.add_argument("--archive")
    parser.add_argument("--at")
    parser.add_argument("--cancel", type=float)
    parser.add_argument("--limit", type=float, default=600)
    parser.add_argument("--text", default=r"file-0000")
    options = parser.parse_args()
    os.makedirs(options.out, exist_ok=True)
    osa('tell application "Finder" to close every window')
    if options.archive:
        os.makedirs(options.at, exist_ok=True)
        subprocess.run(["/sbin/mount", "-F", "-t", "arcforgefs", "-o", "rdonly,nosuid,nodev", options.archive,
                        options.at], check=True)
    version = subprocess.run(["sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip()
    result = {"name": options.name, "macos": version}
    calls = Calls()
    time.sleep(3)
    before = calls.total()
    module_before = counters(options.at) if options.archive else None
    here = os.path.dirname(os.path.abspath(__file__))
    folder = os.path.realpath(options.folder)
    script = f'''
        set f to (POSIX file "{folder}") as alias
        tell application "Finder"
            activate
            set w to make new Finder window to f
            set current view of w to list view
            set bounds of w to {{160, 90, 1500, 900}}
        end tell'''
    start, clock = time.time(), time.monotonic()
    opener = threading.Thread(target=lambda: result.update(script=osa(script)))
    opener.start()
    if options.cancel is None:
        # Read the rows only, not the title or the path.
        seen = subprocess.run([os.path.join(here, "wait-text"), options.text, str(options.limit), "160,150,1340,640"],
                              capture_output=True, text=True)
        result["recognizer"] = seen.stderr.strip()[-200:]
        result["rows_after"] = float(seen.stdout) if seen.returncode == 0 else None
    else:
        time.sleep(options.cancel)
        subprocess.run(["screencapture", "-x", os.path.join(options.out, options.name + "-loading.png")])
        closing = time.monotonic()
        result["close_script"] = osa('tell application "Finder" to close every window')
        result["window_closed_in"] = round(time.monotonic() - closing, 1)
    settled, last = time.monotonic(), None
    while time.monotonic() - clock < options.limit + 60:
        # Each reading of the counters is a request of its own.
        now = {name: value - before.get(name, 0) for name, value in calls.total().items()}
        if now != last:
            settled, last = time.monotonic(), now
        elif time.monotonic() - settled > 8:
            break
        time.sleep(1)
    result["quiet_after"] = round(settled - clock, 1)
    result["finder_calls"] = last
    result["seconds"] = [{"t": round(row.pop("at") - start, 1)} | {k: v - before.get(k, 0) for k, v in row.items()}
                         for row in [dict(r) for r in calls.rows] if row["at"] >= start - 1]
    subprocess.run(["screencapture", "-x", os.path.join(options.out, options.name + ".png")])
    calls.stop()
    module_after = counters(options.at) if options.archive else None
    if module_after and module_before:
        rows = trace(options.at)
        result["passes"] = passes(rows)
        with open(os.path.join(options.out, options.name + "-trace.txt"), "w") as stream:
            stream.writelines(" ".join(map(str, row)) + "\n" for row in rows)
    osa('tell application "Finder" to close every window')
    time.sleep(2)
    if options.archive:
        for attempt in range(30):
            done = subprocess.run(["/sbin/umount", options.at], capture_output=True, text=True)
            if done.returncode == 0:
                break
            time.sleep(2)
        result["unmount_tries"] = attempt + 1
        time.sleep(1)
        module_after = module_after or last_counters()
        first = module_before["counters"] if module_before else {}
        result["options"] = module_after.get("options")
        result["module"] = {name: value - first.get(name, 0)
                            for name, value in module_after["counters"].items() if isinstance(value, int)}
        if done.returncode:
            result["unmount"] = done.stderr.strip()
            subprocess.run(["diskutil", "unmount", "force", options.at], capture_output=True)
    with open(os.path.join(options.out, options.name + ".json"), "w") as stream:
        json.dump(result, stream, indent=1)
    print(json.dumps({k: v for k, v in result.items() if k not in ("seconds",)})[:3000])


if __name__ == "__main__":
    main()
