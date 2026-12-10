#!/usr/bin/env python3
"""Install ArcForge from its development disk image and record what macOS does.

Run only on a disposable Mac: a GitHub-hosted macOS runner, or a test VM
started with ARCFORGE_DISPOSABLE_MAC=1. A self-hosted runner is not
disposable and is refused. The script opens disk images in Finder,
installs into /Applications, changes Launch Services registrations, switches
the appearance and moves ArcForge to the Trash. It refuses to run anywhere
else.

Scenes, in order:

1. baseline: Launch Services' default app and every app for each type
   ArcForge declares, and for one file of each extension; the Quick Look
   providers; Gatekeeper's status;
2. clean install: the image, quarantined as a browser download is, is
   opened with DiskImageMounter; its Finder window is captured in light and
   dark appearance; Finder copies ArcForge.app to /Applications; the image
   is ejected;
3. first launch: Gatekeeper's verdict on the quarantined copy, and the
   alert macOS shows when it is opened, captured and read, then dismissed
   with Escape. Gatekeeper is turned on first where it is off, as in a
   test VM; GitHub's runners have it on. Then a launch after the
   quarantine is removed, which lets the app start as Open Anyway would;
   the first window, and a ZIP opened with the app;
4. the CLI through a link in a private bin folder, with nothing else on
   PATH and outside any checkout: ZIP and 7z archives are created, listed,
   tested and extracted, and the extracted bytes compared;
5. registrations after install: every default that existed is unchanged,
   ArcForge is among the apps for each declared type, and one Quick Look
   extension is registered, from /Applications;
6. uninstall: Finder moves the app to the Trash, and the registrations
   are recorded while it is there; then the trashed copy is deleted, as
   emptying the Trash does, and the registrations must return to the
   baseline; what stays in ~/Library is listed; the user's archives are
   unchanged;
7. upgrade, with --older-app: the older app is installed and launched with
   a settings file, Finder replaces it from the new image, and the new app
   launches. The installed files must be exactly the image's, the settings
   kept, and one Quick Look extension registered, the new one. Then it is
   uninstalled again.

report.json and the PNG captures are written to --output. A capture macOS
refuses is recorded as unavailable with the reason. The exit status is
nonzero when a requirement of scenes 2 to 7 fails; the report names each.

Python 3.9 or later; no third-party modules.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = Path(__file__).resolve().parent.parent
APP_NAME = "ArcForge.app"
APP_ID = "com.stokaro.arcforge"
EXTENSION_ID = "com.stokaro.arcforge.quicklook"
VOLUME = "ArcForge Unsigned"
INSTALLED = Path("/Applications") / APP_NAME
EXECUTABLE = "Contents/MacOS/arcforge"
SETTINGS = Path.home() / "Library/Application Support/ArcForge/settings.json"
# One file per extension whose type ArcForge declares.
EXTENSIONS = [
    "zip", "7z", "tar", "tar.gz", "tgz", "gz", "tar.bz2", "bz2", "tar.xz", "xz",
    "Z", "rar", "zst", "tzst", "br", "lz", "lzma", "zz",
]
# What macOS or ArcForge may leave in the user's Library.
LEFTOVERS = [
    "Library/Application Support/ArcForge",
    "Library/Preferences/com.stokaro.arcforge.plist",
    "Library/Saved Application State/com.stokaro.arcforge.savedState",
    "Library/Caches/com.stokaro.arcforge",
    "Library/HTTPStorages/com.stokaro.arcforge",
    "Library/Containers/com.stokaro.arcforge.quicklook",
    "Library/Application Scripts/com.stokaro.arcforge.quicklook",
]
KEYCHAIN_SERVICE = "org.stokaro.arcforge.archive-password"


class Failure(Exception):
    pass


def run(*arguments, check=True, timeout=120, env=None, cwd=None):
    result = subprocess.run(
        [str(argument) for argument in arguments],
        capture_output=True, text=True, timeout=timeout, env=env, cwd=cwd,
    )
    if check and result.returncode != 0:
        raise Failure(f"{arguments[0]} exited {result.returncode}: {result.stderr.strip()}")
    return result


def osascript(script: str, timeout=120):
    return run("osascript", "-e", script, check=False, timeout=timeout)


def tree_digest(app: Path) -> str:
    """The digest `cargo xtask verify-dmg` records as app_tree_sha256."""
    digest = hashlib.sha256()
    for path in sorted(p for p in app.rglob("*") if p.is_file() or p.is_symlink()):
        if path.is_symlink():
            raise Failure(f"unexpected link in the app: {path}")
        relative = path.relative_to(app).as_posix()
        if not relative.isascii():
            raise Failure(f"the app holds a name outside ASCII: {relative}")
        mode = path.stat().st_mode & 0o777
        content = hashlib.sha256(path.read_bytes()).hexdigest()
        digest.update(f"{relative}\0{mode:o}\0{content}\n".encode())
    return digest.hexdigest()


def file_digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def quick_look_providers(identifier: str) -> list:
    """Every registered copy and version of one Quick Look extension, with
    its election and fields, as `pluginkit -m -A -D -vvv` lists them."""
    listing = run("pluginkit", "-m", "-A", "-D", "-vvv", "-p", "com.apple.quicklook.preview").stdout
    entries = []
    current = None
    for line in listing.splitlines():
        stripped = line.strip()
        field = re.match(r"([A-Za-z][A-Za-z ]*?) = (.*)", stripped)
        if field and current is not None:
            current[field.group(1)] = field.group(2)
        elif stripped:
            mark = stripped[0] if stripped[0] in "+-!=" else ""
            current = {"id": stripped.lstrip("+-!= ").split("(", 1)[0], "election": mark, "line": stripped}
            entries.append(current)
    return [entry for entry in entries if entry["id"] == identifier]


class Probe:
    def __init__(self, options):
        self.options = options
        self.output = options.output
        self.work = Path(tempfile.mkdtemp(prefix="arcforge-dmg-install-"))
        self.report = {"failures": [], "scenes": {}}
        # What this check creates outside its work folder, removed at the end,
        # and ArcForge's settings as they were before, restored at the end.
        self.created = []
        self.settings_before = SETTINGS.read_bytes() if SETTINGS.exists() else None
        self.enabled_gatekeeper = False
        self.launches = []
        self.helper = self.build("macos_install_probe.swift", "install-probe")
        self.capture_helper = self.build("capture_macos_window.swift", "capture-window")
        self.types = []

    def build(self, source: str, name: str) -> Path:
        binary = self.work / name
        run("xcrun", "swiftc", ROOT / "scripts" / source, "-o", binary, timeout=600)
        return binary

    def require(self, scene: str, condition: bool, message: str) -> None:
        if not condition:
            self.report["failures"].append(f"{scene}: {message}")

    def query(self, *arguments) -> dict:
        result = run(self.helper, *arguments, check=False, timeout=60)
        try:
            return json.loads(result.stdout)
        except ValueError:
            return {"status": "failed", "reason": result.stderr.strip()}

    def registrations(self, fixtures: Path) -> dict:
        files = sorted(fixtures.iterdir())
        plugins = quick_look_providers(EXTENSION_ID)
        types = self.query("handlers", *self.types)
        named = self.query("files", *files)
        # A failed query must not pass for "nothing changed".
        if types.get("status") != "observed" or sorted(types.get("types", {})) != sorted(self.types):
            raise Failure(f"Launch Services did not answer for every type: {types}")
        if named.get("status") != "observed" or sorted(named.get("files", {})) != sorted(f.name for f in files):
            raise Failure(f"Launch Services did not answer for every file: {named}")
        return {
            "types": types["types"],
            "files": named["files"],
            "quick_look": plugins,
            "quick_look_paths": [entry.get("Path", "") for entry in plugins],
            "launch_services_records": self.launch_services_records(),
        }

    def launch_services_records(self) -> list:
        dump = run(
            "/System/Library/Frameworks/CoreServices.framework/Frameworks/"
            "LaunchServices.framework/Support/lsregister",
            "-dump", check=False, timeout=300,
        ).stdout
        records = []
        identifier = re.compile(rf"^identifier:\s+{re.escape(APP_ID)}\s*$", re.MULTILINE)
        path = re.compile(r"^path:\s+(.*?)(?: \(0x[0-9a-f]+\))?\s*$", re.MULTILINE)
        for block in re.split(r"^-{20,}\s*$", dump, flags=re.MULTILINE):
            if identifier.search(block):
                found = path.search(block)
                records.append(found.group(1) if found else None)
        return records

    def capture_window(self, pid: int, png: Path, window_id: int | None = None) -> dict:
        arguments = [self.capture_helper, pid, png]
        if window_id is not None:
            arguments.append(window_id)
        result = run(*arguments, check=False, timeout=60)
        try:
            return json.loads(result.stdout)
        except ValueError:
            return {"status": "unavailable", "reason": result.stderr.strip()}

    def finder_pid(self) -> int | None:
        result = run("pgrep", "-x", "Finder", check=False)
        return int(result.stdout.split()[0]) if result.stdout.split() else None

    def app_pids(self, app: Path) -> list:
        listing = run("ps", "-axo", "pid=,command=").stdout
        executable = str(app / EXECUTABLE)
        return [
            int(line.split(None, 1)[0]) for line in listing.splitlines()
            if len(line.split(None, 1)) == 2 and line.split(None, 1)[1].startswith(executable)
        ]

    def launch(self, *arguments) -> subprocess.Popen:
        """`open` without waiting for it: it does not return while macOS
        asks about a downloaded app."""
        process = subprocess.Popen(
            ["open", *[str(argument) for argument in arguments]],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
        )
        self.launches.append(process)
        return process

    @staticmethod
    def launch_result(process: subprocess.Popen, timeout: float) -> dict:
        """What `open` reported, or that it is still waiting."""
        try:
            _, stderr = process.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            return {"status": None, "waiting": True}
        return {"status": process.returncode, "stderr": stderr.strip()}

    def dismiss_alert(self) -> dict:
        """Choose Done, which leaves the app where it is. Never Return: the
        default button is Move to Trash. The agent showing the alert does not
        take keyboard focus, so a key press reaches it only once it is made
        frontmost."""
        clicked = osascript('''
tell application "System Events" to tell process "CoreServicesUIAgent"
    repeat with candidate in windows
        if exists button "Done" of candidate then
            click button "Done" of candidate
            return "clicked Done"
        end if
    end repeat
end tell
return "no Done button"''', timeout=30)
        result = {"click": clicked.stdout.strip() or clicked.stderr.strip()}
        if self.wait(lambda: not self.alert_windows(), 5):
            result["dismissed"] = True
            return result
        escape = osascript('''
tell application "System Events"
    set frontmost of process "CoreServicesUIAgent" to true
    delay 0.5
    key code 53
end tell''', timeout=30)
        result["escape"] = {"status": escape.returncode, "stderr": escape.stderr.strip()}
        result["dismissed"] = bool(self.wait(lambda: not self.alert_windows(), 5))
        return result

    def alert_windows(self) -> list:
        """On-screen windows of the agent that shows Gatekeeper's alerts."""
        pids = run("pgrep", "-x", "CoreServicesUIAgent", check=False).stdout.split()
        if not pids:
            return []
        return [window for window in self.query("windows", *pids).get("windows", [])
                if window.get("window_id") is not None]

    def recognize(self, png: Path) -> list:
        result = run(self.capture_helper, "--recognize-text", png, check=False, timeout=60)
        try:
            return json.loads(result.stdout).get("texts", [])
        except ValueError:
            return []

    def quit_app(self, app: Path) -> None:
        for pid in self.app_pids(app):
            subprocess.run(["kill", "-TERM", str(pid)], check=False)
        for _ in range(20):
            if not self.app_pids(app):
                return
            time.sleep(0.5)
        for pid in self.app_pids(app):
            subprocess.run(["kill", "-KILL", str(pid)], check=False)

    def wait(self, condition, timeout: float, interval: float = 1.0):
        deadline = time.monotonic() + timeout
        while True:
            value = condition()
            if value or time.monotonic() >= deadline:
                return value
            time.sleep(interval)

    # Scenes.

    def environment(self) -> None:
        self.report["environment"] = {
            "product_version": run("sw_vers", "-productVersion").stdout.strip(),
            "build_version": run("sw_vers", "-buildVersion").stdout.strip(),
            "machine": platform.machine(),
            "rosetta": run("/usr/bin/arch", "-x86_64", "/usr/bin/true", check=False).returncode == 0,
            "gatekeeper": run("spctl", "--status", check=False).stdout.strip(),
            "dark_mode": self.dark_mode(),
            "disk_image": self.options.dmg.name,
            "disk_image_sha256": file_digest(self.options.dmg),
            "older_app": str(self.options.older_app) if self.options.older_app else None,
        }

    def dark_mode(self) -> bool:
        result = osascript('tell application "System Events" to tell appearance preferences to get dark mode')
        return result.stdout.strip() == "true"

    def set_dark_mode(self, enabled: bool) -> None:
        osascript(
            'tell application "System Events" to tell appearance preferences '
            f'to set dark mode to {"true" if enabled else "false"}'
        )
        time.sleep(2)

    def fixtures(self) -> Path:
        folder = self.work / "types"
        folder.mkdir()
        for extension in EXTENSIONS:
            (folder / f"sample.{extension}").write_bytes(b"\0" * 64)
        return folder

    def archives(self) -> Path:
        """The user's archives, which nothing may change."""
        folder = Path.home() / "Documents/ArcForge DMG probe"
        if folder.exists():
            raise Failure(f"{folder} exists; remove it first")
        folder.mkdir(parents=True)
        self.created.append(folder)
        with zipfile.ZipFile(folder / "photos.zip", "w") as writer:
            writer.writestr("Holiday/notes.txt", "Kept by the uninstall.\n")
        return folder

    def mount(self, image: Path, scene: str, captures: bool) -> dict:
        result = {}
        downloads = Path.home() / "Downloads"
        downloads.mkdir(exist_ok=True)
        copy = downloads / image.name
        if copy not in self.created:
            if copy.exists():
                raise Failure(f"{copy} exists; remove it first")
            self.created.append(copy)
        shutil.copyfile(image, copy)
        # The quarantine a browser gives a download it has not opened yet.
        run("xattr", "-w", "com.apple.quarantine", f"0081;{int(time.time()):x};Safari;", copy)
        self.launch(copy)
        volume = Path("/Volumes") / VOLUME
        mounted = self.wait(volume.exists, 180)
        self.require(scene, bool(mounted), "DiskImageMounter did not mount the image")
        if not mounted:
            shot = self.output / f"{scene}-mount-failed.png"
            run("screencapture", "-x", shot, check=False)
            raise Failure("the image did not mount")
        result["volume"] = str(volume)
        result["entries"] = sorted(entry.name for entry in volume.iterdir())
        self.require(
            scene,
            result["entries"] == sorted([".DS_Store", ".VolumeIcon.icns", ".background", ".fseventsd", "Applications", APP_NAME]),
            f"the volume holds {result['entries']}",
        )
        result["app_tree_sha256"] = tree_digest(volume / APP_NAME)
        finder = self.finder_pid()
        window = self.wait(lambda: self.query("window", finder, VOLUME).get("window_id"), 15)
        result["window_opened_by_mount"] = bool(window)
        if not window:
            run("open", volume)
            window = self.wait(lambda: self.query("window", finder, VOLUME).get("window_id"), 15)
        result["window"] = self.query("window", finder, VOLUME)
        bounds = result["window"].get("bounds") or {}
        self.require(scene, (bounds.get("Width"), bounds.get("Height")) == (640, 400),
                     f"Finder did not open the window the .DS_Store describes: {bounds}")
        if captures and window:
            time.sleep(2)
            light = self.dark_mode()
            self.set_dark_mode(False)
            result["capture_light"] = self.capture_window(finder, self.output / "dmg-window-light.png", window)
            self.set_dark_mode(True)
            result["capture_dark"] = self.capture_window(finder, self.output / "dmg-window-dark.png", window)
            self.set_dark_mode(light)
        return result

    def finder_copy(self, scene: str) -> dict:
        script = (
            'tell application "Finder" to duplicate '
            f'(POSIX file "/Volumes/{VOLUME}/{APP_NAME}" as alias) '
            'to (POSIX file "/Applications" as alias) with replacing'
        )
        result = osascript(script, timeout=600)
        copied = {"copied_by": "Finder", "status": result.returncode, "stderr": result.stderr.strip()}
        if result.returncode != 0:
            # Recorded: the copy below is not what a user does.
            if INSTALLED.exists():
                shutil.rmtree(INSTALLED)
            run("ditto", f"/Volumes/{VOLUME}/{APP_NAME}", INSTALLED)
            copied["copied_by"] = "ditto, after Finder refused"
        osascript('tell application "Finder" to close every window')
        self.require(scene, copied["copied_by"] == "Finder", f"Finder did not copy the app: {copied['stderr']}")
        copied["quarantined"] = run(
            "xattr", "-p", "com.apple.quarantine", INSTALLED, check=False
        ).returncode == 0
        self.require(scene, INSTALLED.exists(), "nothing was installed")
        return copied

    def eject(self, scene: str) -> dict:
        result = run("hdiutil", "detach", f"/Volumes/{VOLUME}", check=False, timeout=120)
        self.require(scene, result.returncode == 0 and not Path(f"/Volumes/{VOLUME}").exists(),
                     f"the image did not eject: {result.stderr.strip()}")
        return {"status": result.returncode, "stderr": result.stderr.strip()}

    def gatekeeper(self, scene: str) -> dict:
        result = {"status_before": run("spctl", "--status", check=False).stdout.strip()}
        if "disabled" in result["status_before"]:
            enabled = run("sudo", "-n", "spctl", "--master-enable", check=False)
            self.enabled_gatekeeper = enabled.returncode == 0
            result["enable"] = {"status": enabled.returncode, "stderr": enabled.stderr.strip()}
        result["status"] = run("spctl", "--status", check=False).stdout.strip()
        assessment = run("spctl", "-a", "-vv", "-t", "exec", INSTALLED, check=False)
        result["assessment"] = {"status": assessment.returncode, "output": assessment.stderr.strip()}
        result["signature"] = run("codesign", "-dv", INSTALLED, check=False).stderr.strip()
        result["quarantine"] = run("xattr", "-p", "com.apple.quarantine", INSTALLED, check=False).stdout.strip()
        opened = self.launch(INSTALLED)
        alerts = []
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline and not alerts and not self.app_pids(INSTALLED):
            alerts = self.alert_windows()
            time.sleep(1)
        result["launched_while_quarantined"] = bool(self.app_pids(INSTALLED))
        result["alert_windows"] = alerts
        if not result["launched_while_quarantined"]:
            time.sleep(2)
            screen = self.output / "gatekeeper-screen.png"
            run("screencapture", "-x", screen, check=False)
            result["screen_text"] = self.recognize(screen) if screen.exists() else []
        if alerts:
            # The alert grows into place; take its settled frame.
            alerts = self.alert_windows() or alerts
            alert = max(alerts, key=lambda window: window["bounds"]["Width"] * window["bounds"]["Height"])
            result["alert_window"] = alert
            png = self.output / "gatekeeper-alert.png"
            run("screencapture", "-x", "-o", "-l", alert["window_id"], png, check=False)
            result["alert_text"] = self.recognize(png) if png.exists() else []
        if not result["launched_while_quarantined"]:
            result["alert_dismissed"] = self.dismiss_alert()
            self.require(scene, result["alert_dismissed"]["dismissed"], "Gatekeeper's alert did not close")
        result["open"] = self.launch_result(opened, 10)
        # The verdict is the requirement. Whether macOS then shows its alert
        # also depends on the machine: a test VM with System Integrity
        # Protection off started the rejected app without one.
        self.require(scene, assessment.returncode != 0 and "rejected" in result["assessment"]["output"],
                     f"Gatekeeper did not reject the unsigned app: {result['assessment']}")
        self.quit_app(INSTALLED)
        # Lets the app start, as System Settings' Open Anyway would; the
        # check does not click through System Settings.
        run("xattr", "-dr", "com.apple.quarantine", INSTALLED, check=False)
        return result

    def first_launch(self, scene: str, archives: Path, captures: bool) -> dict:
        result = {}
        opened = self.launch(INSTALLED)
        pids = self.wait(lambda: self.app_pids(INSTALLED), 30)
        self.require(scene, bool(pids), "the installed app did not start")
        if not pids:
            result["open"] = self.launch_result(opened, 5)
            result["quarantine"] = run("xattr", "-p", "com.apple.quarantine", INSTALLED,
                                       check=False).stdout.strip()
            result["assessment"] = run("spctl", "-a", "-vv", "-t", "exec", INSTALLED,
                                       check=False).stderr.strip()
            screen = self.output / f"{scene}-screen.png"
            run("screencapture", "-x", screen, check=False)
            result["screen_text"] = self.recognize(screen) if screen.exists() else []
            return result
        pid = pids[0]
        result["executable_architectures"] = run("lipo", "-archs", INSTALLED / EXECUTABLE, check=False).stdout.strip()
        time.sleep(3)
        if captures:
            result["capture_first_window"] = self.capture_window(pid, self.output / "installed-first-launch.png")
        archive = archives / "photos.zip"
        self.launch("-a", INSTALLED, archive)
        names = self.wait(
            lambda: [
                name for name in json.loads(
                    run(self.capture_helper, "--window-names", pid, check=False).stdout or "{}"
                ).get("names", []) if archive.name in name
            ],
            30,
        )
        result["opened_archive_window"] = names
        self.require(scene, bool(names), "no app window named the opened archive")
        if captures and names:
            time.sleep(2)
            result["capture_archive"] = self.capture_window(pid, self.output / "installed-archive-open.png")
        self.quit_app(INSTALLED)
        return result

    def cli(self, scene: str) -> dict:
        folder = self.work / "cli"
        bin_folder = folder / "bin"
        bin_folder.mkdir(parents=True)
        # The documented route: a link to the CLI inside the app.
        (bin_folder / "arcforge-cli").symlink_to(INSTALLED / "Contents/MacOS/arcforge-cli")
        env = {"PATH": str(bin_folder), "HOME": str(Path.home()), "TMPDIR": str(folder)}
        (folder / "note.txt").write_text("Created by the installed CLI.\n")
        steps = []

        def step(*arguments):
            result = run("arcforge-cli", *arguments, check=False, env=env, cwd=folder, timeout=120)
            steps.append({"arguments": list(arguments), "exit_code": result.returncode,
                          "stderr": result.stderr.strip()[:2000]})
            self.require(scene, result.returncode == 0, f"arcforge-cli {' '.join(arguments)} failed")
            return result

        # Started by name through PATH, as a shell does.
        run_name = shutil.which("arcforge-cli", path=env["PATH"])
        self.require(scene, run_name is not None, "the link is not found on PATH")
        version = step("--version")
        for archive, extra in (("created.zip", []), ("created.7z", ["--format", "7z"])):
            step("create", *extra, "--output", archive, "--json", "--", "note.txt")
            step("list", archive, "--json")
            step("test", archive, "--json")
            destination = f"out-{archive.replace('.', '-')}"
            step("extract", archive, "--output", destination, "--json")
            extracted = folder / destination / "note.txt"
            self.require(
                scene,
                extracted.exists() and extracted.read_bytes() == (folder / "note.txt").read_bytes(),
                f"{archive} did not extract the original bytes",
            )
        return {"version": version.stdout.strip(), "path": env["PATH"], "steps": steps}

    def compare_registrations(self, scene: str, before: dict, after: dict, installed: bool) -> dict:
        """Requirements for an installed app (installed=True) or for one that
        is gone, Trash emptied (installed=False)."""
        changes = {}
        for identifier, previous in before["types"].items():
            current = after["types"].get(identifier, {})
            if previous.get("default") != current.get("default"):
                changes[identifier] = {"before": previous.get("default"), "after": current.get("default")}
                # A default another app held must stay; a type without one
                # may get ArcForge as its only app.
                self.require(
                    scene,
                    previous.get("default") is None and installed,
                    f"the default app for {identifier} changed from {previous.get('default')} "
                    f"to {current.get('default')}",
                )
            arcforge = [path for path in current.get("handlers", []) if path.endswith(f"/{APP_NAME}")]
            if installed and current.get("known"):
                self.require(scene, arcforge == [str(INSTALLED)],
                             f"ArcForge is not offered once, from /Applications, for {identifier}: {arcforge}")
            if not installed:
                self.require(scene, not arcforge, f"ArcForge is still offered for {identifier}: {arcforge}")
        for name, previous in before["files"].items():
            current = after["files"].get(name, {})
            if previous.get("default") != current.get("default"):
                changes[name] = {"before": previous.get("default"), "after": current.get("default")}
                self.require(
                    scene,
                    previous.get("default") is None and installed,
                    f"the default app for {name} changed from {previous.get('default')} to {current.get('default')}",
                )
        paths = after["quick_look_paths"]
        if installed:
            self.require(
                scene,
                len(paths) == 1 and str(INSTALLED) in paths[0],
                f"Quick Look registers {paths}, not one extension from /Applications",
            )
        return changes

    def uninstall(self, scene: str, baseline: dict, fixtures: Path, archives: Path, digests: dict) -> dict:
        self.quit_app(INSTALLED)
        script = (
            f'tell application "Finder" to set trashed to delete (POSIX file "{INSTALLED}" as alias)\n'
            'return POSIX path of (trashed as alias)'
        )
        result = osascript(script, timeout=120)
        moved = {"moved_by": "Finder", "status": result.returncode, "stderr": result.stderr.strip()}
        trashed = result.stdout.strip().rstrip("/") if result.returncode == 0 else ""
        if result.returncode != 0:
            moved["moved_by"] = "NSFileManager trashItem, after Finder refused"
            moved["trash"] = self.query("trash", INSTALLED)
            trashed = (moved["trash"].get("trashed_to") or "").rstrip("/")
        moved["trashed_to"] = trashed
        self.require(scene, moved["moved_by"] == "Finder", f"Finder did not move the app to the Trash: {moved['stderr']}")
        self.require(scene, not INSTALLED.exists(), "the app is still in /Applications")
        self.require(scene, bool(trashed) and Path(trashed).exists(), "the app is not in the Trash")
        # While the app is in the Trash: recorded, not required, because the
        # user can still put it back.
        time.sleep(10)
        moved["registrations_in_trash"] = self.registrations(fixtures)
        # Emptying the Trash deletes it; Launch Services and pluginkit notice
        # that on their own.
        if trashed and Path(trashed).name.startswith("ArcForge") and "/.Trash/" in trashed:
            shutil.rmtree(trashed, ignore_errors=True)
        moved["trashed_copy_deleted"] = bool(trashed) and not Path(trashed).exists()
        after = self.wait(
            lambda: (lambda state: state if not state["quick_look_paths"] else None)(self.registrations(fixtures)),
            120, 10,
        ) or self.registrations(fixtures)
        moved["registrations"] = after
        moved["changes_from_baseline"] = self.compare_registrations(scene, baseline, after, installed=False)
        self.require(scene, not after["quick_look_paths"],
                     f"Quick Look still lists ArcForge's extension: {after['quick_look_paths']}")
        # A record of a deleted path offers nothing; Launch Services drops it
        # later. A record of a copy that still exists is a stale install.
        source = str(self.options.older_app.resolve()) if self.options.older_app else None
        existing = [path for path in after["launch_services_records"]
                    if path and Path(path).exists() and path != source]
        self.require(scene, not existing, f"Launch Services still records ArcForge at {existing}")
        moved["leftovers"] = {
            relative: (Path.home() / relative).exists() for relative in LEFTOVERS
        }
        moved["keychain_items"] = run(
            "security", "find-generic-password", "-s", KEYCHAIN_SERVICE, check=False
        ).returncode == 0
        unchanged = {name: file_digest(archives / name) == digest for name, digest in digests.items()}
        moved["archives_unchanged"] = unchanged
        self.require(scene, all(unchanged.values()), "the uninstall changed the user's archives")
        return moved

    def upgrade(self, scene: str, fixtures: Path, archives: Path) -> dict:
        result = {}
        older = self.options.older_app
        run("ditto", older, INSTALLED)
        result["older_tree_sha256"] = tree_digest(INSTALLED)
        SETTINGS.parent.mkdir(parents=True, exist_ok=True)
        SETTINGS.write_text(json.dumps({"schema_version": 1, "show_hidden_files": True, "folders_first": False}))
        self.launch(INSTALLED)
        started = self.wait(lambda: self.app_pids(INSTALLED), 30)
        self.require(scene, bool(started), "the older app did not start")
        time.sleep(3)
        self.quit_app(INSTALLED)
        result["older_registrations"] = self.registrations(fixtures)
        mounted = self.mount(self.options.dmg, scene, captures=False)
        result["mount"] = mounted
        result["copy"] = self.finder_copy(scene)
        result["eject"] = self.eject(scene)
        run("xattr", "-dr", "com.apple.quarantine", INSTALLED, check=False)
        result["installed_tree_sha256"] = tree_digest(INSTALLED)
        self.require(
            scene,
            result["installed_tree_sha256"] == mounted["app_tree_sha256"],
            "the upgraded app is not exactly the image's: an older file remained or one is missing",
        )
        self.launch(INSTALLED)
        started = self.wait(lambda: self.app_pids(INSTALLED), 30)
        self.require(scene, bool(started), "the upgraded app did not start")
        time.sleep(3)
        self.quit_app(INSTALLED)
        settings = json.loads(SETTINGS.read_text()) if SETTINGS.exists() else {}
        result["settings_after"] = settings
        self.require(
            scene,
            settings.get("show_hidden_files") is True and settings.get("folders_first") is False,
            "the upgrade lost the settings",
        )
        after = self.registrations(fixtures)
        result["registrations"] = after
        paths = after["quick_look_paths"]
        self.require(scene, len(paths) == 1 and str(INSTALLED) in paths[0],
                     f"after the upgrade Quick Look registers {paths}")
        return result

    def check(self) -> None:
        self.environment()
        info = plistlib.loads(run(
            "hdiutil", "imageinfo", "-plist", self.options.dmg
        ).stdout.encode())
        self.report["image"] = {"format": info.get("Format"), "properties": info.get("Properties")}
        # The types the app declares, from the image's own Info.plist.
        work_mount = self.work / "inspect"
        run("hdiutil", "attach", "-nobrowse", "-noautoopen", "-readonly", "-mountpoint", work_mount, self.options.dmg)
        try:
            plist = plistlib.loads((work_mount / APP_NAME / "Contents/Info.plist").read_bytes())
        finally:
            run("hdiutil", "detach", work_mount, check=False)
        self.types = plist["CFBundleDocumentTypes"][0]["LSItemContentTypes"]
        self.report["declared"] = {
            "types": self.types,
            "rank": plist["CFBundleDocumentTypes"][0]["LSHandlerRank"],
            "minimum_macos": plist.get("LSMinimumSystemVersion"),
        }
        fixtures = self.fixtures()
        archives = self.archives()
        digests = {path.name: file_digest(path) for path in archives.iterdir()}
        scenes = self.report["scenes"]
        baseline = self.registrations(fixtures)
        scenes["baseline"] = baseline
        self.require("baseline", not baseline["quick_look_paths"], "ArcForge was registered before the install")

        install = scenes["install"] = {}
        install["mount"] = self.mount(self.options.dmg, "install", captures=True)
        install["copy"] = self.finder_copy("install")
        install["eject"] = self.eject("install")
        install["installed_tree_sha256"] = tree_digest(INSTALLED)
        self.require("install", install["installed_tree_sha256"] == install["mount"]["app_tree_sha256"],
                     "the installed app differs from the image's")
        install["gatekeeper"] = self.gatekeeper("install")
        scenes["first_launch"] = self.first_launch("first_launch", archives, captures=True)
        scenes["cli"] = self.cli("cli")
        after = self.registrations(fixtures)
        scenes["registered"] = {
            "registrations": after,
            "changes_from_baseline": self.compare_registrations("registered", baseline, after, installed=True),
        }
        scenes["uninstall"] = self.uninstall("uninstall", baseline, fixtures, archives, digests)
        if self.options.older_app:
            scenes["upgrade"] = self.upgrade("upgrade", fixtures, archives)
            scenes["upgrade_uninstall"] = self.uninstall("upgrade_uninstall", baseline, fixtures, archives, digests)

    def cleanup(self) -> None:
        for process in self.launches:
            if process.poll() is None:
                process.kill()
        if self.enabled_gatekeeper:
            restored = run("sudo", "-n", "spctl", "--master-disable", check=False)
            self.report["gatekeeper_restored"] = {"status": restored.returncode, "stderr": restored.stderr.strip()}
        self.quit_app(INSTALLED)
        if Path(f"/Volumes/{VOLUME}").exists():
            run("hdiutil", "detach", "-force", f"/Volumes/{VOLUME}", check=False)
        if INSTALLED.exists():
            shutil.rmtree(INSTALLED, ignore_errors=True)
        for path in self.created:
            if path.is_dir():
                shutil.rmtree(path, ignore_errors=True)
            elif path.exists():
                path.unlink()
        if self.settings_before is None:
            if SETTINGS.exists():
                SETTINGS.unlink()
        else:
            SETTINGS.write_bytes(self.settings_before)
        shutil.rmtree(self.work, ignore_errors=True)


