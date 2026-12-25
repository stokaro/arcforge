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
   dark appearance; ArcForge is dragged onto Applications in that window
   with the mouse, as a user does, and Finder copies it; the image is
   ejected;
3. first launch: Gatekeeper's verdict on the quarantined copy, and the
   alert macOS shows when it is opened, captured and read, then answered
   with Done. Gatekeeper is turned on first where it is off, as in a test
   VM; GitHub's runners have it on. Then the path the free edition's users
   take: System Settings, Privacy & Security, Open Anyway, the alert after
   it, and an administrator's name and password, each captured and read. The app must start, and start again without asking; the
   first window, and a ZIP opened with the app;
4. the CLI through a link in a private bin folder, with nothing else on
   PATH and outside any checkout: ZIP and 7z archives are created, listed,
   tested and extracted, and the extracted bytes compared;
5. registrations after install: every default that existed is unchanged.
   ArcForge is among the apps for each declared type unless macOS reserves
   installer packages for Installer. One Quick Look extension is registered
   from /Applications;
6. uninstall: Finder moves the app to the Trash, and the registrations
   are recorded while it is there; then the trashed copy is deleted, as
   emptying the Trash does, and the registrations must return to the
   baseline; what stays in ~/Library is listed; the user's archives are
   unchanged;
7. upgrade, with --older-app: the older app is installed and launched with
   a settings file, ArcForge is dragged onto Applications from the new
   image and Replace chosen in Finder's question, and the new app is
   opened. Where Finder's copy is quarantined, as a download is, the
   launch goes through Gatekeeper and Open Anyway again if macOS asks.
   The installed files must be exactly the image's, the settings kept, and
   one Quick Look extension registered, the new one. Then it is
   uninstalled again.

report.json and the PNG captures are written to --output. A capture macOS
refuses is recorded as unavailable with the reason. The exit status is
nonzero when a requirement of scenes 2 to 7 fails; the report names each.

