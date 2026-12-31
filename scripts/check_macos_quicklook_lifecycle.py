#!/usr/bin/env python3
"""Follow ArcForge's Quick Look extension through a user's installation (#98).

Run only on a disposable Mac: a GitHub-hosted macOS runner, or a test VM
started with ARCFORGE_DISPOSABLE_MAC=1. The script installs into
/Applications, registers a test-only competing Quick Look extension,
changes Quick Look elections, scripts Finder and System Settings, turns
Gatekeeper's assessments on if they are off (and tries to turn them back
off at the end, which macOS 15 and 26 refuse), and
moves ArcForge to the Trash. It refuses to run anywhere else.

Each step records ArcForge's registration as `pluginkit -m -v -i
com.stokaro.arcforge.quicklook` prints it (path, version, election), every
other Quick Look extension, Launch Services' default apps for ArcForge's
types and files, and what the Quick Look host did: `qlmanage -p` previews a
TAR, which only ArcForge previews, and a ZIP and a 7z, which the test
competitor previews too. Which extension served a preview comes from the
host's log (RunningBoard names the extension process it launched) and from
the extensions' own log lines, never from content-type declarations. For a
preview ArcForge served, `lsof` names the inode of the executable the
extension process runs, which must be the installed file's.

Scenes, in order:

1. baseline: nothing of ArcForge installed;
2. competitor: a minimal preview extension for ZIP and 7z
   (scripts/macos_quicklook_competitor.swift), signed ad hoc and
   registered from ~/Applications, must serve both; its state is the
   baseline the later scenes compare other extensions with;
3. clean install: the disk image, quarantined as a browser download is, is
   attached; Finder copies ArcForge.app to /Applications; the image is
   ejected. Recorded, not required: the registration and a TAR preview
   before ArcForge was ever opened, and the first open of the quarantined
   copy, which Gatekeeper refuses. Then the quarantine is removed, as Open
   Anyway does (scripts/check_macos_dmg_install.py goes through Open
   Anyway itself), the app is opened once and quit. Required: one
   registration, from /Applications, with the image's version; ArcForge
   serves the TAR; other extensions and default apps unchanged. The ZIP
   and 7z previews, in qlmanage and in Finder, record which of the two
   extensions macOS chose. Then the competitor is switched off, as a user
   does when another app's preview appears. ArcForge must serve ZIP and
   either serve 7z or explicitly decline it in Free. The competitor is
   set back to the default election.
4. install twice: Finder copies the same image over the installed app,
   choosing Replace, and the app is opened: the same requirements, and the
   TAR preview runs the new copy's executable;
5. disable: System Settings' Quick Look switch for ArcForge (General >
   Login Items & Extensions > Extensions, By Category on macOS 26, the
   Quick Look info button; on macOS 12 to 14 the ArcForge check box under
   Extensions > Quick Look, in System Settings > Privacy & Security or in
   System Preferences on 12) is turned off, where the check finds it, and
   then `pluginkit -e ignore`
   repeats it. Required: the election is `-` after both, ArcForge serves
   nothing, the competitor serves ZIP and 7z. Recorded: whether the
   election survives a reinstall while it is off;
6. re-enable: the switch, then `pluginkit -e use`: election `+`, ArcForge
   serves the TAR again. Then the competitor is registered again, as an
   update of that app does, and the ZIP and 7z previews record which
   extension macOS chooses;
7. interrupted upgrade: the installed app is replaced by a copy without
   the extension's executable and the app's seal, as a copy that stopped
   midway leaves it; the diagnostics are recorded; Finder's Replace from
   the image must recover one working registration and no orphan;
8. damaged extension: one byte of the extension's executable is changed;
   the same diagnostics and recovery;
9. upgrade, with --older-app: the older app is installed and opened, it
   serves the TAR from its own executable; Finder replaces it from the
   image; recorded before the new app is opened, required after: one
   registration, the new executable serves the TAR, no other version;
10. uninstall: Finder moves the app to the Trash (recorded while it is
    there) and empties the Trash. Required: no ArcForge registration,
    other extensions as in the competitor's baseline, default apps as in
    the first baseline, no Launch Services record of an existing ArcForge
    copy;
11. install and uninstall once more: the cycle repeats from a clean state,
    and the election the user chose earlier is recorded;
12. the competitor is removed, and every Quick Look extension must be as in
    the first baseline.

report.json and the PNG captures are written to --output. A capture macOS
refuses is recorded as unavailable with the reason. The exit status is
nonzero when a requirement fails; the report names each.

Python 3.8 or later (macOS 12 has 3.8.9); no third-party modules.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_macos_dmg_install as install  # noqa: E402
import check_macos_quicklook as previews  # noqa: E402
from check_macos_dmg_install import Failure, osascript, run  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
APP_NAME = install.APP_NAME
INSTALLED = install.INSTALLED
VOLUME = install.VOLUME
EXTENSION_ID = install.EXTENSION_ID
QUICK_LOOK = "com.apple.quicklook.preview"
APPEX = "Contents/PlugIns/ArcForgeQuickLook.appex"
EXTENSION_EXECUTABLE = f"{APPEX}/Contents/MacOS/arcforge-quicklook"
EXTENSION_PROCESS = "arcforge-quicklook"
ARCFORGE_PREFIX = "ArcForge Quick Look:"
SHOWING = re.compile(r"showing request (\d+): state (\S+)")
LSREGISTER = (
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
    "LaunchServices.framework/Support/lsregister"
)
# The test-only competitor. "test" is reserved for testing (RFC 2606), so
# the identifiers name no real developer.
COMPETITOR_APP = "ArcForgeLifecycleCompetitor.app"
COMPETITOR_APP_ID = "test.arcforge.quicklook-competitor"
COMPETITOR_ID = f"{COMPETITOR_APP_ID}.preview"
COMPETITOR_NAME = "Lifecycle Competitor"
COMPETITOR_PROCESS = "competitor-preview"
COMPETITOR_PREFIX = "ArcForge lifecycle competitor:"
COMPETITOR_TYPES = ["public.zip-archive", "org.7-zip.7-zip-archive"]
SETTINGS_PANE = "x-apple.systempreferences:com.apple.LoginItems-Settings.extension"
EXTENSIONS_PANE_12 = "/System/Library/PreferencePanes/Extensions.prefPane"
# The file each scene previews, and which extensions declare its type.
FIXTURES = {"tar": "Lifecycle.tar", "zip": "Lifecycle.zip", "7z": "Lifecycle.7z"}
EXTENSION_LAUNCH = re.compile(r"xpcservice<([A-Za-z0-9._-]+)\(")
ELECTION_MARKS = "+-=!?"


def legacy_settings_route(major: int) -> str:
    """Where macOS 14 and earlier list the Quick Look extensions."""
    if major <= 12:
        return "System Preferences > Extensions > Quick Look"
    return "System Settings > Privacy & Security > Extensions > Quick Look"


def select_list_row(process: str, title: str) -> str:
    """Select the row of a list in `process` that shows `title`, as a click
    does: the categories of System Preferences' Extensions pane."""
    return osascript(f'''
on findRow(parentElement, depth)
    tell application "System Events"
        repeat with child in (UI elements of parentElement)
            try
                if role of child is "AXRow" then
                    repeat with cell in (UI elements of child)
                        repeat with item_ in ((UI elements of cell) & {{cell}})
                            if (value of item_ as text) is "{title}" or (name of item_ as text) is "{title}" then
                                set selected of child to true
                                return "selected"
                            end if
                        end repeat
                    end repeat
                end if
            end try
            if depth < 8 then
                set found to my findRow(child, depth + 1)
                if found is "selected" then return found
            end if
        end repeat
    end tell
    return "absent"
end findRow
tell application "System Events" to tell process "{process}"
    return my findRow(window 1, 0)
end tell''', timeout=120).stdout.strip()


def parse_pluginkit(text: str) -> list:
    """Entries of `pluginkit -m -A -D -vvv`: identifier, version, the
    user's election (`+` use, `-` ignore, `=` superseded by another copy,
    empty for the default) and the indented fields, such as Path, UUID and
    Timestamp."""
    entries = []
    current = None
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("("):
            continue
        field = re.match(r"([A-Za-z][A-Za-z ]*?) = (.*)", stripped)
        if field and current is not None and line[:1] in (" ", "\t"):
            current["fields"][field.group(1)] = field.group(2)
            continue
        mark = line[0] if line[0] in ELECTION_MARKS else ""
        head = re.match(r"([^\s(]+)\(([^)]*)\)", line[1:].strip() if mark else stripped)
        if not head:
            continue
        current = {"id": head.group(1), "version": head.group(2), "election": mark, "fields": {}}
        entries.append(current)
    return entries


