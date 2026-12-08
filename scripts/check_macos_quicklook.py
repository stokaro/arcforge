#!/usr/bin/env python3
"""Register ArcForge's Quick Look extension and record native evidence.

Run on a Mac with a logged-in console session: a GitHub macOS runner or a
developer Mac. The script

1. writes one small archive of every format the extension declares, with
   the CLI inside the app bundle, the Python standard library and
   /usr/bin/zip and /usr/bin/compress;
2. copies the unpacked ArcForge.app to ~/Applications and registers it with
   LaunchServices and pluginkit;
3. records each fixture's content type, every Quick Look provider pluginkit
   lists for each declared type with its election, whether ArcForge's is
   enabled, and the SDK the extension records in its Info.plist;
4. previews a copy of one fixture that is not judged, with qlmanage and,
   with --automation, in Finder: the first preview after registration
   starts Quick Look in the host and the extension for the first time.
   It records how long that took and keeps the system log of it;
5. opens each fixture with `qlmanage -p`, waits for the extension's
   "showing request" log line, captures the Quick Look panel with its
   window chrome, and records the state, version and keyboard focus the
   extension logged and how many seconds after the launch it logged
   them. A preview that does not show leaves the system log of it, what
   windows qlmanage had and whether the extension ran. A qlmanage that
   stalled before Quick Look entered the extension's code (no extension
   line at all, no crash report, qlmanage running without a window) is
   started once more, and both attempts are recorded;
6. closes a preview and opens another, and with --automation also moves
   to the next file inside one panel, reading the panel's title from its
   capture with text recognition, and presses Space on a file in Finder;
7. with --open-in-app, opens a fixture with `open -a` and records whether
   the app shows it, or why that was not observed;
8. writes report.json next to the PNG files;
9. unregisters and deletes what it installed, also after a failure.

A capture that macOS refuses (a locked screen, no screen-recording
permission) is recorded as unavailable with the reason, not as a pass. The
exit status is nonzero when the extension is not registered exactly once
from the installed copy, the warm-up preview did not show, a fixture was
not served by ArcForge (the failure names any other enabled provider of
its type, such as another archive app's extension), a fixture did not
show its expected state, a log names another version, the outline did
not take the keyboard focus, the second preview of the reselect check
did not show, or, with --automation, a Finder preview did not show its
expected state, the extension did not log its close after Escape, or the
panel named the first file before the right arrow key and not the next
one after it.

The extension logs "preview closed" when Quick Look takes its view away.
Finder does that when Escape closes the panel. The qlmanage panels here
end when the script terminates qlmanage, and the system often removes the
extension without that step, so a qlmanage scene records whether the
close was logged but does not require it.

`--fixtures-only DIR` writes the fixtures and stops, for
`cargo run -p arcforge-quicklook-macos --features render-scenes --example
render_scenes`.

Python 3.9 or later; no third-party modules.
"""

from __future__ import annotations

import argparse
import json
import lzma
import os
from pathlib import Path
import platform
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = Path(__file__).resolve().parent.parent
BUNDLE_ID = "com.stokaro.arcforge.quicklook"
EXTENSION_PROCESS = "arcforge-quicklook"
APP_NAME = "ArcForge.app"
APPEX = "Contents/PlugIns/ArcForgeQuickLook.appex"
CLI = "Contents/MacOS/arcforge-cli"
LSREGISTER = (
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
    "LaunchServices.framework/Support/lsregister"
)
LOG_PREFIX = "ArcForge Quick Look:"
PASSWORD = "fixture-password"
SHOWING = re.compile(r"showing request (\d+): state (\S+), (\d+) rows, (\d+) ms, focus (.+)$")
PREPARING = re.compile(r"preparing request (\d+), version (.+)$")
# What the system logged around a preview that did not show: qlmanage,
# the extension and the services that launch, check and scan it.
SYSTEM_LOG_PREDICATE = (
    'process == "qlmanage" OR process == "arcforge-quicklook" OR process == "pkd" '
    'OR process == "syspolicyd" OR process == "XprotectService" OR process == "amfid" '
    'OR process == "QuickLookUIService" OR process == "filecoordinationd" '
    'OR eventMessage CONTAINS[c] "arcforge" OR eventMessage CONTAINS "qlmanage"'
)