Open Anyway asks for an administrator's name and password. macOS fills in
the name of the account the check runs as, and the check does not know
that account's password, so it sets a new random one first: with
sysadminctl -resetPasswordFor, or, if macOS refuses that or the prompt
rejects the result, with dscl's passwd. The password reaches those tools,
the helper that verifies it through Open Directory and the prompt only
through standard input or the environment, never a command line, and is
never written anywhere. The reset can leave the login keychain and the
account's SecureToken with the old password, which is why it is done only
on a disposable Mac. If the prompt accepts neither, the check presses
Cancel, records that administrator authentication was not exercised, and
removes the quarantine so that the later scenes still run.
When Open Anyway does not open the app, the check records the failure,
then removes the quarantine so that the later scenes still run.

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
import pwd
import secrets
import shutil
import signal
import string
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = Path(__file__).resolve().parent.parent
APP_NAME = "ArcForge.app"
APP_ID = "com.stokaro.arcforge"
EXTENSION_ID = "com.stokaro.arcforge.quicklook"
INSTALLER_PACKAGE_TYPE = "com.apple.installer-package-archive"
APPLE_INSTALLER = "/System/Library/CoreServices/Installer.app"
VOLUME = "ArcForge Unsigned"
INSTALLED = Path("/Applications") / APP_NAME
EXECUTABLE = "Contents/MacOS/arcforge"
SETTINGS = Path.home() / "Library/Application Support/ArcForge/settings.json"
# One file per extension whose type ArcForge declares.
EXTENSIONS = [
    "zip", "7z", "tar", "tar.gz", "tgz", "gz", "tar.bz2", "bz2", "tar.xz", "xz",
    "Z", "rar", "zst", "tzst", "lz4", "tlz4", "br", "lz", "lzma", "zz", "cpio", "cpgz", "xar", "pkg",
    "rpm", "deb",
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
# System Settings' Privacy & Security pane, where Open Anyway is.
SECURITY_PANE = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"
OPEN_ANYWAY = "Open Anyway"
# The buttons that confirm a password prompt, in the order tried.
CONFIRM_PASSWORD = ["Modify Settings", "OK", "Allow", "Unlock", "Continue"]
# The buttons of the alert after Open Anyway that open the app. Never Move
# to Trash.
CONFIRM_OPEN = ["Open Anyway", "Open"]


def accepted_types(plist):
    """Cover every document declaration, including packages before per-type icons."""
    types = []
    for declaration in plist["CFBundleDocumentTypes"]:
        if declaration["LSHandlerRank"] != "Alternate":
            raise Failure("ArcForge must not take over a default file handler")
        types.extend(declaration["LSItemContentTypes"])
    if not types or len(set(types)) != len(types):
        raise Failure("missing or duplicate content types")
    return types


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


def translocated(command: str) -> bool:
    """Whether a process's command line runs ArcForge from App
    Translocation's random read-only folder."""
    return "/AppTranslocation/" in command and re.search(
        re.escape(f"/{APP_NAME}/{EXECUTABLE}") + r"(\s|$)", command) is not None


def new_password() -> str:
    """A random password for the account the check runs as: letters and
    digits only, so that no tool reads it as an option or splits it."""
    alphabet = string.ascii_letters + string.digits
    return "".join(secrets.choice(alphabet) for _ in range(24))


def strays(home: Path) -> list:
    """Copies of the app in the folders a drag that missed Applications can
    drop it in."""
    return [home / folder / APP_NAME for folder in ("Desktop", "Documents", "Downloads")
            if (home / folder / APP_NAME).exists()]


def confirm_button(buttons: list, allowed: list) -> str | None:
    """The first allowed button the window has. Anything else, Move to
    Trash above all, is never pressed."""
    return next((title for title in allowed if title in buttons), None)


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
        self.hosted = os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
        # The password the check set on its own account for Open Anyway's
        # prompt, the reset methods tried, and why authentication was not
        # exercised, if it was not.
        self.password = None
        self.resets_tried = []
        self.no_authentication = None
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
        try:
            result = run(self.helper, *arguments, check=False, timeout=60)
        except subprocess.TimeoutExpired:
            return {"status": "timed out", "command": arguments[0]}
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

    def app_processes(self, app: Path) -> dict:
        """The app's processes and their executables. For the installed app
        that includes a copy macOS runs translocated, from a random
        read-only folder, as it may for a quarantined app."""
        listing = run("ps", "-axo", "pid=,command=").stdout
        executable = str(app / EXECUTABLE)
        found = {}
        for line in listing.splitlines():
            fields = line.split(None, 1)
            if len(fields) != 2:
                continue
            command = fields[1]
            if command == executable or command.startswith(executable + " "):
                found[int(fields[0])] = executable
            elif app == INSTALLED and translocated(command):
                found[int(fields[0])] = command.split(f"/{EXECUTABLE}", 1)[0] + f"/{EXECUTABLE}"
        return found

    def app_pids(self, app: Path) -> list:
        return sorted(self.app_processes(app))

    def app_window(self) -> bool:
        """Whether the installed app shows a window. Its process exists
        while macOS still asks about it, so the process alone does not say
        that it runs."""
        pids = self.app_pids(INSTALLED)
        return bool(pids) and any(window.get("layer") == 0
                                  for window in self.query("windows", *pids).get("windows", []))

    def open_installed(self, scene: str) -> dict:
        """Open the installed app, which macOS must not ask about any more.
        An alert it shows anyway is recorded and answered with Done."""
        leftover = self.alert_windows()
        if leftover:
            # An earlier step left it; it is not this launch's answer.
            result = {"leftover_alerts": leftover, "leftover_dismissed": self.dismiss_alert()}
        else:
            result = {}
        before = {window["window_id"] for window in self.alert_windows()}

        def new_alerts() -> list:
            return [window for window in self.alert_windows() if window["window_id"] not in before]

        result["open"] = self.launch(INSTALLED)
        self.wait(lambda: self.app_window() or new_alerts(), 30)
        result["alert_windows"] = new_alerts()
        if result["alert_windows"]:
            self.require(scene, False, "macOS asked again after Open Anyway")
            result["alert_accessibility"] = self.accessibility(result["alert_windows"][0]["pid"])
            result["alert_dismissed"] = self.dismiss_alert()
        result["started"] = self.app_window()
        result["executables"] = sorted(set(self.app_processes(INSTALLED).values()))
        self.require(scene, not any("/AppTranslocation/" in path for path in result["executables"]),
                     f"macOS ran the app translocated: {result['executables']}")
        return result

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

    def processes(self, name: str) -> list:
        return [int(pid) for pid in run("pgrep", "-x", name, check=False).stdout.split()]

    def screen_windows(self) -> list:
        """Every on-screen window, of any process, at any layer."""
        return [window for window in self.query("windows").get("windows", [])
                if window.get("window_id") is not None]

    def accessibility(self, pid: int) -> dict:
        """The Accessibility text of a process's windows: each title,
        description and value once, in order, and the buttons."""
        dump = self.query("ui", pid)
        elements = dump.get("elements", [])
        texts = []
        for element in elements:
            for key in ("title", "description", "value"):
                value = element.get(key)
                if isinstance(value, str) and value and value not in texts:
                    texts.append(value)
        return {
            "trusted": dump.get("trusted"),
            "texts": texts,
            "buttons": [element.get("title") or element.get("description") or ""
                        for element in elements if element.get("role") == "AXButton"],
            "password_field": any("AXSecureTextField" in (element.get("role"), element.get("subrole"))
                                  for element in elements),
        }

    def record_window(self, window: dict, png: Path) -> dict:
        """One window, captured by ID, with the text read from the capture."""
        run("screencapture", "-x", "-o", "-l", window["window_id"], png, check=False)
        captured = png.exists()
        return {"window": window, "capture": png.name if captured else None,
                "capture_text": self.recognize(png) if captured else []}

    def record_screen(self, png: Path) -> dict:
        run("screencapture", "-x", png, check=False)
        captured = png.exists()
        return {"capture": png.name if captured else None,
                "capture_text": self.recognize(png) if captured else []}

    def press(self, pid: int, title: str, process: str) -> dict:
        """Press a button through Accessibility, or through System Events
        where this helper is not trusted."""
        pressed = self.query("press", pid, title)
        if pressed.get("status") == "pressed" or pressed.get("trusted", True):
            return pressed
        clicked = osascript(f'''
tell application "System Events" to tell process "{process}"
    repeat with candidate in (entire contents of every window)
        try
            if role of candidate is "AXButton" and (name of candidate is "{title}" or description of candidate is "{title}") then
                click candidate
                return "pressed"
            end if
        end try
    end repeat
end tell
return "absent"''', timeout=120)
        return {"status": clicked.stdout.strip() or "failed", "by": "System Events",
                "stderr": clicked.stderr.strip()}

    def secret_run(self, *arguments, timeout=60, env=None, stdin=None) -> subprocess.CompletedProcess | None:
        """Run a command whose environment or standard input holds a
        password. Without a terminal of its own, a tool that prompts for a
        password reads it from standard input. A timeout's message would
        repeat the arguments, so it is reduced to None."""
        try:
            return subprocess.run([str(argument) for argument in arguments], env=env, input=stdin,
                                  start_new_session=stdin is not None,
                                  capture_output=True, text=True, timeout=timeout, check=False)
        except subprocess.TimeoutExpired:
            return None

    def verify_password(self, user: str, password: str) -> bool:
        checked = self.secret_run(self.helper, "verify-password", user,
                                  env={**os.environ, "ARCFORGE_PROMPT_PASSWORD": password})
        try:
            return checked is not None and json.loads(checked.stdout).get("status") == "verified"
        except ValueError:
            return False

    def reset_password(self) -> bool:
        """Set a new random password on the account the check runs as, with
        the next method not tried yet. True once Open Directory accepts it."""
        user = pwd.getpwuid(os.getuid()).pw_name
        record = self.report.setdefault("password_reset", {"user": user, "attempts": []})
        if not disposable_mac(os.environ):
            # main() already refuses; the password is never reset elsewhere.
            record["refused"] = "not a disposable Mac"
            return False
        for method in ("sysadminctl", "dscl"):
            if method in self.resets_tried:
                continue
            self.resets_tried.append(method)
            password = new_password()
            if method == "sysadminctl":
                # "-" makes sysadminctl prompt for the password.
                command = ["sudo", "-n", "sysadminctl", "-resetPasswordFor", user, "-newPassword", "-"]
                stdin = f"{password}\n{password}\n"
            else:
                # dscl reads interactive commands from standard input.
                command = ["sudo", "-n", "dscl", "-q", "."]
                stdin = f"passwd /Users/{user} {password}\n"
            done = self.secret_run(*command, stdin=stdin, timeout=120)
            attempt = {"method": method, "command": " ".join(command)}
            if done is None:
                attempt["status"] = "timed out"
            else:
                attempt["status"] = done.returncode
                attempt["output"] = (done.stdout + done.stderr).replace(password, "[password]").strip()[-800:]
            attempt["verified"] = self.verify_password(user, password)
            record["attempts"].append(attempt)
            if attempt["verified"]:
                record["method"] = method
                self.password = password
                return True
        return False

    def answer_prompt(self, scene: str, pid: int, owner: str | None, text: dict, prefix: str) -> dict:
        """Fill in the administrator prompt and confirm it. If macOS rejects
        the password set one way, set it the other way and try again; if
        it accepts none, press Cancel and record that authentication was
        not exercised."""
        user = pwd.getpwuid(os.getuid()).pw_name
        result = {"tries": []}
        confirm = confirm_button(text["buttons"], CONFIRM_PASSWORD)
        result["confirm"] = confirm
        if not confirm:
            self.require(scene, False, f"the password prompt has no button to confirm it: {text['buttons']}")
            result["cancel"] = self.press(pid, "Cancel", owner or "coreautha")
            result["outcome"] = "failed"
            return result
        while self.no_authentication is None and (self.password is not None or self.reset_password()):
            attempt = {"method": self.report["password_reset"].get("method")}
            result["tries"].append(attempt)
            attempt["filled"] = self.fill_prompt(pid, user, self.password)
            if attempt["filled"].get("status") != "filled":
                self.require(scene, False, f"the password prompt could not be filled in: {attempt['filled']}")
                result["cancel"] = self.press(pid, "Cancel", owner or "coreautha")
                result["outcome"] = "failed"
                return result
            attempt["pressed"] = self.press(pid, confirm, owner or "coreautha")
            attempt["accepted"] = bool(self.wait(lambda: not self.accessibility(pid)["password_field"], 10))
            if attempt["accepted"]:
                result["outcome"] = "accepted"
                return result
            # macOS kept the prompt open: it rejected this password.
            self.password = None
        if self.no_authentication is None:
            methods = ", ".join(self.resets_tried) or "none"
            self.no_authentication = (f"the prompt accepted no reset password (methods: {methods})"
                                      if result["tries"] else f"the password could not be reset (methods: {methods})")
            self.report.setdefault("limits", []).append(
                f"administrator authentication not exercised: {self.no_authentication}")
        result["rejected"] = self.record_screen(self.output / f"{prefix}-password-rejected.png")
        result["cancel"] = self.press(pid, "Cancel", owner or "coreautha")
        result["outcome"] = "not exercised"
        result["reason"] = self.no_authentication
        return result

    def fill_prompt(self, pid: int, name: str, password: str) -> dict:
        """Put the name and the password into the prompt through
        Accessibility. They go to the helper in its environment, not on
        its command line."""
        filled = self.secret_run(self.helper, "credentials", pid, env={
            **os.environ, "ARCFORGE_PROMPT_USER": name, "ARCFORGE_PROMPT_PASSWORD": password})
        if filled is None:
            return {"status": "timed out"}
        try:
            return json.loads(filled.stdout)
        except ValueError:
            return {"status": "failed", "reason": filled.stderr.strip()}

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
            # An Intel Mac runs x86_64 code too, without Rosetta 2.
            "rosetta": platform.machine() == "arm64"
            and run("/usr/bin/arch", "-x86_64", "/usr/bin/true", check=False).returncode == 0,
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
        # The mount point exists, and refuses access, a moment before the
        # volume is mounted on it.
        mounted = self.wait(lambda: os.path.ismount(volume), 180)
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

    def finder_copy(self, scene: str, digest: str, prefix: str) -> dict:
        """Drag ArcForge onto Applications in the image's window, as the
        window asks, and choose Replace where Finder asks first. Finder
        marks such a copy so that macOS does not translocate it; a copy
        made otherwise may be."""
        replacing = INSTALLED.exists()
        covering = self.alert_windows()
        if covering:
            # An alert left from an earlier failure would take the drag.
            self.require(scene, False, f"an alert covered the image's window: {covering}")
            self.dismiss_alert()
        osascript('tell application "Finder" to activate')
        time.sleep(1)
        finder = self.finder_pid()
        bounds = self.query("window", finder, VOLUME).get("bounds") or {}
        icons = self.icons(finder, bounds)
        copied = {"copied_by": "Finder drag", "icons": icons, "replacing": replacing}
        if set(icons) == {"ArcForge", "Applications"}:
            start, end = icons["ArcForge"], icons["Applications"]
            # Kept only if the drag misses: the screen it started from and
            # the one it left, and what was mounted.
            shots = [self.output / f"{prefix}-drag-{moment}.png" for moment in ("before", "after")]
            elsewhere = strays(Path.home())
            windows = self.screen_windows()
            run("screencapture", "-x", shots[0], check=False)
            copied["drag"] = self.query("drag", finder, VOLUME, start["x"], start["y"], end["x"], end["y"])
            run("screencapture", "-x", shots[1], check=False)
            released = copied["drag"].get("status") == "dragged"
            if released and replacing:
                copied["replace"] = self.replace_dialog(finder, prefix)
            copied["complete"] = released and bool(self.wait(lambda: self.copy_complete(digest), 180, interval=3))
            if copied["complete"]:
                for shot in shots:
                    shot.unlink(missing_ok=True)
            else:
                dropped = [path for path in strays(Path.home()) if path not in elsewhere]
                copied["missed"] = {
                    "dropped_to": [str(path) for path in dropped],
                    "captures": [shot.name for shot in shots if shot.exists()],
                    "windows_before": windows,
                    "volumes": sorted(entry.name for entry in Path("/Volumes").iterdir()),
                }
                # This check's own drop. Launch Services would offer it
                # beside the installed app in every later scene.
                for path in dropped:
                    shutil.rmtree(path)
        else:
            copied["complete"] = False
        if not copied["complete"]:
            # Recorded: what follows is not what a user does.
            result = osascript(
                'tell application "Finder" to duplicate '
                f'(POSIX file "/Volumes/{VOLUME}/{APP_NAME}" as alias) '
                'to (POSIX file "/Applications" as alias) with replacing', timeout=600)
            copied["copied_by"] = "Finder scripting, after the drag missed Applications"
            copied["scripting"] = {"status": result.returncode, "stderr": result.stderr.strip()}
            if result.returncode != 0:
                if INSTALLED.exists():
                    shutil.rmtree(INSTALLED)
                run("ditto", f"/Volumes/{VOLUME}/{APP_NAME}", INSTALLED)
                copied["copied_by"] = "ditto, after Finder refused"
        osascript('tell application "Finder" to close every window')
        self.require(scene, copied["copied_by"] == "Finder drag",
                     f"dragging ArcForge onto Applications did not copy it: icons {icons}, "
                     f"drag {copied.get('drag')}, dropped to {copied.get('missed', {}).get('dropped_to')}")
        copied["quarantine"] = run("xattr", "-p", "com.apple.quarantine", INSTALLED, check=False).stdout.strip()
        copied["quarantined"] = bool(copied["quarantine"])
        self.require(scene, INSTALLED.exists(), "nothing was installed")
        return copied

    def icons(self, finder: int, bounds: dict) -> dict:
        """The screen centers of the app's and Applications' icons in the
        image's window."""
        found = {}
        for element in self.query("ui", finder).get("elements", []):
            frame = element.get("frame")
            title = element.get("title")
            if element.get("role") != "AXImage" or title not in ("ArcForge", "Applications") or not frame:
                continue
            x, y = frame["x"] + frame["width"] / 2, frame["y"] + frame["height"] / 2
            if bounds and bounds["X"] <= x <= bounds["X"] + bounds["Width"] and bounds["Y"] <= y <= bounds["Y"] + bounds["Height"]:
                found[title] = {"x": round(x), "y": round(y)}
        return found

    def replace_dialog(self, finder: int, prefix: str) -> dict:
        """Finder's question before it replaces the installed app."""
        before = {window["window_id"] for window in self.screen_windows()}
        asked = self.wait(lambda: "Replace" in self.accessibility(finder)["buttons"], 30)
        result = {"asked": bool(asked)}
        if not asked:
            return result
        time.sleep(1)
        result["accessibility"] = self.accessibility(finder)
        new = [window for window in self.screen_windows()
               if window["window_id"] not in before and window["pid"] == finder]
        if new:
            result.update(self.record_window(new[0], self.output / f"{prefix}-replace.png"))
        else:
            result.update(self.record_screen(self.output / f"{prefix}-replace.png"))
        result["pressed"] = self.press(finder, "Replace", "Finder")
        return result

    def copy_complete(self, digest: str) -> bool:
        try:
            return INSTALLED.exists() and tree_digest(INSTALLED) == digest
        except (Failure, OSError):
            return False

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
        # The verdict is the requirement. Whether macOS then shows its alert
        # also depends on the machine: a test VM with System Integrity
        # Protection off starts the rejected app without one.
        self.require(scene, assessment.returncode != 0 and "rejected" in result["assessment"]["output"],
                     f"Gatekeeper did not reject the unsigned app: {result['assessment']}")
        result.update(self.refused_launch(scene, "gatekeeper"))
        if self.hosted:
            self.require(scene, bool(result["alert_windows"]), "Gatekeeper's alert did not appear")
        result["open_anyway"] = self.allow(scene, "open-anyway", result)
        return result

    def refused_launch(self, scene: str, prefix: str) -> dict:
        """Open the quarantined app as a user does, and answer Gatekeeper's
        alert with Done."""
        result = {"quarantine": run("xattr", "-p", "com.apple.quarantine", INSTALLED, check=False).stdout.strip()}
        opened = self.launch(INSTALLED)
        alerts = []
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline and not alerts and not self.app_window():
            alerts = self.alert_windows()
            time.sleep(1)
        result["launched_while_quarantined"] = not alerts and self.app_window()
        result["alert_windows"] = alerts
        if not result["launched_while_quarantined"]:
            time.sleep(2)
            screen = self.output / f"{prefix}-screen.png"
            run("screencapture", "-x", screen, check=False)
            result["screen_text"] = self.recognize(screen) if screen.exists() else []
        if alerts:
            # The alert grows into place; take its settled frame.
            alerts = self.alert_windows() or alerts
            alert = max(alerts, key=lambda window: window["bounds"]["Width"] * window["bounds"]["Height"])
            result["alert_window"] = alert
            pid = alert["pid"]
            result["alert_accessibility"] = self.accessibility(pid)
            png = self.output / f"{prefix}-alert.png"
            run("screencapture", "-x", "-o", "-l", alert["window_id"], png, check=False)
            result["alert_text"] = self.recognize(png) if png.exists() else []
        if not result["launched_while_quarantined"]:
            result["alert_dismissed"] = self.dismiss_alert()
            self.require(scene, result["alert_dismissed"]["dismissed"], "Gatekeeper's alert did not close")
        result["open"] = self.launch_result(opened, 10)
        return result

    def allow(self, scene: str, prefix: str, refused: dict) -> dict:
        """Open Anyway after a refusal. Where it fails, or the prompt cannot
        be answered, that is recorded and the quarantine removed, so the
        later scenes still run."""
        if refused["launched_while_quarantined"]:
            self.quit_app(INSTALLED)
            return {"skipped": "macOS started the app without asking"}
        result = self.open_anyway(scene, prefix)
        if not result.get("launched"):
            run("xattr", "-dr", "com.apple.quarantine", INSTALLED, check=False)
            result["fallback"] = ("the quarantine was removed: administrator authentication was not exercised"
                                  if result.get("authentication") == "not exercised"
                                  else "the quarantine was removed after Open Anyway failed")
        self.quit_app(INSTALLED)
        return result

    def open_anyway(self, scene: str, prefix: str) -> dict:
        """What the user does after Done: System Settings, Privacy &
        Security, Open Anyway, the alert after it, and an administrator's
        name and password. Each window is captured and its text read
        through Accessibility and from the capture."""
        result = {"steps": []}
        steps = result["steps"]
        started = time.monotonic()

        def step(kind: str, **fields) -> dict:
            entry = {"step": kind, "seconds": round(time.monotonic() - started, 1), **fields}
            steps.append(entry)
            return entry

        before = {window["window_id"] for window in self.screen_windows()}
        opened = run("open", SECURITY_PANE, check=False)
        result["settings_url"] = {"url": SECURITY_PANE, "status": opened.returncode, "stderr": opened.stderr.strip()}
        settings = self.wait(lambda: self.processes("System Settings"), 30)
        if not settings:
            self.require(scene, False, "System Settings did not open")
            return result
        pid = settings[0]
        shown = self.wait(lambda: self.query("show", pid, OPEN_ANYWAY).get("status") == "shown", 30)
        time.sleep(2)
        windows = [window for window in self.query("windows", pid).get("windows", []) if window.get("layer") == 0]
        pane = step("settings", accessibility=self.accessibility(pid), shown=bool(shown))
        if windows:
            largest = max(windows, key=lambda window: window["bounds"]["Width"] * window["bounds"]["Height"])
            pane.update(self.record_window(largest, self.output / f"{prefix}-settings.png"))
        else:
            pane.update(self.record_screen(self.output / f"{prefix}-settings.png"))
        if not shown:
            self.require(scene, False, f"Privacy & Security showed no {OPEN_ANYWAY} button: {pane['accessibility']['buttons']}")
            self.close_settings()
            return result
        step("press", button=OPEN_ANYWAY, result=self.press(pid, OPEN_ANYWAY, "System Settings"))

        answered_password = answered_alert = launched_again = False
        quiet_since = time.monotonic()
        deadline = time.monotonic() + 150
        while time.monotonic() < deadline and not self.app_window():
            time.sleep(1)
            current = self.screen_windows()
            new = [window for window in current if window["window_id"] not in before]
            # The prompt for the password: a new window of another process,
            # or a sheet on System Settings' window.
            prompt = None
            for candidate in sorted({window["pid"] for window in new} | {pid}):
                if candidate in self.app_pids(INSTALLED):
                    continue
                text = self.accessibility(candidate)
                if text["password_field"]:
                    prompt = (candidate, text)
                    break
            if prompt and not answered_password:
                prompt_pid, text = prompt
                owner = next((window["owner"] for window in current if window["pid"] == prompt_pid), None)
                entry = step("password prompt", owner=owner, accessibility=text)
                entry["screen"] = self.record_screen(self.output / f"{prefix}-password-screen.png")
                own = [window for window in new if window["pid"] == prompt_pid]
                if own:
                    entry.update(self.record_window(own[0], self.output / f"{prefix}-password.png"))
                answered_password = True
                entry["answer"] = self.answer_prompt(scene, prompt_pid, owner, text, prefix)
                if entry["answer"]["outcome"] != "accepted":
                    result["authentication"] = entry["answer"]["outcome"]
                    break
                quiet_since = time.monotonic()
                continue
            alerts = [window for window in new if window.get("owner") == "CoreServicesUIAgent"]
            if alerts and not answered_alert:
                alert = max(alerts, key=lambda window: window["bounds"]["Width"] * window["bounds"]["Height"])
                time.sleep(1)
                text = self.accessibility(alert["pid"])
                for _ in range(5):
                    # A window that is still being laid out may not list
                    # its buttons yet.
                    if confirm_button(text["buttons"], CONFIRM_OPEN):
                        break
                    time.sleep(1)
                    text = self.accessibility(alert["pid"])
                entry = step("alert", accessibility=text)
                entry.update(self.record_window(alert, self.output / f"{prefix}-alert.png"))
                confirm = confirm_button(text["buttons"], CONFIRM_OPEN)
                entry["confirm"] = confirm
                if not confirm:
                    self.require(scene, False, f"the alert after {OPEN_ANYWAY} offers no way to open: {text['buttons']}")
                    break
                entry["pressed"] = self.press(alert["pid"], confirm, "CoreServicesUIAgent")
                answered_alert = True
                quiet_since = time.monotonic()
                continue
            if not launched_again and time.monotonic() - quiet_since > 20:
                # Nothing happened: the user opens the app again.
                step("open again")
                self.launch(INSTALLED)
                launched_again = True
                quiet_since = time.monotonic()
        result["password_asked"] = answered_password
        result["alert_after"] = answered_alert
        result["opened_again"] = launched_again
        result["launched"] = bool(self.wait(self.app_window, 15))
        if result["launched"]:
            processes = self.app_processes(INSTALLED)
            step("launched", executables=sorted(set(processes.values())))
            result["translocated"] = any("/AppTranslocation/" in path for path in processes.values())
            # Finder marks a dragged copy so that macOS runs it in place.
            self.require(scene, not result["translocated"], f"macOS ran the app translocated: {processes}")
        elif result.get("authentication") != "not exercised":
            step("failed", screen=self.record_screen(self.output / f"{prefix}-failed.png"))
        if result.get("authentication") != "not exercised":
            self.require(scene, result["launched"], f"{OPEN_ANYWAY} did not open the app")
        result["left_on_screen"] = self.clear_prompts()
        if result["launched"]:
            self.require(scene, not result["left_on_screen"],
                         f"a window of macOS stayed open after the app started: {result['left_on_screen']}")
        result["quarantine_after"] = run("xattr", "-p", "com.apple.quarantine", INSTALLED, check=False).stdout.strip()
        result["assessment_after"] = run("spctl", "-a", "-vv", "-t", "exec", INSTALLED, check=False).stderr.strip()
        self.close_settings()
        return result

    def clear_prompts(self) -> list:
        """Record and close what is still asking: Gatekeeper's alerts with
        Done, an administrator prompt with Cancel. Nothing else is
        pressed."""
        left = []
        if self.alert_windows():
            left.append({"alert": self.accessibility(self.alert_windows()[0]["pid"]),
                         "dismissed": self.dismiss_alert()})
        for prompt_pid in self.processes("coreautha"):
            text = self.accessibility(prompt_pid)
            if text["password_field"]:
                left.append({"prompt": text, "cancel": self.press(prompt_pid, "Cancel", "coreautha")})
        return left

    def close_settings(self) -> None:
        for pid in self.processes("System Settings"):
            subprocess.run(["kill", "-TERM", str(pid)], check=False)

    def first_launch(self, scene: str, archives: Path, captures: bool) -> dict:
        opened = self.open_installed(scene)
        result = {key: value for key, value in opened.items() if key != "open"}
        pids = self.app_pids(INSTALLED) if opened["started"] else []
        self.require(scene, bool(pids), "the installed app did not start")
        if not pids:
            result["open"] = self.launch_result(opened["open"], 5)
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
        (bin_folder / "afc").symlink_to(INSTALLED / "Contents/MacOS/afc")
        env = {"PATH": str(bin_folder), "HOME": str(Path.home()), "TMPDIR": str(folder)}
        (folder / "note.txt").write_text("Created by the installed CLI.\n")
        steps = []

        def step(*arguments):
            result = run("afc", *arguments, check=False, env=env, cwd=folder, timeout=120)
            steps.append({"arguments": list(arguments), "exit_code": result.returncode,
                          "stderr": result.stderr.strip()[:2000]})
            self.require(scene, result.returncode == 0, f"afc {' '.join(arguments)} failed")
            return result

        # Started by name through PATH, as a shell does.
        run_name = shutil.which("afc", path=env["PATH"])
        self.require(scene, run_name is not None, "the link is not found on PATH")
        version = step("--version")
        for archive in ("created.zip", "created.7z"):
            step("create", "--json", "--", archive, "note.txt")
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
                # Recent macOS releases reserve installer packages for Installer.
                # Recognize its exact response before and after the install.
                installer_only = (
                    identifier == INSTALLER_PACKAGE_TYPE
                    and previous.get("default") == current.get("default") == APPLE_INSTALLER
                    and previous.get("handlers") == current.get("handlers") == [APPLE_INSTALLER]
                )
                self.require(scene, installer_only or arcforge == [str(INSTALLED)],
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
        result["copy"] = self.finder_copy(scene, mounted["app_tree_sha256"], "upgrade")
        result["eject"] = self.eject(scene)
        if result["copy"]["quarantined"]:
            # A downloaded update: macOS may ask again.
            refused = self.refused_launch(scene, "upgrade-gatekeeper")
            result["gatekeeper"] = refused
            result["asked_again"] = bool(refused["alert_windows"])
            result["open_anyway"] = self.allow(scene, "upgrade-open-anyway", refused)
        result["installed_tree_sha256"] = tree_digest(INSTALLED)
        self.require(
            scene,
            result["installed_tree_sha256"] == mounted["app_tree_sha256"],
            "the upgraded app is not exactly the image's: an older file remained or one is missing",
        )
        opened = self.open_installed(scene)
        result["launch"] = {key: value for key, value in opened.items() if key != "open"}
        self.require(scene, opened["started"], "the upgraded app did not start")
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
        self.types = accepted_types(plist)
        self.report["declared"] = {
            "types": self.types,
            "rank": "Alternate",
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
        install["copy"] = self.finder_copy("install", install["mount"]["app_tree_sha256"], "install")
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
        self.close_settings()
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

    def terminated(signum, frame):
        raise SystemExit(128 + signum)

    # A job that hits its time limit gets SIGTERM; clean up all the same.
    signal.signal(signal.SIGTERM, terminated)
    try:
        probe.check()
    except Exception as error:
        probe.report["failures"].append(f"aborted: {error!r}")
    except BaseException as error:
        probe.report["failures"].append(f"aborted: {error!r}")
        raise
    finally:
        try:
            probe.cleanup()
        except Exception as error:
            probe.report["failures"].append(f"cleanup aborted: {error!r}")
        finally:
            (options.output / "report.json").write_text(json.dumps(probe.report, indent=2, sort_keys=True))
    for limit in probe.report.get("limits", []):
        print(f"NOT TESTED {limit}", file=sys.stderr)
    for failure in probe.report["failures"]:
        print(f"FAILED {failure}", file=sys.stderr)
    print(f"Report: {options.output / 'report.json'}")
    return 1 if probe.report["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
