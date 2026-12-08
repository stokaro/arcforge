#!/usr/bin/env python3
"""Open archives in a packaged ArcForge.app the way Finder does, and check
that the running application opened each one.

macOS passes files opened from Finder, the Dock, `open -a` or NSWorkspace
as an open-documents Apple event, not on the command line. This script
sends them with `open -a`: once while ArcForge is not running (a cold
launch, when the event arrives before the first frame) and then while it
runs (warm), once while it is hidden and not drawn. An open document keeps its archive file open, so the check
reads the application's own state with `lsof`: the descriptor of the
expected file, matched by device and inode, held for two seconds, and none
of the file it replaced.

The application runs with its own settings folder (ARCFORGE_PORTABLE_HOME)
and temporary folder (TMPDIR) inside the evidence directory. It is asked to
quit through NSRunningApplication, as the Dock's Quit does, and the bundle
is unregistered from Launch Services at the end.

Usage, after `cargo xtask package` (unpacks dist/arcforge-*-TARGET.zip):
  python3 scripts/check_macos_open_documents.py --target TARGET --directory NEW_DIR
or with an application bundle that is already unpacked:
  python3 scripts/check_macos_open_documents.py --app PATH/ArcForge.app --directory NEW_DIR
"""

import argparse
import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURE_HEX = ROOT / "tests/fixtures/python-zipfile.hex"
LSREGISTER = Path(
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
    "LaunchServices.framework/Support/lsregister"
)
# Names that a command line would split, take for an option, or that differ
# between Foundation's decomposed spelling and the precomposed bytes on disk.
FOLDER = "open documents Ärger"
NAMES = ["with space.zip", "-leading hyphen.zip", "Zwölf café 日本.zip"]


# How long a document must stay open to count as opened.
HOLD_SECONDS = 2.0


class CheckFailed(Exception):
    pass


def run(arguments, **options):
    return subprocess.run(arguments, check=False, capture_output=True, text=True, **options)


def sha256(path):
    return run(["/usr/bin/shasum", "-a", "256", str(path)]).stdout.split(" ")[0]


def unpack_bundle(target, directory):
    """Unpack the development bundle `cargo xtask package` wrote for
    `target`, with ditto as Finder's Archive Utility would."""
    archives = sorted((ROOT / "dist").glob(f"arcforge-*-{target}.zip"))
    if len(archives) != 1:
        raise CheckFailed(f"expected one dist/arcforge-*-{target}.zip, found {len(archives)}")
    destination = directory / "bundle"
    result = run(["/usr/bin/ditto", "-x", "-k", str(archives[0]), str(destination)])
    if result.returncode != 0:
        raise CheckFailed(f"ditto could not unpack {archives[0].name}: {result.stderr.strip()}")
    apps = sorted(destination.glob("*/ArcForge.app"))
    if len(apps) != 1:
        raise CheckFailed(f"{archives[0].name} holds {len(apps)} ArcForge.app bundles")
    return archives[0], apps[0]


def bundle_identifier(app):
    with open(app / "Contents/Info.plist", "rb") as handle:
        return plistlib.load(handle)["CFBundleIdentifier"]


def executable_processes(executable):
    """PIDs of processes running `executable`, by its resolved path."""
    listing = run(["/bin/ps", "-axww", "-o", "pid=,comm="]).stdout
    target = os.path.realpath(executable)
    pids = []
    for line in listing.splitlines():
        pid, _, command = line.strip().partition(" ")
        if command and os.path.realpath(command.strip()) == target:
            pids.append(int(pid))
    return pids


def other_instances(identifier, executable):
    """Running applications with the bundle identifier that are not this
    bundle: Launch Services would send the event to them instead."""
    script = (
        "ObjC.import('AppKit');"
        f"var apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('{identifier}');"
        "var out = [];"
        "for (var i = 0; i < apps.count; i++) {"
        "  var app = apps.objectAtIndex(i);"
        "  out.push(app.processIdentifier + ' ' + ObjC.unwrap(app.executableURL.path));"
        "}"
        "out.join('\\n');"
    )
    listing = run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script]).stdout
    target = os.path.realpath(executable)
    others = []
    for line in listing.splitlines():
        pid, _, path = line.strip().partition(" ")
        if pid and os.path.realpath(path) != target:
            others.append(f"{pid} {path}")
    return others


def open_files(pid):
    """(device, inode) of every file the process holds open."""
    output = run(["/usr/sbin/lsof", "-n", "-P", "-p", str(pid), "-FDi"]).stdout
    held, device = set(), None
    for line in output.splitlines():
        if line.startswith("f"):
            device = None
        elif line.startswith("D"):
            device = int(line[1:], 16)
        elif line.startswith("i") and device is not None:
            held.add((device, int(line[1:])))
    return held