# Fixture, and the exact state the extension logs for it inside the Quick
# Look sandbox.
SCENES = [
    ("Trip Photos.zip", "Complete"),
    ("Encrypted Entries.zip", "Complete"),
    # The end record is cut off: damaged, as the application's alert says.
    ("Truncated.zip", "Unavailable(Corrupt)"),
    ("Empty.zip", "Empty"),
    # 120,000 rows exceed the model's bound: the first ones are listed.
    ("Partial.zip", "Partial(Limit(Nodes))"),
    ("Too Many.zip", "Unavailable(Limit(Source))"),
    ("Sample.7z", "Complete"),
    ("Sample RAR5.rar", "Complete"),
    ("Sample RAR4.rar", "Complete"),
    ("Encrypted Names.rar", "Unavailable(PasswordRequired)"),
    # Quick Look grants the extension the previewed file only, so the core
    # cannot open the other volumes; the preview says so and offers ArcForge.
    ("Volumes.part01.rar", "Unavailable(VolumesUnavailable)"),
    # The same state without the sandbox: the other volumes are missing.
    ("First Part/Volumes.part01.rar", "Unavailable(VolumesUnavailable)"),
    ("Sample.tar", "Complete"),
    ("Sample.tar.gz", "Complete"),
    ("Sample.tgz", "Complete"),
    ("Sample.tar.bz2", "Complete"),
    ("Sample.tar.xz", "Complete"),
    ("Sample.tar.zst", "Complete"),
    ("Sample.tar.lz", "Complete"),
    ("Sample.tar.br", "Complete"),
    ("Readme.txt.gz", "Complete"),
    ("Readme.txt.bz2", "Complete"),
    ("Readme.txt.xz", "Complete"),
    ("Readme.txt.zst", "Complete"),
    ("Readme.txt.br", "Complete"),
    ("Readme.txt.lz", "Complete"),
    ("Readme.txt.lzma", "Complete"),
    ("Readme.txt.zz", "Complete"),
    ("Readme.txt.Z", "Complete"),
]

STAMP = (2024, 1, 2, 3, 4, 6)


def run(*arguments, check=True, timeout=120, stdin=None):
    return subprocess.run(
        [str(argument) for argument in arguments],
        check=check,
        capture_output=True,
        text=True,
        timeout=timeout,
        input=stdin,
    )


def write_source(root: Path) -> Path:
    """A small folder with a hidden file, the input of the CLI fixtures."""
    trip = root / "Trip"
    (trip / "Photos").mkdir(parents=True)
    (trip / "Docs").mkdir()
    (trip / "Photos/beach.jpg").write_bytes(bytes(range(256)) * 8)
    (trip / "Photos/dunes.jpg").write_bytes(bytes(reversed(range(256))) * 12)
    (trip / "Docs/Plan.txt").write_text("Day 1: beach\nDay 2: dunes\n")
    (trip / "Readme.txt").write_text("Trip photos and notes.\n" * 20)
    (trip / ".notes").write_text("hidden\n")
    return trip


def write_fixtures(directory: Path, cli: Path) -> None:
    directory = directory.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    hex_text = (ROOT / "tests/fixtures/native-preview.hex").read_text()
    original = bytes.fromhex("".join(hex_text.split()))
    (directory / "Trip Photos.zip").write_bytes(original)
    (directory / "Truncated.zip").write_bytes(original[:-30])
    with zipfile.ZipFile(directory / "Empty.zip", "w"):
        pass
    (directory / "notes.txt").write_text("Not an archive.\n")
    # 120,000 outline rows exceed the model's 110,000-node bound.
    with zipfile.ZipFile(directory / "Partial.zip", "w", zipfile.ZIP_STORED) as archive:
        for index in range(60_000):
            name = f"folder-{index:05}/file-{index:05}.txt"
            archive.writestr(zipfile.ZipInfo(name, STAMP), b"")
    # 100,001 entries exceed the background open budget.
    with zipfile.ZipFile(directory / "Too Many.zip", "w", zipfile.ZIP_STORED) as archive:
        for index in range(100_001):
            archive.writestr(zipfile.ZipInfo(f"f{index:06}", STAMP), b"")

    with tempfile.TemporaryDirectory(prefix="arcforge-fixture-source-") as scratch:
        scratch = Path(scratch)
        trip = write_source(scratch)
        # Traditional ZIP encryption: names stay listed, contents need a password.
        subprocess.run(
            ["/usr/bin/zip", "-q", "-r", "-P", PASSWORD,
             str(directory / "Encrypted Entries.zip"), "Docs", "Readme.txt"],
            cwd=trip,
            check=True,
        )
        run(cli, "create", trip, "--output", directory / "Sample.7z", "--format", "7z")
        run(cli, "create", trip, "--output", directory / "Sample RAR5.rar", "--format", "rar")
        run(cli, "create", trip, "--output", directory / "Sample RAR4.rar", "--format", "rar4")
        run(
            cli, "create", trip, "--output", directory / "Encrypted Names.rar",
            "--format", "rar", "--password-stdin", "--encrypt-names",
            stdin=PASSWORD + "\n",
        )
        noise = scratch / "Noise"
        noise.mkdir()
        (noise / "noise.bin").write_bytes(random.Random(7).randbytes(300_000))
        run(
            cli, "create", noise, "--output", directory / "Volumes.rar",
            "--format", "rar", "--level", "0", "--volume-size", "100k",
        )
        (directory / "First Part").mkdir()
        shutil.copyfile(directory / "Volumes.part01.rar", directory / "First Part/Volumes.part01.rar")
        for suffix, format_name in [
            ("tar", "tar"), ("tar.gz", "tar.gz"), ("tgz", "tar.gz"), ("tar.bz2", "tar.bz2"),
            ("tar.xz", "tar.xz"), ("tar.zst", "tar.zst"), ("tar.lz", "tar.lz"),
            ("tar.br", "tar.br"),
        ]:
            run(cli, "create", trip, "--output", directory / f"Sample.{suffix}", "--format", format_name)
        readme = trip / "Readme.txt"
        for suffix, format_name in [
            ("gz", "gzip"), ("bz2", "bzip2"), ("xz", "xz"), ("zst", "zstd"),
            ("br", "brotli"), ("lz", "lzip"), ("zz", "zlib"),
        ]:
            run(cli, "create", readme, "--output", directory / f"Readme.txt.{suffix}", "--format", format_name)
        (directory / "Readme.txt.lzma").write_bytes(
            lzma.compress(readme.read_bytes(), format=lzma.FORMAT_ALONE)
        )
        with open(directory / "Readme.txt.Z", "wb") as compressed:
            subprocess.run(["/usr/bin/compress", "-c", str(readme)], stdout=compressed, check=True)


