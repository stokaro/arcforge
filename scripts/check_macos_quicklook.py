#!/usr/bin/env python3
"""Register ArcForge's Quick Look extension and record native evidence.

Run on a Mac with a logged-in console session: a GitHub macOS runner or a
developer Mac. The script

1. writes one small archive of every format the extension declares, with
   the CLI inside the app bundle, the Python standard library and
   /usr/bin/zip and /usr/bin/compress;
2. copies the unpacked ArcForge.app to ~/Applications and registers it with
   LaunchServices and pluginkit;
3. records each fixture's content type, the Quick Look providers pluginkit
   lists for the declared types, and whether ArcForge's is enabled;
4. opens each fixture with `qlmanage -p` (and Finder's Quick Look with
   --finder), captures the screen, and collects the extension's log lines,
   which name the state it showed;
5. writes report.json next to the PNG files;
6. unregisters and deletes what it installed, also after a failure.

A capture that macOS refuses (a locked screen, no screen-recording
permission) is recorded as unavailable with the reason, not as a pass. The
exit status is nonzero when the extension is not registered or a fixture
did not show its expected state.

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
APP_NAME = "ArcForge.app"
APPEX = "Contents/PlugIns/ArcForgeQuickLook.appex"
CLI = "Contents/MacOS/arcforge-cli"
LSREGISTER = (
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
    "LaunchServices.framework/Support/lsregister"
)
LOG_PREFIX = "ArcForge Quick Look:"
PASSWORD = "fixture-password"

# Fixture, and the start of the state the extension logs for it inside the
# Quick Look sandbox. None records what happens without expecting a state.
SCENES = [
    ("Trip Photos.zip", "Complete"),
    ("Encrypted Entries.zip", "Complete"),
    ("Truncated.zip", "Unavailable"),
    ("Empty.zip", "Empty"),
    ("Partial.zip", "Partial"),
    ("Too Many.zip", "Unavailable(Limit"),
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
    """Every Quick Look preview provider pluginkit lists, with its state."""
    listing = run("pluginkit", "-mAvvv", "-p", "com.apple.quicklook.preview").stdout
    entries = []
    current = None
    for line in listing.splitlines():
        stripped = line.strip()
        field = re.match(r"([A-Za-z][A-Za-z ]*?) = (.*)", stripped)
        if field and current is not None:
            current[field.group(1)] = field.group(2)
        elif stripped:
            # "+    com.example.id(1.0)" starts an entry. The optional mark is
            # the user's election: + use, - ignore.
            mark = stripped[0] if stripped[0] in "+-!=" else ""
            identifier = stripped.lstrip("+-!= ").split("(", 1)[0]
            current = {"id": identifier, "election": mark}
            entries.append(current)
    return entries


def declared_types(extension: Path) -> list:
    text = run("plutil", "-convert", "json", "-o", "-", extension / "Contents/Info.plist").stdout
    return json.loads(text)["NSExtension"]["NSExtensionAttributes"]["QLSupportedContentTypes"]


def competing_providers(types: list) -> list:
    """Other providers that declare one of ArcForge's content types."""
    found = []
    for entry in providers():
        path = entry.get("Path")
        if not path or entry["id"] == BUNDLE_ID:
            continue
        try:
            shared = sorted(set(types) & set(declared_types(Path(path))))
        except (subprocess.CalledProcessError, KeyError, ValueError):
            continue
        if shared:
            found.append({**entry, "shared_types": shared})
    return found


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
    result = run("/usr/sbin/screencapture", "-x", png, check=False, timeout=30)
    if result.returncode == 0 and png.exists():
        return {"status": "captured", "capture_kind": "full-screen", "native_window_chrome": True}
    return {
        "status": "unavailable",
        "reason": (result.stderr.strip() or f"screencapture exited {result.returncode}"),
    }


def log_lines(since: str) -> list:
    result = run(
        "/usr/bin/log", "show", "--style", "compact", "--start", since,
        "--predicate", f'eventMessage CONTAINS "{LOG_PREFIX}"',
        check=False, timeout=120,
    )
    return [line for line in result.stdout.splitlines() if LOG_PREFIX in line]


def now_for_log() -> str:
    return time.strftime("%Y-%m-%d %H:%M:%S")


def quick_look(path: Path, png: Path, helper: Path | None, settle: float) -> dict:
    since = now_for_log()
    time.sleep(1)
    viewer = subprocess.Popen(
        ["qlmanage", "-p", str(path)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(settle)
        shot = capture(png, helper, viewer.pid)
    finally:
        viewer.terminate()
        try:
            viewer.wait(timeout=10)
        except subprocess.TimeoutExpired:
            viewer.kill()
            viewer.wait()
    time.sleep(1)
    return {"since": since, "capture": shot, "log": log_lines(since)}


def finder_quick_look(path: Path, png: Path, settle: float) -> dict:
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
    if result.returncode != 0:
        return {"since": since, "status": "unavailable", "reason": result.stderr.strip()}
    time.sleep(settle)
    shot = capture(png, None, None)
    run("osascript", "-e", 'tell application "System Events" to key code 53', check=False)
    run("osascript", "-e", 'tell application "Finder" to close every window', check=False)
    time.sleep(1)
    return {"since": since, "capture": shot, "log": log_lines(since)}


def build_helper(directory: Path) -> Path | None:
    binary = directory / "capture-macos-window"
    result = run(
        "xcrun", "swiftc", ROOT / "scripts/capture_macos_window.swift", "-o", binary,
        check=False, timeout=300,
    )
    return binary if result.returncode == 0 else None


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
            report["extension"] = {
                "bundle_id": BUNDLE_ID,
                "architectures": run("lipo", "-archs", executable).stdout.split(),
                "signature": run("codesign", "-dvv", extension, check=False).stderr.splitlines(),
                "declared_types": types,
                "pluginkit": [entry for entry in providers() if entry["id"] == BUNDLE_ID],
                "competing_providers": competing_providers(types),
            }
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
                scene["qlmanage"] = quick_look(path, output / f"qlmanage-{stem}.png", helper, options.settle)
                if options.finder:
                    scene["finder"] = finder_quick_look(path, output / f"finder-{stem}.png", options.settle)
                shown = [line for line in scene["qlmanage"]["log"] if "showing request" in line]
                scene["shown"] = shown
                scene["matches_expected"] = (
                    any(f"state {expected}" in line for line in shown) if expected else None
                )
                report["scenes"].append(scene)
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
    parser.add_argument("--finder", action="store_true", help="also use Finder's Quick Look (needs automation access)")
    parser.add_argument("--settle", type=float, default=4.0, help="seconds to wait before a capture")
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
    registered = bool(report["extension"].get("pluginkit"))
    failed = [
        scene["fixture"] for scene in report["scenes"] if scene["matches_expected"] is False
    ]
    print(json.dumps({
        "registered": registered,
        "scenes": len(report["scenes"]),
        "unexpected": failed,
        "captures": sum(
            scene["qlmanage"]["capture"].get("status") == "captured" for scene in report["scenes"]
        ),
        "report": str(output / "report.json"),
    }))
    return 0 if registered and not failed else 1


if __name__ == "__main__":
    sys.exit(main())
