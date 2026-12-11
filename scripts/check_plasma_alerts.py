"""Check every alert of the inventory in the Plasma session of run_plasma_alerts.sh.

ArcForge shows each alert twice. The first time the check reads the dialog
through AT-SPI, clicks the window behind it and presses Return, and the second
time it presses Escape. Return has to choose the default button, Escape the
dismissing one, and the click must not reach the window.
"""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi
from gi.repository import GLib

COMPANION = Path("/usr/libexec/arcforge/arcforge-alert-kde")
ARCHIVE = "Alert check.zip"
FIRST, SECOND = "A first file.txt", "B second file.txt"
# Tabs of the Inspector. The second one is open under the alerts.
TAB, OPEN_TAB = "Info", "Hex"
POINTER = re.compile(r"wl_pointer[@#]\d+\.(?:motion\(\d+, |enter\(\d+, wl_surface[@#]\d+, )([\d.]+), ([\d.]+)\)")


def different(lines):
    """One alert for each question, with the longest text that the tests gave it."""
    kept = {}
    for line in lines:
        alert = json.loads(line)
        question = re.sub(r"“[^”]*”", "“”", alert["question"])
        question = re.sub(r"\d[\d,.]*", "0", question)
        key = (question, alert["kind"], alert["dismiss"], alert["loses_data"], alert["destructive"],
               alert["details"] is not None)
        size = (len(alert["actions"]), len(alert["detail"]))
        if key not in kept or size > kept[key][0]:
            # Every alert follows the session's appearance.
            kept[key] = (size, {**alert, "appearance": "system"})
    return [alert for _, alert in kept.values()]


def wait(description, predicate, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := predicate():
            return result
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {description}")


def xdotool(*arguments):
    return subprocess.run(["xdotool", *map(str, arguments)], check=True, timeout=8, capture_output=True,
                          text=True).stdout.strip()


def click(point):
    xdotool("mousemove", *point)
    time.sleep(0.05)
    xdotool("click", 1)


def walk(node, depth=0):
    yield node
    if depth < 14:
        for index in range(min(node.childCount, 200)):
            child = node.getChildAtIndex(index)
            if child is not None:
                yield from walk(child, depth + 1)


def nodes(pid):
    found = []
    try:
        for application in pyatspi.Registry.getDesktop(0):
            if application is not None and application.get_process_id() == pid:
                found.extend(walk(application))
    except (GLib.Error, LookupError, RuntimeError):
        pass
    return found


def target(pid, name):
    """The row or tab `name`, with its place in the window."""
    return next((node for node in nodes(pid)
                 if node.name == name and node.getState().contains(pyatspi.STATE_SHOWING)
                 and node.queryComponent().getExtents(pyatspi.WINDOW_COORDS).width > 20), None)


def selected(pid, name):
    return any(node.name == name and node.getState().contains(pyatspi.STATE_SELECTED) for node in nodes(pid))


def companion(parent):
    children = subprocess.run(["ps", "--no-headers", "--ppid", str(parent), "-o", "pid="],
                              capture_output=True, text=True, timeout=5).stdout.split()
    for pid in children:
        try:
            if Path(f"/proc/{pid}/exe").resolve(strict=True) == COMPANION:
                return int(pid)
        except FileNotFoundError:
            continue
    return None


def buttons(pid):
    """The dialog's buttons from left to right, once it is on the screen and has the focus."""
    found = []
    for node in nodes(pid):
        try:
            state = node.getState()
            if node.getRoleName() in ("push button", "button") and state.contains(pyatspi.STATE_SHOWING):
                extents = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                found.append({"label": node.name.replace("&", ""), "x": extents.x,
                              "default": state.contains(pyatspi.STATE_IS_DEFAULT),
                              "focused": state.contains(pyatspi.STATE_FOCUSED)})
        except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
            return None
    found.sort(key=lambda button: button["x"])
    return found if any(button["focused"] for button in found) else None


class X11:
    def __init__(self, pid, trace, server_trace):
        del trace, server_trace
        self.window = wait("the ArcForge window", lambda: self.windows(pid))[0]

    @staticmethod
    def windows(pid):
        found = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)], capture_output=True,
                               text=True, timeout=8).stdout.split()
        return [int(window) for window in found]

    def point(self, x, y):
        geometry = dict(line.split("=") for line in
                        xdotool("getwindowgeometry", "--shell", self.window).splitlines())
        return int(geometry["X"]) + x, int(geometry["Y"]) + y

    def attached(self, pid):
        """Whether the dialog of `pid` belongs to the window and blocks it."""
        for window in self.windows(pid):
            properties = subprocess.run(["xprop", "-id", str(window), "WM_TRANSIENT_FOR", "_NET_WM_STATE"],
                                        capture_output=True, text=True, timeout=8).stdout
            owner = re.search(r"WM_TRANSIENT_FOR\(WINDOW\): window id # (0x[0-9a-f]+)", properties)
            if owner and int(owner[1], 16) == self.window and "_NET_WM_STATE_MODAL" in properties:
                return True
        return False