def identity(path):
    status = os.stat(path)
    return (status.st_dev, status.st_ino)


def wait_for(description, condition, timeout):
    deadline = time.monotonic() + timeout
    while True:
        value = condition()
        if value:
            return value
        if time.monotonic() > deadline:
            raise CheckFailed(f"timed out after {timeout} s waiting for {description}")
        time.sleep(0.1)


def running_application(pid, expression):
    """Evaluate a JavaScript `expression` over the NSRunningApplication
    `app` of `pid`. Zero-argument methods are read as properties. This
    sends no Apple event, so it needs no automation permission."""
    script = (
        "ObjC.import('AppKit');"
        f"var app = $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid});"
        f"app.isNil() ? 'gone' : String({expression});"
    )
    return run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script]).stdout.strip()


def hide_application(pid, timeout):
    """Hide the application, as Command-H does, so eframe stops drawing its
    window and runs only the logic pass."""
    running_application(pid, "app.hide")
    wait_for("ArcForge to hide", lambda: running_application(pid, "app.hidden") == "true", timeout)


def wait_steadily(description, condition, hold, timeout):
    """Wait until `condition` stays true for `hold` seconds on end. AppKit
    opens a launch document's file for a moment of its own even in a build
    that never opens the archive, so one sample proves nothing."""
    deadline = time.monotonic() + timeout
    since = None
    while True:
        now = time.monotonic()
        if condition():
            since = now if since is None else since
            if now - since >= hold:
                return
        else:
            since = None
        if now > deadline:
            raise CheckFailed(f"timed out after {timeout} s waiting for {description}")
        time.sleep(0.1)


def quit_application(pid, timeout):
    answer = running_application(pid, "app.terminate ? 'asked' : 'refused'")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        # Gone from Launch Services too, which keeps a record of a running
        # application.
        if not process_exists(pid) and running_application(pid, "'running'") == "gone":
            return f"quit ({answer})"
        time.sleep(0.1)
    if process_exists(pid):
        os.kill(pid, 9)
        return f"killed after {timeout} s ({answer})"
    return f"quit ({answer}); Launch Services still lists it after {timeout} s"


def registered_bundles():
    """Bundle paths in the Launch Services database, from lines such as
    `path:   /Applications/App.app (0x1a2b)`."""
    listing = run([str(LSREGISTER), "-dump"]).stdout
    paths = set()
    for line in listing.splitlines():
        if line.startswith("path:"):
            paths.add(re.sub(r" \(0x[0-9a-f]+\)$", "", line[5:].strip()))
    return paths


def unregister(app, timeout=20.0):
    """Remove the bundle from Launch Services. Launch Services registers it
    again while it still counts the application as running, so ask until
    the database has not listed the bundle for two checks a second apart."""
    if not LSREGISTER.is_file():
        return "lsregister is missing"
    deadline = time.monotonic() + timeout
    absent = 0
    while absent < 2:
        run([str(LSREGISTER), "-u", str(app)])
        time.sleep(1.0)
        absent = absent + 1 if str(app) not in registered_bundles() else 0
        if time.monotonic() > deadline:
            return f"still registered after {timeout} s"
    return "unregistered"


