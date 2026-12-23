#!/usr/bin/env python3
"""Open archives in a packaged ArcForge.app the way Finder does, and check
that the running application opened each one.

macOS passes files opened from Finder, the Dock, `open -a` or NSWorkspace
as an open-documents Apple event, not on the command line. This script
sends them with `open -a`: once while ArcForge is not running (a cold
launch, when the event arrives before the first frame) and then while it
runs (warm). A plain `open -a` must bring ArcForge to the front from
another application; `open -g` must leave that application in front,
with ArcForge's window visible and with it hidden and not drawn. An open
document keeps its archive file open, so the check reads the application's
own state with `lsof`. Each expected device and inode must stay open for
two seconds. An open archive remains open when another arrives. The check
also counts visible document windows after a batch and a hard-link alias.

With --protected-folders, one file is opened from a new folder in
~/Downloads, which macOS protects: an application may read it there only
because the user opened it through Launch Services. Run that only where a
consent prompt cannot interrupt anyone, such as a CI runner.

Minimized windows are not checked here: minimizing another application's
window needs accessibility permission. check_macos_minimized_windows.py does.

When a step fails, the evidence records where ArcForge stands: its
NSRunningApplication state, the front application, the on-screen windows
(owner, layer and bounds, no titles), the fixtures it holds, its
count-only log lines, a one-second `sample` of its threads and the
Transparency, Consent and Control (TCC) log lines that name it. With
--screenshot-on-failure it also saves a screenshot, which needs screen
recording permission, so use that on CI only.

The application runs with its own settings folder (ARCFORGE_PORTABLE_HOME)
and temporary folder (TMPDIR) inside the evidence directory. It is asked to
quit through NSRunningApplication, as the Dock's Quit does, and the bundle
is unregistered from Launch Services at the end.

Usage, after `cargo xtask package` (unpacks the ZIP for TARGET in dist/, or in
the folder of --packages):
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
NAMES = ["with space.zip", "-leading hyphen.zip", "Zwölf café 日本.zip", "opened while hidden.zip", "batch.zip"]


# How long a document must stay open to count as opened.
HOLD_SECONDS = 2.0


class CheckFailed(Exception):
    pass


def run(arguments, **options):
    return subprocess.run(arguments, check=False, capture_output=True, text=True, **options)


def sha256(path):
    return run(["/usr/bin/shasum", "-a", "256", str(path)]).stdout.split(" ")[0]


def unpack_bundle(target, packages, directory):
    """Unpack the development bundle `cargo xtask package` wrote for
    `target`, with ditto as Finder's Archive Utility would. The name of
    another variant than the full one follows the target. The version starts
    with a digit, which leaves out the C library, arcforge-library-...."""
    archives = sorted(packages.glob(f"arcforge-[0-9]*-{target}*.zip"))
    if len(archives) != 1:
        raise CheckFailed(f"expected one arcforge-[0-9]*-{target}*.zip in {packages}, found {len(archives)}")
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


def request_log(log):
    """ArcForge's own log lines: the count-only trail of each open request
    (received, resolved, then served or waiting) and its other messages,
    without AppKit's."""
    if not log.is_file():
        return []
    return [line for line in log.read_text(errors="replace").splitlines() if line.startswith("arcforge")]


WINDOWS_SCRIPT = """
ObjC.import('CoreGraphics');
ObjC.import('AppKit');
// kCGWindowListExcludeDesktopElements, from front to back.
var list = ObjC.castRefToObject($.CGWindowListCopyWindowInfo(16, 0));
var out = [];
for (var i = 0; i < list.count; i++) {
  var w = list.objectAtIndex(i);
  var b = w.objectForKey('kCGWindowBounds');
  var onscreen = w.objectForKey('kCGWindowIsOnscreen');
  var item = {
    pid: ObjC.unwrap(w.objectForKey('kCGWindowOwnerPID')),
    owner: ObjC.unwrap(w.objectForKey('kCGWindowOwnerName')),
    layer: ObjC.unwrap(w.objectForKey('kCGWindowLayer')),
    onscreen: onscreen.isNil() ? false : ObjC.unwrap(onscreen),
    alpha: ObjC.unwrap(w.objectForKey('kCGWindowAlpha')),
    bounds: b.isNil() ? null : ['X', 'Y', 'Width', 'Height'].map(function (k) {
      return ObjC.unwrap(b.objectForKey(k));
    })
  };
  if ((item.onscreen && item.layer < 1000) || item.pid == TARGET_PID) out.push(item);
}
JSON.stringify(out);
"""