def launched_extensions(lines: list) -> list:
    """The extensions a Quick Look host's log says RunningBoard launched,
    such as `xpcservice<com.stokaro.arcforge.quicklook([anon<qlmanage>...`."""
    found = []
    for line in lines:
        for identifier in EXTENSION_LAUNCH.findall(line):
            if identifier not in found:
                found.append(identifier)
    return found


def log_pid(line: str, process: str) -> int | None:
    """The process ID in a compact `log show` line of `process`."""
    match = re.search(rf"\s{re.escape(process)}\[(\d+):", line)
    return int(match.group(1)) if match else None


def free_decline(arcforge: list, competitor: list, version: str) -> bool:
    return (
        not competitor
        and not any(SHOWING.search(line) for line in arcforge)
        and previews.declined_by_level(arcforge)
        and previews.logged_versions(arcforge) == [version]
    )


def installed_outline(arcforge: list, competitor: list, version: str) -> bool:
    scene = {}
    previews.evaluate(scene, arcforge, "Complete", version)
    return not competitor and scene["matches_expected"] and scene["version_matches"] and scene["focus_ok"]


def matches_installation(result: dict, expected: str) -> bool:
    inode = result["installed_inode"]
    if inode is None or any(
        item.get("status") == "observed" and item.get("inode") != inode
        for item in result["arcforge_executables"]
    ):
        return False
    return result["declined_by_level"] if expected == "declined-by-level" else result["installed_outline"]


def served_by(arcforge: list, competitor: list) -> str:
    """Which extension showed a preview, from their own log lines."""
    shown = any(SHOWING.search(line) for line in arcforge)
    if shown and competitor:
        return "both"
    if shown:
        return "arcforge"
    if competitor:
        return "competitor"
    return "none"


def host_stalled(result: dict, expected: str | None) -> bool:
    """RunningBoard can start a service before Quick Look requests a view.
    Keep the first observation. Never restart after a window, an alert,
    a crash, another provider or any code logged by either extension."""
    provider = {"arcforge": EXTENSION_ID, "competitor": COMPETITOR_ID}.get(expected)
    evidence = result.get("diagnosis", {})
    return (
        provider is not None
        and result["host"] == "qlmanage"
        and result["served_by"] == "none"
        and result["launched"] in ([], [provider])
        and not result["arcforge_log"] and not result["competitor_log"]
        and result["alert"] is None
        and evidence.get("qlmanage_running") is True
        and evidence.get("window_count") == 0
        and evidence.get("crash_reports") == []
    )


def crash_reports(launched: float) -> list | None:
    reports = Path.home() / "Library/Logs/DiagnosticReports"
    try:
        return sorted(item.name for process in (EXTENSION_PROCESS, COMPETITOR_PROCESS)
                      for item in reports.glob(f"{process}*")
                      if item.stat().st_mtime >= launched - 1)
    except OSError:
        return None


def lsof_executable(text: str, name: str) -> dict | None:
    """The inode and path of `name` among the files `lsof -F in` lists."""
    inode = None
    for line in text.splitlines():
        if line.startswith("i"):
            inode = line[1:]
        elif line.startswith("n") and line.endswith(f"/{name}"):
            return {"inode": int(inode) if inode and inode.isdigit() else None, "path": line[1:]}
    return None


def app_processes(listing: str) -> list:
    """The process IDs of `ps -axo pid=,command=` lines that run an
    ArcForge.app's main executable, wherever the copy is."""
    found = []
    for line in listing.splitlines():
        parts = line.split(None, 1)
        if len(parts) != 2 or not parts[0].isdigit():
            continue
        command = parts[1]
        executable = f"/{APP_NAME}/Contents/MacOS/arcforge"
        at = command.find(executable)
        folder = command[:at]
        # The executable itself, not an argument naming it.
        own = at > 0 and folder.startswith("/") and not folder.endswith(" ") and " /" not in folder
        if own and command[at + len(executable):at + len(executable) + 1] in ("", " "):
            found.append(int(parts[0]))
    return found


def translocated(path: str) -> bool:
    """A path inside App Translocation's read-only mirror of a quarantined
    app."""
    return "/AppTranslocation/" in path


def unrelated(entries: list) -> list:
    """Every other Quick Look extension, as the comparisons see it: what a
    user could notice, not the registration's UUID or time."""
    return sorted(
        [entry["id"], entry["version"], entry["election"], entry["fields"].get("Path", "")]
        for entry in entries if entry["id"] != EXTENSION_ID
    )


def damage_offset(header: bytes) -> int:
    """An offset in the padding after a 64-bit Mach-O's load commands:
    still on the first page, which the kernel checks against the code
    signature when the process starts."""
    if header[:4] != bytes([0xCF, 0xFA, 0xED, 0xFE]) or len(header) < 32:
        raise Failure("the extension's executable is not a 64-bit Mach-O file")
    commands = int.from_bytes(header[20:24], "little")
    offset = 32 + commands + 16
    if offset >= len(header) or offset >= 0x4000:
        raise Failure("the extension's load commands leave no padding to damage")
    return offset


