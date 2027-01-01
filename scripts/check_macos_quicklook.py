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
   line at all, no crash report, qlmanage running without a window or with
   a panel that waits for the extension it launched) is started once more,
   and both attempts are recorded;
6. closes a preview and opens another, and with --automation also moves
   to the next file inside one panel, reading the panel's title from its
   capture with text recognition, and presses Space on a file in Finder.
   The right arrow key is pressed again, up to three times, while the
   panel stays on the first file, and each press records which process
   was in front;
7. with --open-in-app and --automation, clicks Open in ArcForge in
   Finder's panel with a posted mouse event, found by text recognition in
   a capture of the panel and in its accessibility tree: on a ZIP while
   ArcForge is not running, then on a gzip TAR while it runs. ArcForge
   must hold the file open, matched by device and inode, for two seconds,
   have let go of the one before, and be in front. The check records
   whether the panel stays on screen after the click and after Finder
   comes back, presses Escape, and asks ArcForge to quit as the Dock's
   Quit does. A failed step keeps a screenshot (on CI only), the button's
   rectangle, the front application and ArcForge's open files. The
   button opens the file itself, so the check also requires that the
   installed ArcForge declares no URL scheme;
8. with --corpus, previews every archive of the shared corpus
   (tests/fixtures/native-preview-corpus.json, #99) and compares the state
   and the number of rows that the extension logged with what the corpus
   says. For Free, a recognized format above the level must instead have
   an explicit matching decline. With --automation it also passes all of them to one panel and
   presses the right arrow through them faster than they load;
9. compares the SHA-256 of every fixture with the one before the previews;
10. writes report.json next to the PNG files;
11. unregisters and deletes what it installed, also after a failure.

A capture that macOS refuses (a locked screen, no screen-recording
permission) is recorded as unavailable with the reason, not as a pass. The
exit status is nonzero when the extension is not registered exactly once
from the installed copy, the warm-up preview did not show, a fixture was
neither shown nor explicitly declined as required by the package (the failure names any other enabled provider of
its type, such as another archive app's extension), a fixture did not
show its expected state, a log names another version, the outline did
not take the keyboard focus, the second preview of the reselect check
did not show, or, with --automation, a Finder preview did not show its
expected state, the extension did not log its close after Escape, or the
panel named the first file before the right arrow key and not the next
one after it, or, with --corpus, a preview differed from the corpus or the
panel did not end at the last archive, or a preview changed a fixture or
left a file beside it, or the extension still had a previewed file open,
or, with --open-in-app, a click on Open in ArcForge did
not open its file in ArcForge in front, Escape did not close the panel
afterward, ArcForge declares a URL scheme, or ArcForge did not quit when
asked.

The extension logs "preview closed" when Quick Look takes its view away.
Finder does that when Escape closes the panel. The qlmanage panels here
end when the script terminates qlmanage, and the system often removes the
extension without that step, so a qlmanage scene records whether the
close was logged but does not require it.

`--fixtures-only DIR` writes the fixtures and stops, for
`cargo run -p arcforge-quicklook-macos --features render-scenes --example
render_scenes`.

Python 3.8 or later, as macOS 12 has it; no third-party modules.
"""

from __future__ import annotations

import argparse
from collections import Counter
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

import check_macos_open_documents as open_documents
import native_preview_corpus as corpus

ROOT = Path(__file__).resolve().parent.parent
BUNDLE_ID = "com.stokaro.arcforge.quicklook"
EXTENSION_PROCESS = "arcforge-quicklook"
APP_NAME = "ArcForge.app"
APPEX = "Contents/PlugIns/ArcForgeQuickLook.appex"
CLI = "Contents/MacOS/afc"
LSREGISTER = (
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
    "LaunchServices.framework/Support/lsregister"
)
LOG_PREFIX = "ArcForge Quick Look:"
# The title of the extension's button that hands the file to the app.
OPEN_LABEL = "Open in ArcForge"
PASSWORD = "fixture-password"
SHOWING = re.compile(r"showing request (\d+): state (\S+), (\d+) rows, (\d+) ms, focus (.+)$")
DECLINED = re.compile(r"declining request (\d+): excluded by settings$")
DROPPED = re.compile(r"dropped request (\d+): ")
LEVEL_DECLINE = re.compile(r"declining request (\d+): above the level$")
DECLINED_STATE = "Declined(Level)"
EXTENSION_PID = re.compile(r"arcforge-quicklook\[(\d+):")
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
    ("Readme.txt.lz4", "Complete"),
]

STAMP = (2024, 1, 2, 3, 4, 6)


def package_variant(app: Path) -> str:
    """Use the verified app's manifest. A Store purchase needs its own check."""
    variant = json.loads((app / "Contents/Resources/BUILD-INFO.json").read_text())["variant"]
    if variant not in ("free", "full"):
        raise ValueError(f"Expected a direct or Free package, got {variant!r}")
    return variant


def package_scenes(variant: str) -> list:
    # These are known sample contents. In particular, Readme.txt.gz is a
    # single stream and Sample.tar.gz is a compressed TAR.
    included = {
        "Trip Photos.zip", "Encrypted Entries.zip", "Truncated.zip", "Empty.zip",
        "Partial.zip", "Too Many.zip", "Sample.tar", "Sample.tgz", "Sample.tar.gz", "Sample.tar.xz",
    }
    return [
        (name, DECLINED_STATE if variant == "free" and name not in included else expected)
        for name, expected in SCENES
    ]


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
        run(cli, "create", "--format", "7z", "--", directory / "Sample.7z", trip)
        run(cli, "create", "--format", "rar", "--", directory / "Sample RAR5.rar", trip)
        run(cli, "create", "--format", "rar4", "--", directory / "Sample RAR4.rar", trip)
        run(
            cli, "create", "--password-stdin", "--encrypt-names", "--",
            directory / "Encrypted Names.rar", trip,
            stdin=PASSWORD + "\n",
        )
        noise = scratch / "Noise"
        noise.mkdir()
        (noise / "noise.bin").write_bytes(random.Random(7).getrandbits(300_000 * 8).to_bytes(300_000, "little"))
        run(
            cli, "create", "--level", "0", "--volume-size", "100k", "--",
            directory / "Volumes.rar", noise,
        )
        (directory / "First Part").mkdir()
        shutil.copyfile(directory / "Volumes.part01.rar", directory / "First Part/Volumes.part01.rar")
        for suffix, format_name in [
            ("tar", "tar"), ("tar.gz", "tar.gz"), ("tgz", "tar.gz"), ("tar.bz2", "tar.bz2"),
            ("tar.xz", "tar.xz"), ("tar.zst", "tar.zst"), ("tar.lz", "tar.lz"),
            ("tar.br", "tar.br"),
        ]:
            run(cli, "create", "--format", format_name, "--", directory / f"Sample.{suffix}", trip)
        readme = trip / "Readme.txt"
        for suffix, format_name in [
            ("gz", "gzip"), ("bz2", "bzip2"), ("xz", "xz"), ("zst", "zstd"),
            ("br", "brotli"), ("lz", "lzip"), ("zz", "zlib"),
        ]:
            run(cli, "create", "--format", format_name, "--", directory / f"Readme.txt.{suffix}", readme)
        (directory / "Readme.txt.lzma").write_bytes(
            lzma.compress(readme.read_bytes(), format=lzma.FORMAT_ALONE)
        )
        with open(directory / "Readme.txt.Z", "wb") as compressed:
            subprocess.run(["/usr/bin/compress", "-c", str(readme)], stdout=compressed, check=True)
        # ArcForge does not write LZ4. A frame with one stored block and no
        # checksum of the data needs no other program.
        text = readme.read_bytes()
        (directory / "Readme.txt.lz4").write_bytes(
            bytes.fromhex("04224d18604082") + (len(text) | 1 << 31).to_bytes(4, "little")
            + text + bytes(4)
        )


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


def logged_state(state: dict) -> str:
    """A state of the corpus as the extension logs it: `Complete`,
    `Unavailable(PasswordRequired)`, `Partial(Limit(Nodes))`."""
    def camel(text: str) -> str:
        return "".join(part.capitalize() for part in text.split("_"))

    text = camel(state["kind"])
    inner = state.get("reason", state.get("detail"))
    if inner is None:
        return text
    return f"{text}({logged_state(inner) if isinstance(inner, dict) else camel(inner)})"


def capture(png: Path, helper: Path | None, pid: int | None, window_id: int | None = None) -> dict:
    if helper is not None and pid is not None:
        exact = [window_id] if window_id is not None else []
        result = run(helper, pid, png, *exact, check=False, timeout=30)
        try:
            report = json.loads(result.stdout)
        except ValueError:
            report = {"status": "unavailable", "reason": result.stderr.strip()}
        if report.get("status") == "captured" or window_id is not None:
            return report
        fallback = {"window_capture": report.get("reason") or report.get("status")}
    elif window_id is not None:
        return {"status": "unavailable", "reason": "exact window capture needs a helper and a process ID"}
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
    running. On the Intel runners qlmanage then launched the extension and
    connected to its view service, and both processes idled until qlmanage
    was stopped, without a window or with a panel that showed a spinner.
    Starting qlmanage again is a fair retry only then; a preview that
    reached the extension and showed nothing is ArcForge's failure, and a
    panel without the extension is a preview of another program."""
    diagnosis = result.get("diagnosis")
    windows = (diagnosis or {}).get("windows", {}).get("windows")
    return (
        diagnosis is not None
        and not result["log"]
        and not diagnosis.get("crash_reports")
        and bool(diagnosis.get("qlmanage_running"))
        and (windows == 0 or windows == 1 and diagnosis.get("extension_launched") is True)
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


def preview_responses(lines: list, *, panel: bool = False) -> list:
    """Match a preparation and response in the same process, in order.
    A panel can prefetch neighbors and cancel outstanding requests. A
    single file needs a response to every preparation."""
    # Generations belong to preview controllers. In a multi-file panel,
    # two controllers in the same process can both prepare request 1
    # before either replies. Consume one preparation per reply.
    pending = Counter()
    responses = []
    for line in lines:
        process = EXTENSION_PID.search(line)
        if not process:
            continue
        pid = process.group(1)
        if line.endswith("preview closed"):
            for response in reversed(responses):
                if response["pid"] == pid:
                    response["closed"] = True
                    break
            continue
        prepared = PREPARING.search(line)
        refused = LEVEL_DECLINE.search(line)
        shown = SHOWING.search(line)
        canceled = DROPPED.search(line) or DECLINED.search(line)
        if canceled and not panel:
            return []
        event = prepared or refused or shown or canceled
        if not event:
            if not panel and ("showing request " in line or "declining request " in line):
                return []
            continue
        key = (pid, event.group(1))
        if prepared:
            if pending[key] and not panel:
                return []
            pending[key] += 1
        elif pending[key]:
            pending[key] -= 1
            if not pending[key]:
                del pending[key]
            if canceled:
                continue
            responses.append({
                "pid": pid, "closed": False,
                "state": shown.group(2) if shown else DECLINED_STATE,
                "rows": int(shown.group(3)) if shown else 0,
                "focus": shown.group(5).strip() if shown else None,
            })
        elif not panel:
            return []
    return [] if pending and not panel else responses


def declined_by_level(lines: list) -> bool:
    responses = preview_responses(lines)
    return bool(responses) and all(item["state"] == DECLINED_STATE for item in responses)


def shows_outline(lines: list, version: str, rows: int) -> bool:
    # Quick Look prefetches adjacent files, sometimes *after* the selected
    # file. The panel title and a distinct row count identify the target.
    return logged_versions(lines) == [version] and any(
        item["state"] == "Complete" and item["focus"] == "outline" and item["rows"] == rows
        for item in preview_responses(lines, panel=True)
    )


def wait_for_shown(since: str, count: int, timeout: float, *, allow_declined: bool = False,
                   expect_level_decline: bool = False) -> list:
    """The extension's log lines since `since`, once `count` requests were
    shown or `timeout` seconds passed."""
    deadline = time.monotonic() + timeout
    while True:
        lines = log_lines(since)
        if (
            len(shown_requests(lines)) >= count
            or (expect_level_decline and declined_by_level(lines))
            or (allow_declined and any(DECLINED.search(line) for line in lines))
            or time.monotonic() >= deadline
        ):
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


def panel_title(
    helper: Path | None, pid: int, png: Path, name: str | None = None, window_id: int | None = None,
) -> dict:
    """Capture the panel of `pid` and read its texts; with `name`, say
    whether one of them names that file."""
    shot = capture(png, helper, pid, window_id)
    texts = recognized_texts(helper, png) if shot.get("status") == "captured" else {
        "status": "unavailable", "reason": shot.get("reason", "the panel was not captured"),
    }
    texts["capture"] = shot
    if name is not None:
        texts["shows"] = names(texts, name)
    return texts


def shows_zip_card(texts: dict) -> bool:
    return any(text.strip().casefold() in {"zip", "zip archive"} for text in texts.get("texts", []))


def wait_for_title(
    helper: Path | None, pid: int, png: Path, name: str, timeout: float,
    window_id: int | None = None, *, require_zip_card: bool = False,
) -> dict:
    """Wait for the captured panel to name the file and, when requested,
    show the ZIP label of Finder's generic card."""
    deadline = time.monotonic() + min(timeout, 15)
    while True:
        texts = panel_title(helper, pid, png, name, window_id)
        matched = texts["shows"] and (not require_zip_card or shows_zip_card(texts))
        if matched or texts.get("status") != "observed" or time.monotonic() >= deadline:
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
    expect_level_decline: bool = False,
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
        lines = wait_for_shown(since, 1, options.timeout, expect_level_decline=expect_level_decline)
        if not shown_requests(lines) and not (expect_level_decline and declined_by_level(lines)):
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
            # from a script is not; bring qlmanage forward first. On a CI
            # runner another process can still be in front when the key is
            # sent, so a key that left the panel on the first file is sent
            # again, up to three times, and each press records the process
            # in front. A preview that swallows the key keeps the panel
            # where it is however often it is pressed, so the check still
            # fails then.
            presses = []
            for _ in range(3):
                pressed = run(
                    "osascript",
                    "-e", "tell application \"System Events\"",
                    "-e", f"set frontmost of (first process whose unix id is {viewer.pid}) to true",
                    "-e", "delay 0.5",
                    "-e", "set frontPid to unix id of first process whose frontmost is true",
                    "-e", "key code 124",
                    "-e", "end tell",
                    "-e", "return frontPid",
                    check=False, timeout=30,
                )
                if pressed.returncode != 0:
                    break
                front = pressed.stdout.strip()
                presses.append({"front_pid": front, "front_is_panel": front == str(viewer.pid)})
                # Quick Look prepares the next file before the panel moves
                # to it, so a second log line does not show the move; the
                # panel's title does.
                result["titles"] = wait_for_title(
                    helper, viewer.pid, png.with_name(f"{png.stem}-after-key.png"),
                    paths[-1].name, options.timeout,
                )
                if result["titles"].get("shows") or result["titles"].get("status") != "observed":
                    break
            result["next_key"] = (
                {"status": "pressed", "presses": presses} if presses
                else {"status": "unavailable", "reason": pressed.stderr.strip()}
            )
        # Let the outline draw before the capture.
        time.sleep(options.settle)
        result["capture"] = capture(png, helper, viewer.pid)
        # The extension closes the file once its rows are read.
        wanted = {path.resolve() for path in paths}
        result["held_open"] = sorted({
            file for pid in extension_processes() for file in descriptors(pid)
            if Path(file).resolve() in wanted
        })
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


def close_outline_with_space(since: str) -> bool:
    """Require the provider's close before cleanup can close the panel for it."""
    sent = run("osascript", "-e", 'tell application "System Events" to keystroke space',
               check=False, timeout=30)
    if sent.returncode:
        return False
    for _ in range(10):
        time.sleep(0.3)
        responses = preview_responses(log_lines(since))
        if responses and responses[-1]["closed"]:
            return True
    return False


def finder_quick_look(path: Path, png: Path, options, *, expect_level_decline: bool = False) -> dict:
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
    wait_for_shown(since, 1, options.timeout, expect_level_decline=expect_level_decline)
    time.sleep(options.settle)
    shot = capture(png, None, None)
    # I11 also exercises the second Space with keyboard focus in the outline.
    closed_with_space = close_outline_with_space(since) if path.name == "Trip Photos.zip" else None
    if not closed_with_space:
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
        "closed_with_space": closed_with_space,
        "closed_logged": any("preview closed" in line for line in lines),
        **timings(lines, pressed),
    }


def helper_json(helper: Path | None, *arguments, timeout: float = 60) -> dict:
    """What a mode of the capture helper printed, or why it printed nothing."""
    if helper is None:
        return {"status": "unavailable", "reason": "the capture helper did not build"}
    result = run(helper, *arguments, check=False, timeout=timeout)
    try:
        return json.loads(result.stdout)
    except ValueError:
        return {"status": "unavailable", "reason": result.stderr.strip() or f"the helper exited {result.returncode}"}


def screen_windows(helper: Path | None) -> list:
    """On-screen windows from front to back: ID, owner, layer and bounds."""
    return helper_json(helper, "--windows").get("windows", [])


def panel_window(before: list, after: list) -> dict | None:
    """The Quick Look panel among the on-screen windows after Space: the
    frontmost one that was not on screen before, below the layers of the
    cursor and screen savers, at least 320 by 200 points."""
    known = {window.get("id") for window in before}
    for window in after:
        bounds = window.get("bounds")
        if (
            window.get("id") in known or not bounds or window.get("layer", 0) >= 1000
            or window.get("alpha", 0) <= 0
        ):
            continue
        if bounds[2] >= 320 and bounds[3] >= 200:
            return window
    return None


def spelled(text: str) -> str:
    """`text` without spaces and case, which text recognition can drop or
    add around a control's label."""
    return "".join(text.split()).casefold()


def label_box(found: dict, label: str) -> list | None:
    """Where the recognized text spells `label`: a rectangle relative to
    the image, origin at the top left. Text recognition can read
    neighboring controls as one line, so the label is found as a run of
    words, whose boxes are joined."""
    wanted = spelled(label)
    for observation in found.get("observations", []):
        words = observation.get("words") or []
        for start in range(len(words)):
            joined = ""
            for end in range(start, len(words)):
                joined += spelled(words[end]["text"])
                if joined == wanted:
                    boxes = [word["box"] for word in words[start:end + 1]]
                    left = min(box[0] for box in boxes)
                    top = min(box[1] for box in boxes)
                    right = max(box[0] + box[2] for box in boxes)
                    bottom = max(box[1] + box[3] for box in boxes)
                    return [left, top, right - left, bottom - top]
                if not wanted.startswith(joined):
                    break
        if not words and spelled(observation.get("text", "")) == wanted:
            return observation["box"]
    return None


def on_screen(box: list, region: list) -> list:
    """A rectangle relative to a capture of `region` (x, y, width and
    height in screen points), in screen points."""
    x, y, width, height = region
    return [
        round(x + box[0] * width, 1), round(y + box[1] * height, 1),
        round(box[2] * width, 1), round(box[3] * height, 1),
    ]


def inside(rect: list, region: list) -> bool:
    return (
        rect[0] >= region[0] and rect[1] >= region[1]
        and rect[0] + rect[2] <= region[0] + region[2]
        and rect[1] + rect[3] <= region[1] + region[3]
    )


def center(rect: list) -> list:
    return [round(rect[0] + rect[2] / 2, 1), round(rect[1] + rect[3] / 2, 1)]


# Files of the system that every application holds; the evidence lists the rest.
SYSTEM_FILES = ("/System/", "/usr/", "/Library/", "/private/var/db/", "/dev/")


def regular_files(listing: str) -> list:
    """The regular files in `lsof -F ftn` output that the process holds
    through a descriptor, without mapped code ("txt") and system files."""
    files = []
    record = {}
    for line in listing.splitlines() + ["f"]:
        if not line:
            continue
        if line[0] in "pf":
            name = record.get("n", "")
            if record.get("t") == "REG" and record.get("f", "").isdigit() and not name.startswith(SYSTEM_FILES):
                files.append(name)
            record = {}
        if line[0] != "p":
            record[line[0]] = line[1:]
    return files


def descriptors(pid: int) -> list:
    return regular_files(run("/usr/sbin/lsof", "-n", "-P", "-p", pid, "-Fftn", check=False).stdout)


def show_in_finder(path: Path, helper: Path | None, options, *, allow_declined: bool = False) -> dict:
    """Select `path` in Finder and press Space, wait for ArcForge's preview,
    and find Quick Look's panel among the windows that appeared."""
    since = now_for_log()
    time.sleep(1)
    selected = run("osascript", "-e", f'''
        tell application "Finder"
            activate
            reveal POSIX file "{path}"
            select POSIX file "{path}"
        end tell
    ''', check=False, timeout=60)
    if selected.returncode != 0:
        return {"since": since, "status": "unavailable", "reason": selected.stderr.strip()}
    time.sleep(1)
    before = screen_windows(helper)
    pressed = run("osascript", "-e", 'tell application "System Events" to keystroke space', check=False, timeout=30)
    if pressed.returncode != 0:
        return {"since": since, "status": "unavailable", "reason": pressed.stderr.strip()}
    lines = wait_for_shown(since, 1, options.timeout, allow_declined=allow_declined)
    time.sleep(options.settle)
    shown = shown_requests(lines)
    return {
        "since": since,
        "status": "shown" if shown else "not-shown",
        "shown": shown,
        "declined": any(DECLINED.search(line) for line in lines),
        "panel": panel_window(before, screen_windows(helper)),
    }


def find_button(panel: dict, png: Path, helper: Path | None) -> dict:
    """Find Open in ArcForge in the panel: by text recognition in a capture
    of the panel's bounds, and in the accessibility tree of the panel's
    process. The click goes to the recognized label, or else to the
    accessibility frame; the helper posts it only when the accessibility
    hit test at that point finds the button."""
    region = [round(value) for value in panel["bounds"]]
    shot = run("/usr/sbin/screencapture", "-x", "-R", ",".join(map(str, region)), png, check=False, timeout=30)
    if shot.returncode == 0 and png.exists():
        found = helper_json(helper, "--find-text", png)
    else:
        found = {"status": "unavailable", "reason": shot.stderr.strip() or f"screencapture exited {shot.returncode}"}
    box = label_box(found, OPEN_LABEL)
    accessible = helper_json(helper, "--find-button", OPEN_LABEL, panel["pid"], timeout=120)
    frames = [
        button["frame"] for button in accessible.get("buttons", [])
        if button.get("frame") and button["frame"][2] > 0 and inside(button["frame"], region)
    ]
    result = {
        "region": region,
        "capture": png.name if png.exists() else None,
        "recognized": [observation["text"] for observation in found.get("observations", [])]
        if found.get("status") == "observed" else found,
        "text_rect": on_screen(box, region) if box else None,
        "accessibility": {key: accessible.get(key) for key in ("status", "reason", "trusted", "visited")},
        "accessibility_rects": frames,
    }
    result["rect"] = result["text_rect"] or (frames[0] if frames else None)
    result["method"] = "text recognition" if result["text_rect"] else ("accessibility" if frames else None)
    # Whether the recognized label's center lies in the accessibility frame.
    result["agree"] = bool(result["text_rect"] and frames) and inside(center(result["text_rect"]) + [0, 0], frames[0])
    return result


def failure_screenshot(png: Path) -> str:
    """A screenshot of the moment a step failed, on a CI runner only, where
    no one's screen is recorded."""
    if os.environ.get("GITHUB_ACTIONS") != "true":
        return "not taken outside CI"
    result = run("/usr/sbin/screencapture", "-x", png, check=False, timeout=30)
    return png.name if result.returncode == 0 and png.exists() else f"screencapture exited {result.returncode}"


def open_problems(step: dict, bundle_id: str) -> list:
    """What a click on Open in ArcForge did not do: open the file in ArcForge,
    bring ArcForge to the front, and leave a panel that Escape closes as
    usual."""
    if step.get("error"):
        return [step["error"]]
    problems = []
    if step.get("active") != "true":
        problems.append("ArcForge is not the active application after the click")
    if step.get("frontmost") != bundle_id:
        problems.append(f"{step.get('frontmost')} is in front after the click, not ArcForge")
    if step.get("panel_after_escape") is not False:
        problems.append("Quick Look's panel is still on screen after Escape")
    if not step.get("closed_logged"):
        problems.append("the extension did not log that its preview closed")
    return problems


def wait_for_panel_archives(pid: int, archives: list[Path], timeout: float):
    want = {open_documents.identity(path) for path in archives}
    names = ", ".join(path.name for path in archives)
    open_documents.wait_steadily(
        f"ArcForge to hold the requested archives open ({names})",
        lambda: want <= open_documents.open_files(pid), open_documents.HOLD_SECONDS, timeout,
    )


def open_from_panel(
    step: str, path: Path, previously_open: list[Path], pid: int | None, installed: Path,
    helper: Path | None, output: Path, options,
) -> tuple:
    """Preview `path` in Finder, click Open in ArcForge with a real mouse
    event and check that ArcForge holds it and the previous archives open,
    matched by device and inode, for two seconds. With no `pid`
    ArcForge must start (a cold open); with one, that process must take
    the file (a warm open). Then bring Finder back and press Escape, and
    record whether the panel stayed on screen at each moment."""
    executable = installed / "Contents/MacOS/arcforge"
    bundle_id = open_documents.bundle_identifier(installed)
    stem = f"open-in-arcforge-{step}"
    record = {"step": step, "launch": "warm" if pid else "cold", "fixture": path.name}
    archives = [*previously_open, path]
    since = now_for_log()
    panel = None
    try:
        running = open_documents.executable_processes(executable)
        if running != ([pid] if pid else []):
            raise open_documents.CheckFailed(f"ArcForge processes before the click: {running}")
        finder = show_in_finder(path, helper, options)
        record["finder"] = finder
        if finder["status"] != "shown":
            raise open_documents.CheckFailed(
                f"Finder's Quick Look did not show {path.name}: {finder.get('reason', finder['status'])}"
            )
        panel = finder["panel"]
        if panel is None:
            raise open_documents.CheckFailed("no Quick Look panel window appeared after Space")
        record["button"] = button = find_button(panel, output / f"{stem}-before.png", helper)
        if button["rect"] is None:
            raise open_documents.CheckFailed("Open in ArcForge was found neither by text recognition nor by accessibility")
        clicked = time.monotonic()
        record["click"] = helper_json(helper, "--click", *center(button["rect"]), panel["id"], OPEN_LABEL)
        if record["click"].get("status") != "clicked":
            raise open_documents.CheckFailed(f"the click was not posted: {record['click'].get('reason')}")
        if pid is None:
            pid = open_documents.wait_for(
                "ArcForge to start", lambda: open_documents.executable_processes(executable), options.timeout,
            )[0]
        record["pid"] = pid
        wait_for_panel_archives(pid, archives, options.timeout)
        record["held_fixtures"] = [archive.name for archive in archives]
        record["seconds_to_open"] = round(time.monotonic() - clicked - open_documents.HOLD_SECONDS, 2)
        if open_documents.executable_processes(executable) != [pid]:
            raise open_documents.CheckFailed("a second ArcForge process started")
        record["active"] = open_documents.running_application(pid, "app.active")
        front = open_documents.frontmost()
        record["frontmost"] = front[1] if front else None
        record["window_names"] = window_names(helper, pid).get("names")
        record["descriptors"] = descriptors(pid)
        record["panel_after_open"] = any(window.get("id") == panel["id"] for window in screen_windows(helper))
        record["after_open_capture"] = capture(output / f"{stem}-after.png", None, None)
        run("osascript", "-e", 'tell application "Finder" to activate', check=False, timeout=30)
        finder_pid = open_documents.finder_pid()
        record["finder_in_front_again"] = finder_pid is not None and open_documents.bring_to_front(finder_pid, 10.0)
        time.sleep(1)
        record["panel_after_finder_front"] = any(
            window.get("id") == panel["id"] for window in screen_windows(helper)
        )
        record["finder_front_capture"] = capture(output / f"{stem}-finder-again.png", None, None)
        run("osascript", "-e", 'tell application "System Events" to key code 53', check=False, timeout=30)
        time.sleep(1)
        record["panel_after_escape"] = any(window.get("id") == panel["id"] for window in screen_windows(helper))
    except (open_documents.CheckFailed, subprocess.TimeoutExpired) as error:
        record["error"] = str(error)
        front = open_documents.frontmost()
        record["diagnosis"] = {
            "screenshot": failure_screenshot(output / f"{stem}-failure.png"),
            "front": list(front) if front else None,
            "windows": screen_windows(helper),
            "arcforge_processes": open_documents.executable_processes(executable),
        }
        if pid is not None and open_documents.process_exists(pid):
            record["diagnosis"]["descriptors"] = descriptors(pid)
            held = open_documents.open_files(pid)
            record["diagnosis"]["held_fixtures"] = sorted(
                archive.name for archive in archives if open_documents.identity(archive) in held
            )
            record["diagnosis"]["application"] = open_documents.running_application(
                pid, "JSON.stringify({active: app.active, hidden: app.hidden, finishedLaunching: app.finishedLaunching})",
            )
        # Leave Finder without a panel for whatever runs next.
        run("osascript", "-e", 'tell application "Finder" to activate', check=False, timeout=30)
        time.sleep(1)
        run("osascript", "-e", 'tell application "System Events" to key code 53', check=False, timeout=30)
    finally:
        run("osascript", "-e", 'tell application "Finder" to close every window', check=False, timeout=30)
        time.sleep(1)
        record["log"] = log_lines(since)
    record["handed_over_logged"] = any("handed the archive to ArcForge" in line for line in record["log"])
    record["closed_logged"] = any("preview closed" in line for line in record["log"])
    record["problems"] = open_problems(record, bundle_id)
    return record, pid


def url_types(app: Path) -> list:
    """The URL types `app` declares in its Info.plist. Open in ArcForge
    opens the previewed file itself, so ArcForge declares none, and no web
    page or other application can send it a URL that names a file."""
    text = run("plutil", "-convert", "json", "-o", "-", app / "Contents/Info.plist").stdout
    return json.loads(text).get("CFBundleURLTypes") or []


def declared_url_types(app: Path) -> dict:
    """`url_types` for the report, or why it could not be read."""
    try:
        return {"url_types": url_types(app)}
    except (OSError, subprocess.SubprocessError, ValueError) as error:
        return {"url_types": None, "url_types_error": str(error)}


def open_in_arcforge(installed: Path, fixtures: Path, scratch: Path, output: Path, helper: Path | None, options) -> dict:
    """Click Open in ArcForge in Finder's Quick Look panel twice: on a ZIP
    while ArcForge is not running, then on a gzip TAR, which ArcForge
    reads through a private copy of the decompressed TAR, while it runs
    with the ZIP open. Both archives must remain open in that process.
    The installed ArcForge must declare no URL scheme.
    ArcForge is asked to quit as the Dock's Quit does. Launch Services
    starts it with the system's environment, so it uses the account's
    settings folder; the check removes that folder if this check created
    it."""
    folder = scratch / "open-in-arcforge"
    folder.mkdir()
    cold = folder / "Cold Open.zip"
    warm = folder / "Warm Open.tar.gz"
    shutil.copyfile(fixtures / "Trip Photos.zip", cold)
    shutil.copyfile(fixtures / "Sample.tar.gz", warm)
    executable = installed / "Contents/MacOS/arcforge"
    settings = Path.home() / "Library/Application Support/ArcForge"
    settings_existed = settings.exists()
    result = {"bundle_id": open_documents.bundle_identifier(installed)}
    pid = None
    try:
        result.update(declared_url_types(installed))
        result["cold"], pid = open_from_panel("cold", cold, [], None, installed, helper, output, options)
        if pid is not None and "error" not in result["cold"]:
            result["warm"], pid = open_from_panel("warm", warm, [cold], pid, installed, helper, output, options)
        else:
            result["warm"] = {"problems": ["not run: the cold open did not open the file"]}
        if pid is not None and "error" not in result["warm"]:
            result["quit"] = open_documents.quit_application(pid, options.timeout)
    finally:
        if pid is not None and open_documents.process_exists(pid):
            result["quit_last"] = open_documents.quit_application(pid, options.timeout)
        for other in open_documents.executable_processes(executable):
            result.setdefault("killed", []).append(other)
            os.kill(other, 9)
        if not settings_existed and settings.exists():
            shutil.rmtree(settings, ignore_errors=True)
            result["settings_removed"] = not settings.exists()
    result["passed"] = (
        not result["cold"]["problems"] and not result["warm"]["problems"]
        and result.get("url_types") == []
        and str(result.get("quit", "")).startswith("quit") and not result.get("killed")
    )
    return result


def publish_preview_policy(installed: Path, options) -> str:
    """Load the desktop profile and let normal quit drain the settings worker."""
    executable = installed / "Contents/MacOS/arcforge"
    run("open", "-a", installed)
    pid = open_documents.wait_for(
        "the installed ArcForge process",
        lambda: next(iter(open_documents.executable_processes(executable)), None),
        options.timeout,
    )

    def workspace_visible():
        windows = open_documents.window_list(pid)
        return isinstance(windows, list) and any(
            window["pid"] == pid and window["layer"] == 0 and window["onscreen"]
            for window in windows
        )

    try:
        open_documents.wait_for("the ArcForge workspace", workspace_visible, options.timeout)
    finally:
        result = open_documents.quit_application(pid, options.timeout)
    return result


def policy_preview(path: Path, png: Path, helper: Path | None, expected: str, options) -> dict:
    declined = expected == "Declined"
    finder = show_in_finder(path, helper, options, allow_declined=declined)
    panel = finder.get("panel")
    title = {}
    try:
        if panel:
            title = wait_for_title(
                helper, panel["pid"], png, path.name, options.timeout, panel["id"],
                require_zip_card=declined,
            )
    finally:
        run("osascript", "-e", 'tell application "System Events" to key code 53', check=False, timeout=30)
        run("osascript", "-e", 'tell application "Finder" to close every window', check=False, timeout=30)
    observed = title.get("capture", {})
    matched_panel = (
        panel is not None
        and title.get("shows") is True
        and observed.get("capture_kind") == "native-window"
        and observed.get("window_id") == panel["id"]
    )
    shown = finder.get("shown", [])
    if declined:
        matched_preview = finder.get("declined") is True and not shown and shows_zip_card(title)
    else:
        matched_preview = bool(shown) and shown[-1]["state"] == expected
    return {"expected": expected, "matched": matched_panel and matched_preview, "finder": finder, "title": title}


def not_archives_policy(installed: Path, fixtures: Path, scratch: Path, output: Path, helper: Path | None, options) -> dict:
    """Exercise the signed app's policy publication and Finder's next request."""
    settings = Path.home() / "Library/Application Support/ArcForge/settings.json"
    original = settings.read_bytes() if settings.is_file() else None
    settings.parent.mkdir(parents=True, exist_ok=True)
    executable = installed / "Contents/MacOS/arcforge"
    trials = [
        (["zip"], [
            ("excluded-zip", "Trip Photos.zip", "Declined"),
            ("unlisted-7z", "Sample.7z", "Complete"),
        ]),
        ([], [("restored-zip", "Trip Photos.zip", "Complete")]),
    ]
    results = {}
    quits = []

    def restore_settings():
        if original is None:
            settings.unlink(missing_ok=True)
        else:
            settings.write_bytes(original)

    try:
        for excluded, scenes in trials:
            # Use ArcForge's normal profile, so the app publishes the file
            # to its group with its own signature. The probe never reads
            # or writes directly inside the protected group container.
            settings.write_text(json.dumps({"schema_version": 1, "not_archives": excluded}))
            result = publish_preview_policy(installed, options)
            quits.append(result)
            if not result.startswith("quit (asked)"):
                break
            for scene, fixture, expected in scenes:
                path = scratch / f"{scene}{Path(fixture).suffix}"
                shutil.copyfile(fixtures / fixture, path)
                results[scene] = policy_preview(path, output / f"not-archives-{scene}.png", helper, expected, options)
    finally:
        for pid in open_documents.executable_processes(executable):
            open_documents.quit_application(pid, options.timeout)
        restore_settings()
        try:
            restored = publish_preview_policy(installed, options)
        finally:
            restore_settings()
    passed = len(quits) == len(trials) and all(result.startswith("quit (asked)") for result in quits)
    return {"passed": passed and restored.startswith("quit (asked)") and all(step["matched"] for step in results.values()),
            "trials": results, "quit": quits, "restored_profile": restored}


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
    responses = preview_responses(lines)
    scene["matches_expected"] = bool(responses) and all(item["state"] == expected for item in responses)
    scene["versions"] = logged_versions(lines)
    scene["version_matches"] = scene["versions"] == [version]
    scene["closed_logged"] = bool(responses) and responses[-1]["closed"]
    # The outline takes the keyboard when it is shown, as Finder's list does.
    outline = expected.startswith(("Complete", "Partial"))
    scene["focus"] = shown[-1]["focus"] if shown else None
    scene["focus_ok"] = (scene["focus"] == "outline") if outline else True


def finder_failures(scenes: list, requested: bool) -> list:
    if not requested:
        return []
    return [scene["fixture"] for scene in scenes if scene.get("finder", {}).get("passed") is not True]


def reselect(fixtures: Path, output: Path, helper: Path | None, options, version: str) -> dict:
    """Close a preview and open another, as selecting the next file does;
    with --automation, also move to the next file inside one panel."""
    first = fixtures / "Trip Photos.zip"
    second = fixtures / ("Sample.tar.gz" if options.variant == "free" else "Sample.7z")
    closed = previewed([first], output / "reselect-1-trip-photos-zip.png", helper, options)
    stem = second.name.lower().replace(".", "-")
    reopened = previewed([second], output / f"reselect-2-{stem}.png", helper, options)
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
        first_rows = result["first"]["shown"]
        second_rows = result["second"]["shown"]
        observed = (
            bool(first_rows and second_rows)
            and first_rows[-1]["rows"] != second_rows[-1]["rows"]
            and shows_outline(panel["log"], version, first_rows[-1]["rows"])
            and shows_outline(panel["log"], version, second_rows[-1]["rows"])
            and not any("declining request " in line for line in panel["log"])
            and not panel.get("held_open")
        )
        result["in_panel"]["both_outlines"] = observed
        result["passed"] = (
            result["passed"] and observed and result["in_panel"]["moved"] is True
            and panel.get("next_key", {}).get("status") == "pressed"
        )
        if "stalled_attempt" in panel:
            result["in_panel"]["stalled_attempt"] = panel["stalled_attempt"]
    return result


# Files of the shared corpus whose types few other apps offer to open.
OPEN_WITH = [
    "Japanese Names.lzh", "Damaged Member.lha", "Old Backup.arj", "Sources.sit", "Resume.hqx",
    "Drivers.cab", "Backup.wim", "Weather.apk", "Weather.xapk",
]
# Open With goes by the suffix. Quick Look leaves these files alone, except
# for the help file, and they need no contents here.
OPEN_WITH_BY_SUFFIX = [
    "firmware.bin", "Manual.chm", "Installer.dmg", "Disc.iso", "Windows.vhd", "Windows.vhdx",
    "Linux.vmdk", "Linux.vdi", "Linux.qcow2",
]


def open_with_files(probe: Path, paths: list[Path]) -> dict:
    """Ask Launch Services about the files themselves, including the default app."""
    result = json.loads(run(probe, "files", *paths).stdout)
    if result.get("status") != "observed" or set(result.get("files", {})) != {p.name for p in paths}:
        raise RuntimeError("Launch Services did not report every file.")
    return result["files"]


def open_with_problems(before: dict, after: dict, installed: Path) -> list:
    problems = []
    for name, old in before.items():
        current = after.get(name, {})
        if str(installed) not in current.get("handlers", []):
            problems.append(f"Open With does not offer the installed app for {name}.")
        if old.get("default") and old["default"] != current.get("default"):
            problems.append(f"The existing default app changed for {name}.")
    return problems


def corpus_scenes(fixtures: Path, output: Path, helper: Path | None, options, version: str) -> list:
    """One qlmanage preview of each archive of the shared corpus."""
    scenes = []
    declined = free_corpus_declines() if options.variant == "free" else set()
    for case in corpus.cases():
        name = case["file"]
        stem = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
        preview = previewed([fixtures / name], output / f"corpus-{stem}.png", helper, options,
                            expect_level_decline=name in declined)
        scene = {"fixture": name, "covers": case["covers"], "qlmanage": preview}
        scene["expected_state"] = DECLINED_STATE if name in declined else logged_state(case["preview"]["state"])
        scene["expected_rows"] = 0 if name in declined else len(case["preview"].get("rows", []))
        evaluate(scene, preview["log"], scene["expected_state"], version)
        shown = scene["shown"]
        scene["passed"] = (
            scene["matches_expected"] and (name in declined or shown[-1]["rows"] == scene["expected_rows"])
            and scene["version_matches"] and scene["focus_ok"] and not preview.get("held_open")
        )
        scenes.append(scene)
    return scenes


def free_corpus_declines() -> set:
    # The Rust test checks this list against the actual byte detector.
    return set((ROOT / "tests/fixtures/quicklook-free-declines.txt").read_text().splitlines())


MAX_LOST_PRESSES = 2


def presses_short(title: dict, files: list) -> int | None:
    """How many files before the last one the panel's title names, or None
    when it names the last file, no file, or could not be read."""
    if title.get("status") != "observed" or names(title, files[-1]):
        return None
    for index in range(len(files) - 2, -1, -1):
        if names(title, files[index]):
            return len(files) - 1 - index
    return None


def selection_cases() -> list:
    # Both ends must show an outline on Free. The only complete 11-row
    # fixture comes last, so a preceding response cannot pass for it.
    cases = corpus.cases()
    end = next(case for case in cases if case["file"] == "Trip Photos.zip")
    start = next(case for case in cases if case["file"] == "Compressed.tar.gz")
    return [start, *(case for case in cases if case not in (start, end)), end]


def shows_trip_photos(texts: dict) -> bool:
    # A neighbor can prefetch the target even before the first keypress.
    # Solid.7z also has Empty and README.txt. Require the separate folder
    # row without counting the title or its debug prefix as a match.
    folder = any(re.sub(r"[^a-z0-9]", "", text.casefold()) == "tripphotos" for text in texts.get("texts", []))
    return texts.get("status") == "observed" and folder and all(
        names(texts, expected) for expected in ("Trip Photos.zip", "empty", "Readme.txt")
    )


def verify_final_outline(panel: dict, helper: Path | None, png: Path) -> bool:
    if shows_trip_photos(panel):
        return True
    # At 1x Vision can read the folder icon as a leading digit. Read the
    # same PNG at the helper's larger scale. Require all four labels in
    # one observation, including the folder separate from the ZIP title.
    if (panel.get("capture", {}).get("status") != "captured"
            or panel.get("status") != "observed" or not names(panel, "Trip Photos.zip")):
        return False
    try:
        detail = helper_json(helper, "--find-text", png)
    except subprocess.TimeoutExpired:
        panel["detail_read"] = {"status": "timeout"}
        return False
    panel["detail_read"] = {
        "status": detail.get("status"),
        "texts": [item["text"] for item in detail.get("observations", [])],
    }
    return shows_trip_photos(panel["detail_read"])


def finish_selection(result: dict, files: list, pid: int, helper: Path | None, png: Path, timeout: float) -> None:
    """Correct a short burst only while the same panel shows a known predecessor."""
    title = result["title"]
    remaining = presses_short(title, files)
    if remaining is None or remaining > MAX_LOST_PRESSES:
        return
    result["title_after_burst"] = title
    result["lost_presses"] = 0
    result["before_correction"] = []
    window = title.get("capture", {}).get("window_id")
    if window is None:
        result["problems"].append("could not identify the panel after the burst")
        return
    focused = run(
        "osascript", "-e", 'tell application "System Events"',
        "-e", f"set frontmost of (first process whose unix id is {pid}) to true",
        "-e", "delay 0.5", "-e", "end tell", check=False, timeout=30,
    )
    if focused.returncode:
        result["problems"].append("could not focus the panel after the burst")
        return
    # The title can advance while qlmanage comes forward. A single
    # extra Right at the end wraps the panel to the first file.
    while remaining:
        current = panel_title(helper, pid, png, files[-1], window)
        result["before_correction"].append(current)
        result["title"] = current
        if current.get("shows"):
            return
        short = presses_short(current, files)
        if short is None or short > remaining:
            result["problems"].append("the panel did not show an expected predecessor")
            return
        pressed = run(
            "osascript", "-e", 'tell application "System Events"',
            "-e", "set frontPid to unix id of first process whose frontmost is true",
            "-e", f'if frontPid is not {pid} then error "Quick Look lost focus"',
            "-e", "key code 124", "-e", "end tell", check=False, timeout=30,
        )
        if pressed.returncode:
            result["problems"].append("could not advance the focused panel")
            return
        result["lost_presses"] += 1
        remaining = short - 1
        if remaining:
            time.sleep(1)
    result["title"] = wait_for_title(helper, pid, png, files[-1], timeout, window)


def rapid_selection(fixtures: Path, output: Path, helper: Path | None, options, version: str) -> dict:
    """Press through the whole corpus 80 ms apart. Record and repeat up
    to MAX_LOST_PRESSES if the panel stops just short of the last file."""
    cases = selection_cases()
    last = cases[-1]
    png = output / "corpus-quick-selection.png"
    since = now_for_log()
    time.sleep(1)
    launched = time.time()
    viewer = subprocess.Popen(
        ["qlmanage", "-p", *(str(fixtures / case["file"]) for case in cases)],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    result = {"files": len(cases), "last": last["file"], "problems": []}
    problems = result["problems"]
    try:
        if not shown_requests(wait_for_shown(since, 1, options.timeout)):
            problems.append("the first archive did not show")
            return result
        time.sleep(options.settle)
        pressed = run(
            "osascript",
            "-e", "tell application \"System Events\"",
            "-e", f"set frontmost of (first process whose unix id is {viewer.pid}) to true",
            "-e", "delay 0.5",
            "-e", f"repeat {len(cases) - 1} times",
            "-e", "key code 124",
            "-e", "delay 0.08",
            "-e", "end repeat",
            "-e", "end tell",
            check=False, timeout=60,
        )
        if pressed.returncode != 0:
            result["status"] = "unavailable"
            result["reason"] = pressed.stderr.strip()
            return result
        result["title"] = wait_for_title(helper, viewer.pid, png, last["file"], options.timeout)
        finish_selection(result, [case["file"] for case in cases], viewer.pid, helper, png, options.timeout)
        if result["title"].get("status") != "observed" or not result["title"].get("shows"):
            problems.append(f"the panel did not end at {last['file']}")
        time.sleep(options.settle)
        final = panel_title(helper, viewer.pid, png, last["file"])
        result["capture"] = final["capture"]
        result["final_panel"] = final
        if not verify_final_outline(final, helper, png):
            problems.append(f"the final capture did not show the contents of {last['file']}")
        result["held_open"] = sorted({
            Path(file).name for pid in extension_processes() for file in descriptors(pid)
            if Path(file).resolve().is_relative_to(fixtures.resolve())
        })
        if result["held_open"]:
            problems.append(f"the extension still has {', '.join(result['held_open'])} open")
    finally:
        stop(viewer)
    time.sleep(1)
    lines = log_lines(since)
    result["shown"] = shown_requests(lines)
    result["dropped"] = sum("dropped request" in line for line in lines)
    result["log"] = lines
    if not shows_outline(lines, version, len(last["preview"]["rows"])):
        problems.append(f"the extension did not show {last['file']}")
    result["system"] = system_log(since, png.with_suffix(".system.log"), launched)
    if result["system"]["crash_reports"]:
        problems.append("the extension crashed")
    result["status"] = "passed" if not problems else "failed"
    return result


def moved(before: dict, after: dict, first: str) -> bool | None:
    """Whether the panel went to the next file: its title named the first
    file before the key and names the next one after it. When the title
    could not be read, or never named the first file, the move is
    unverified (None) rather than failed."""
    if names(before, first) and after.get("status") == "observed":
        return bool(after.get("shows"))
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
        "variant": options.variant,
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
        shared = fixtures / "Corpus"
        if options.corpus:
            corpus.write(shared)
            # Ask through NSWorkspace before any explicit registration.
            probe = scratch / "file-handlers"
            run("xcrun", "swiftc", ROOT / "scripts/macos_install_probe.swift", "-o", probe, timeout=600)
            offered = [shared / name for name in OPEN_WITH]
            for name in OPEN_WITH_BY_SUFFIX:
                (scratch / name).write_bytes(b"only the suffix counts")
                offered.append(scratch / name)
            old_handlers = open_with_files(probe, offered)
        before = corpus.digests(fixtures)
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
            if options.corpus:
                handlers = open_with_files(probe, offered)
                report["open_with"] = {
                    "before": old_handlers, "after": handlers,
                    "problems": open_with_problems(old_handlers, handlers, installed),
                }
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
            for name, expected in package_scenes(options.variant):
                path = fixtures / name
                stem = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
                kind = content_type(path)
                scene = {
                    "fixture": name,
                    "content_type": kind,
                    "declared": kind in types,
                    "expected_state": expected,
                }
                decline = expected == DECLINED_STATE
                scene["qlmanage"] = previewed([path], output / f"qlmanage-{stem}.png", helper, options,
                                              expect_level_decline=decline)
                if options.automation and blocked is None:
                    scene["finder"] = finder_quick_look(path, output / f"finder-{stem}.png", options,
                                                       expect_level_decline=decline)
                    if scene["finder"]["status"] == "unavailable":
                        # A refused or unanswered automation prompt would
                        # cost a timeout per fixture.
                        blocked = scene["finder"]["reason"]
                elif options.automation:
                    scene["finder"] = {"status": "unavailable", "reason": blocked}
                finder = scene.get("finder", {})
                if finder.get("status") in ("ran", "not-shown"):
                    evaluate(finder, finder["log"], expected, report["extension"]["version"])
                    finder["passed"] = finder["matches_expected"] and finder["closed_logged"] and finder["version_matches"]
                    if path.name == "Trip Photos.zip":
                        finder["passed"] &= finder["focus_ok"] and finder.get("closed_with_space") is True
                    if decline and finder["passed"]:
                        finder["status"] = "declined-by-level"
                elif options.automation:
                    finder["passed"] = False
                evaluate(scene, scene["qlmanage"]["log"], expected, report["extension"]["version"])
                # ArcForge served the file only if its own log shows it.
                scene["competing_providers"] = competitors(report["extension"]["providers_by_type"], kind)
                scene["served_by_arcforge"] = bool(scene["shown"]) and scene["version_matches"]
                report["scenes"].append(scene)
            report["reselect"] = reselect(fixtures, output, helper, options, report["extension"]["version"])
            if options.corpus:
                version = report["extension"]["version"]
                report["corpus"] = corpus_scenes(shared, output, helper, options, version)
                if options.automation:
                    report["quick_selection"] = rapid_selection(shared, output, helper, options, version)
            after = corpus.digests(fixtures)
            report["fixtures"] = {
                "files": len(before),
                "changed": sorted(name for name in before if after.get(name) != before[name]),
                "added": sorted(set(after) - set(before)),
            }
            if options.open_in_app:
                report["open_in_app"] = open_in_arcforge(installed, fixtures, scratch, output, helper, options)
            if options.not_archives:
                report["not_archives"] = not_archives_policy(installed, fixtures, scratch, output, helper, options)
        finally:
            subprocess.run(["pkill", "-x", "qlmanage"], check=False)
            unregistered = None
            if installed.exists():
                subprocess.run(["pluginkit", "-r", str(installed / APPEX)], check=False)
                # Launch Services registers a bundle again while it counts
                # the application as running, as it can for a moment after
                # the Open in ArcForge check quits ArcForge, so this asks
                # until the bundle stays out of its database.
                unregistered = open_documents.unregister(installed)
                shutil.rmtree(installed)
            if created_applications and applications.exists() and not any(applications.iterdir()):
                applications.rmdir()
            report["cleanup"] = {
                "app_removed": not installed.exists(),
                "launch_services": unregistered,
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
        help="with --automation, also click Open in ArcForge in Finder's panel with a mouse event "
        "and check that ArcForge opens the file; posts the click on a GitHub-hosted runner only",
    )
    parser.add_argument(
        "--corpus", action="store_true",
        help="also preview every archive of the shared corpus and compare it with what the corpus says",
    )
    parser.add_argument(
        "--not-archives", action="store_true",
        help="check the installed Developer ID bundle's Not Archives policy in Finder on a disposable runner",
    )
    parser.add_argument("--timeout", type=float, default=60.0, help="seconds to wait for a preview to show")
    parser.add_argument("--settle", type=float, default=1.0, help="seconds to let a shown preview draw before a capture")
    options = parser.parse_args()
    if options.open_in_app and not options.automation:
        parser.error("--open-in-app clicks in Finder's panel and needs --automation")
    if options.not_archives and (
        not options.automation
        or os.environ.get("GITHUB_ACTIONS") != "true"
        or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
    ):
        parser.error("--not-archives changes the installed settings and requires --automation on a GitHub-hosted runner")

    source = options.app.resolve()
    if source.name != APP_NAME or not (source / APPEX).is_dir():
        parser.error(f"{source} is not an ArcForge.app with the Quick Look extension")
    if options.fixtures_only:
        write_fixtures(options.fixtures_only, source / CLI)
        return 0
    options.variant = package_variant(source)
    if options.not_archives and options.variant != "full":
        parser.error("--not-archives requires the full Developer ID package")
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
        and not (scene["expected_state"] == DECLINED_STATE and scene["matches_expected"] and scene["version_matches"])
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
    finder_failed = finder_failures(report["scenes"], options.automation)
    differing = [scene["fixture"] for scene in report.get("corpus", []) if not scene["passed"]]
    handler_problems = report.get("open_with", {}).get("problems", [])
    for problem in handler_problems:
        print(f"Open With: {problem}", file=sys.stderr)
    for scene in report.get("corpus", []):
        if not scene["passed"]:
            print(
                f"Corpus, {scene['fixture']}: expected {scene['expected_state']} with "
                f"{scene['expected_rows']} rows, the extension logged {scene['shown']}.",
                file=sys.stderr,
            )
    selection = report.get("quick_selection", {})
    for problem in selection.get("problems", []):
        print(f"Quick selection: {problem}.", file=sys.stderr)
    changed = report["fixtures"]["changed"] + report["fixtures"]["added"]
    held = sorted({
        name for scene in report["scenes"] for name in scene["qlmanage"].get("held_open", [])
    })
    clicked = report.get("open_in_app")
    opened = "not-run" if clicked is None else {
        "passed": clicked.get("passed"),
        **{
            step: {
                "problems": clicked.get(step, {}).get("problems"),
                "button": clicked.get(step, {}).get("button", {}).get("method"),
                "seconds_to_open": clicked.get(step, {}).get("seconds_to_open"),
                "panel_after_open": clicked.get(step, {}).get("panel_after_open"),
                "panel_after_finder_front": clicked.get(step, {}).get("panel_after_finder_front"),
            }
            for step in ("cold", "warm")
        },
        "url_types": clicked.get("url_types"),
        "url_types_error": clicked.get("url_types_error"),
        "quit": clicked.get("quit"),
        "quit_last": clicked.get("quit_last"),
    }
    for step in ("cold", "warm"):
        for problem in (clicked or {}).get(step, {}).get("problems") or []:
            print(f"Open in ArcForge, {step} open: {problem}.", file=sys.stderr)
    if (clicked or {}).get("url_types"):
        print(f"ArcForge declares URL types: {clicked['url_types']}.", file=sys.stderr)
    if (clicked or {}).get("url_types_error"):
        print(f"ArcForge's URL types could not be read: {clicked['url_types_error']}.", file=sys.stderr)
    print(json.dumps({
        "registered_once_from_installed_copy": registered,
        "variant": report["variant"],
        "declined_by_level": [
            scene["fixture"] for scene in report["scenes"]
            if scene["expected_state"] == DECLINED_STATE and scene["matches_expected"] and scene["version_matches"]
        ],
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
        "corpus": len(report.get("corpus", [])),
        "corpus_differing": differing,
        "quick_selection": selection.get("status"),
        "fixtures_changed": changed,
        "still_open_in_the_extension": held,
        "warm_up": {
            "shown": warm.get("shown"),
            "qlmanage_shown_after_seconds": warm.get("qlmanage", {}).get("shown_after_seconds"),
            "finder_shown_after_seconds": warm.get("finder", {}).get("shown_after_seconds"),
        },
        "qlmanage_stalls_started_again": stalls,
        "slowest_scene_shown_after_seconds": max(measured, default=None),
        "open_in_arcforge": opened,
        "not_archives": report.get("not_archives", {}).get("passed"),
        "captures": sum(
            scene["qlmanage"]["capture"].get("status") == "captured" for scene in report["scenes"]
        ),
        "report": str(output / "report.json"),
    }))
    selection_ok = not (options.corpus and options.automation) or selection.get("status") == "passed"
    passed = registered and reselected and selection_ok and bool(warm.get("shown")) and not (
        not_served or unexpected or versions or focus or finder_failed
        or differing or handler_problems or selection.get("problems") or changed or held
    ) and (not options.open_in_app or bool(report.get("open_in_app", {}).get("passed"))) and (
        not options.not_archives or bool(report.get("not_archives", {}).get("passed"))
    )
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
