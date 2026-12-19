#!/usr/bin/env python3
"""Follow the Quick Look manual test (#666) the way a user does, on a disposable Mac.

Run only in a disposable test VM started with ARCFORGE_DISPOSABLE_MAC=1. The
script downloads the disk image with Safari, installs ArcForge into
/Applications with a mouse drag in Finder, opens it with Control-click >
Open, turns its Quick Look extension off and on in System Preferences
(macOS 12 and earlier) or System Settings (macOS 13 and 14), installs it
again, moves it to the Trash and empties the Trash. It refuses to run
anywhere else, and on macOS 15 and later, where
scripts/check_macos_quicklook_lifecycle.py covers the same ground.

The steps are those of issue #666, with its file names:

1. `sw_vers`, `uname -m` and every Quick Look extension (baseline.txt);
2. Safari downloads a ZIP of the image, as GitHub's artifact download
   is one, from a web server this script runs on 127.0.0.1, and opens it
   ("Open safe files after downloading" is on by default); the image
   then carries Safari's quarantine. The image is opened, ArcForge is
   dragged onto Applications in its window, and the image is ejected;
3. before ArcForge is opened: the registration, and Space on sample.tar
   in Finder;
4. Control-click > Open on ArcForge in /Applications (the context menu
   through Accessibility's AXShowMenu), Open in the alert, then Quit;
5. the registration, the seal, Space on sample.tar and the log command;
6. the extension is switched off in the Extensions list, then the
   registration, Space and the log command. macOS 13 shows the check box
   clear at the default election while Quick Look uses the extension, so
   there it is selected and then cleared, as a user has to;
7. switched on again in the same place, and the same records;
8. the image is opened again, ArcForge dragged onto Applications and
   Replace chosen; the registration before ArcForge is opened; then
   Control-click > Open once more, Quit, the registration, Space;
9. Finder moves ArcForge to the Trash and empties it; the registration,
   every extension (after.txt), `diff baseline.txt after.txt`, Space;
10. install and Control-click > Open once more, the registration (does the
    choice of step 7 remain?), and the uninstall of step 9.

Each step writes its command output as `step-NN-NAME.txt` (the command
first, then what it printed) and its captures as `step-NN-NAME.png` to
--output, with the home folder written as ~. summary.json records, per
step, what was observed beside what the issue expects, and the exit
status is nonzero when an expectation is not met. A capture macOS refuses
is recorded as unavailable.

Python 3.8 or later (macOS 12 has 3.8.9); no third-party modules. Needs
the Command Line Tools for `swiftc`.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_macos_dmg_install as install  # noqa: E402
from check_macos_dmg_install import Failure, osascript, run  # noqa: E402
from check_macos_quicklook_lifecycle import legacy_settings_route, select_list_row  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
APP_NAME = install.APP_NAME
INSTALLED = install.INSTALLED
VOLUME = install.VOLUME
EXTENSION_ID = install.EXTENSION_ID
APPEX_PATH = str(INSTALLED / "Contents/PlugIns/ArcForgeQuickLook.appex")
TEST_FOLDER = Path.home() / "Desktop/ql-test"
SAMPLE = TEST_FOLDER / "sample.tar"
# The issue's commands.
REGISTRATION = ["pluginkit", "-m", "-A", "-D", "-v", "-i", EXTENSION_ID]
ALL_EXTENSIONS = ["pluginkit", "-m", "-A", "-D", "-v", "-p", "com.apple.quicklook.preview"]
LOG = ["/usr/bin/log", "show", "--last", "2m", "--style", "compact", "--predicate",
       'eventMessage CONTAINS "ArcForge Quick Look:"']
SEAL = ["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(INSTALLED)]
LOG_TIME = re.compile(r"^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d+)")
SHOWING = re.compile(r"\sarcforge-quicklook\[\d+:[0-9a-f]+\] ArcForge Quick Look: showing request")
ELECTION_MARKS = "+-=!"


def parse_registration(text: str) -> list:
    """The entries of `pluginkit -m -A -D -v -i ID`: a mark (`+` on, `-`
    off, empty for the default), the identifier, the version and the
    path, which is the last tab-separated field."""
    entries = []
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("(") or "(" not in stripped:
            continue
        mark = line[0] if line[:1] in ELECTION_MARKS else ""
        head = stripped.lstrip(ELECTION_MARKS).strip()
        identifier, _, rest = head.partition("(")
        version = rest.split(")", 1)[0]
        fields = [field.strip() for field in line.split("\t") if field.strip()]
        entries.append({"mark": mark, "id": identifier.strip(), "version": version,
                        "path": fields[-1] if len(fields) > 1 else None})
    return entries


def showing_lines(log_text: str, since: datetime.datetime) -> list:
    """`showing request` lines of ArcForge's extension logged at or after
    `since`, from compact `log show` output."""
    found = []
    for line in log_text.splitlines():
        stamp = LOG_TIME.match(line)
        if not stamp or not SHOWING.search(line):
            continue
        if datetime.datetime.strptime(stamp.group(1)[:26], "%Y-%m-%d %H:%M:%S.%f") >= since:
            found.append(line)
    return found


def redact(text: str, home: str, names: list) -> str:
    """The home folder as ~, and the Mac's own names as <mac>."""
    text = text.replace(home, "~")
    for name in names:
        if name:
            text = text.replace(name, "<mac>")
    return text