def disposable_mac(environment) -> bool:
    """A fresh GitHub-hosted runner, or a VM its owner marked disposable."""
    hosted = (environment.get("GITHUB_ACTIONS") == "true"
              and environment.get("RUNNER_ENVIRONMENT") == "github-hosted")
    return hosted or environment.get("ARCFORGE_DISPOSABLE_MAC") == "1"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dmg", required=True, type=Path, help="the development disk image")
    parser.add_argument("--older-app", type=Path, help="an older ArcForge.app to upgrade from")
    parser.add_argument("--output", required=True, type=Path, help="a new folder for report.json and captures")
    options = parser.parse_args()
    if not disposable_mac(os.environ):
        print("This check installs into /Applications and changes Launch Services and the appearance; "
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
    probe = Probe(options)
    try:
        probe.check()
    except (Failure, subprocess.TimeoutExpired, OSError, KeyError, ValueError) as error:
        probe.report["failures"].append(f"aborted: {error}")
    finally:
        probe.cleanup()
        (options.output / "report.json").write_text(json.dumps(probe.report, indent=2, sort_keys=True))
    for failure in probe.report["failures"]:
        print(f"FAILED {failure}", file=sys.stderr)
    print(f"Report: {options.output / 'report.json'}")
    return 1 if probe.report["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
