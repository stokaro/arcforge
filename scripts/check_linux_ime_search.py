"""Compose archive search text with input methods on Linux.

Run it through run_linux_desktop_replay.sh with ARCFORGE_REPLAY_IME=mozc.
On Openbox X11 the session also sets the us intl keymap, and the replay
first composes café from a dead key through IBus, then 日本 through the
Mozc candidate window. On GNOME Shell Wayland it composes 日本 through
the shell's IBus integration and the text-input protocol. Only keyboard
input is sent. AT-SPI reads the search field and the archive rows. On X11
the XIM messages of the second composition are recorded with the X RECORD
extension, for ArcForge and for a GTK reference entry.
"""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_go import editor_values, keys, walk
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool


ARCHIVE = "Input methods.zip"
JAPANESE = "日本-guide.txt"
ACCENTED = "café-menu.txt"
PLAIN = "cafe-plain.txt"
OTHER = "notes.txt"
NAMES = (JAPANESE, ACCENTED, PLAIN, OTHER)


def wait(description, predicate, timeout=16):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        try:
            if result := predicate():
                return result
        except (LookupError, RuntimeError):
            pass
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def mapped_popups():
    """Small mapped top-level X11 windows, such as a candidate window."""
    from Xlib import X, display, error

    connection = display.Display()
    try:
        found = set()
        for window in connection.screen().root.query_tree().children:
            try:
                geometry = window.get_geometry()
                if (window.get_attributes().map_state == X.IsViewable
                        and 40 <= geometry.width <= 600 and 16 <= geometry.height <= 500):
                    found.add(window.id)
            except (error.BadWindow, error.BadDrawable):
                continue
        return found
    finally:
        connection.close()


def popup_frames(ids):
    """Root coordinates of the given X11 windows."""
    from Xlib import display, error

    connection = display.Display()
    try:
        frames = []
        root = connection.screen().root
        for window_id in sorted(ids):
            try:
                window = connection.create_resource_object("window", window_id)
                geometry = window.get_geometry()
                origin = window.translate_coords(root, 0, 0)
                frames.append([-origin.x, -origin.y, geometry.width, geometry.height])
            except (error.BadWindow, error.BadDrawable):
                continue
        return frames
    finally:
        connection.close()


def start_xim_record(path, **windows):
    """Record the XIM traffic on the X server until stop_xim_record."""
    recorder = Path(__file__).with_name("linux_xim_record.py")
    process = subprocess.Popen([sys.executable, "-B", str(recorder), str(path),
                                *(f"{name}={window}" for name, window in windows.items())],
                               stdout=subprocess.DEVNULL, stderr=path.with_suffix(".log").open("wb"))
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and process.poll() is None:
        if path.exists() and re.search(r'"(ready|error)"', path.read_text(encoding="utf-8")):
            break
        time.sleep(0.1)
    return process


def stop_xim_record(process, path):
    """Stop a recording and return its key events and XIM messages, one line each."""
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)
    lines = []
    for line in path.read_text(encoding="utf-8").splitlines() if path.exists() else []:
        item = json.loads(line)
        if "key" in item:
            lines.append(f"{item['t']} device {item['key']} {item['keycode']}")
        elif "xim" in item:
            details = {key: value for key, value in item.items() if key not in ("t", "from", "to", "xim")}
            lines.append(f"{item['t']} {item['from']} -> {item['to']} {item['xim']} "
                         f"{json.dumps(details, ensure_ascii=False)}")
        elif "error" in item:
            lines.append(item["error"])
    return lines