def providers() -> list:
    """Every Quick Look preview provider pluginkit lists, with its state:
    every version and every copy (-A -D), so a second ArcForge shows too."""
    listing = run("pluginkit", "-m", "-A", "-D", "-vvv", "-p", "com.apple.quicklook.preview").stdout
    entries = []
    current = None
    for line in listing.splitlines():
        stripped = line.strip()
        field = re.match(r"([A-Za-z][A-Za-z ]*?) = (.*)", stripped)
        if field and current is not None:
            current[field.group(1)] = field.group(2)
        elif stripped:
            # "+    com.example.id(1.0)" starts an entry. The optional mark is
            # the user's election, + use or - ignore, or = for a copy that
            # another copy of the same extension supersedes.
            mark = stripped[0] if stripped[0] in "+-!=" else ""
            identifier = stripped.lstrip("+-!= ").split("(", 1)[0]
            current = {"id": identifier, "election": mark}
            entries.append(current)
    return entries


def declared_types(extension: Path) -> list:
    text = run("plutil", "-convert", "json", "-o", "-", extension / "Contents/Info.plist").stdout
    return json.loads(text)["NSExtension"]["NSExtensionAttributes"]["QLSupportedContentTypes"]


def providers_by_type(types: list, entries: list) -> dict:
    """For each of ArcForge's content types, every provider that declares
    it, with its election: "+" turned on, "-" turned off, "=" superseded,
    "" the default.
    macOS uses one provider per type, so an enabled other one can serve a
    file instead of ArcForge."""
    table = {content_type: [] for content_type in types}
    for entry in entries:
        path = entry.get("Path")
        if not path:
            continue
        try:
            declared = set(declared_types(Path(path)))
        except (subprocess.CalledProcessError, KeyError, ValueError):
            continue
        for content_type in types:
            if content_type in declared:
                table[content_type].append({
                    "id": entry["id"], "election": entry["election"], "path": path,
                })
    return table


def competitors(table: dict, content_type: str) -> list:
    """Other providers for `content_type` that are neither turned off nor
    superseded."""
    return sorted({
        provider["id"] for provider in table.get(content_type, [])
        if provider["id"] != BUNDLE_ID and provider["election"] not in ("-", "=")
    })


def content_type(path: Path) -> str:
    return run("mdls", "-raw", "-name", "kMDItemContentType", path, check=False).stdout.strip()


def screen_state() -> dict:
    users = run("ioreg", "-n", "Root", "-d1").stdout
    return {
        "locked": '"CGSSessionScreenIsLocked"=Yes' in users,
        # Whether this account owns the console, not the account's name.
        "console_is_this_user": run("stat", "-f", "%u", "/dev/console").stdout.strip()
        == str(os.getuid()),
    }


def capture(png: Path, helper: Path | None, pid: int | None) -> dict:
    if helper is not None and pid is not None:
        result = run(helper, pid, png, check=False, timeout=30)
        try:
            report = json.loads(result.stdout)
        except ValueError:
            report = {"status": "unavailable", "reason": result.stderr.strip()}
        if report.get("status") == "captured":
            return report
        fallback = {"window_capture": report.get("reason") or report.get("status")}
    else:
        fallback = {}
    result = run("/usr/sbin/screencapture", "-x", png, check=False, timeout=30)
    if result.returncode == 0 and png.exists():
        return {"status": "captured", "capture_kind": "full-screen", "native_window_chrome": True, **fallback}
    return {
        "status": "unavailable",
        "reason": (result.stderr.strip() or f"screencapture exited {result.returncode}"),
    }


def window_names(helper: Path | None, pid: int) -> dict:
    if helper is None:
        return {"status": "unavailable", "reason": "the capture helper did not build"}
    result = run(helper, "--window-names", pid, check=False, timeout=30)
    try:
        return json.loads(result.stdout)
    except ValueError:
        return {"status": "unavailable", "reason": result.stderr.strip()}


def log_lines(since: str) -> list:
    result = run(
        "/usr/bin/log", "show", "--style", "compact", "--start", since,
        "--predicate", f'eventMessage CONTAINS "{LOG_PREFIX}"',
        check=False, timeout=120,
    )
    # `log show` logs its own arguments, which contain the prefix too.
    return [
        line for line in result.stdout.splitlines()
        if LOG_PREFIX in line and f" {EXTENSION_PROCESS}[" in line
    ]


def now_for_log() -> str:
    return time.strftime("%Y-%m-%d %H:%M:%S")