def process_exists(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--app", type=Path, help="an unpacked ArcForge.app to open files with")
    source.add_argument("--target", help="unpack dist/arcforge-*-TARGET.zip and use its ArcForge.app")
    parser.add_argument("--directory", type=Path, required=True, help="a new directory for fixtures and evidence")
    parser.add_argument("--timeout", type=float, default=60.0, help="seconds to wait for each step")
    parser.add_argument("--keep-registration", action="store_true", help="leave the bundle registered with Launch Services")
    args = parser.parse_args()

    if sys.platform != "darwin":
        parser.error("this check needs macOS")
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=False)
    package = None
    if args.target:
        try:
            package, app = unpack_bundle(args.target, directory)
        except CheckFailed as error:
            parser.error(str(error))
    else:
        app = args.app.resolve()
    executable = app / "Contents/MacOS/arcforge"
    if not executable.is_file():
        parser.error(f"{app} has no Contents/MacOS/arcforge")
    fixtures = directory / FOLDER
    fixtures.mkdir()
    home = directory / "home"
    home.mkdir()
    temporary = directory / "tmp"
    temporary.mkdir()
    log = directory / "arcforge.log"

    data = bytes.fromhex("".join(FIXTURE_HEX.read_text().split()))
    archives = []
    for name in NAMES:
        path = fixtures / name
        path.write_bytes(data)
        archives.append(path)
    identifier = bundle_identifier(app)
    build_info = app / "Contents/Resources/BUILD-INFO.json"
    evidence = {
        "check": "macOS open-documents events (open -a), cold and warm",
        "macos": platform.mac_ver()[0],
        "machine": platform.machine(),
        "package": package.name if package else None,
        "package_sha256": sha256(package) if package else None,
        "app": str(app),
        "bundle_identifier": identifier,
        "executable_sha256": sha256(executable),
        "build_info": json.loads(build_info.read_text()) if build_info.is_file() else None,
        "fixture": str(FIXTURE_HEX.relative_to(ROOT)),
        "files": [os.fsencode(path).hex() for path in archives],
        "steps": [],
        "result": "failed",
    }

    def record(step):
        evidence["steps"].append(step)
        print(json.dumps(step, ensure_ascii=False), flush=True)

    pid = None
    try:
        if executable_processes(executable):
            raise CheckFailed(f"{executable} is already running; quit it first")
        others = other_instances(identifier, executable)
        if others:
            raise CheckFailed(
                f"another {identifier} is running and would receive the events: {others}"
            )

        def open_with_app(paths, cold, background):
            command = ["/usr/bin/open", "-a", str(app)]
            if background:
                # As a sender that keeps ArcForge in the background.
                command.append("-g")
            if cold:
                command += [
                    "--stdout", str(log), "--stderr", str(log),
                    "--env", f"ARCFORGE_PORTABLE_HOME={home}",
                    "--env", f"TMPDIR={temporary}/",
                ]
            # Absolute paths: `open` itself would take "-leading…" for an option.
            command += [str(path) for path in paths]
            started = time.monotonic()
            result = run(command)
            if result.returncode != 0:
                raise CheckFailed(f"open returned {result.returncode}: {result.stderr.strip()}")
            return command, started

        def expect_open(step, paths, expected, replaced, cold=False, background=False):
            nonlocal pid
            command, started = open_with_app(paths, cold, background)
            if cold:
                pid = wait_for("ArcForge to start", lambda: executable_processes(executable), args.timeout)[0]
            elif executable_processes(executable) != [pid]:
                raise CheckFailed("the running ArcForge did not receive the event")
            want = identity(expected)
            gone = [identity(path) for path in replaced]

            def opened():
                held = open_files(pid)
                return want in held and not any(old in held for old in gone)

            wait_steadily(f"ArcForge to keep {expected.name} open", opened, HOLD_SECONDS, args.timeout)
            if executable_processes(executable) != [pid]:
                raise CheckFailed("a second ArcForge process started")
            others_held = sorted(
                path.name for path in archives
                if path != expected and identity(path) in open_files(pid)
            )
            if others_held:
                raise CheckFailed(f"files that should not be open are open: {others_held}")
            seconds = round(time.monotonic() - started - HOLD_SECONDS, 2)
            record({
                "step": step,
                "launch": "cold" if cold else "warm",
                "command": command,
                "pid": pid,
                "opened": expected.name,
                "hidden": running_application(pid, "app.hidden"),
                "seconds_to_open": seconds,
            })

        expect_open("cold launch with a name containing spaces", [archives[0]], archives[0], [], cold=True)
        expect_open("warm open of a name with a leading hyphen", [archives[1]], archives[1], [archives[0]])
        # A hidden window is not drawn: the request is served by eframe's
        # logic pass alone.
        hide_application(pid, args.timeout)
        expect_open(
            "warm open of a precomposed non-ASCII name while hidden",
            [archives[2]], archives[2], [archives[1]], background=True,
        )
        # Of several files the first opens; the window holds one archive.
        expect_open("warm open of several files", [archives[0], archives[1]], archives[0], [archives[2]])

        outcome = quit_application(pid, args.timeout)
        record({"step": "quit through NSRunningApplication", "outcome": outcome})
        if not outcome.startswith("quit"):
            raise CheckFailed(f"ArcForge did not quit: {outcome}")
        pid = None
        for path in archives:
            if path.read_bytes() != data:
                raise CheckFailed(f"{path.name} changed")
        evidence["result"] = "passed"
    except CheckFailed as error:
        evidence["error"] = str(error)
        print(f"check_macos_open_documents: {error}", file=sys.stderr)
    finally:
        if pid is not None and process_exists(pid):
            evidence["cleanup"] = quit_application(pid, 10)
        if not args.keep_registration:
            evidence["launch_services"] = unregister(app)
            if evidence["launch_services"] != "unregistered":
                print(f"check_macos_open_documents: {app} is {evidence['launch_services']}", file=sys.stderr)
        evidence["log"] = log.read_text(errors="replace") if log.is_file() else ""
        (directory / "evidence.json").write_text(
            json.dumps(evidence, ensure_ascii=False, indent=2) + "\n"
        )
        # The settings and temporary folders belong to this run only.
        shutil.rmtree(temporary, ignore_errors=True)
    return 0 if evidence["result"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