def run(application, output, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    wayland = session != "x11"
    output.mkdir()
    portable = output / "settings"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 1040, "height": 700},
        "pane_sizes": {"favorites": 180, "inspector": 300},
    }) + "\n")
    fixture = output / ARCHIVE
    with zipfile.ZipFile(fixture, "x") as archive:
        for name in NAMES:
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"{name}\n".encode())
    original = fixture.read_bytes()
    trace = output / ("wayland-client.log" if wayland else "application.log")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable)}
    if wayland:
        env["WAYLAND_DEBUG"] = "client"
        env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "session": session, "desktop": env.get("XDG_CURRENT_DESKTOP"),
              "platform": platform.platform(), "input": "XTEST keyboard events only",
              "status": "failed", "steps": [], "frames": [], "checks": {}}
    checks = report["checks"]
    # Contract misses (#675) are recorded and fail the run at the end, so
    # that one miss still leaves the later frames as evidence.
    findings = report["findings"] = []
    title = f"{ARCHIVE} — ArcForge"

    def expect(condition, finding):
        if not condition:
            findings.append(finding)

    def press(*chords):
        report["steps"].append({"keys": chords})
        keys(*chords)

    def type_keys(*names):
        # One key per event, as a person types into an input method.
        report["steps"].append({"keys": names})
        subprocess.run(["xdotool", "key", "--delay", "120", *names], check=True, timeout=10)

    def workspace():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def rows():
        app = workspace()
        if not app:
            return set()
        return {node.name for node in walk(app) if node.getRoleName() == "table row" and node.name}

    def windows():
        app = workspace()
        return [node.name for node in app if node.getRoleName() in ("frame", "window")] if app else []

    def search_text():
        app = workspace()
        values = list(editor_values(app, focused_only=True)) if app else []
        return values[0] if values else None

    def field_frame():
        app = workspace()
        for node in walk(app) if app else ():
            state = node.getState()
            if (node.getRoleName() in ("entry", "text") and state.contains(pyatspi.STATE_EDITABLE)
                    and state.contains(pyatspi.STATE_FOCUSED)):
                extents = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
                return [extents.x, extents.y, extents.width, extents.height]
        return None

    def input_method_windows(stage):
        """On X11, check that the input method windows open below the field (#687)."""
        if wayland:
            return
        field = field_frame()
        popups = popup_frames(wait(f"an input method window at {stage}", lambda: mapped_popups() or None))
        checks.setdefault("input_method_windows", {})[stage] = {"field": field, "windows": popups}
        if field:
            bottom = field[1] + field[3]
            covering = [frame for frame in popups if frame[1] < bottom - 2 and frame[1] + frame[3] > field[1]]
            expect(not covering, f"{stage}: input method windows {covering} cover the search field {field}")

    def focused_window():
        if wayland:
            window = window_state(trace).get(title)
            return bool(window and window["keyboard_focus"])
        try:
            active = xdotool("getactivewindow")
            return xdotool("getwindowname", active) == title
        except subprocess.CalledProcessError:
            return False

    def frame(name):
        subprocess.run(["import", "-window", "root", str(output / f"{name}.png")], check=True, timeout=8)
        report["frames"].append(name)

    def ibus(*arguments):
        return subprocess.run(["ibus", *arguments], capture_output=True, text=True, timeout=8)

    def unchanged_state(stage):
        assert focused_window(), f"{stage}: the archive window lost keyboard focus or its title changed"
        assert windows() == window_count, f"{stage}: a window opened or closed: {windows()}"
        assert fixture.read_bytes() == original, f"{stage}: the archive changed on disk"

    def select_candidate(expected):
        """Convert, open the candidate window, and move to the expected candidate.

        The first Space converts and the second opens the candidate window
        on the next candidate, so Up and then Down walk back to the one
        expected while the window stays open.
        """
        seen = []

        def step(key):
            press(key)
            time.sleep(0.35)
            seen.append(search_text())
            return seen[-1]

        step("space")
        wait("a converted composition", lambda: search_text() not in (None, "にほん"))
        step("space")
        popups = None
        if not wayland:
            # Mozc shows suggestions and candidates in the same popup window.
            popups = wait("the mapped candidate window", lambda: mapped_popups() or None)
        for key, limit in (("Up", 3), ("Down", 20)):
            for _ in range(limit):
                if search_text() == expected:
                    return seen, popups
                step(key)
        if search_text() == expected:
            return seen, popups
        raise AssertionError(f"Candidate {expected!r} not reached; preedit values {seen}")

    xim = None
    with trace.open("wb") as stream:
        process = subprocess.Popen([application, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)
        try:
            wait("all archive rows and a focused archive window",
                 lambda: rows() >= set(NAMES) and focused_window())
            window_count = windows()
            press("Down")
            time.sleep(0.4)
            press("ctrl+f")
            wait("the focused empty search field", lambda: search_text() == "")

            if session == "x11":
                # Dead key: the us intl layout sends dead_acute, IBus composes é.
                engine = "xkb:us:intl:eng"
                if ibus("engine", engine).returncode != 0:
                    engine = "xkb:us::eng"
                    ibus("engine", engine)
                checks["dead_key_engine"] = ibus("engine").stdout.strip()
                type_keys("c", "a", "f")
                wait("the ASCII prefix caf", lambda: search_text() == "caf")
                press("dead_acute")
                time.sleep(0.5)
                checks["after_dead_key"] = search_text()
                unchanged_state("pending dead key")
                press("e")
                wait("the composed query café", lambda: search_text() == "café")
                filtered = wait("only the accented row", lambda: (
                    rows() if ACCENTED in rows() and PLAIN not in rows() and JAPANESE not in rows() else None
                ))
                checks["dead_key_rows"] = sorted(filtered)
                unchanged_state("composed dead key")
                frame("01-dead-key-search")
                press("ctrl+a", "BackSpace")
                wait("all rows after clearing the query", lambda: search_text() == "" and rows() >= set(NAMES))
                ibus("engine", "mozc-jp")
                wait("Mozc as the active IBus engine", lambda: ibus("engine").stdout.strip() == "mozc-jp")
            checks["japanese_engine"] = ibus("engine").stdout.strip() or "selected by GNOME Shell input sources"

            # Japanese: type nihon, convert, pick 日本 in the candidate window.
            # Mozc keeps a final n pending; nn completes ん.
            type_keys("n", "i", "h", "o", "n", "n")
            wait("the Hiragana composition にほん", lambda: search_text() == "にほん")
            # The reading is not a query yet: no row may disappear for it.
            time.sleep(0.6)
            checks["rows_during_composition"] = sorted(rows())
            expect(rows() >= set(NAMES),
                   f"the uncommitted reading filtered the rows: {sorted(rows())}")
            unchanged_state("Hiragana composition")
            input_method_windows("02-composition")
            frame("02-composition")
            seen, popups = select_candidate("日本")
            checks["candidate_preedit_values"] = seen
            if popups is not None:
                checks["candidate_windows"] = len(popups)
            time.sleep(0.4)
            checks["rows_during_conversion"] = sorted(rows())
            expect(rows() >= set(NAMES),
                   f"the uncommitted candidate filtered the rows: {sorted(rows())}")
            unchanged_state("candidate selection")
            input_method_windows("03-candidates")
            frame("03-candidates")
            # Return confirms the candidate; the field keeps focus.
            press("Return")
            wait("the committed query 日本 in the focused field", lambda: search_text() == "日本")
            time.sleep(0.4)
            checks["focused_after_commit"] = search_text() == "日本"
            expect(checks["focused_after_commit"], "the Return that confirmed the candidate left the search field")
            filtered = wait("only the Japanese row", lambda: (
                rows() if JAPANESE in rows() and not rows() & {ACCENTED, PLAIN, OTHER} else None
            ))
            checks["committed_rows"] = sorted(filtered)
            if popups:
                wait("the candidate window to close", lambda: popups.isdisjoint(mapped_popups()))
            unchanged_state("committed composition")
            frame("04-committed-search")

            # Escape while composing cancels only the composition.
            if not wayland:
                # The XIM messages show what reaches winit for each key.
                xim = start_xim_record(output / "xim-arcforge.jsonl", arcforge=xdotool("getactivewindow"))
            type_keys("k", "a", "n", "a")
            try:
                wait("a second composition after the committed text",
                     lambda: search_text() == "日本かな", timeout=6)
                checks["second_preedit_in_field"] = True
            except AssertionError:
                # The input method still composes in its own window, so
                # the Escape and commit checks below still apply.
                checks["second_preedit_in_field"] = False
                checks["field_during_second_composition"] = search_text()
                expect(False, "the second composition did not reach the search field; "
                              f"the field held {search_text()!r}")
                frame("05-second-composition-outside-field")
            time.sleep(0.6)
            checks["rows_during_second_composition"] = sorted(rows())
            expect(JAPANESE in rows() and not rows() & {ACCENTED, PLAIN, OTHER},
                   f"the second reading changed the filtered rows: {sorted(rows())}")
            if not wayland:
                checks["windows_before_escape"] = popup_frames(mapped_popups())
            press("Escape")
            try:
                wait("the composition canceled and the query kept in the focused field",
                     lambda: search_text() == "日本", timeout=5)
                checks["escapes_to_cancel"] = 1
            except AssertionError:
                # Mozc over XIM first closes its suggestion window and keeps
                # the reading; a GTK entry with GTK_IM_MODULE=xim does the same
                # (native-reference.json). Only that state is accepted, and
                # the next Escape must cancel the reading without leaving
                # text behind (#694).
                checks["after_first_escape"] = search_text()
                windows_left = [] if wayland else popup_frames(mapped_popups())
                checks["windows_after_first_escape"] = windows_left
                expect(not wayland and search_text() == "日本かな" and not windows_left,
                       f"Escape during the second composition left {search_text()!r} in the field")
                frame("05-first-escape-keeps-reading")
                press("Escape")
                try:
                    wait("the reading canceled by the second Escape", lambda: search_text() == "日本", timeout=5)
                except AssertionError:
                    checks["after_another_escape"] = search_text()
                    raise
                checks["escapes_to_cancel"] = 2
            time.sleep(0.4)
            checks["rows_after_cancel"] = sorted(rows())
            expect(JAPANESE in rows() and not rows() & {ACCENTED, PLAIN, OTHER},
                   f"canceling the second reading changed the filtered rows: {sorted(rows())}")
            assert search_text() == "日本", "Escape during composition left the search field"
            unchanged_state("Escape during composition")
            frame("05-escape-cancels-composition")
            if checks["second_preedit_in_field"]:
                # A composition after the cancel still reaches the field
                # (#686), and Escape cancels it again. BackSpace is not used:
                # over XIM, Mozc sends no preedit update when the last
                # reading character is deleted, for GTK as well.
                type_keys("k", "a", "n", "a")
                try:
                    wait("a third composition after the cancel", lambda: search_text() == "日本かな", timeout=6)
                    checks["third_preedit_in_field"] = True
                except AssertionError:
                    checks["third_preedit_in_field"] = search_text()
                    raise
                frame("05-third-composition")
                for _ in range(2):
                    press("Escape")
                    try:
                        wait("the third reading canceled", lambda: search_text() == "日本", timeout=4)
                        break
                    except AssertionError:
                        pass
                checks["after_third_cancel"] = search_text()
                assert search_text() == "日本", f"Escape left {search_text()!r} after the third composition"
                wait("only the Japanese row after the third composition", lambda: (
                    JAPANESE in rows() and not rows() & {ACCENTED, PLAIN, OTHER}
                ))
            if not checks["second_preedit_in_field"]:
                # Does a later commit still arrive without its preedit?
                type_keys("k", "a", "n", "a")
                time.sleep(1.0)
                press("Return")
                try:
                    wait("the second commit 日本かな", lambda: search_text() == "日本かな", timeout=6)
                    checks["second_commit"] = "日本かな"
                except AssertionError:
                    checks["second_commit"] = search_text()
                    raise
                press("BackSpace")
                press("BackSpace")
                wait("the query 日本 again", lambda: search_text() == "日本")
                wait("only the Japanese row again", lambda: (
                    JAPANESE in rows() and not rows() & {ACCENTED, PLAIN, OTHER}
                ))

            # A second Escape leaves the field and keeps the query.
            press("Escape")
            wait("the search field released focus", lambda: search_text() is None)
            kept = rows()
            assert JAPANESE in kept and not kept & {ACCENTED, PLAIN, OTHER}, kept
            checks["after_second_escape_rows"] = sorted(kept)
            unchanged_state("second Escape")
            frame("06-escape-leaves-search")
            if wayland:
                text = trace.read_text(errors="replace")
                checks["text_input_v3"] = {
                    "preedit_events": len(re.findall(r"zwp_text_input_v3[@#]\d+\.preedit_string\(", text)),
                    "commit_strings": re.findall(r'zwp_text_input_v3[@#]\d+\.commit_string\("([^"]*)"\)', text),
                }
            report.update(source_unchanged=True, pointer_events=0)
            assert not findings, f"input method search contract: {findings}"
            report["status"] = "passed"
        except Exception as error:
            report["reason"] = f"{type(error).__name__}: {error}"
            report["last_search_text"] = search_text()
            report["last_rows"] = sorted(rows())
            report["last_engine"] = ibus("engine").stdout.strip()
            try:
                frame("failure")
            except Exception:
                pass
            raise
        finally:
            if xim:
                checks["xim_sequence"] = stop_xim_record(xim, output / "xim-arcforge.jsonl")
            (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def native_reference(output):
    """Send the same Mozc keys to a GTK 3 entry over the IBus module and over XIM.

    The entry logs its preedit and text, which shows what the input method
    sends for each key, independently of ArcForge, egui and winit.
    """
    script = Path(__file__).with_name("linux_ime_reference_entry.py")
    reference = {"keys": "n i h o n n, Space, Space, Up or Down to 日本, Return, k a n a, Escape, Escape, "
                         "k a n a, BackSpace, BackSpace",
                 "modules": {}}
    for module in ("ibus", "xim"):
        log = output / f"reference-{module}.json"
        result = reference["modules"][module] = {"steps": {}}

        def events():
            try:
                return json.loads(log.read_text(encoding="utf-8"))["events"]
            except (FileNotFoundError, ValueError, KeyError):
                return []

        def last(kind):
            values = [event["value"] for event in events() if event["event"] == kind]
            return values[-1] if values else ""

        def step(name):
            time.sleep(1.5)
            result["steps"][name] = {"preedit": last("preedit"), "text": last("text"),
                                     "windows": popup_frames(mapped_popups())}
            subprocess.run(["import", "-window", "root", str(output / f"reference-{module}-{name}.png")],
                           check=True, timeout=8)

        def active_title():
            try:
                return xdotool("getwindowname", xdotool("getactivewindow"))
            except subprocess.CalledProcessError:
                return None

        def key(*names):
            subprocess.run(["xdotool", "key", "--delay", "120", *names], check=True, timeout=10)

        env = {**os.environ, "GTK_IM_MODULE": module, "GDK_BACKEND": "x11"}
        recording = None
        entry = subprocess.Popen(["/usr/bin/python3", "-B", str(script), str(log)], env=env,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            wait("the reference entry", lambda: any(event["event"] == "ready" for event in events()))
            wait("the focused reference window", lambda: active_title() == "Input method reference")
            subprocess.run(["ibus", "engine", "mozc-jp"], check=True, timeout=8)
            key("n", "i", "h", "o", "n", "n")
            wait(f"the reading in the {module} entry", lambda: last("preedit") == "にほん", timeout=8)
            key("space")
            time.sleep(0.4)
            key("space")
            for name, limit in (("Up", 3), ("Down", 20)):
                for _ in range(limit):
                    if last("preedit") == "日本":
                        break
                    key(name)
                    time.sleep(0.35)
            key("Return")
            wait(f"日本 committed in the {module} entry", lambda: last("text") == "日本", timeout=8)
            if module == "xim":
                recording = start_xim_record(output / "xim-reference.jsonl", gtk_entry=xdotool("getactivewindow"))
            key("k", "a", "n", "a")
            wait(f"the second reading in the {module} entry", lambda: last("preedit") == "かな", timeout=8)
            step("1-second-reading")
            key("Escape")
            step("2-after-first-escape")
            key("Escape")
            step("3-after-second-escape")
            key("k", "a", "n", "a")
            wait(f"the third reading in the {module} entry", lambda: last("preedit") == "かな", timeout=8)
            key("BackSpace", "BackSpace")
            step("4-after-backspaces")
        except Exception as error:
            result["error"] = f"{type(error).__name__}: {error}"
            result["last"] = {"preedit": last("preedit"), "text": last("text")}
        finally:
            if recording:
                result["xim_sequence"] = stop_xim_record(recording, output / "xim-reference.jsonl")
                recording = None
            entry.terminate()
            try:
                entry.wait(timeout=5)
            except subprocess.TimeoutExpired:
                entry.kill()
                entry.wait(timeout=5)
    (output / "native-reference.json").write_text(json.dumps(reference, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted", "Run only on a disposable hosted runner"
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") in ("x11", "gnome")
    try:
        run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
    finally:
        if os.environ["ARCFORGE_REPLAY_SESSION"] == "x11":
            native_reference(Path(sys.argv[2]))