def log_time(line: str) -> float | None:
    """The time of a compact `log show` line, in seconds since the epoch."""
    try:
        return time.mktime(time.strptime(line[:19], "%Y-%m-%d %H:%M:%S")) + float(line[19:23])
    except ValueError:
        return None


def timings(lines: list, start: float) -> dict:
    """Seconds from `start` (qlmanage's launch or the Space key) to the
    extension's first "preparing" and "showing" lines, as measured, so a
    report shows how close a preview came to the wait's bound."""
    measured = {}
    for key, pattern in (("preparing_after_seconds", PREPARING), ("shown_after_seconds", SHOWING)):
        stamps = [log_time(line) for line in lines if pattern.search(line)]
        stamps = [stamp for stamp in stamps if stamp is not None]
        measured[key] = round(stamps[0] - start, 2) if stamps else None
    return measured


def extension_processes() -> list:
    listing = run("pgrep", "-x", EXTENSION_PROCESS, check=False).stdout
    return [int(pid) for pid in listing.split()]


def system_log(since: str, path: Path, launched: float) -> dict:
    """Write what the system logged since `since` about qlmanage, the
    extension and the services that launch it to `path`, and say whether
    the extension was launched or crashed."""
    result = run(
        "/usr/bin/log", "show", "--style", "compact", "--start", since,
        "--predicate", SYSTEM_LOG_PREDICATE, check=False, timeout=300,
    )
    path.write_text(result.stdout)
    lines = result.stdout.splitlines()
    reports = Path.home() / "Library/Logs/DiagnosticReports"
    crashes = sorted(
        report.name for report in reports.glob(f"{EXTENSION_PROCESS}*")
        if report.stat().st_mtime >= launched - 1
    ) if reports.is_dir() else []
    return {
        "system_log": path.name,
        "system_log_lines": len(lines),
        # RunningBoard names each extension process it launches for a host.
        "extension_launched": any(f"xpcservice<{BUNDLE_ID}" in line for line in lines),
        "crash_reports": crashes,
    }


def host_stall(result: dict) -> bool:
    """Whether a qlmanage preview that did not show stalled before Quick
    Look entered the extension's code: the extension logged nothing, not
    even that it built its view, left no crash report, and qlmanage kept
    running without a window. On the Intel runners qlmanage then launched
    the extension and connected to its view service, and both processes
    idled until qlmanage was stopped. Starting qlmanage again is a fair
    retry only then; a preview that reached the extension and showed
    nothing is ArcForge's failure."""
    diagnosis = result.get("diagnosis")
    return (
        diagnosis is not None
        and not result["log"]
        and not diagnosis.get("crash_reports")
        and bool(diagnosis.get("qlmanage_running"))
        and diagnosis.get("windows", {}).get("windows") == 0
    )


def shown_requests(lines: list) -> list:
    """The "showing request" lines, parsed."""
    shown = []
    for line in lines:
        match = SHOWING.search(line)
        if match:
            shown.append({
                "request": int(match.group(1)),
                "state": match.group(2),
                "rows": int(match.group(3)),
                "ms": int(match.group(4)),
                "focus": match.group(5).strip(),
            })
    return shown


def logged_versions(lines: list) -> list:
    return sorted({match.group(2).strip() for match in map(PREPARING.search, lines) if match})


def wait_for_shown(since: str, count: int, timeout: float) -> list:
    """The extension's log lines since `since`, once `count` requests were
    shown or `timeout` seconds passed."""
    deadline = time.monotonic() + timeout
    while True:
        lines = log_lines(since)
        if len(shown_requests(lines)) >= count or time.monotonic() >= deadline:
            return lines
        time.sleep(1)


def recognized_texts(helper: Path | None, png: Path) -> dict:
    """The text Vision recognizes in a capture. The Quick Look panel draws
    its title: its window-server name is empty, and System Events read no
    title or text from it on the CI runners, so the capture is where the
    title can be read."""
    if helper is None or not png.exists():
        return {"status": "unavailable", "reason": "no capture to read"}
    result = run(helper, "--recognize-text", png, check=False, timeout=60)
    try:
        return json.loads(result.stdout)
    except ValueError:
        return {"status": "unavailable", "reason": result.stderr.strip()}


def names(texts: dict, name: str) -> bool:
    """Whether recognized texts contain `name`, ignoring case and spaces,
    which text recognition adds or drops around punctuation."""
    wanted = "".join(name.split()).casefold()
    return any(wanted in "".join(text.split()).casefold() for text in texts.get("texts", []))


def panel_title(helper: Path | None, pid: int, png: Path, name: str | None = None) -> dict:
    """Capture the panel of `pid` and read its texts; with `name`, say
    whether one of them names that file."""
    shot = capture(png, helper, pid)
    texts = recognized_texts(helper, png) if shot.get("status") == "captured" else {
        "status": "unavailable", "reason": shot.get("reason", "the panel was not captured"),
    }
    texts["capture"] = shot
    if name is not None:
        texts["shows"] = names(texts, name)
    return texts