def window_list(pid):
    """On-screen windows from front to back, and every window of `pid`.
    Titles are left out: they can name files, and reading them needs screen
    recording permission."""
    script = WINDOWS_SCRIPT.replace("TARGET_PID", str(int(pid)))
    answer = run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script])
    try:
        return json.loads(answer.stdout)
    except ValueError:
        return f"unavailable: {answer.stderr.strip()}"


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


def frontmost():
    """(pid, bundle identifier) of the frontmost application, or None."""
    script = (
        "ObjC.import('AppKit');"
        "var a = $.NSWorkspace.sharedWorkspace.frontmostApplication;"
        "a.isNil() ? '' : a.processIdentifier + ' ' + ObjC.unwrap(a.bundleIdentifier);"
    )
    answer = run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script]).stdout.strip()
    pid, _, identifier = answer.partition(" ")
    return (int(pid), identifier) if pid else None


def finder_pid():
    script = (
        "ObjC.import('AppKit');"
        "var apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('com.apple.finder');"
        "apps.count ? String(apps.objectAtIndex(0).processIdentifier) : '';"
    )
    answer = run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script]).stdout.strip()
    return int(answer) if answer else None


def bring_to_front(pid, timeout):
    """Activate another application, as clicking it would; True once it
    is frontmost."""
    running_application(pid, "app.activateWithOptions(0)")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        front = frontmost()
        if front and front[0] == pid:
            return True
        time.sleep(0.1)
    return False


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
    result = run([str(LSREGISTER), "-dump"], timeout=120)
    result.check_returncode()
    listing = result.stdout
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
    while True:
        run([str(LSREGISTER), "-u", str(app)])
        time.sleep(1.0)
        try:
            paths = registered_bundles()
        except (OSError, subprocess.SubprocessError):
            return "Launch Services query failed"
        if not paths:
            return "Launch Services returned no registration data"
        absent = absent + 1 if str(app) not in paths else 0
        if absent == 2:
            return "unregistered"
        if time.monotonic() > deadline:
            return f"removal not confirmed after {timeout} s"