class Lifecycle:
    def __init__(self, options):
        self.options = options
        self.output = options.output
        self.work = Path(tempfile.mkdtemp(prefix="arcforge-quicklook-lifecycle-"))
        self.report = {"failures": [], "scenes": {}}
        self.created = []
        self.helper = self.build("macos_install_probe.swift", "install-probe")
        self.types = []
        self.image_version = None
        self.competitor = None
        self.created_user_applications = False
        self.enabled_gatekeeper = False
        self.major = int(platform.mac_ver()[0].split(".")[0])

    # Helpers.

    def build(self, source: str, name: str) -> Path:
        binary = self.work / name
        run("xcrun", "swiftc", ROOT / "scripts" / source, "-o", binary, timeout=600)
        return binary

    def require(self, scene: str, condition: bool, message: str) -> bool:
        if not condition:
            self.report["failures"].append(f"{scene}: {message}")
        return bool(condition)

    def query(self, *arguments) -> dict:
        result = run(self.helper, *arguments, check=False, timeout=60)
        try:
            return json.loads(result.stdout)
        except ValueError:
            return {"status": "failed", "reason": result.stderr.strip()}

    def wait(self, condition, timeout: float, interval: float = 1.0):
        deadline = time.monotonic() + timeout
        while True:
            value = condition()
            if value or time.monotonic() >= deadline:
                return value
            time.sleep(interval)

    def pids(self, name: str) -> list:
        return [int(pid) for pid in run("pgrep", "-x", name, check=False).stdout.split()]

    def app_pids(self) -> list:
        """ArcForge's app processes: the installed copy's, or a translocated
        one's, which macOS starts for a quarantined copy where Gatekeeper
        does not assess apps."""
        return app_processes(run("ps", "-axo", "pid=,command=").stdout)

    def quit_app(self) -> None:
        for pid in self.app_pids():
            subprocess.run(["kill", "-TERM", str(pid)], check=False)
        if not self.wait(lambda: not self.app_pids(), 10, 0.5):
            for pid in self.app_pids():
                subprocess.run(["kill", "-KILL", str(pid)], check=False)

    def screen(self, name: str) -> dict:
        png = self.output / f"{name}.png"
        result = run("screencapture", "-x", png, check=False, timeout=30)
        if result.returncode == 0 and png.exists():
            return {"status": "captured", "file": png.name}
        return {"status": "unavailable", "reason": result.stderr.strip() or f"exit {result.returncode}"}

    def window_capture(self, process: str, name: str) -> dict:
        """The largest on-screen window of `process`, with its chrome."""
        pids = self.pids(process)
        windows = [window for window in (self.query("windows", *pids).get("windows", []) if pids else [])
                   if window.get("window_id") is not None and window.get("layer") == 0]
        if not windows:
            return {"status": "unavailable", "reason": f"{process} has no window on screen"}
        window = max(windows, key=lambda item: item["bounds"]["Width"] * item["bounds"]["Height"])
        png = self.output / f"{name}.png"
        result = run("screencapture", "-x", "-o", "-l", window["window_id"], png, check=False, timeout=30)
        if result.returncode == 0 and png.exists():
            return {"status": "captured", "file": png.name, "bounds": window["bounds"]}
        return {"status": "unavailable", "reason": result.stderr.strip() or f"exit {result.returncode}"}

    # What macOS has registered.

    def pluginkit_entries(self, *selector) -> list:
        return parse_pluginkit(run("pluginkit", "-m", "-A", "-D", "-vvv", *selector).stdout)

    def arcforge_entries(self) -> list:
        return [entry for entry in self.pluginkit_entries("-i", EXTENSION_ID) if entry["id"] == EXTENSION_ID]

    def launch_services_records(self) -> list:
        dump = run(LSREGISTER, "-dump", check=False, timeout=300).stdout
        records = []
        identifier = re.compile(rf"^identifier:\s+{re.escape(install.APP_ID)}\s*$", re.MULTILINE)
        path = re.compile(r"^path:\s+(.*?)(?: \(0x[0-9a-f]+\))?\s*$", re.MULTILINE)
        for block in re.split(r"^-{20,}\s*$", dump, flags=re.MULTILINE):
            if identifier.search(block):
                found = path.search(block)
                records.append(found.group(1) if found else None)
        return records

    def state(self, records: bool = False) -> dict:
        """ArcForge's registration as `pluginkit -m -v -i` prints it, every
        Quick Look extension, and Launch Services' default apps."""
        listing = run("pluginkit", "-m", "-v", "-i", EXTENSION_ID, check=False)
        everything = self.pluginkit_entries("-p", QUICK_LOOK)
        types = self.query("handlers", *self.types)
        files = self.query("files", *sorted(self.fixtures.iterdir()))
        if types.get("status") != "observed" or files.get("status") != "observed":
            raise Failure(f"Launch Services did not answer: {types} {files}")
        answers = [*types["types"].values(), *files["files"].values()]
        state = {
            "pluginkit_v": listing.stdout.strip(),
            "arcforge": [entry for entry in everything if entry["id"] == EXTENSION_ID],
            "unrelated": unrelated(everything),
            "defaults": {
                **{identifier: value.get("default") for identifier, value in types["types"].items()},
                **{name: value.get("default") for name, value in files["files"].items()},
            },
            # Every ArcForge copy Open With offers for a type or file.
            "offered": sorted({path for answer in answers for path in answer.get("handlers", [])
                               if path.endswith(f"/{APP_NAME}")}),
        }
        if records:
            state["launch_services_records"] = self.launch_services_records()
        return state

    def election(self) -> str | None:
        entries = self.arcforge_entries()
        return entries[0]["election"] if len(entries) == 1 else None

    # What the Quick Look host does.

    def extension_lines(self, since: str) -> tuple:
        result = run(
            "/usr/bin/log", "show", "--style", "compact", "--start", since, "--predicate",
            f'eventMessage CONTAINS "{ARCFORGE_PREFIX}" OR eventMessage CONTAINS "{COMPETITOR_PREFIX}"',
            timeout=120,
        )
        arcforge = [line for line in result.stdout.splitlines()
                    if ARCFORGE_PREFIX in line and f" {EXTENSION_PROCESS}[" in line]
        competitor = [line for line in result.stdout.splitlines()
                      if COMPETITOR_PREFIX in line and f" {COMPETITOR_PROCESS}[" in line]
        return arcforge, competitor

    def host_lines(self, since: str, hosts: tuple) -> list:
        predicate = " OR ".join(f'process == "{host}"' for host in hosts)
        result = run("/usr/bin/log", "show", "--style", "compact", "--start", since,
                     "--predicate", predicate, timeout=180)
        return [line for line in result.stdout.splitlines() if "xpcservice<" in line]

    def executable_of(self, pid: int) -> dict:
        result = run("lsof", "-a", "-p", pid, "-d", "txt", "-F", "in", check=False, timeout=30)
        found = lsof_executable(result.stdout, EXTENSION_PROCESS)
        if found is None:
            return {"pid": pid, "status": "unavailable", "reason": result.stderr.strip() or "not listed"}
        return {"pid": pid, "status": "observed", **found}

    def installed_inode(self) -> int | None:
        path = INSTALLED / EXTENSION_EXECUTABLE
        return path.stat().st_ino if path.exists() else None

    def preview(self, kind: str, expect: str | None = None, finder: bool = False, timeout: float = 45.0) -> dict:
        """Preview a fixture in qlmanage, or with Space in Finder, and
        record which extension the host launched and which one showed it.
        A preview nothing showed is waited for `timeout` seconds; one
        expected to show nothing, 12."""
        path = self.fixtures / FIXTURES[kind]
        if expect == "none":
            timeout = 12.0
        result = self.preview_once(path, finder, timeout)
        if host_stalled(result, expect):
            first = result
            result = self.preview_once(path, finder, timeout)
            result["started_again_after_stall"] = True
            result["stalled_attempt"] = first
        result["expected"] = expect
        if expect is not None:
            result["matches_expected"] = (
                result["declined_by_level"] if expect == "declined-by-level" else result["served_by"] == expect
            )
        return result

    def preview_once(self, path: Path, finder: bool, timeout: float) -> dict:
        since = time.strftime("%Y-%m-%d %H:%M:%S")
        time.sleep(1)
        result = {"file": path.name, "host": "Finder" if finder else "qlmanage"}
        viewer = None
        if finder:
            script = f'''
tell application "Finder"
    activate
    reveal POSIX file "{path}"
    select POSIX file "{path}"
end tell
delay 1
tell application "System Events" to key code 49'''
            pressed = osascript(script, timeout=60)
            result["space"] = {"status": pressed.returncode, "stderr": pressed.stderr.strip()}
        else:
            launched = time.time()
            viewer = subprocess.Popen(["qlmanage", "-p", str(path)],
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            lines = self.wait(
                lambda: (lambda found: found if (any(SHOWING.search(line) for line in found[0])
                         or previews.declined_by_level(found[0]) or found[1])
                         else None)(self.extension_lines(since)),
                timeout,
            )
            if viewer is not None and not lines:
                # After terminate() neither of these observations is possible.
                windows = self.query("windows", viewer.pid)
                observed = windows.get("status") == "observed" and isinstance(windows.get("windows"), list)
                result["diagnosis"] = {
                    "qlmanage_running": viewer.poll() is None,
                    "window_count": len(windows["windows"]) if observed else None,
                }
            # While the preview is up: the file the extension process runs.
            arcforge, _ = lines or self.extension_lines(since)
            pids = sorted({pid for pid in (log_pid(line, EXTENSION_PROCESS) for line in arcforge) if pid})
            result["arcforge_executables"] = [self.executable_of(pid) for pid in pids]
            result["alert"] = self.gatekeeper_alert()
        finally:
            if viewer is not None:
                viewer.terminate()
                try:
                    viewer.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    viewer.kill()
                    viewer.wait(timeout=10)
            if finder:
                osascript('tell application "System Events" to key code 53', timeout=30)
                time.sleep(1)
                osascript('tell application "Finder" to close every window', timeout=30)
        time.sleep(1)
        arcforge, competitor = self.extension_lines(since)
        if "diagnosis" in result:
            result["diagnosis"]["crash_reports"] = crash_reports(launched)
        hosts = ("Finder", "QuickLookUIService") if finder else ("qlmanage",)
        result["launched"] = launched_extensions(self.host_lines(since, hosts))
        result["arcforge_log"] = [line.split(ARCFORGE_PREFIX, 1)[1].strip() for line in arcforge]
        result["competitor_log"] = [line.split(COMPETITOR_PREFIX, 1)[1].strip() for line in competitor]
        result["served_by"] = served_by(arcforge, competitor)
        result["declined_by_level"] = free_decline(arcforge, competitor, self.preview_version)
        result["installed_outline"] = installed_outline(arcforge, competitor, self.preview_version)
        inode = self.installed_inode()
        result["installed_inode"] = inode
        observed = [item.get("inode") for item in result["arcforge_executables"] if item.get("status") == "observed"]
        result["ran_installed_executable"] = bool(observed) and all(value == inode for value in observed)
        return result

    def gatekeeper_alert(self) -> dict | None:
        """Gatekeeper's alert, if one is up: its text, then Done, which
        leaves the app where it is (never Return: the default button is Move
        to Trash). macOS 14 and earlier show OK instead, which also leaves
        the app in place."""
        if not self.pids("CoreServicesUIAgent"):
            return None
        texts = osascript('''
tell application "System Events" to tell process "CoreServicesUIAgent"
    if (count of windows) is 0 then return ""
    set found to {}
    repeat with candidate in windows
        -- Not the "Verifying" progress window that comes first on Intel.
        if (exists button "Done" of candidate) or (exists button "Cancel" of candidate) or (exists button "OK" of candidate) then
            repeat with item_ in (static texts of candidate)
                set end of found to (value of item_ as text)
            end repeat
        end if
    end repeat
    set AppleScript's text item delimiters to linefeed
    return found as text
end tell''', timeout=30).stdout.strip()
        if not texts:
            return None
        self.screen(f"gatekeeper-alert-{int(time.time())}")
        # Done in Gatekeeper's alert; Cancel in the prompt macOS shows for
        # a downloaded app when Gatekeeper does not assess apps; OK in the
        # alert of macOS 14 and earlier.
        clicked = osascript('''
tell application "System Events" to tell process "CoreServicesUIAgent"
    repeat with label in {"Done", "Cancel", "OK"}
        repeat with candidate in windows
            if exists button (label as text) of candidate then
                click button (label as text) of candidate
                return "clicked " & label
            end if
        end repeat
    end repeat
end tell
return "no Done, Cancel or OK button"''', timeout=30).stdout.strip()
        return {"text": texts.splitlines(), "dismissed": clicked}

    # Installing and removing.

    def fixtures_and_types(self) -> None:
        """The fixtures, and the types the image's app declares; a 7z needs
        ArcForge's own CLI, run from the image."""
        self.fixtures = self.work / "fixtures"
        self.fixtures.mkdir()
        source = self.work / "source.txt"
        source.write_text("Previewed by the lifecycle check.\n")
        with zipfile.ZipFile(self.fixtures / FIXTURES["zip"], "w") as writer:
            writer.write(source, "Notes/source.txt")
        with tarfile.open(self.fixtures / FIXTURES["tar"], "w") as writer:
            writer.add(source, "Notes/source.txt")
        mount = self.work / "inspect"
        run("hdiutil", "attach", "-nobrowse", "-noautoopen", "-readonly", "-mountpoint", mount, self.options.dmg)
        try:
            app = mount / APP_NAME
            self.variant = previews.package_variant(app)
            plist = plistlib.loads((app / "Contents/Info.plist").read_bytes())
            appex = plistlib.loads((app / APPEX / "Contents/Info.plist").read_bytes())
            run(app / "Contents/MacOS/afc", "create", self.fixtures / FIXTURES["7z"], source,
                cwd=self.work)
            self.image_tree = install.tree_digest(app)
        finally:
            run("hdiutil", "detach", mount, check=False)
        self.types = install.accepted_types(plist)
        self.image_version = appex["CFBundleShortVersionString"]
        self.preview_version = f"{self.image_version} ({appex['CFBundleVersion']})"
        self.report["image"] = {
            "variant": self.variant,
            "file": self.options.dmg.name,
            "sha256": install.file_digest(self.options.dmg),
            "app_tree_sha256": self.image_tree,
            "app_version": plist["CFBundleShortVersionString"],
            "extension": {
                "identifier": appex["CFBundleIdentifier"],
                "version": appex["CFBundleShortVersionString"],
                "build": appex["CFBundleVersion"],
                "minimum_macos": appex.get("LSMinimumSystemVersion"),
                "types": appex["NSExtension"]["NSExtensionAttributes"]["QLSupportedContentTypes"],
            },
        }

    def attach_image(self) -> Path:
        """The image as a browser download: quarantined, then attached.
        The app on the volume carries the quarantine, and so does the copy
        Finder makes of it."""
        downloads = Path.home() / "Downloads"
        downloads.mkdir(exist_ok=True)
        copy = downloads / self.options.dmg.name
        if copy not in self.created:
            if copy.exists():
                raise Failure(f"{copy} exists; remove it first")
            self.created.append(copy)
            shutil.copyfile(self.options.dmg, copy)
            run("xattr", "-w", "com.apple.quarantine", f"0081;{int(time.time()):x};Safari;", copy)
        run("hdiutil", "attach", "-noautoopen", copy, timeout=300)
        volume = Path("/Volumes") / VOLUME
        if not self.wait(volume.exists, 60):
            raise Failure("the image did not attach")
        return volume

    def detach_image(self, scene: str) -> None:
        result = run("hdiutil", "detach", f"/Volumes/{VOLUME}", check=False, timeout=120)
        self.require(scene, result.returncode == 0, f"the image did not eject: {result.stderr.strip()}")

    def finder_copy(self, scene: str) -> dict:
        """Finder's Replace, when ArcForge is installed already."""
        replacing = INSTALLED.exists()
        result = osascript(
            'tell application "Finder" to duplicate '
            f'(POSIX file "/Volumes/{VOLUME}/{APP_NAME}" as alias) '
            'to (POSIX file "/Applications" as alias) with replacing',
            timeout=600,
        )
        osascript('tell application "Finder" to close every window')
        copied = {"replaced": replacing, "status": result.returncode, "stderr": result.stderr.strip()}
        self.require(scene, result.returncode == 0, f"Finder did not copy the app: {copied['stderr']}")
        self.require(scene, INSTALLED.exists() and install.tree_digest(INSTALLED) == self.image_tree,
                     "the installed app is not exactly the image's")
        return copied

    def open_app(self, scene: str) -> dict:
        """Open the installed app once and quit it, as a user does after an
        install or upgrade; macOS registers the extension then."""
        process = subprocess.Popen(["open", str(INSTALLED)], stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, text=True)
        started = self.wait(self.app_pids, 30)
        self.require(scene, bool(started), "the app did not start")
        commands = [line.strip() for line in run("ps", "-o", "command=", "-p", ",".join(map(str, started))).stdout
                    .splitlines()] if started else []
        self.require(scene, not started or all(command.startswith(str(INSTALLED)) for command in commands),
                     f"the app did not run from /Applications: {commands}")
        time.sleep(3)
        self.quit_app()
        try:
            process.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
        return {"started": bool(started), "commands": commands}

    def open_until_registered(self, scene: str) -> list:
        """Open the app until macOS lists its extension, at most three times.
        This prepares a scene and proves nothing: macOS can miss a copy that
        was put in place of a deleted one, and takes it at a later opening
        (#997). The scenes that follow a user's steps open the app once."""
        opens = []
        while len(opens) < 3:
            opens.append(self.open_app(scene))
            if self.wait(self.arcforge_entries, 20):
                break
        return opens

    def approve(self) -> dict:
        """What Open Anyway leaves: the copy without its quarantine.
        scripts/check_macos_dmg_install.py goes through Open Anyway; this
        check needs the result only."""
        quarantined = run("xattr", "-p", "com.apple.quarantine", INSTALLED, check=False).returncode == 0
        run("xattr", "-dr", "com.apple.quarantine", INSTALLED, check=False)
        return {"was_quarantined": quarantined, "quarantine_removed_as_open_anyway_does": True}

    def install_from_image(self, scene: str, before_open: bool = True) -> dict:
        """Attach the image, let Finder copy or replace the app, eject, then
        open the app once. With `before_open`, the registration and a TAR
        preview are recorded before the app is opened."""
        result = {}
        self.attach_image()
        result["while_mounted"] = [entry["fields"].get("Path") for entry in self.arcforge_entries()]
        result["copy"] = self.finder_copy(scene)
        self.detach_image(scene)
        if before_open:
            time.sleep(5)
            result["before_open"] = {"state": self.state(), "tar": self.preview("tar")}
        result["approve"] = self.approve()
        result["open"] = self.open_app(scene)
        return result

    def installed_requirements(self, scene: str, state: dict, version: str | None = None) -> None:
        """One registration, from /Applications, with the expected version;
        other extensions and every default app as they were."""
        entries = state["arcforge"]
        self.require(scene, len(entries) == 1,
                     f"pluginkit lists {len(entries)} registrations of ArcForge's extension: {state['pluginkit_v']}")
        if entries:
            path = entries[0]["fields"].get("Path", "")
            self.require(scene, path == str(INSTALLED / APPEX), f"the extension is registered from {path}")
            expected = version or self.image_version
            self.require(scene, entries[0]["version"] == expected,
                         f"pluginkit reports version {entries[0]['version']}, not {expected}")
        # Builds before the disk image (#58) declare no document types, so
        # Open With offers none of them; such an older app must not be
        # offered from anywhere.
        offered = self.offered(state)
        declared = bool(plistlib.loads((INSTALLED / "Contents/Info.plist").read_bytes())
                        .get("CFBundleDocumentTypes"))
        expected = [str(INSTALLED)] if declared else []
        self.require(scene, offered == expected,
                     f"Open With offers ArcForge from {offered}, not {expected}")
        if version is None:
            state["cli"] = self.cli_status(scene)
            found = {other["identifier"]: other for other in state["cli"].get("competitors") or []}
            shared = found.get(COMPETITOR_ID, {}).get("shared_content_types")
            self.require(scene, shared == COMPETITOR_TYPES,
                         f"afc quicklook status reports {shared} as the competitor's types")
        self.unchanged(scene, state)

    def cli_status(self, scene: str, enabled: bool = True, executable: bool = True, step: str | None = None) -> dict:
        """What the installed `afc quicklook status` reports (#684):
        the one copy in /Applications, as macOS has it, and `step` as the
        only next step besides the competitor's. macOS may take a copy
        without an executable off its list."""
        answer = run(INSTALLED / "Contents/MacOS/afc", "quicklook", "status", "--json", check=False)
        if not self.require(scene, answer.returncode == 0,
                            f"afc quicklook status failed: {answer.stderr.strip()}"):
            return {"status": answer.returncode, "stderr": answer.stderr.strip()}
        status = json.loads(answer.stdout)["data"]
        copies = [(copy["path"], copy["enabled"], copy["executable_exists"]) for copy in status["copies"]]
        expected = [(str(INSTALLED / APPEX), enabled, executable)]
        self.require(scene, copies == expected or (not executable and not copies),
                     f"afc quicklook status reports the copies {copies}, not {expected}")
        steps = [item["kind"] for item in status["steps"] if item["kind"] != "turn_off_competitor"]
        self.require(scene, steps == ([step] if step else []),
                     f"afc quicklook status names the steps {steps}, not {step}")
        return status

    def unchanged(self, scene: str, state: dict, baseline: dict | None = None, installed: bool = True) -> None:
        """Other Quick Look extensions as in `baseline`, and every default
        app as before the install. As scripts/check_macos_dmg_install.py
        requires, a default another app held stays, and a type or file no
        app opened may get the installed ArcForge as its only app while it
        is installed."""
        baseline = baseline or self.competitor_baseline
        added = [entry for entry in state["unrelated"] if entry not in baseline["unrelated"]]
        removed = [entry for entry in baseline["unrelated"] if entry not in state["unrelated"]]
        self.require(scene, not added and not removed,
                     f"another Quick Look extension changed: added {added}, removed {removed}")
        changed = {}
        for key, value in self.baseline["defaults"].items():
            now = state["defaults"].get(key)
            if now != value and not (installed and value is None and now == str(INSTALLED)):
                changed[key] = (value, now)
        self.require(scene, not changed, f"default apps changed: {changed}")

    def tar_served(self, scene: str, preview: dict) -> None:
        self.require(scene, preview["served_by"] == "arcforge",
                     f"ArcForge did not show the TAR preview ({preview['served_by']}, launched {preview['launched']})")
        if preview["served_by"] == "arcforge":
            self.require(scene, preview["ran_installed_executable"],
                         f"the extension process did not run the installed executable: {preview['arcforge_executables']}")

    def offered(self, state: dict) -> list:
        """The ArcForge copies Open With offers, apart from a translocated
        mirror and the older app the upgrade scene copies from."""
        source = str(self.options.older_app) if self.options.older_app else None
        return [path for path in state["offered"] if not translocated(path) and path != source]

    def no_orphans(self, scene: str, state: dict) -> None:
        stale = [entry["fields"].get("Path") for entry in state["arcforge"]
                 if not Path(entry["fields"].get("Path", "/nonexistent")).exists()]
        self.require(scene, not stale, f"registrations of copies that no longer exist: {stale}")
        others = [entry["fields"].get("Path") for entry in state["arcforge"]
                  if entry["fields"].get("Path") != str(INSTALLED / APPEX)]
        self.require(scene, not others, f"registrations of other copies: {others}")
        superseded = [entry for entry in state["arcforge"] if entry["election"] == "="]
        self.require(scene, not superseded, f"superseded registrations remain: {superseded}")

    # The competitor.

    def build_competitor(self) -> Path:
        applications = Path.home() / "Applications"
        if not applications.exists():
            applications.mkdir()
            self.created_user_applications = True
        app = applications / COMPETITOR_APP
        if app.exists():
            raise Failure(f"{app} exists; remove it first")
        self.created.append(app)
        appex = app / "Contents/PlugIns/CompetitorPreview.appex"
        (app / "Contents/MacOS").mkdir(parents=True)
        (appex / "Contents/MacOS").mkdir(parents=True)
        target = f"{platform.machine()}-apple-macos11"
        empty = self.work / "competitor-app.swift"
        empty.write_text("import Foundation\n")
        run("xcrun", "swiftc", "-target", target, empty, "-o", app / "Contents/MacOS/competitor", timeout=600)
        run("xcrun", "swiftc", "-application-extension", "-target", target,
            ROOT / "scripts/macos_quicklook_competitor.swift",
            "-o", appex / "Contents/MacOS" / COMPETITOR_PROCESS, timeout=600)
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
            "CFBundleIdentifier": COMPETITOR_APP_ID,
            "CFBundleName": "ArcForgeLifecycleCompetitor",
            "CFBundleDisplayName": COMPETITOR_NAME,
            "CFBundleExecutable": "competitor",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "1.0",
            "CFBundleVersion": "1",
            "LSMinimumSystemVersion": "11.0",
            "LSUIElement": True,
        }))
        (appex / "Contents/Info.plist").write_bytes(plistlib.dumps({
            "CFBundleIdentifier": COMPETITOR_ID,
            "CFBundleName": "CompetitorPreview",
            "CFBundleDisplayName": f"{COMPETITOR_NAME} Preview",
            "CFBundleExecutable": COMPETITOR_PROCESS,
            "CFBundleInfoDictionaryVersion": "6.0",
            "CFBundlePackageType": "XPC!",
            "CFBundleShortVersionString": "1.0",
            "CFBundleVersion": "1",
            "CFBundleSupportedPlatforms": ["MacOSX"],
            "LSMinimumSystemVersion": "11.0",
            "NSExtension": {
                "NSExtensionAttributes": {
                    "QLIsDataBasedPreview": False,
                    "QLSupportedContentTypes": COMPETITOR_TYPES,
                    "QLSupportsSearchableItems": False,
                },
                "NSExtensionPointIdentifier": QUICK_LOOK,
                "NSExtensionPrincipalClass": "ArcForgeLifecycleCompetitorController",
            },
        }))
        # An extension without the sandbox does not load; the competitor
        # needs nothing else.
        entitlements = self.work / "competitor.entitlements"
        entitlements.write_bytes(plistlib.dumps({
            "com.apple.security.app-sandbox": True,
            "com.apple.security.files.user-selected.read-only": True,
        }))
        run("codesign", "--force", "--sign", "-", "--options", "runtime", "--entitlements", entitlements, appex)
        run("codesign", "--force", "--sign", "-", "--options", "runtime", app)
        run("codesign", "--verify", "--deep", "--strict", app)
        return app

    def add_competitor(self, scene: str) -> dict:
        app = self.build_competitor()
        run(LSREGISTER, "-f", "-R", "-trusted", app)
        run("pluginkit", "-a", app / "Contents/PlugIns/CompetitorPreview.appex")
        self.competitor = app
        registered = self.wait(
            lambda: [entry for entry in self.pluginkit_entries("-i", COMPETITOR_ID) if entry["id"] == COMPETITOR_ID],
            30,
        ) or []
        result = {"registered": registered}
        self.require(scene, len(registered) == 1, f"the competitor did not register: {registered}")
        result["zip"] = self.preview("zip", "competitor")
        result["7z"] = self.preview("7z", "competitor")
        for kind in ("zip", "7z"):
            self.require(scene, result[kind]["served_by"] == "competitor",
                         f"the competitor did not show the {kind} preview, so it cannot compete")
        return result

    def remove_competitor(self) -> None:
        if self.competitor is None:
            return
        subprocess.run(["pluginkit", "-r", str(self.competitor / "Contents/PlugIns/CompetitorPreview.appex")],
                       check=False, capture_output=True)
        subprocess.run([LSREGISTER, "-u", str(self.competitor)], check=False, capture_output=True)
        shutil.rmtree(self.competitor, ignore_errors=True)
        self.competitor = None

    # System Settings.

    def settings(self, enable: bool, name: str) -> dict:
        """Turn ArcForge's Quick Look switch on or off in System Settings:
        General > Login Items & Extensions, under Extensions (By Category on
        macOS 26) the info button of Quick Look, then the switch named
        ArcForge in the sheet. On macOS 15 the switch reads off until the
        user turned it on (pluginkit's election `+`), also when Quick Look
        uses the extension by default, so turning it off from the default
        takes two presses there: on, then off."""
        if self.major < 15:
            return self.extensions_list(enable, name)
        result = {"route": "System Settings", "target": "on" if enable else "off"}
        run("open", SETTINGS_PANE, check=False)
        shown = self.wait(lambda: osascript(
            'tell application "System Events" to tell process "System Settings" to return (count of windows) > 0',
            timeout=30).stdout.strip() == "true", 20)
        if not shown:
            return {**result, "status": "unavailable", "reason": "System Settings opened no window"}
        # macOS 26 lists extensions by app first; its By Category view is
        # the list macOS 15 shows, with a Quick Look row.
        by_category = '''
tell application "System Events" to tell process "System Settings"
    set everything to entire contents of window 1
    repeat with element in everything
        try
            if role of element is "AXRadioButton" and (description of element as text) is "By Category" then
                perform action "AXPress" of element
                return "pressed"
            end if
        end try
    end repeat
    return "absent"
end tell'''
        time.sleep(3)
        result["by_category"] = osascript(by_category, timeout=120).stdout.strip()
        # The pane lists the extensions a few seconds after it opens.
        info_button = '''
tell application "System Events" to tell process "System Settings"
    set found to false
    set everything to entire contents of window 1
    repeat with element in everything
        try
            if found and role of element is "AXButton" then
                click element
                return "clicked"
            end if
            if role of element is "AXStaticText" and (value of element as text) is "Quick Look" then set found to true
        end try
    end repeat
    if found then return "no button after Quick Look"
    return "no Quick Look row"
end tell'''
        opened = self.wait(
            lambda: (lambda text: text if text != "no Quick Look row" else None)(
                osascript(info_button, timeout=120).stdout.strip()),
            30, 2) or "no Quick Look row"
        result["info_button"] = opened
        if opened != "clicked":
            result["screen"] = self.screen(f"{name}-unavailable")
            self.close_settings()
            return {**result, "status": "unavailable", "reason": opened}
        time.sleep(2)
        switch = '''
tell application "System Events" to tell process "System Settings"
    set everything to entire contents of sheet 1 of window 1
    repeat with element in everything
        try
            if role of element is "AXCheckBox" and (name of element as text) is "ArcForge" then
                ACTION
            end if
        end try
    end repeat
    return "missing"
end tell'''
        read = switch.replace("ACTION", "return (value of element as text)")
        # Pressed with its accessibility action, as VoiceOver does; a click
        # at the switch's position did not toggle it in a test VM.
        click = switch.replace("ACTION", 'perform action "AXPress" of element\n                return "clicked"')
        before = osascript(read, timeout=60).stdout.strip()
        result["switch_before"] = before
        result["capture_before"] = self.window_capture("System Settings", f"{name}-before")
        if before not in ("0", "1"):
            self.close_settings()
            return {**result, "status": "unavailable", "reason": f"no ArcForge switch in the sheet: {before}"}
        clicks = 0
        wanted = "1" if enable else "0"
        current = before
        election = self.election()
        # Off from the default election takes on, then off.
        if not enable and before == "0" and election != "-":
            osascript(click, timeout=60)
            clicks += 1
            time.sleep(2)
            current = osascript(read, timeout=60).stdout.strip()
        if current != wanted:
            osascript(click, timeout=60)
            clicks += 1
            time.sleep(2)
        result["clicks"] = clicks
        result["election_before"] = election
        result["switch_after"] = osascript(read, timeout=60).stdout.strip()
        result["capture_after"] = self.window_capture("System Settings", f"{name}-after")
        self.close_settings()
        time.sleep(2)
        result["election_after"] = self.election()
        result["status"] = "changed"
        return result

    def extensions_list(self, enable: bool, name: str) -> dict:
        """macOS 14 and earlier: ArcForge's check box in the Quick Look
        list of Extensions, under System Settings > Privacy & Security
        (Extensions is at the bottom) on macOS 13 and 14, and in System
        Preferences on macOS 12. The check box is named after the
        extension, ArcForge Quick Look. At the default election it is on
        on macOS 12 and 14 but off on macOS 13, as the switch of macOS 15
        is, so there turning it off takes on, then off."""
        owner = "System Preferences" if self.major <= 12 else "System Settings"
        result = {"route": legacy_settings_route(self.major), "target": "on" if enable else "off"}
        if self.major <= 12:
            run("open", "-b", "com.apple.systempreferences", EXTENSIONS_PANE_12, check=False)
        else:
            run("open", install.SECURITY_PANE, check=False)
        pid = self.wait(lambda: self.pids(owner), 20)
        if not pid:
            return {**result, "status": "unavailable", "reason": f"{owner} did not start"}
        pid = pid[0]
        time.sleep(3)
        if self.major <= 12:
            result["quick_look"] = select_list_row(owner, "Quick Look")
        else:
            result["extensions"] = self.wait(lambda: self.query("act", pid, "AXPress", "AXButton", "Extensions")
                                             .get("status") == "performed", 20, 2)
            time.sleep(3)
            result["quick_look"] = self.query("act", pid, "AXPress", "AXButton", "Quick Look*").get("status")
        time.sleep(3)
        box = self.wait(lambda: (lambda found: found if found.get("status") == "observed" else None)(
            self.query("act", pid, "read", "AXCheckBox", "ArcForge*")), 20, 2) or {}
        result["switch_before"] = box.get("number")
        result["capture_before"] = self.window_capture(owner, f"{name}-before")
        if box.get("number") not in (0, 1):
            result["screen"] = self.screen(f"{name}-unavailable")
            self.close_extensions_list(owner, pid)
            return {**result, "status": "unavailable", "reason": f"no ArcForge check box: {box}"}
        election = self.election()
        wanted = 1 if enable else 0
        clicks = 0
        current = box["number"]
        if not enable and current == 0 and election != "-":
            self.query("act", pid, "AXPress", "AXCheckBox", "ArcForge*")
            clicks += 1
            time.sleep(2)
            current = self.query("act", pid, "read", "AXCheckBox", "ArcForge*").get("number")
        if current != wanted:
            self.query("act", pid, "AXPress", "AXCheckBox", "ArcForge*")
            clicks += 1
            time.sleep(2)
        result["clicks"] = clicks
        result["election_before"] = election
        result["switch_after"] = self.query("act", pid, "read", "AXCheckBox", "ArcForge*").get("number")
        result["capture_after"] = self.window_capture(owner, f"{name}-after")
        self.close_extensions_list(owner, pid)
        time.sleep(2)
        result["election_after"] = self.election()
        result["status"] = "changed"
        return result

    def close_extensions_list(self, owner: str, pid: int) -> None:
        self.query("press", pid, "Done")
        time.sleep(1)
        osascript(f'tell application "{owner}" to quit', timeout=30)
        self.wait(lambda: not self.pids(owner), 10)

    def close_settings(self) -> None:
        osascript('''
tell application "System Events" to tell process "System Settings"
    try
        set everything to entire contents of sheet 1 of window 1
        repeat with element in everything
            if role of element is "AXButton" and (name of element as text) is "Done" then
                click element
                exit repeat
            end if
        end repeat
    end try
end tell''', timeout=60)
        time.sleep(1)
        osascript('tell application "System Settings" to quit', timeout=30)
        self.wait(lambda: not self.pids("System Settings"), 10)

    def elect(self, scene: str, enable: bool, label: str) -> dict:
        """The user's route, where the check finds it, then pluginkit's,
        which must leave the same election."""
        mark = "+" if enable else "-"
        result = {"settings": self.settings(enable, f"{label}-settings")}
        if result["settings"]["status"] == "changed":
            self.require(scene, result["settings"]["election_after"] == mark,
                         f"System Settings left election {result['settings']['election_after']!r}, not {mark!r}")
        command = ["pluginkit", "-e", "use" if enable else "ignore", "-i", EXTENSION_ID]
        for attempt in ("first", "again"):
            run(*command)
            time.sleep(2)
            result[f"pluginkit_{attempt}"] = self.election()
            self.require(scene, result[f"pluginkit_{attempt}"] == mark,
                         f"`{' '.join(command)}` ({attempt}) left election {result[f'pluginkit_{attempt}']!r}")
        return result

    # Scenes.

    def environment(self) -> None:
        self.report["environment"] = {
            "product_version": run("sw_vers", "-productVersion").stdout.strip(),
            "build_version": run("sw_vers", "-buildVersion").stdout.strip(),
            "machine": platform.machine(),
            "gatekeeper": run("spctl", "--status", check=False).stdout.strip(),
            "older_app": self.options.older_app.name if self.options.older_app else None,
            # For the captures: Dark, or Light when the key is absent.
            "appearance": run("defaults", "read", "-g", "AppleInterfaceStyle", check=False).stdout.strip() or "Light",
            # The desktop in points; a capture's pixel size over it is the
            # scale. system_profiler lists no display on the runners.
            "desktop_bounds": osascript(
                'tell application "Finder" to get bounds of window of desktop', timeout=30).stdout.strip(),
        }
        # Gatekeeper assesses apps on a user's Mac; a test VM may have it
        # off, and then macOS runs a quarantined copy translocated. Turned
        # on as scripts/check_macos_dmg_install.py does; turning them back off
        # at the end is attempted and recorded.
        if "disabled" in self.report["environment"]["gatekeeper"]:
            enabled = run("sudo", "-n", "spctl", "--master-enable", check=False)
            self.enabled_gatekeeper = enabled.returncode == 0
            self.report["environment"]["gatekeeper_enabled_for_the_check"] = {
                "status": enabled.returncode, "stderr": enabled.stderr.strip(),
                "now": run("spctl", "--status", check=False).stdout.strip(),
            }

    def clean_install(self, scene: str) -> dict:
        result = {}
        self.attach_image()
        result["while_mounted"] = [entry["fields"].get("Path") for entry in self.arcforge_entries()]
        result["copy"] = self.finder_copy(scene)
        self.detach_image(scene)
        time.sleep(5)
        result["before_open"] = {"state": self.state(), "tar": self.preview("tar")}
        # The first open of the quarantined copy: Gatekeeper refuses the ad
        # hoc signed app. Recorded, with the registration it leaves.
        opened = subprocess.Popen(["open", str(INSTALLED)], stdout=subprocess.DEVNULL,
                                  stderr=subprocess.PIPE, text=True)
        # The refused app's process exists for a moment before the alert
        # appears, so the alert is awaited first; on the Intel runner a
        # "Verifying" progress window comes before it. Where Gatekeeper does not
        # assess apps, none comes and the app runs.
        alert = self.wait(self.gatekeeper_alert, 60)
        result["quarantined_open"] = {
            "alert": alert,
            "running_after_the_alert": bool(self.app_pids()),
        }
        self.quit_app()
        if opened.poll() is None:
            opened.kill()
        time.sleep(3)
        result["quarantined_open"]["state"] = self.state()
        result["approve"] = self.approve()
        result["open"] = self.open_app(scene)
        result["screen_after_open"] = self.screen("clean-install-after-open")
        state = result["state"] = self.state(records=True)
        self.installed_requirements(scene, state)
        self.no_orphans(scene, state)
        result["tar"] = self.preview("tar", "arcforge")
        self.tar_served(scene, result["tar"])
        result["selection"] = self.selection()
        result["competitor_off"] = self.competitor_off(scene)
        return result

    def selection(self) -> dict:
        """Which extension macOS chose for ZIP and 7z while ArcForge's and
        the competitor's are both enabled, in qlmanage and Finder."""
        return {
            "elections": {
                "arcforge": self.election(),
                "competitor": [entry["election"] for entry in self.pluginkit_entries("-i", COMPETITOR_ID)
                               if entry["id"] == COMPETITOR_ID],
                "registered": {
                    entry["id"]: entry["fields"].get("Timestamp")
                    for entry in self.pluginkit_entries("-p", QUICK_LOOK)
                    if entry["id"] in (EXTENSION_ID, COMPETITOR_ID)
                },
            },
            "zip": self.preview("zip"),
            "7z": self.preview("7z"),
            "zip_finder": self.preview("zip", finder=True),
        }

    def reinstall(self, scene: str) -> dict:
        before = self.installed_inode()
        result = self.install_from_image(scene)
        state = result["state"] = self.state()
        self.installed_requirements(scene, state)
        self.no_orphans(scene, state)
        result["replaced_executable"] = before != self.installed_inode()
        result["tar"] = self.preview("tar", "arcforge")
        self.tar_served(scene, result["tar"])
        result["selection"] = self.selection()
        return result

    def disable(self, scene: str) -> dict:
        result = {"route": self.elect(scene, False, "disable")}
        state = result["state"] = self.state()
        self.unchanged(scene, state)
        result["cli"] = self.cli_status(scene, enabled=False, step="turn_on")
        result["tar"] = self.preview("tar", "none")
        self.require(scene, "arcforge" != result["tar"]["served_by"] and EXTENSION_ID not in result["tar"]["launched"],
                     f"Quick Look launched the disabled extension: {result['tar']['launched']}")
        for kind in ("zip", "7z"):
            result[kind] = self.preview(kind, "competitor")
            self.require(scene, result[kind]["served_by"] == "competitor",
                         f"with ArcForge's extension off, the competitor did not show the {kind} preview")
        # Recorded: whether a reinstall keeps the user's choice.
        kept = self.install_from_image(f"{scene}_reinstall", before_open=False)
        kept["election"] = self.election()
        result["reinstall_while_off"] = kept
        return result

    def enable(self, scene: str) -> dict:
        result = {"route": self.elect(scene, True, "enable")}
        state = result["state"] = self.state()
        self.installed_requirements(scene, state)
        result["tar"] = self.preview("tar", "arcforge")
        self.tar_served(scene, result["tar"])
        result["selection"] = self.selection()
        result["competitor_updated"] = self.competitor_updated()
        return result

    def competitor_updated(self) -> dict:
        """Register the competitor again, as an update of that app does,
        while ArcForge's extension is switched on, and record which of the
        two macOS chooses then."""
        run(LSREGISTER, "-f", "-R", "-trusted", self.competitor)
        time.sleep(3)
        return {"selection": self.selection()}

    def competitor_off(self, scene: str) -> dict:
        """The user's remedy when another app's preview appears: switch the
        other extension off. ArcForge must preview ZIP. For 7z, Free
        declines the request and the full edition shows the outline. The
        competitor is set back to the default election, and which extension
        serves then is recorded."""
        run("pluginkit", "-e", "ignore", "-i", COMPETITOR_ID)
        time.sleep(2)
        expected = {"zip": "arcforge", "7z": "declined-by-level" if self.variant == "free" else "arcforge"}
        result = {kind: self.preview(kind, outcome) for kind, outcome in expected.items()}
        for kind, outcome in expected.items():
            result[kind]["matches_expected"] = matches_installation(result[kind], outcome)
            self.require(scene, result[kind]["matches_expected"],
                         f"with the competitor switched off, expected {outcome} for {kind}")
        run("pluginkit", "-e", "default", "-i", COMPETITOR_ID)
        time.sleep(2)
        result["competitor_election_after"] = [
            entry["election"] for entry in self.pluginkit_entries("-i", COMPETITOR_ID) if entry["id"] == COMPETITOR_ID
        ]
        self.require(scene, result["competitor_election_after"] == [""],
                     f"the competitor's election did not return to the default: {result['competitor_election_after']}")
        result["after_default"] = {kind: self.preview(kind) for kind in ("zip", "7z")}
        return result

    def diagnose(self) -> dict:
        """What a user or support sees when the installed copy is broken."""
        verify = run("codesign", "--verify", "--deep", "--strict", "--verbose=2", INSTALLED, check=False)
        listing = run("pluginkit", "-m", "-v", "-i", EXTENSION_ID, check=False).stdout.strip()
        registered = [entry["fields"].get("Path", "") for entry in self.arcforge_entries()]
        return {
            "codesign_verify": {"status": verify.returncode, "output": verify.stderr.strip().splitlines()[-6:]},
            "pluginkit_v": listing,
            "registered_executables_present": {
                path: (Path(path) / "Contents/MacOS" / EXTENSION_PROCESS).exists() for path in registered
            },
        }

    def broken(self, scene: str, damage: str) -> dict:
        """Break the installed copy, record what macOS and Quick Look do and
        what the diagnostics say, then recover with Finder's Replace."""
        result = {"damage": damage}
        self.quit_app()
        if damage == "interrupted copy":
            volume = self.attach_image()
            shutil.rmtree(INSTALLED)
            run("ditto", volume / APP_NAME, INSTALLED)
            self.detach_image(scene)
            (INSTALLED / EXTENSION_EXECUTABLE).unlink()
            (INSTALLED / "Contents/_CodeSignature/CodeResources").unlink()
        else:
            executable = INSTALLED / EXTENSION_EXECUTABLE
            data = bytearray(executable.read_bytes())
            offset = damage_offset(bytes(data[:0x4000]))
            data[offset] ^= 0xFF
            executable.write_bytes(bytes(data))
            result["changed_offset"] = offset
        time.sleep(3)
        result["state"] = self.state()
        result["diagnostics"] = self.diagnose()
        interrupted = damage == "interrupted copy"
        result["cli"] = self.cli_status(scene, executable=not interrupted,
                                        step="reinstall_app" if interrupted else None)
        self.require(scene, result["diagnostics"]["codesign_verify"]["status"] != 0,
                     "codesign accepted the damaged app, so the diagnostics would not show the damage")
        result["tar"] = self.preview("tar")
        self.require(scene, result["tar"]["served_by"] != "arcforge",
                     "the damaged extension still showed a preview")
        recovery = result["recovery"] = self.install_from_image(f"{scene}_recovery", before_open=False)
        state = recovery["state"] = self.state(records=True)
        self.installed_requirements(f"{scene}_recovery", state)
        self.no_orphans(f"{scene}_recovery", state)
        recovery["diagnostics"] = self.diagnose()
        self.require(f"{scene}_recovery", recovery["diagnostics"]["codesign_verify"]["status"] == 0,
                     "the recovered app does not verify")
        recovery["tar"] = self.preview("tar", "arcforge")
        self.tar_served(f"{scene}_recovery", recovery["tar"])
        return result

    def upgrade(self, scene: str) -> dict:
        result = {}
        older = self.options.older_app
        self.quit_app()
        if INSTALLED.exists():
            shutil.rmtree(INSTALLED)
        run("ditto", older, INSTALLED)
        older_plist = plistlib.loads((INSTALLED / APPEX / "Contents/Info.plist").read_bytes())
        result["older_version"] = older_plist["CFBundleShortVersionString"]
        result["older_opens"] = self.open_until_registered(scene)
        state = result["older_state"] = self.state()
        self.installed_requirements(scene, state, version=result["older_version"])
        result["older_tar"] = self.preview("tar", "arcforge")
        self.tar_served(scene, result["older_tar"])
        result["install"] = self.install_from_image(scene)
        state = result["state"] = self.state(records=True)
        self.installed_requirements(scene, state)
        self.no_orphans(scene, state)
        result["tar"] = self.preview("tar", "arcforge")
        self.tar_served(scene, result["tar"])
        return result

    def uninstall(self, scene: str) -> dict:
        self.quit_app()
        result = {}
        moved = osascript(f'tell application "Finder" to delete (POSIX file "{INSTALLED}" as alias)', timeout=120)
        result["moved"] = {"status": moved.returncode, "stderr": moved.stderr.strip()}
        self.require(scene, moved.returncode == 0 and not INSTALLED.exists(),
                     f"Finder did not move the app to the Trash: {moved.stderr.strip()}")
        time.sleep(10)
        result["in_trash"] = self.state()
        emptied = osascript('tell application "Finder" to empty trash', timeout=300)
        result["emptied"] = {"status": emptied.returncode, "stderr": emptied.stderr.strip()}
        trash = Path.home() / ".Trash"
        left = sorted(path.name for path in trash.iterdir() if path.name.startswith("ArcForge")) \
            if trash.is_dir() else []
        self.require(scene, emptied.returncode == 0 and not left,
                     f"Finder did not empty the Trash: {emptied.stderr.strip()} {left}")
        for name in left:
            shutil.rmtree(trash / name, ignore_errors=True)
        after = self.wait(lambda: (lambda state: state if not state["arcforge"] else None)(self.state()), 120, 10) \
            or self.state()
        after["launch_services_records"] = self.launch_services_records()
        result["state"] = after
        self.require(scene, not after["arcforge"], f"pluginkit still lists ArcForge's extension: {after['pluginkit_v']}")
        self.unchanged(scene, after, installed=False)
        # A translocated copy is the read-only mirror macOS made when the
        # quarantined copy was opened (where Gatekeeper let it run, as in a
        # test VM); it stays mounted until the session ends. Recorded, and
        # required not to be offered in Open With.
        source = str(self.options.older_app) if self.options.older_app else None
        existing = [path for path in after["launch_services_records"]
                    if path and Path(path).exists() and path != source and not translocated(path)]
        self.require(scene, not existing, f"Launch Services still records ArcForge at {existing}")
        result["translocated_records"] = [path for path in after["launch_services_records"]
                                          if path and translocated(path)]
        self.require(scene, not self.offered(after), f"Open With still offers ArcForge: {after['offered']}")
        result["tar"] = self.preview("tar", "none")
        self.require(scene, result["tar"]["served_by"] == "none" and EXTENSION_ID not in result["tar"]["launched"],
                     "Quick Look still launched ArcForge's extension after the uninstall")
        return result

    def check(self) -> None:
        self.environment()
        self.fixtures_and_types()
        scenes = self.report["scenes"]
        self.baseline = scenes["baseline"] = self.state(records=True)
        self.require("baseline", not self.baseline["arcforge"], "ArcForge's extension was registered before the install")
        scenes["competitor"] = self.add_competitor("competitor")
        self.competitor_baseline = scenes["competitor"]["state"] = self.state()
        scenes["clean_install"] = self.clean_install("clean_install")
        scenes["install_twice"] = self.reinstall("install_twice")
        scenes["disable"] = self.disable("disable")
        scenes["enable"] = self.enable("enable")
        scenes["interrupted_upgrade"] = self.broken("interrupted_upgrade", "interrupted copy")
        scenes["damaged_extension"] = self.broken("damaged_extension", "changed executable")
        if self.options.older_app:
            scenes["upgrade"] = self.upgrade("upgrade")
        scenes["uninstall"] = self.uninstall("uninstall")
        again = scenes["install_again"] = self.install_from_image("install_again", before_open=False)
        again["state"] = self.state()
        again["election_kept_after_uninstall"] = self.election()
        self.installed_requirements("install_again", again["state"])
        again["tar"] = self.preview("tar", "arcforge")
        self.tar_served("install_again", again["tar"])
        scenes["uninstall_again"] = self.uninstall("uninstall_again")
        self.remove_competitor()
        final = scenes["competitor_removed"] = self.state()
        self.unchanged("competitor_removed", final, self.baseline, installed=False)
        self.require("competitor_removed", not final["arcforge"], "ArcForge's extension is registered at the end")

    def cleanup(self) -> None:
        subprocess.run(["pkill", "-x", "qlmanage"], check=False)
        if self.enabled_gatekeeper:
            restored = run("sudo", "-n", "spctl", "--master-disable", check=False)
            self.report["gatekeeper_restored"] = {"status": restored.returncode, "stderr": restored.stderr.strip()}
        osascript('tell application "System Settings" to quit', timeout=30)
        self.quit_app()
        if Path(f"/Volumes/{VOLUME}").exists():
            run("hdiutil", "detach", "-force", f"/Volumes/{VOLUME}", check=False)
        if INSTALLED.exists():
            subprocess.run(["pluginkit", "-r", str(INSTALLED / APPEX)], check=False, capture_output=True)
            shutil.rmtree(INSTALLED, ignore_errors=True)
        self.remove_competitor()
        for path in self.created:
            if path.is_dir():
                shutil.rmtree(path, ignore_errors=True)
            elif path.exists():
                path.unlink()
        applications = Path.home() / "Applications"
        if self.created_user_applications and applications.exists() and not any(applications.iterdir()):
            applications.rmdir()
        shutil.rmtree(self.work, ignore_errors=True)