class Route:
    def __init__(self, options):
        self.options = options
        self.output = options.output
        self.work = Path(tempfile.mkdtemp(prefix="arcforge-quicklook-route-"))
        self.major = int(platform.mac_ver()[0].split(".")[0])
        self.summary = {"steps": {}, "failures": []}
        self.created = []
        self.server = None
        self.names = sorted({socket.gethostname(), socket.gethostname().split(".")[0],
                             run("scutil", "--get", "ComputerName", check=False).stdout.strip(),
                             run("scutil", "--get", "LocalHostName", check=False).stdout.strip()},
                            key=len, reverse=True)
        self.helper = self.work / "install-probe"
        run("xcrun", "swiftc", ROOT / "scripts/macos_install_probe.swift", "-o", self.helper, timeout=600)
        self.download = None

    # Helpers.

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

    def pid(self, name: str) -> int | None:
        found = run("pgrep", "-x", name, check=False).stdout.split()
        return int(found[0]) if found else None

    def expect(self, step: str, condition: bool, message: str) -> bool:
        if not condition:
            self.summary["failures"].append(f"{step}: {message}")
        return bool(condition)

    def save(self, name: str, command: list, extra: str = "") -> str:
        """Run an issue command and keep its output as name.txt."""
        result = run(*command, check=False, timeout=180)
        text = result.stdout + (result.stderr if result.stderr.strip() else "")
        body = f"$ {shlex.join(str(part) for part in command)}\n{text}"
        if extra:
            body += extra
        (self.output / f"{name}.txt").write_text(redact(body, str(Path.home()), self.names))
        return text

    def registration(self, name: str) -> list:
        return parse_registration(self.save(name, REGISTRATION))

    def capture_window(self, window_id: int, name: str) -> dict:
        png = self.output / f"{name}.png"
        result = run("screencapture", "-x", "-o", "-l", window_id, png, check=False, timeout=30)
        if result.returncode == 0 and png.exists():
            return {"status": "captured", "file": png.name}
        return {"status": "unavailable", "reason": result.stderr.strip() or f"exit {result.returncode}"}

    def capture_screen(self, name: str) -> dict:
        png = self.output / f"{name}.png"
        result = run("screencapture", "-x", png, check=False, timeout=30)
        if result.returncode == 0 and png.exists():
            return {"status": "captured", "file": png.name}
        return {"status": "unavailable", "reason": result.stderr.strip() or f"exit {result.returncode}"}

    def capture_corner(self, name: str) -> dict:
        """The top right corner of the screen, where macOS shows
        notifications: 480 x 240 points."""
        bounds = osascript('tell application "Finder" to get bounds of window of desktop', timeout=30).stdout
        width = int(bounds.split(",")[2]) if bounds.count(",") == 3 else 1920
        png = self.output / f"{name}.png"
        result = run("screencapture", "-x", "-R", f"{width - 480},0,480,240", png, check=False, timeout=30)
        if result.returncode == 0 and png.exists():
            return {"status": "captured", "file": png.name}
        return {"status": "unavailable", "reason": result.stderr.strip() or f"exit {result.returncode}"}

    def windows(self, owner: str) -> list:
        pid = self.pid(owner)
        if pid is None:
            return []
        return [window for window in self.query("windows", pid).get("windows", [])
                if window.get("window_id") is not None]

    def texts(self, pid: int) -> dict:
        elements = self.query("ui", pid).get("elements", [])
        texts = []
        for element in elements:
            for key in ("title", "description", "value"):
                value = element.get(key)
                if isinstance(value, str) and value and value not in texts:
                    texts.append(value)
        buttons = [element.get("title") or element.get("description") or ""
                   for element in elements if element.get("role") == "AXButton"]
        return {"texts": texts, "buttons": buttons}

    def notifications(self, name: str) -> dict:
        """What the notification agent has on screen, read and captured."""
        result = {"windows": self.windows("NotificationCenter")}
        pid = self.pid("NotificationCenter")
        if pid and result["windows"]:
            result.update(self.texts(pid))
        result["capture"] = self.capture_corner(name)
        return result

    def app_processes(self) -> list:
        listing = run("ps", "-axo", "pid=,command=").stdout
        return [line.strip() for line in listing.splitlines()
                if f"/{APP_NAME}/Contents/MacOS/arcforge" in line and "arcforge-quicklook" not in line]

    def quit_app(self) -> None:
        osascript('tell application "ArcForge" to quit', timeout=30)
        if not self.wait(lambda: not self.app_processes(), 15):
            run("pkill", "-x", "arcforge", check=False)
            self.wait(lambda: not self.app_processes(), 10)

    def close_finder_windows(self) -> None:
        osascript('tell application "Finder" to close every window', timeout=30)

    # Space in Finder.

    def space(self, step: str) -> dict:
        """Space on sample.tar in Finder, the panel captured, then the log
        command; `new_showing` counts ArcForge's `showing request` lines
        logged after Space was pressed."""
        self.close_finder_windows()
        since = datetime.datetime.now() - datetime.timedelta(seconds=1)
        pressed = osascript(f'''
tell application "Finder"
    activate
    reveal POSIX file "{SAMPLE}"
    select POSIX file "{SAMPLE}"
end tell
delay 1
tell application "System Events" to key code 49''', timeout=60)
        result = {"space": pressed.returncode}
        # Quick Look's panel is a Finder window above the ordinary ones.
        panel = self.wait(lambda: [window for window in self.windows("Finder") if (window.get("layer") or 0) > 0], 15)
        time.sleep(4)
        panel = [window for window in self.windows("Finder") if (window.get("layer") or 0) > 0] or panel
        if panel:
            result["panel"] = self.capture_window(panel[0]["window_id"], f"{step}-preview")
        else:
            result["panel"] = {"status": "unavailable", "reason": "no Quick Look panel on screen"}
            result["screen"] = self.capture_screen(f"{step}-preview-screen")
        osascript('tell application "System Events" to key code 53', timeout=30)
        time.sleep(1)
        self.close_finder_windows()
        text = self.save(f"{step}-log", LOG)
        result["new_showing"] = len(showing_lines(text, since))
        return result

    # Installing.

    def safari_download(self, step: str) -> dict:
        """The image as Safari downloads it: a ZIP, as GitHub serves an
        artifact, from a server on 127.0.0.1, which Safari opens."""
        result = {}
        serve = self.work / "serve"
        serve.mkdir()
        archive = serve / f"arcforge-{platform.machine()}-artifact.zip"
        run("ditto", "-c", "-k", "--sequesterRsrc", self.options.dmg, archive)
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        self.server = subprocess.Popen(
            [sys.executable, "-m", "http.server", str(port), "--bind", "127.0.0.1", "--directory", str(serve)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.wait(lambda: run("curl", "-fsI", f"http://127.0.0.1:{port}/", check=False).returncode == 0, 20)
        downloads = Path.home() / "Downloads"
        image = downloads / self.options.dmg.name
        for path in (image, downloads / archive.name):
            if path.exists():
                raise Failure(f"{path} exists; remove it first")
            self.created.append(path)
        run("open", "-a", "Safari", f"http://127.0.0.1:{port}/{archive.name}")
        # Safari asks once per site whether it may download.
        allowed = self.wait(lambda: self.query("press", self.pid("Safari") or 0, "Allow").get("status") == "pressed", 30, 2)
        result["allow_downloads_prompt"] = bool(allowed)
        # With "Open safe files after downloading" Safari unpacks the ZIP;
        # without it, Finder opens it as a user would. Safari unpacks into
        # its .download folder and has taken over a minute and a half to
        # move the image out of it on macOS 14.
        started = time.monotonic()
        self.wait(lambda: image.exists() or (downloads / archive.name).exists(), 300)
        time.sleep(3)
        if not image.exists() and (downloads / archive.name).exists():
            run("open", downloads / archive.name)
            result["opened_zip_in_finder"] = True
        self.wait(image.exists, 120)
        result["image_in_downloads"] = image.exists()
        result["seconds_until_image"] = round(time.monotonic() - started)
        osascript('tell application "Safari" to quit', timeout=30)
        self.server.terminate()
        self.server.wait(timeout=10)
        self.server = None
        if not image.exists():
            raise Failure("Safari's download did not leave the image in Downloads")
        self.download = image
        quarantine = run("xattr", "-p", "com.apple.quarantine", image, check=False).stdout.strip()
        result["quarantine"] = quarantine
        event = quarantine.split(";")[-1] if quarantine.count(";") >= 3 else ""
        database = Path.home() / "Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2"
        events = run("sqlite3", "-header", database,
                     "SELECT LSQuarantineEventIdentifier, LSQuarantineAgentBundleIdentifier, "
                     "LSQuarantineAgentName, LSQuarantineTypeNumber FROM LSQuarantineEvent "
                     f"WHERE LSQuarantineEventIdentifier = '{event}'", check=False).stdout
        (self.output / f"{step}-quarantine.txt").write_text(redact(
            f"$ xattr -p com.apple.quarantine ~/Downloads/{image.name}\n{quarantine}\n\n"
            f"$ sqlite3 -header ~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2 "
            f"\"SELECT ... WHERE LSQuarantineEventIdentifier = '{event}'\"\n{events}",
            str(Path.home()), self.names))
        self.expect(step, ";Safari;" in quarantine, f"the image does not carry Safari's quarantine: {quarantine!r}")
        return result

    def drag_install(self, step: str) -> dict:
        """Open the image, drag ArcForge onto Applications in its window,
        choose Replace if Finder asks, and eject the image in Finder."""
        result = {"replacing": INSTALLED.exists()}
        self.close_finder_windows()
        run("open", self.download)
        volume = Path("/Volumes") / VOLUME
        self.expect(step, bool(self.wait(lambda: os.path.ismount(volume), 180)), "the image did not mount")
        finder = self.pid("Finder")
        window = self.wait(lambda: self.query("window", finder, VOLUME).get("window_id"), 30)
        if not window:
            run("open", volume)
            window = self.wait(lambda: self.query("window", finder, VOLUME).get("window_id"), 15)
        time.sleep(2)
        bounds = self.query("window", finder, VOLUME).get("bounds") or {}
        icons = {}
        for element in self.query("ui", finder).get("elements", []):
            frame = element.get("frame")
            title = element.get("title")
            if element.get("role") != "AXImage" or title not in ("ArcForge", "Applications") or not frame:
                continue
            x, y = frame["x"] + frame["width"] / 2, frame["y"] + frame["height"] / 2
            if bounds and bounds["X"] <= x <= bounds["X"] + bounds["Width"] \
                    and bounds["Y"] <= y <= bounds["Y"] + bounds["Height"]:
                icons[title] = (round(x), round(y))
        result["icons"] = icons
        if set(icons) != {"ArcForge", "Applications"}:
            raise Failure(f"the image's window shows {sorted(icons)}, not ArcForge and Applications")
        before = INSTALLED.stat().st_ino if INSTALLED.exists() else None
        osascript('tell application "Finder" to activate')
        time.sleep(1)
        start, end = icons["ArcForge"], icons["Applications"]
        known = {window["window_id"] for window in self.windows("Finder")}
        result["drag"] = self.query("drag", finder, VOLUME, start[0], start[1], end[0], end[1]).get("status")
        if result["replacing"]:
            asked = self.wait(lambda: "Replace" in self.texts(finder)["buttons"], 30)
            result["replace_asked"] = bool(asked)
            if asked:
                time.sleep(1)
                dialog = self.texts(finder)
                result["replace_text"] = [text for text in dialog["texts"] if "replace" in text.lower()]
                new = [window for window in self.windows("Finder") if window["window_id"] not in known]
                if new:
                    result["replace_capture"] = self.capture_window(new[0]["window_id"], f"{step}-replace")
                result["replace"] = self.query("press", finder, "Replace").get("status")
        digest = install.tree_digest(volume / APP_NAME)
        copied = self.wait(lambda: INSTALLED.exists() and INSTALLED.stat().st_ino != before
                           and self.digest(INSTALLED) == digest, 180, 3)
        self.expect(step, bool(copied), "Finder did not copy ArcForge from the image")
        ejected = osascript(f'tell application "Finder" to eject disk "{VOLUME}"', timeout=120)
        self.wait(lambda: not os.path.ismount(volume), 60)
        result["ejected"] = not os.path.ismount(volume)
        self.expect(step, result["ejected"], f"the image did not eject: {ejected.stderr.strip()}")
        self.close_finder_windows()
        result["installed_quarantine"] = run("xattr", "-p", "com.apple.quarantine", INSTALLED,
                                             check=False).stdout.strip()
        return result

    def digest(self, app: Path) -> str | None:
        try:
            return install.tree_digest(app)
        except (Failure, OSError):
            return None

    def control_click_open(self, step: str) -> dict:
        """Control-click > Open on ArcForge in /Applications, then Open in
        the alert, as the guide tells a user of macOS 14 and earlier."""
        result = {}
        self.close_finder_windows()
        osascript(f'tell application "Finder"\nactivate\nreveal POSIX file "{INSTALLED}"\nend tell', timeout=60)
        time.sleep(2)
        finder = self.pid("Finder")
        # AXShowMenu waits while the menu is open and then reports -25204.
        result["show_menu"] = self.query("act", finder, "AXShowMenu", "AXImage", "ArcForge").get("error")
        opened = self.wait(lambda: self.query("act", finder, "read", "AXMenuItem", "Open").get("status") == "observed", 10)
        result["context_menu"] = bool(opened)
        if not opened:
            raise Failure("Finder's context menu for ArcForge did not open")
        result["menu_open"] = self.query("act", finder, "AXPress", "AXMenuItem", "Open").get("status")
        agent = self.pid("CoreServicesUIAgent")
        alert = self.wait(lambda: [window for window in self.windows("CoreServicesUIAgent")
                                   if (window.get("layer") or 0) > 0], 60)
        result["running_before_alert"] = self.app_processes()
        if alert:
            time.sleep(2)
            agent = self.pid("CoreServicesUIAgent")
            alert = [window for window in self.windows("CoreServicesUIAgent") if (window.get("layer") or 0) > 0]
            result["alert"] = self.texts(agent)
            result["alert_capture"] = self.capture_window(alert[0]["window_id"], f"{step}-alert")
            choice = "Open" if "Open" in result["alert"]["buttons"] else None
            result["alert_choice"] = choice
            if choice:
                result["alert_press"] = self.query("press", agent, choice).get("status")
            else:
                for label in ("Cancel", "OK", "Done"):
                    if label in result["alert"]["buttons"]:
                        self.query("press", agent, label)
                        break
        started = self.wait(self.app_processes, 60)
        result["app_processes"] = started or []
        self.expect(step, bool(started), "ArcForge did not start")
        self.expect(step, bool(started) and all(line.split(None, 1)[1].startswith(f"{INSTALLED}/") for line in started),
                    f"ArcForge did not run from /Applications: {started}")
        time.sleep(6)
        result["notification"] = self.notifications(f"{step}-notification")
        self.quit_app()
        result["quit"] = not self.app_processes()
        return result

    def uninstall(self, step: str) -> dict:
        self.quit_app()
        self.close_finder_windows()
        moved = osascript(f'tell application "Finder" to delete (POSIX file "{INSTALLED}" as alias)', timeout=120)
        emptied = osascript('tell application "Finder" to empty trash', timeout=300)
        self.wait(lambda: not INSTALLED.exists(), 30)
        result = {"moved": moved.returncode, "emptied": emptied.returncode,
                  "trash": sorted(path.name for path in (Path.home() / ".Trash").glob("ArcForge*"))}
        self.expect(step, moved.returncode == 0 and emptied.returncode == 0 and not INSTALLED.exists()
                    and not result["trash"], f"Finder did not move ArcForge to the Trash and empty it: {result}")
        time.sleep(10)
        return result

    # The issue's steps.

    def step01(self) -> dict:
        self.save("step-01-system", ["sw_vers"])
        machine = run("uname", "-m").stdout.strip()
        with (self.output / "step-01-system.txt").open("a") as handle:
            handle.write(f"$ uname -m\n{machine}\n")
        self.save("baseline", ALL_EXTENSIONS)
        entries = self.registration("step-01-pluginkit")
        gatekeeper = run("spctl", "--status", check=False).stdout.strip()
        self.expect("step-01", not entries, "ArcForge's extension is registered before the install")
        return {"machine": machine, "gatekeeper": gatekeeper, "registered": entries}

    def step02(self) -> dict:
        result = {"download": self.safari_download("step-02")}
        result["install"] = self.drag_install("step-02")
        return result

    def step03(self) -> dict:
        entries = self.registration("step-03-pluginkit")
        space = self.space("step-03")
        self.expect("step-03", not entries, f"registered before ArcForge was opened: {entries}")
        self.expect("step-03", space["new_showing"] == 0, "ArcForge showed the preview before it was opened")
        return {"registered": entries, "space": space}

    def step04(self) -> dict:
        return self.control_click_open("step-04")

    def step05(self) -> dict:
        entries = self.registration("step-05-pluginkit")
        seal = self.save("step-05-codesign", SEAL)
        space = self.space("step-05")
        self.expect("step-05", [entry["path"] for entry in entries] == [APPEX_PATH],
                    f"not exactly one registration from /Applications: {entries}")
        self.expect("step-05", space["new_showing"] > 0, "ArcForge did not show the preview")
        return {"registered": entries, "seal_valid": "satisfies its Designated Requirement" in seal, "space": space}

    def switch(self, step: str, enable: bool) -> dict:
        result = {"route": legacy_settings_route(self.major)}
        if self.major <= 12:
            result.update(self.preferences_switch(step, enable))
        else:
            result.update(self.settings_switch(step, enable))
        entries = self.registration(f"{step}-pluginkit")
        space = self.space(step)
        mark = "+" if enable else "-"
        self.expect(step, [entry["mark"] for entry in entries] == [mark],
                    f"the registration is not marked {mark}: {entries}")
        if enable:
            self.expect(step, space["new_showing"] > 0, "ArcForge did not show the preview after it was turned on")
        else:
            self.expect(step, space["new_showing"] == 0, "ArcForge showed the preview while it was off")
        result.update({"registered": entries, "space": space})
        return result

    def settings_switch(self, step: str, enable: bool) -> dict:
        """macOS 13 and 14: System Settings > Privacy & Security >
        Extensions (at the bottom) > Quick Look, then ArcForge's check box."""
        result = {}
        run("open", "-b", "com.apple.systempreferences")
        self.wait(lambda: self.pid("System Settings"), 20)
        time.sleep(3)
        # The sidebar row, selected as a click does; the URL opens the same pane.
        run("open", install.SECURITY_PANE)
        time.sleep(4)
        app = self.pid("System Settings")
        result["extensions"] = self.wait(lambda: self.query("act", app, "AXPress", "AXButton", "Extensions")
                                         .get("status") == "performed", 20, 2)
        time.sleep(3)
        result["capture_extensions"] = self.capture_window(self.main_window("System Settings"), f"{step}-extensions")
        result["quick_look"] = self.query("act", app, "AXPress", "AXButton", "Quick Look*").get("element")
        time.sleep(3)
        result.update(self.check_box(step, app, "System Settings", enable))
        return result

    def preferences_switch(self, step: str, enable: bool) -> dict:
        """macOS 12 and earlier: System Preferences > Extensions, Quick Look
        in its list, then ArcForge's check box."""
        result = {}
        run("open", "-b", "com.apple.systempreferences")
        self.wait(lambda: self.pid("System Preferences"), 20)
        time.sleep(3)
        app = self.pid("System Preferences")
        result["extensions"] = self.query("act", app, "AXPress", "AXButton", "Extensions").get("status")
        time.sleep(3)
        result["capture_extensions"] = self.capture_window(self.main_window("System Preferences"), f"{step}-extensions")
        result["quick_look"] = select_list_row("System Preferences", "Quick Look")
        time.sleep(2)
        result.update(self.check_box(step, app, "System Preferences", enable))
        return result

    def main_window(self, owner: str) -> int | None:
        windows = [window for window in self.windows(owner) if window.get("layer") == 0]
        return windows[0]["window_id"] if windows else None

    def check_box(self, step: str, app: int, owner: str, enable: bool) -> dict:
        result = {}
        box = self.wait(lambda: (lambda found: found if found.get("status") == "observed" else None)(
            self.query("act", app, "read", "AXCheckBox", "ArcForge*")), 20, 2) or {}
        result["check_box"] = box.get("element")
        result["value_before"] = box.get("number")
        window = self.main_window(owner)
        result["capture_before"] = self.capture_window(window, f"{step}-settings-before") if window else None
        wanted = 1 if enable else 0
        current = box.get("number")
        presses = []
        # At the default election macOS 13 shows the box cleared while
        # Quick Look uses the extension, so off takes on, then off.
        mark = [entry["mark"] for entry in parse_registration(run(*REGISTRATION, check=False).stdout)]
        result["mark_before"] = mark
        if box and not enable and current == 0 and mark == [""]:
            presses.append(self.query("act", app, "AXPress", "AXCheckBox", "ArcForge*").get("status"))
            time.sleep(2)
            current = self.query("act", app, "read", "AXCheckBox", "ArcForge*").get("number")
            result["value_between"] = current
            result["capture_between"] = (self.capture_window(window, f"{step}-settings-between")
                                         if window else None)
        if box and current != wanted:
            presses.append(self.query("act", app, "AXPress", "AXCheckBox", "ArcForge*").get("status"))
            time.sleep(2)
        result["presses"] = presses
        after = self.query("act", app, "read", "AXCheckBox", "ArcForge*")
        result["value_after"] = after.get("number")
        result["capture_after"] = self.capture_window(window, f"{step}-settings-after") if window else None
        self.expect(step, after.get("number") == wanted, f"ArcForge's check box reads {after.get('number')}, not {wanted}")
        self.query("press", app, "Done")
        time.sleep(1)
        osascript(f'tell application "{owner}" to quit', timeout=30)
        self.wait(lambda: not self.pid(owner), 15)
        return result

    def step06(self) -> dict:
        return self.switch("step-06", enable=False)

    def step07(self) -> dict:
        return self.switch("step-07", enable=True)

    def step08(self) -> dict:
        result = {"install": self.drag_install("step-08")}
        before = self.registration("step-08-pluginkit-before-open")
        result["registered_before_open"] = before
        result["open"] = self.control_click_open("step-08")
        entries = self.registration("step-08-pluginkit")
        self.save("step-08-codesign", SEAL)
        result["registered"] = entries
        result["space"] = self.space("step-08")
        self.expect("step-08", [entry["path"] for entry in entries] == [APPEX_PATH],
                    f"not exactly one registration from /Applications after the reinstall: {entries}")
        self.expect("step-08", result["space"]["new_showing"] > 0, "ArcForge did not show the preview after the reinstall")
        return result

    def removed(self, step: str, after: str) -> dict:
        result = {"uninstall": self.uninstall(step)}
        entries = self.registration(f"{step}-pluginkit")
        self.save(after, ALL_EXTENSIONS)
        diff = run("diff", self.output / "baseline.txt", self.output / f"{after}.txt", check=False)
        (self.output / f"{step}-diff.txt").write_text(
            f"$ diff baseline.txt {after}.txt\n{diff.stdout}{diff.stderr}")
        # The first line of each file is the command, the same in both.
        result["diff_status"] = diff.returncode
        result["registered"] = entries
        self.expect(step, not entries, f"ArcForge is still registered: {entries}")
        self.expect(step, diff.returncode == 0, "the other Quick Look extensions changed")
        return result

    def step09(self) -> dict:
        result = self.removed("step-09", "after")
        result["space"] = self.space("step-09")
        self.expect("step-09", result["space"]["new_showing"] == 0, "ArcForge showed the preview after the uninstall")
        return result

    def step10(self) -> dict:
        result = {"install": self.drag_install("step-10"), "open": self.control_click_open("step-10")}
        entries = self.registration("step-10-pluginkit")
        result["registered"] = entries
        result["mark_after_reinstall"] = [entry["mark"] for entry in entries]
        result["uninstall"] = self.removed("step-10-uninstall", "after-step-10")
        return result

    def check(self) -> None:
        if not SAMPLE.exists():
            (TEST_FOLDER / "files").mkdir(parents=True, exist_ok=True)
            (TEST_FOLDER / "files/readme.txt").write_text("Quick Look test\n")
            run("tar", "-cf", SAMPLE, "-C", TEST_FOLDER / "files", "readme.txt")
            run("ditto", "-c", "-k", TEST_FOLDER / "files", TEST_FOLDER / "sample.zip")
            self.created.append(TEST_FOLDER)
        self.summary["environment"] = {
            "product_version": run("sw_vers", "-productVersion").stdout.strip(),
            "build_version": run("sw_vers", "-buildVersion").stdout.strip(),
            "machine": platform.machine(),
            "sip": run("csrutil", "status", check=False).stdout.strip(),
            "gatekeeper": run("spctl", "--status", check=False).stdout.strip(),
            "image": self.options.dmg.name,
            "image_sha256": install.file_digest(self.options.dmg),
            "settings_route": legacy_settings_route(self.major),
        }
        for number in range(1, 11):
            name = f"step-{number:02d}"
            try:
                self.summary["steps"][name] = getattr(self, f"step{number:02d}")()
            except (Failure, subprocess.TimeoutExpired, OSError, KeyError, ValueError) as error:
                self.summary["steps"][name] = {"aborted": str(error)}
                self.summary["failures"].append(f"{name}: aborted: {error}")
                self.capture_screen(f"{name}-aborted")
                break

    def cleanup(self) -> None:
        if self.server is not None:
            self.server.terminate()
        for owner in ("System Settings", "System Preferences", "Safari"):
            osascript(f'if application "{owner}" is running then tell application "{owner}" to quit', timeout=30)
        self.quit_app()
        if os.path.ismount(f"/Volumes/{VOLUME}"):
            run("hdiutil", "detach", "-force", f"/Volumes/{VOLUME}", check=False)
        if INSTALLED.exists():
            subprocess.run(["pluginkit", "-r", APPEX_PATH], check=False, capture_output=True)
            shutil.rmtree(INSTALLED, ignore_errors=True)
        for path in self.created:
            if path.is_dir():
                shutil.rmtree(path, ignore_errors=True)
            elif path.exists():
                path.unlink()
        shutil.rmtree(self.work, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dmg", required=True, type=Path, help="the development disk image")
    parser.add_argument("--output", required=True, type=Path, help="a new folder for the step files")
    options = parser.parse_args()
    if os.environ.get("ARCFORGE_DISPOSABLE_MAC") != "1":
        print("This check installs into /Applications, downloads with Safari and changes Quick Look "
              "elections; run it only in a disposable VM (ARCFORGE_DISPOSABLE_MAC=1).", file=sys.stderr)
        return 2
    if sys.platform != "darwin" or int(platform.mac_ver()[0].split(".")[0]) >= 15:
        print("This check follows the routes of macOS 14 and earlier; on macOS 15 and later run "
              "scripts/check_macos_quicklook_lifecycle.py.", file=sys.stderr)
        return 2
    if INSTALLED.exists() or os.path.ismount(f"/Volumes/{VOLUME}"):
        print("Start from a Mac without ArcForge and without its image mounted.", file=sys.stderr)
        return 2
    options.dmg = options.dmg.resolve()
    options.output.mkdir(parents=True)
    route = Route(options)
    try:
        route.check()
    finally:
        route.cleanup()
        text = json.dumps(route.summary, indent=2, sort_keys=True)
        (options.output / "summary.json").write_text(redact(text, str(Path.home()), route.names) + "\n")
    for failure in route.summary["failures"]:
        print(f"FAILED {failure}", file=sys.stderr)
    print(f"Summary: {options.output / 'summary.json'}")
    return 1 if route.summary["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