def wait_for_title(helper: Path | None, pid: int, png: Path, name: str, timeout: float) -> dict:
    """The panel's texts once its capture names `name`, or the last ones
    read when `timeout` seconds passed."""
    deadline = time.monotonic() + min(timeout, 15)
    while True:
        texts = panel_title(helper, pid, png, name)
        if texts["shows"] or texts.get("status") != "observed" or time.monotonic() >= deadline:
            return texts
        time.sleep(0.5)


def stop(process: subprocess.Popen) -> None:
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def quick_look(
    paths: list, png: Path, helper: Path | None, options, keys: bool = False, keep_log: bool = False,
) -> dict:
    """Preview `paths` in one qlmanage panel. With `keys`, press the right
    arrow once the first is shown, which moves the panel to the next file.
    A preview that does not show within the wait, or any with `keep_log`,
    leaves the system's log of it next to its capture."""
    since = now_for_log()
    time.sleep(1)
    viewer = subprocess.Popen(
        ["qlmanage", "-p", *map(str, paths)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    launched = time.time()
    result = {"since": since}
    try:
        lines = wait_for_shown(since, 1, options.timeout)
        if not shown_requests(lines):
            # The state when the wait ended, before qlmanage is stopped.
            result["diagnosis"] = {
                "qlmanage_running": viewer.poll() is None,
                "windows": window_names(helper, viewer.pid),
                "extension_processes": extension_processes(),
            }
        if keys and shown_requests(lines):
            time.sleep(options.settle)
            result["before_key"] = panel_title(
                helper, viewer.pid, png.with_name(f"{png.stem}-before-key.png"),
            )
            # The key goes to the frontmost process, which a panel started
            # from a script is not; bring qlmanage forward first.
            pressed = run(
                "osascript",
                "-e", "tell application \"System Events\"",
                "-e", f"set frontmost of (first process whose unix id is {viewer.pid}) to true",
                "-e", "delay 0.5",
                "-e", "key code 124",
                "-e", "end tell",
                check=False, timeout=30,
            )
            result["next_key"] = (
                {"status": "pressed"} if pressed.returncode == 0
                else {"status": "unavailable", "reason": pressed.stderr.strip()}
            )
            if pressed.returncode == 0:
                # Quick Look prepares the next file before the panel moves
                # to it, so a second log line does not show the move; the
                # panel's title does.
                result["titles"] = wait_for_title(
                    helper, viewer.pid, png.with_name(f"{png.stem}-after-key.png"),
                    paths[-1].name, options.timeout,
                )
        # Let the outline draw before the capture.
        time.sleep(options.settle)
        result["capture"] = capture(png, helper, viewer.pid)
    finally:
        stop(viewer)
    time.sleep(1)
    result["log"] = log_lines(since)
    result.update(timings(result["log"], launched))
    if keep_log or "diagnosis" in result:
        logged = system_log(since, png.with_suffix(".system.log"), launched)
        result.setdefault("diagnosis", {}).update(logged)
    return result


def previewed(paths: list, png: Path, helper: Path | None, options, **kwargs) -> dict:
    """A qlmanage preview, started once more after a host stall. The
    stalled attempt's capture and system log keep a "-stalled" suffix and
    its record is kept with the second attempt's."""
    first = quick_look(paths, png, helper, options, **kwargs)
    if not host_stall(first):
        return first
    for suffix in (".png", ".system.log"):
        kept = png.with_suffix(suffix)
        if kept.exists():
            kept.rename(png.with_name(f"{png.stem}-stalled{suffix}"))
    first["diagnosis"]["system_log"] = f"{png.stem}-stalled.system.log"
    second = quick_look(paths, png, helper, options, **kwargs)
    second["stalled_attempt"] = first
    return second


def finder_quick_look(path: Path, png: Path, options) -> dict:
    since = now_for_log()
    script = f'''
        tell application "Finder"
            activate
            reveal POSIX file "{path}"
            select POSIX file "{path}"
        end tell
        delay 1
        tell application "System Events" to keystroke space
    '''
    result = run("osascript", "-e", script, check=False, timeout=60)
    pressed = time.time()
    if result.returncode != 0:
        return {"since": since, "status": "unavailable", "reason": result.stderr.strip()}
    wait_for_shown(since, 1, options.timeout)
    time.sleep(options.settle)
    shot = capture(png, None, None)
    run("osascript", "-e", 'tell application "System Events" to key code 53', check=False)
    run("osascript", "-e", 'tell application "Finder" to close every window', check=False)
    time.sleep(1)
    lines = log_lines(since)
    return {
        "since": since,
        "status": "ran" if shown_requests(lines) else "not-shown",
        "capture": shot,
        "log": lines,
        "shown": shown_requests(lines),
        # Escape closes Finder's panel the ordinary way.
        "closed_logged": any("preview closed" in line for line in lines),
        **timings(lines, pressed),
    }


def app_processes(executable: Path) -> set:
    listing = run("ps", "-axo", "pid=,command=").stdout
    found = set()
    for line in listing.splitlines():
        pid, _, command = line.strip().partition(" ")
        command = command.strip()
        if command == str(executable) or command.startswith(f"{executable} "):
            found.add(int(pid))
    return found


def open_in_app(installed: Path, fixture: Path, helper: Path | None, timeout: float) -> dict:
    """Open `fixture` with `open -a`, which delivers an open-documents Apple
    event, and look for an app window that names it."""
    executable = installed / "Contents/MacOS/arcforge"
    before = app_processes(executable)
    opened = run("open", "-a", installed, fixture, check=False, timeout=60)
    if opened.returncode != 0:
        return {"status": "failed", "reason": opened.stderr.strip()}
    deadline = time.monotonic() + timeout
    names = {}
    started = set()
    while time.monotonic() < deadline:
        started = app_processes(executable) - before
        for pid in started:
            names = window_names(helper, pid)
            if any(fixture.name in name for name in names.get("names", [])):
                break
        else:
            time.sleep(1)
            continue
        break
    for pid in started:
        subprocess.run(["kill", "-TERM", str(pid)], check=False)
    for _ in range(10):
        if not app_processes(executable) - before:
            break
        time.sleep(0.5)
    for pid in app_processes(executable) - before:
        subprocess.run(["kill", "-KILL", str(pid)], check=False)
    result = {"fixture": fixture.name, "app_started": bool(started), "windows": names}
    if any(fixture.name in name for name in names.get("names", [])):
        return {**result, "status": "opened"}
    if not started:
        reason = "the app did not start"
    elif names.get("windows") and not names.get("screen_recording"):
        reason = "window titles need screen-recording permission, so the opened file could not be seen"
    else:
        reason = (
            f"no app window named the archive within {timeout:.0f} s: the desktop does not "
            "handle open-documents events yet (#56), or does not name the file in its title"
        )
    return {**result, "status": "skipped", "reason": reason}


def build_helper(directory: Path) -> Path | None:
    binary = directory / "capture-macos-window"
    result = run(
        "xcrun", "swiftc", ROOT / "scripts/capture_macos_window.swift", "-o", binary,
        check=False, timeout=300,
    )
    return binary if result.returncode == 0 else None


def evaluate(scene: dict, lines: list, expected: str, version: str) -> None:
    shown = shown_requests(lines)
    scene["shown"] = shown
    scene["matches_expected"] = bool(shown) and shown[-1]["state"] == expected
    scene["versions"] = logged_versions(lines)
    scene["version_matches"] = scene["versions"] == [version]
    scene["closed_logged"] = any("preview closed" in line for line in lines)
    # The outline takes the keyboard when it is shown, as Finder's list does.
    outline = expected.startswith(("Complete", "Partial"))
    scene["focus"] = shown[-1]["focus"] if shown else None
    scene["focus_ok"] = (scene["focus"] == "outline") if outline else True


def reselect(fixtures: Path, output: Path, helper: Path | None, options, version: str) -> dict:
    """Close a preview and open another, as selecting the next file does;
    with --automation, also move to the next file inside one panel."""
    first, second = fixtures / "Trip Photos.zip", fixtures / "Sample.7z"
    closed = previewed([first], output / "reselect-1-trip-photos-zip.png", helper, options)
    reopened = previewed([second], output / "reselect-2-sample-7z.png", helper, options)
    result = {"first": {"fixture": first.name}, "second": {"fixture": second.name}}
    evaluate(result["first"], closed["log"], "Complete", version)
    evaluate(result["second"], reopened["log"], "Complete", version)
    result["first"]["capture"] = closed["capture"]
    result["second"]["capture"] = reopened["capture"]
    for key, preview in (("first", closed), ("second", reopened)):
        if "stalled_attempt" in preview:
            result[key]["stalled_attempt"] = preview["stalled_attempt"]
    result["passed"] = all(
        result[key]["matches_expected"] and result[key]["version_matches"]
        for key in ("first", "second")
    )
    if options.automation:
        panel = previewed([first, second], output / "reselect-3-next-in-panel.png", helper, options, keys=True)
        before = panel.get("before_key", {})
        titles = panel.get("titles", {})
        result["in_panel"] = {
            "next_key": panel.get("next_key"),
            "shown": shown_requests(panel["log"]),
            "log": panel["log"],
            "before_key": before,
            "titles": titles,
            "capture": panel["capture"],
            "moved": moved(before, titles, first.name),
        }
        if "stalled_attempt" in panel:
            result["in_panel"]["stalled_attempt"] = panel["stalled_attempt"]
    return result


def moved(before: dict, after: dict, first: str) -> bool | None:
    """Whether the panel went to the next file: its title named the first
    file before the key and names the next one after it. When the title
    could not be read, or never named the first file, the move is
    unverified (None) rather than failed."""
    if after.get("shows"):
        return True
    if names(before, first) and after.get("status") == "observed":
        return False
    return None


def warm_up(fixture: Path, output: Path, helper: Path | None, options) -> dict:
    """Preview a fixture that is not judged before the scenes are.

    The first preview after registration starts Quick Look in the host and
    the extension for the first time, and is slower than every later one;
    Finder's first preview is too. The scenes judge the previews after it,
    and this one records how long the start took and keeps its system
    log."""
    result = previewed([fixture], output / "warm-up-qlmanage.png", helper, options, keep_log=True)
    shown = shown_requests(result["log"])
    warmed = {
        "fixture": fixture.name,
        "qlmanage": result,
        "shown": bool(shown) and shown[-1]["state"] == "Complete",
    }
    if options.automation:
        warmed["finder"] = finder_quick_look(fixture, output / "warm-up-finder.png", options)
    return warmed


def check(options, source: Path, output: Path) -> dict:
    applications = Path.home() / "Applications"
    created_applications = not applications.exists()
    installed = applications / APP_NAME
    if installed.exists():
        raise SystemExit(f"{installed} exists; remove it first so the check does not replace it")

    report = {
        "host": {
            "os": "macOS",
            "os_version": platform.mac_ver()[0],
            "os_build": run("sw_vers", "-buildVersion").stdout.strip(),
            "machine": platform.machine(),
            "screen": screen_state(),
        },
        "extension": {},
        "scenes": [],
    }
    with tempfile.TemporaryDirectory(prefix="arcforge-quicklook-") as scratch:
        scratch = Path(scratch)
        fixtures = scratch / "fixtures"
        write_fixtures(fixtures, source / CLI)
        helper = build_helper(scratch)
        report["capture_helper"] = "scripts/capture_macos_window.swift" if helper else None
        try:
            applications.mkdir(exist_ok=True)
            shutil.copytree(source, installed, symlinks=True)
            extension = installed / APPEX
            run(LSREGISTER, "-f", "-R", "-trusted", installed)
            run("pluginkit", "-a", extension)
            run("pluginkit", "-e", "use", "-i", BUNDLE_ID)
            time.sleep(2)
            executable = extension / "Contents/MacOS/arcforge-quicklook"
            types = declared_types(extension)
            info = json.loads(run(
                "plutil", "-convert", "json", "-o", "-", extension / "Contents/Info.plist",
            ).stdout)
            report["extension"] = {
                "bundle_id": BUNDLE_ID,
                "architectures": run("lipo", "-archs", executable).stdout.split(),
                "signature": run("codesign", "-dvv", extension, check=False).stderr.splitlines(),
                "declared_types": types,
                "pluginkit": [entry for entry in providers() if entry["id"] == BUNDLE_ID],
                "providers_by_type": providers_by_type(types, providers()),
                # As the extension logs it: "version (build)".
                "version": f"{info['CFBundleShortVersionString']} ({info['CFBundleVersion']})",
                "sdk": {"name": info.get("DTSDKName"), "build": info.get("DTSDKBuild")},
            }
            entries = report["extension"]["pluginkit"]
            report["extension"]["registered_once_from_installed_copy"] = (
                len(entries) == 1
                and Path(entries[0].get("Path", "")).resolve() == extension.resolve()
            )
            warm = scratch / "warm-up"
            warm.mkdir()
            shutil.copyfile(fixtures / "Trip Photos.zip", warm / "Warm Up.zip")
            report["warm_up"] = warm_up(warm / "Warm Up.zip", output, helper, options)
            blocked = None
            for name, expected in SCENES:
                path = fixtures / name
                stem = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
                kind = content_type(path)
                scene = {
                    "fixture": name,
                    "content_type": kind,
                    "declared": kind in types,
                    "expected_state": expected,
                }
                scene["qlmanage"] = previewed([path], output / f"qlmanage-{stem}.png", helper, options)
                if options.automation and blocked is None:
                    scene["finder"] = finder_quick_look(path, output / f"finder-{stem}.png", options)
                    if scene["finder"]["status"] == "unavailable":
                        # A refused or unanswered automation prompt would
                        # cost a timeout per fixture.
                        blocked = scene["finder"]["reason"]
                elif options.automation:
                    scene["finder"] = {"status": "unavailable", "reason": blocked}
                finder = scene.get("finder", {})
                if finder.get("status") in ("ran", "not-shown"):
                    finder_shown = finder.get("shown") or []
                    finder["matches_expected"] = bool(finder_shown) and finder_shown[-1]["state"] == expected
                    finder["passed"] = finder["matches_expected"] and finder["closed_logged"]
                evaluate(scene, scene["qlmanage"]["log"], expected, report["extension"]["version"])
                # ArcForge served the file only if its own log shows it.
                scene["competing_providers"] = competitors(report["extension"]["providers_by_type"], kind)
                scene["served_by_arcforge"] = bool(scene["shown"]) and scene["version_matches"]
                report["scenes"].append(scene)
            report["reselect"] = reselect(fixtures, output, helper, options, report["extension"]["version"])
            if options.open_in_app:
                report["open_in_app"] = open_in_app(
                    installed, fixtures / "Trip Photos.zip", helper, options.timeout,
                )
        finally:
            subprocess.run(["pkill", "-x", "qlmanage"], check=False)
            if installed.exists():
                subprocess.run(["pluginkit", "-r", str(installed / APPEX)], check=False)
                subprocess.run([LSREGISTER, "-u", str(installed)], check=False)
                shutil.rmtree(installed)
            if created_applications and applications.exists() and not any(applications.iterdir()):
                applications.rmdir()
            report["cleanup"] = {
                "app_removed": not installed.exists(),
                "still_registered": [entry for entry in providers() if entry["id"] == BUNDLE_ID],
            }
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--app", type=Path, required=True, help="unpacked ArcForge.app")
    parser.add_argument("--output", type=Path, help="directory for PNG files and report.json")
    parser.add_argument("--fixtures-only", type=Path, metavar="DIR", help="write the fixtures into DIR and stop")
    parser.add_argument(
        "--automation", action="store_true",
        help="also press Space in Finder and move inside one panel with osascript "
        "(needs Automation and Accessibility access)",
    )
    parser.add_argument(
        "--open-in-app", action="store_true",
        help="also open a fixture with `open -a` and record whether the app shows it",
    )
    parser.add_argument("--timeout", type=float, default=60.0, help="seconds to wait for a preview to show")
    parser.add_argument("--settle", type=float, default=1.0, help="seconds to let a shown preview draw before a capture")
    options = parser.parse_args()

    source = options.app.resolve()
    if source.name != APP_NAME or not (source / APPEX).is_dir():
        parser.error(f"{source} is not an ArcForge.app with the Quick Look extension")
    if options.fixtures_only:
        write_fixtures(options.fixtures_only, source / CLI)
        return 0
    if not options.output:
        parser.error("--output is required")
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)

    report = check(options, source, output)
    # The report is published as CI evidence: keep the account name out.
    text = json.dumps(report, indent=2, sort_keys=True).replace(str(Path.home()), "~")
    (output / "report.json").write_text(text + "\n")
    registered = bool(report["extension"].get("registered_once_from_installed_copy"))
    not_served = [
        {"fixture": scene["fixture"], "content_type": scene["content_type"],
         "competing_providers": scene["competing_providers"]}
        for scene in report["scenes"] if not scene["served_by_arcforge"]
    ]
    for scene in not_served:
        if scene["competing_providers"]:
            print(
                f"Quick Look did not use ArcForge for {scene['fixture']} ({scene['content_type']}): "
                f"another enabled provider declares the type: {', '.join(scene['competing_providers'])}. "
                "Turn that app's Quick Look extension off, or ArcForge's on, in System Settings > "
                "General > Login Items & Extensions > Quick Look; this check changes no other app's settings.",
                file=sys.stderr,
            )
        else:
            print(f"ArcForge logged no preview of {scene['fixture']} ({scene['content_type']}).", file=sys.stderr)
    unexpected = [scene["fixture"] for scene in report["scenes"] if not scene["matches_expected"]]
    versions = [scene["fixture"] for scene in report["scenes"] if not scene["version_matches"]]
    focus = [scene["fixture"] for scene in report["scenes"] if not scene["focus_ok"]]
    reselected = bool(report.get("reselect", {}).get("passed"))
    warm = report.get("warm_up", {})
    if not warm.get("shown"):
        print(
            f"The first preview after registration ({warm.get('fixture')}) did not show ArcForge's "
            "outline; its system log is next to the warm-up capture.",
            file=sys.stderr,
        )
    previews = [("warm-up", warm.get("qlmanage", {}))] + [
        (scene["fixture"], scene["qlmanage"]) for scene in report["scenes"]
    ] + [
        (f"reselect {key}", report.get("reselect", {}).get(key, {}))
        for key in ("first", "second", "in_panel")
    ]
    stalls = [name for name, preview in previews if "stalled_attempt" in preview]
    moved_in_panel = report.get("reselect", {}).get("in_panel", {}).get("moved")
    if moved_in_panel is False:
        print("The right arrow key did not move the qlmanage panel to the next file.", file=sys.stderr)
    measured = [
        scene[host].get("shown_after_seconds")
        for scene in report["scenes"] for host in ("qlmanage", "finder") if host in scene
    ]
    measured = [seconds for seconds in measured if seconds is not None]
    finder_failed = [
        scene["fixture"] for scene in report["scenes"]
        if "passed" in scene.get("finder", {}) and not scene["finder"]["passed"]
    ]
    print(json.dumps({
        "registered_once_from_installed_copy": registered,
        "sdk": report["extension"].get("sdk"),
        "not_served_by_arcforge": not_served,
        "scenes": len(report["scenes"]),
        "unexpected": unexpected,
        "other_version": versions,
        "focus_not_on_outline": focus,
        "reselect_passed": reselected,
        "finder_not_shown_or_not_closed": finder_failed,
        "finder_ran": sum(scene.get("finder", {}).get("status") == "ran" for scene in report["scenes"]),
        "moved_in_panel": moved_in_panel,
        "warm_up": {
            "shown": warm.get("shown"),
            "qlmanage_shown_after_seconds": warm.get("qlmanage", {}).get("shown_after_seconds"),
            "finder_shown_after_seconds": warm.get("finder", {}).get("shown_after_seconds"),
        },
        "qlmanage_stalls_started_again": stalls,
        "slowest_scene_shown_after_seconds": max(measured, default=None),
        "open_in_app": report.get("open_in_app", {}).get("status", "not-run"),
        "captures": sum(
            scene["qlmanage"]["capture"].get("status") == "captured" for scene in report["scenes"]
        ),
        "report": str(output / "report.json"),
    }))
    passed = registered and reselected and bool(warm.get("shown")) and moved_in_panel is not False and not (
        not_served or unexpected or versions or focus or finder_failed
    )
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