def summary(report: dict) -> dict:
    """Which extension served each preview of the selection scenes."""
    picks = {}
    for scene, value in report.get("scenes", {}).items():
        selection = value.get("selection") if isinstance(value, dict) else None
        if selection:
            picks[scene] = {kind: selection[kind]["served_by"] for kind in ("zip", "7z", "zip_finder")}
        updated = value.get("competitor_updated") if isinstance(value, dict) else None
        if updated:
            picks[f"{scene}_competitor_updated"] = {
                kind: updated["selection"][kind]["served_by"] for kind in ("zip", "7z", "zip_finder")
            }
    return {"selection": picks, "failures": len(report.get("failures", []))}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dmg", required=True, type=Path, help="the development disk image")
    parser.add_argument("--older-app", type=Path, help="an older ArcForge.app to upgrade from")
    parser.add_argument("--output", required=True, type=Path, help="a new folder for report.json and captures")
    options = parser.parse_args()
    if not install.disposable_mac(os.environ):
        print("This check installs into /Applications and changes Quick Look elections; "
              "run it only on a GitHub-hosted runner or a disposable VM (ARCFORGE_DISPOSABLE_MAC=1).",
              file=sys.stderr)
        return 2
    if sys.platform != "darwin":
        print("This check runs on macOS.", file=sys.stderr)
        return 2
    if INSTALLED.exists():
        print(f"{INSTALLED} exists; start from a Mac without ArcForge.", file=sys.stderr)
        return 2
    if Path(f"/Volumes/{VOLUME}").exists():
        print(f"/Volumes/{VOLUME} is mounted; eject it first.", file=sys.stderr)
        return 2
    options.dmg = options.dmg.resolve()
    if options.older_app:
        options.older_app = options.older_app.resolve()
    options.output.mkdir(parents=True)
    lifecycle = Lifecycle(options)
    try:
        lifecycle.check()
    except (Failure, subprocess.TimeoutExpired, OSError, KeyError, ValueError) as error:
        lifecycle.report["failures"].append(f"aborted: {error}")
    finally:
        lifecycle.cleanup()
        # The report is published as CI evidence: keep the account name out.
        text = json.dumps(lifecycle.report, indent=2, sort_keys=True).replace(str(Path.home()), "~")
        (options.output / "report.json").write_text(text + "\n")
    for failure in lifecycle.report["failures"]:
        print(f"FAILED {failure}", file=sys.stderr)
    print(json.dumps(summary(lifecycle.report), indent=2))
    print(f"Report: {options.output / 'report.json'}")
    return 1 if lifecycle.report["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