def process_exists(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def diagnose(pid, identifier, files, log, directory, since, screenshot):
    """Where ArcForge stands when a step fails. Each probe is independent,
    so one that fails leaves the others."""
    report = {}

    def probe(name, function):
        try:
            report[name] = function()
        except Exception as error:  # noqa: BLE001 - the report must not hide the failure
            report[name] = f"unavailable: {error}"

    probe("process", lambda: run(["/bin/ps", "-o", "stat=,time=,%cpu=", "-p", str(pid)]).stdout.strip())
    probe("application", lambda: json.loads(running_application(
        pid,
        "JSON.stringify({active: app.active, hidden: app.hidden, "
        "finishedLaunching: app.finishedLaunching, terminated: app.terminated})",
    )))
    probe("front", frontmost)
    probe("windows", lambda: window_list(pid))
    probe("held", lambda: sorted(
        path.name for path in files if path.exists() and identity(path) in open_files(pid)
    ))
    probe("log", lambda: request_log(log))

    def sample():
        output = directory / "sample.txt"
        result = run(["/usr/bin/sample", str(pid), "1", "-mayDie", "-file", str(output)], timeout=60)
        if result.returncode != 0 or not output.is_file():
            return f"sample exited with {result.returncode}: {result.stderr.strip()[-500:]}"
        return output.name

    probe("sample", sample)

    def consent():
        # A request's lines share its msgID; only some name the application.
        minutes = max(1, int((time.monotonic() - since) / 60) + 1)
        lines = run([
            "/usr/bin/log", "show", "--last", f"{minutes}m", "--style", "compact",
            "--predicate", 'subsystem == "com.apple.TCC"',
        ], timeout=120).stdout.splitlines()
        requests = {
            match.group(1) for line in lines if identifier in line
            for match in [re.search(r"msgID=([0-9.]+)", line)] if match
        }
        return [
            line for line in lines
            if identifier in line or any(f"msgID={request}," in line for request in requests)
        ][-60:]

    probe("tcc", consent)
    if screenshot:
        def capture():
            output = directory / "failure.png"
            result = run(["/usr/sbin/screencapture", "-x", str(output)], timeout=30)
            return output.name if result.returncode == 0 and output.is_file() else f"screencapture exited with {result.returncode}"

        probe("screenshot", capture)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--app", type=Path, help="an unpacked ArcForge.app to open files with")
    source.add_argument("--target", help="unpack the package for TARGET and use its ArcForge.app")
    parser.add_argument("--packages", type=Path, default=ROOT / "dist", help="the folder of the packages (default: dist)")
    parser.add_argument("--directory", type=Path, required=True, help="a new directory for fixtures and evidence")
    parser.add_argument("--timeout", type=float, default=60.0, help="seconds to wait for each step")
    parser.add_argument("--keep-registration", action="store_true", help="leave the bundle registered with Launch Services")
    parser.add_argument(
        "--protected-folders",
        action="store_true",
        help="also open a file from ~/Downloads; may show a consent prompt, so use it on CI only",
    )
    parser.add_argument(
        "--screenshot-on-failure",
        action="store_true",
        help="save a screenshot when a step fails; needs screen recording permission, so use it on CI only",
    )
    args = parser.parse_args()

    if sys.platform != "darwin":
        parser.error("this check needs macOS")
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=False)
    package = None
    if args.target:
        try:
            package, app = unpack_bundle(args.target, args.packages, directory)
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
    alias = fixtures / "alias.zip"
    os.link(archives[0], alias)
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
        "protected_folders": args.protected_folders,
        "steps": [],
        "result": "failed",
    }

    def record(step):
        evidence["steps"].append(step)
        print(json.dumps(step, ensure_ascii=False), flush=True)

    pid = None
    original_front = frontmost()
    protected = None
    started_check = time.monotonic()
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

        def expect_open(step, paths, expected, cold=False, background=False, front=None):
            """Wait for the exact expected set of open fixtures. `front`
            remains frontmost during a background open."""
            nonlocal pid
            logged = len(request_log(log))
            # Launch Services records when it opened a file in an extended
            # attribute, which moves the file's change time, sometimes while
            # ArcForge reads it.
            status = {path: os.stat(path).st_ctime_ns for path in paths}
            command, started = open_with_app(paths, cold, background)
            if cold:
                pid = wait_for("ArcForge to start", lambda: executable_processes(executable), args.timeout)[0]
            elif executable_processes(executable) != [pid]:
                raise CheckFailed("the running ArcForge did not receive the event")
            want = {identity(path) for path in expected}
            known = {identity(path) for path in archives + ([protected] if protected else [])}

            def opened():
                return open_files(pid) & known == want

            wait_steadily("ArcForge to hold the expected archives", opened, HOLD_SECONDS, args.timeout)
            if executable_processes(executable) != [pid]:
                raise CheckFailed("a second ArcForge process started")
            seconds = round(time.monotonic() - started - HOLD_SECONDS, 2)
            active = running_application(pid, "app.active")
            hidden = running_application(pid, "app.hidden")
            front_now = frontmost()
            record({
                "step": step,
                "launch": "cold" if cold else "warm",
                "command": command,
                "pid": pid,
                "opened": [path.name for path in expected],
                "hidden": hidden,
                "active": active,
                "frontmost": front_now[1] if front_now else None,
                "seconds_to_open": seconds,
                "status_changed": [path.name for path in paths if os.stat(path).st_ctime_ns != status[path]],
                "log": request_log(log)[logged:],
            })
            if background:
                # The sender asked to stay where it was.
                if active != "false":
                    raise CheckFailed(f"{step}: a background open activated ArcForge")
                if front is not None and (front_now is None or front_now[0] != front):
                    raise CheckFailed(f"{step}: a background open took the front from pid {front}")
            elif active != "true":
                raise CheckFailed(f"{step}: ArcForge is not frontmost after a plain open -a")
            return hidden

        def another_application_in_front():
            """Put an application other than ArcForge in front: the one that
            was in front when the check started, or else Finder."""
            candidates = []
            if original_front and original_front[1] != identifier:
                candidates.append(original_front[0])
            finder = finder_pid()
            if finder is not None and finder not in candidates:
                candidates.append(finder)
            for candidate in candidates:
                if bring_to_front(candidate, 10.0):
                    return candidate
            raise CheckFailed(f"no other application came to the front (tried pids {candidates})")

        def document_windows():
            windows = window_list(pid)
            if not isinstance(windows, list):
                raise CheckFailed(f"could not observe document windows: {windows}")
            return [item for item in windows if item["pid"] == pid and item["onscreen"] and item["layer"] == 0]

        expect_open("cold launch with a name containing spaces", [archives[0]], archives[:1], cold=True)
        another_application_in_front()
        expect_open(
            "warm open of a name with a leading hyphen from behind another application",
            [archives[1]], archives[:2],
        )
        other = another_application_in_front()
        expect_open(
            "background open of a precomposed non-ASCII name with the window visible",
            [archives[2]], archives[:3], background=True, front=other,
        )
        hide_application(pid, args.timeout)
        if expect_open(
            "background open of a new archive while hidden", [archives[3]], archives[:4], background=True,
        ) != "true":
            raise CheckFailed("a background open showed the hidden ArcForge")
        if document_windows():
            raise CheckFailed("a background open made an ArcForge document visible while hidden")
        if not bring_to_front(pid, args.timeout):
            raise CheckFailed("ArcForge did not return to the front")
        wait_steadily("all four archive windows after unhiding without opening another file",
                      lambda: len(document_windows()) == 4, HOLD_SECONDS, args.timeout)
        record({"step": "show ArcForge without an open request", "windows": 4})
        hide_application(pid, args.timeout)
        if expect_open(
            "warm batch with a new archive, an open archive, and a hard link to an open archive",
            [archives[4], archives[2], alias], archives,
        ) != "false":
            raise CheckFailed("a plain open -a left ArcForge hidden")

        count = len(archives)
        wait_steadily(f"exactly {count} visible native document windows", lambda: len(document_windows()) == count,
                      HOLD_SECONDS, args.timeout)
        record({"step": "a hard link and a repeated path reuse their document windows", "windows": count})

        if args.protected_folders:
            protected_folder = Path.home() / "Downloads" / f"arcforge-open-documents-check-{os.getpid()}"
            protected_folder.mkdir(parents=True)
            protected = protected_folder / "in Downloads.zip"
            protected.write_bytes(data)
            another_application_in_front()
            expect_open(
                "warm open of a file in the protected Downloads folder",
                [protected], [*archives, protected],
            )

        outcome = quit_application(pid, args.timeout)
        record({"step": "quit through NSRunningApplication", "outcome": outcome})
        if not outcome.startswith("quit"):
            raise CheckFailed(f"ArcForge did not quit: {outcome}")
        pid = None
        for path in [*archives, alias]:
            if path.read_bytes() != data:
                raise CheckFailed(f"{path.name} changed")
        evidence["result"] = "passed"
    except CheckFailed as error:
        evidence["error"] = str(error)
        print(f"check_macos_open_documents: {error}", file=sys.stderr)
        if pid is not None and process_exists(pid):
            evidence["diagnostics"] = diagnose(
                pid, identifier, archives + ([protected] if protected else []), log, directory,
                started_check, args.screenshot_on_failure,
            )
            print(json.dumps(evidence["diagnostics"], ensure_ascii=False), file=sys.stderr)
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
        if protected is not None:
            shutil.rmtree(protected.parent, ignore_errors=True)
        # Give the front back to the application that had it.
        if original_front and process_exists(original_front[0]):
            bring_to_front(original_front[0], 5.0)
    return 0 if evidence["result"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