class Wayland:
    def __init__(self, pid, trace, server_trace):
        del pid
        self.trace, self.server_trace = trace, server_trace
        self.seen = self.requests()
        self.origin = None

    def calibrate(self):
        """Find the window in the nested output: where it sees a pointer whose place is known."""
        def place():
            xdotool("mousemove", 700, 430)
            time.sleep(0.1)
            xdotool("mousemove", 720, 450)
            time.sleep(0.2)
            events = POINTER.findall(self.trace.read_text(errors="replace"))
            return events and (720 - round(float(events[-1][0])), 450 - round(float(events[-1][1])))
        self.origin = wait("a pointer event of the window", place)

    def point(self, x, y):
        if self.origin is None:
            self.calibrate()
        return self.origin[0] + x, self.origin[1] + y

    def requests(self):
        text = self.server_trace.read_text(errors="replace")
        return (len(re.findall(r"zxdg_imported_v[12][@#]\d+\.set_parent_of\(", text)),
                len(re.findall(r"xdg_dialog_v1[@#]\d+\.set_modal\(", text)))

    def attached(self, pid):
        del pid
        now = self.requests()
        new = now[0] > self.seen[0] and now[1] > self.seen[1]
        if new:
            self.seen = now
        return new


def run(application, inventory, output, session, appearance):
    alerts = different(inventory.read_text(encoding="utf-8").splitlines())
    shown = output / "inventory.jsonl"
    shown.write_text("".join(json.dumps(alert, ensure_ascii=False) + "\n" for alert in alerts), encoding="utf-8")
    archive = output / ARCHIVE
    with ZipFile(archive, "x") as fixture:
        for name in (FIRST, SECOND):
            fixture.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), "ArcForge alert check\n")
    original = archive.read_bytes()
    (Path(os.environ["ARCFORGE_PORTABLE_HOME"]) / "settings.json").write_text(
        json.dumps({"appearance": appearance, "window": {"width": 1200, "height": 760}}) + "\n")
    answers, trace = output / "answers.jsonl", output / "arcforge.log"
    captures = output / "captures"
    captures.mkdir()
    report = {"session": session, "appearance": appearance, "architecture": platform.machine(),
              "versions": (output / "versions.txt").read_text().splitlines(), "alerts": []}
    environment = {**os.environ}
    if session == "wayland":
        environment["WAYLAND_DEBUG"] = "client"
        environment.pop("DISPLAY")

    def answered(count):
        if not answers.exists():
            return None
        lines = answers.read_text(encoding="utf-8").splitlines()
        assert len(lines) <= count, f"an answer without a key: {lines[-1]}"
        return json.loads(lines[-1]) if len(lines) == count else None

    with trace.open("xb") as log:
        process = subprocess.Popen([application, "--show-alerts", shown, answers, "--", archive],
                                   env=environment, stdout=log, stderr=log)
        try:
            desktop = {"x11": X11, "wayland": Wayland}[session](process.pid, trace, output / "kwin.log")
            places = {}
            for name in (FIRST, SECOND, TAB, OPEN_TAB):
                bounds = wait(f"the place of {name}", lambda: target(process.pid, name), 60) \
                    .queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                places[name] = (bounds.x + min(28, bounds.width // 2), bounds.y + bounds.height // 2)
            # The alerts start with a selection, which also shows that clicks reach the window.
            click(desktop.point(*places[TAB]))
            wait("the click opens the tab", lambda: selected(process.pid, TAB))
            click(desktop.point(*places[OPEN_TAB]))
            wait("the click opens the other tab", lambda: not selected(process.pid, TAB))
            click(desktop.point(*places[FIRST]))
            wait("the click selects the first row", lambda: selected(process.pid, FIRST))
            for index, alert in enumerate(alerts):
                dismiss = {"cancel": "Cancel", "ok": "OK", "done": "Done"}[alert["dismiss"]]
                result = {"question": alert["question"], "kind": alert["kind"], "problems": []}
                report["alerts"].append(result)
                for round_index, key in enumerate(("Return", "Escape")):
                    pid = wait(f"the companion of alert {index}", lambda: companion(process.pid))
                    found = wait(f"the buttons of alert {index}", lambda: buttons(pid))
                    wait(f"alert {index} attached to the window", lambda: desktop.attached(pid))
                    if round_index == 0:
                        arguments = Path(f"/proc/{pid}/cmdline").read_bytes().decode().split("\0")
                        result["buttons"] = [button["label"] for button in found]
                        result["default"] = [button["label"] for button in found if button["default"]]
                        result["focused"] = [button["label"] for button in found if button["focused"]]
                        result["breeze"] = "breeze6.so" in Path(f"/proc/{pid}/maps").read_text()
                        expected = {dismiss, *(action["label"] for action in alert["actions"])}
                        if alert["details"] is not None:
                            expected.add("Show Details...")
                        if set(result["buttons"]) != expected:
                            result["problems"].append(f"expected the buttons {sorted(expected)}")
                        if result["default"] != [alert["default"]]:
                            result["problems"].append(f"expected the default {alert['default']}")
                        if f"--icon={alert['kind']}" not in arguments:
                            result["problems"].append("the icon is of another kind")
                        if not result["breeze"]:
                            result["problems"].append("not in the Breeze style")
                        for name in (SECOND, TAB):
                            click(desktop.point(*places[name]))
                        time.sleep(0.25)
                        if companion(process.pid) != pid or not selected(process.pid, FIRST) \
                                or selected(process.pid, SECOND) or selected(process.pid, TAB):
                            result["problems"].append("a click reached the window behind")
                        subprocess.run(["import", "-window", "root", captures / f"{index:02}.png"],
                                       check=True, timeout=10)
                    xdotool("key", key)
                    count = index * 2 + round_index + 1
                    answer = wait(f"the answer of alert {index} to {key}", lambda: answered(count))["answer"]
                    result[key.lower()] = answer
                    wanted = {"dismissed": dismiss}
                    if key == "Return" and alert["default"] != dismiss:
                        wanted = {"action": alert["default"]}
                    if answer != wanted:
                        result["problems"].append(f"{key} answered {answer}, not {wanted}")
                    wait("the end of the companion", lambda: companion(process.pid) != pid)
            assert process.wait(timeout=20) == 0, process.returncode
            assert archive.read_bytes() == original, "the archive changed"
            report["archive_unchanged"] = True
        except Exception as error:
            report["error"] = str(error)
            subprocess.run(["import", "-window", "root", output / "failure.png"], check=False, timeout=10)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
    failed = [alert for alert in report["alerts"] if alert["problems"]]
    report["status"] = "passed" if "error" not in report and not failed else "failed"
    (output / "report.json").write_text(json.dumps(report, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{session}: {report['status']}, {len(report['alerts'])} of {len(alerts)} alerts, "
          f"{len(failed)} with problems", report.get("error", ""))
    for alert in failed:
        print(alert["question"], alert["problems"])
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(run(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), *sys.argv[4:]))
