"""Exercise independent archive windows on the isolated X11 replay desktop."""

from configparser import ConfigParser
import json
import os
from pathlib import Path
import platform
import shlex
import subprocess
import sys
import time
import zipfile

from Xlib import X, display
from Xlib.protocol import event
import pyatspi
from gi.repository import GLib

from check_wayland_archive_go import editor_values, keys, wait, walk
from check_wayland_window_captions import capture
from check_wayland_archive_close import active_helper
from check_x11_archive_open_scroll import active_dialog, active_window, await_chooser, xdotool


TITLE = "Collection.zip — ArcForge"
NORTH = "North.txt"
SOUTH = "South.txt"
INDEX = "Index.txt"
RENAMED = "North revised.txt"


def archive(path, *entries):
    path.parent.mkdir()
    with zipfile.ZipFile(path, "x") as output:
        for name in entries:
            output.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"Contents of {name}\n")
    return path.read_bytes()


def visible_windows(pid):
    try:
        windows = xdotool("search", "--all", "--onlyvisible", "--pid", str(pid), "--name", ".+")
    except subprocess.CalledProcessError as error:
        if error.returncode == 1:
            return {}
        raise
    result = {}
    for window in windows.splitlines():
        try:
            result[window] = xdotool("getwindowname", window)
        except subprocess.CalledProcessError:
            # A window can disappear between enumeration and the title query.
            continue
    return result


def close_from_the_taskbar(window):
    """Ask the window manager to close a window, as a taskbar does."""
    server = display.Display()
    try:
        root = server.screen().root
        root.send_event(event.ClientMessage(
            window=server.create_resource_object("window", int(window)),
            client_type=server.intern_atom("_NET_CLOSE_WINDOW"),
            data=(32, [X.CurrentTime, 2, 0, 0, 0]),
        ), event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
        server.sync()
    finally:
        server.close()


def native_control(desktop, helper_pid, text, role=None):
    if helper_pid is None:
        return None
    try:
        app = next((candidate for candidate in desktop if candidate.get_process_id() == helper_pid), None)
        if app is None:
            return None
        return next((node for node in walk(app)
                     if text in node.name and (role is None or node.getRole() == role)
                     and node.getState().contains(pyatspi.STATE_SHOWING)), None)
    except GLib.Error as error:
        # GTK can replace the confirmation helper with the review helper
        # after enumeration. The caller polls for the new live helper.
        if error.domain != "atspi_error" or error.message != "The application no longer exists":
            raise
        return None


def run(application, output, source):
    output.mkdir()
    settings = output / "settings"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "favorites_visible": False, "inspector_visible": False,
        "window": {"width": 900, "height": 680},
    }) + "\n")
    north = output / "North shelf" / "Collection.zip"
    south = output / "South shelf" / "Collection.zip"
    original_north = archive(north, NORTH)
    original_south = archive(south, SOUTH, INDEX)
    alias = output / "Another name.zip"
    os.link(north, alias)
    native_alias = output / os.fsdecode(b"-Non-UTF-8 \xff archive.zip")
    os.link(north, native_alias)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source_commit": source, "os": platform.platform(),
              "session": "x11", "input": "XTEST and Openbox native close", "steps": []}

    def app_tree():
        return next((app for app in desktop if app.name == "arcforge"), None)

    def row(name):
        app = app_tree()
        return next((node for node in walk(app) if node.getRoleName() == "table row"
                     and (node.name == name or node.name.startswith(f"{name},"))), None) if app else None

    def editor():
        app = app_tree()
        return list(editor_values(app, focused_only=True)) if app else []

    def activate(window):
        xdotool("windowactivate", "--sync", window)
        wait("the intended document to gain focus", lambda: active_window() == window)

    def minimize(window):
        xdotool("windowminimize", window)
        wait("the window to be minimized", lambda: window not in visible_windows(process.pid))
        # ArcForge learns of it from the X server, after the window manager.
        time.sleep(1)

    def click_row(name):
        def visible_row_bounds():
            try:
                item = row(name)
                if item is None:
                    return None
                box = item.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
            except GLib.Error as error:
                # A resize can replace an AccessKit object between enumeration
                # and the bounds query. Poll the current tree before clicking.
                if (error.domain == "atspi_error" and error.code == 1
                        and error.message.startswith("/org/a11y/atspi/accessible/")):
                    return None
                raise
            return box if box.width > 0 and box.height > 0 else None

        box = wait(f"visible archive row {name}", visible_row_bounds)
        xdotool("mousemove", str(box.x + min(62, box.width // 2)),
                str(box.y + box.height // 2), "click", "1")
        return xdotool("getactivewindow")

    def step(name):
        report["stage"] = name

    def passed():
        report["steps"].append(report["stage"])

    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WINIT_UNIX_BACKEND": "x11",
           "PATH": f"{application.parent}{os.pathsep}{os.environ['PATH']}"}
    with (output / "application.log").open("wb") as log:
        process = subprocess.Popen([application, "--", north], env=env, stdout=log, stderr=log)
        try:
            step("Two launches route a relative hard link and a second same-named archive to one process")
            wait("the first process to open its archive", lambda: len(visible_windows(process.pid)) == 1 and row(NORTH))
            subprocess.run([application, "--", native_alias.name, south.relative_to(output)], cwd=output,
                           env=env, stdout=log, stderr=log, check=True, timeout=10)

            def document_windows():
                if process.poll() is not None:
                    raise AssertionError(f"ArcForge exited during document open: {process.returncode}")
                candidates = visible_windows(process.pid)
                if len(candidates) > 2:
                    raise AssertionError(f"Opening two archives created extra windows: {candidates}")
                if list(candidates.values()) == [TITLE, TITLE]:
                    return candidates
                return None

            windows = wait("two document windows", document_windows)
            wait("a different native row in each document", lambda: row(NORTH) and row(SOUTH) and row(INDEX))
            foreground = xdotool("getactivewindow")
            for index, window in enumerate(windows):
                # The workspace has a 900-point minimum width. Leave room
                # for both native frames so neither can intercept a row click.
                xdotool("windowsize", window, "900", "680")
                xdotool("windowmove", window, str(20 + 940 * index), "60")
            first = click_row(NORTH)
            second = click_row(SOUTH)
            assert {first, second} == set(windows), (first, second, windows)
            assert foreground == second, "The last distinct requested archive did not start in front"
            passed()

            step("Stage a rename in the first window without changing the second")
            # The first window's last click was on this row; a click within
            # egui's double-click delay (0.3 s) would open the entry instead.
            time.sleep(1)
            assert click_row(NORTH) == first
            keys("68")  # The X11 keycode for F2, independent of the XKB layout.
            wait("the first document's rename field", lambda: NORTH in editor())
            keys("ctrl+a")
            xdotool("type", "--clearmodifiers", RENAMED)
            wait("the complete rename draft", lambda: RENAMED in editor())
            keys("Return")
            wait("the staged first document", lambda: xdotool("getwindowname", first) == f"*{TITLE}"
                 and row(RENAMED) and not row(NORTH))
            assert xdotool("getwindowname", second) == TITLE and row(SOUTH) and row(INDEX)
            assert north.read_bytes() == alias.read_bytes() == original_north
            assert south.read_bytes() == original_south
            passed()

            step("Search in the second window while the first keeps the staged rename")
            activate(second)
            keys("ctrl+f")
            wait("the second document's empty search", lambda: "" in editor())
            xdotool("type", "--clearmodifiers", "South")
            wait("the second document's filtered list", lambda: row(SOUTH) and not row(INDEX))
            assert row(RENAMED) and xdotool("getwindowname", first) == f"*{TITLE}"
            capture(output, "01-independent-documents")
            passed()

            step("Open the hard link from the installed desktop entry and focus the original staged archive")
            entry = Path(__file__).resolve().parents[1] / "assets/brand/org.stokaro.arcforge.desktop"
            subprocess.run(["gio", "launch", entry, alias], env=env,
                           stdout=log, stderr=log, check=True, timeout=10)
            wait("the original archive window to gain focus", lambda: active_window() == first)
            assert visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            assert row(RENAMED) and row(SOUTH) and not row(INDEX)
            capture(output, "01b-reopened-from-desktop")
            passed()

            step("Finish a forwarded X11 startup notification on the existing archive window")
            activate(second)
            startup_id = "arcforge-replay_TIME1"
            subprocess.run([application, "--", alias], env={**env, "DESKTOP_STARTUP_ID": startup_id},
                           stdout=log, stderr=log, check=True, timeout=10)

            def notified_window():
                property_value = subprocess.check_output(
                    ["xprop", "-id", first, "-notype", "_NET_STARTUP_ID"], text=True
                )
                return startup_id in property_value and active_window() == first

            wait("the original archive window to complete the startup notification", notified_window)
            assert visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            passed()

            step("Review the file-manager compression selection in a separate workspace")
            selection = output / "Compression selection"
            selection.mkdir()
            note = selection / "-Note 日本語.txt"
            note.write_bytes(b"first synthetic selection\n")
            directory = selection / "Fixture folder"
            directory.mkdir()
            member = directory / "Nested sample.txt"
            member.write_bytes(b"second synthetic selection\n")
            manifest = ConfigParser(interpolation=None)
            manifest.read(entry.with_name("org.stokaro.arcforge.compress.desktop"), encoding="utf-8")
            command = shlex.split(manifest["Desktop Action compressWithArcForge"]["Exec"])
            assert command == ["arcforge", "--compress", "--", "%F"], command
            subprocess.run([application, *command[1:-1], note, directory], env=env,
                           stdout=log, stderr=log, check=True, timeout=10)

            def compression_workspace():
                extra_windows = set(visible_windows(process.pid)) - {first, second}
                return next(iter(extra_windows)) if len(extra_windows) == 1 else None

            compression_window = wait("the separate compression workspace", compression_workspace)

            def compression_control(text, role=None):
                helper = active_helper(process, "arcforge-alert-gtk")
                return native_control(desktop, helper, text, role)

            await_chooser(process, compression_window)
            wait("the two selected inputs in the creation question", lambda: compression_control("2 items selected"))
            # AT-SPI 2.62 calls the same role "button" instead of "push button".
            review = wait("the Review Contents action", lambda: compression_control(
                "Review Contents", pyatspi.ROLE_PUSH_BUTTON,
            ))
            assert review.queryAction().doAction(0)
            wait("the selected option-like Unicode file", lambda: compression_control(note.name))
            wait("the member of the selected directory", lambda: compression_control(member.name))
            await_chooser(process, compression_window)
            capture(output, "01c-file-manager-compression-review")
            keys("Escape")
            wait("the compression review to close", lambda: compression_control(member.name) is None)
            activate(compression_window)
            keys("alt+F4")
            wait("only the original archive windows after canceling compression", lambda: (
                visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            ))
            assert note.read_bytes() == b"first synthetic selection\n"
            assert member.read_bytes() == b"second synthetic selection\n"
            assert set(selection.rglob("*")) == {note, directory, member}
            assert row(RENAMED) and row(SOUTH) and not row(INDEX)
            passed()

            step("Test the selected archive in its existing workspace")
            service = ConfigParser(interpolation=None)
            service.read(entry.with_name("org.stokaro.arcforge.archive-actions.desktop"), encoding="utf-8")
            test_command = shlex.split(service["Desktop Action testWithArcForge"]["Exec"])
            assert test_command == ["arcforge", "--test-archive", "--", "%f"], test_command
            subprocess.run([application, *test_command[1:-1], south], env=env,
                           stdout=log, stderr=log, check=True, timeout=10)
            wait("the existing archive window to gain focus", lambda: active_window() == second)

            def testing_report():
                app = app_tree()
                return next((node for node in walk(app)
                             if "all 2 entries are intact" in node.name), None) if app else None

            wait("the result for both entries of the selected archive", testing_report)
            assert visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            assert south.read_bytes() == original_south
            capture(output, "01d-file-manager-test")
            passed()

            step("Choose an extraction destination for a new file-manager archive and cancel")
            extract_command = shlex.split(service["Desktop Action extractWithArcForge"]["Exec"])
            assert extract_command == ["arcforge", "--extract-archive", "--", "%f"], extract_command
            selected = output / "Extraction selection" / "-Selected 日本語.zip"
            original_selected = archive(selected, "From the file manager.txt")
            subprocess.run([application, *extract_command[1:-1], selected], env=env,
                           stdout=log, stderr=log, check=True, timeout=10)
            extraction_window = wait("the selected archive's new workspace", compression_workspace)

            picker = wait("the folder chooser owned by the selected archive", lambda: active_dialog(
                extraction_window, title="Choose a folder for extraction",
            ))
            capture(output, "01e-file-manager-extraction-destination")
            keys("Escape")

            def extraction_canceled():
                picker_state = subprocess.run(
                    ["xwininfo", "-id", picker],
                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=5, text=True,
                )
                return ("Map State: IsViewable" not in picker_state.stdout
                        and extraction_window in visible_windows(process.pid))

            wait("Escape dismisses the picker and keeps the archive open", extraction_canceled)
            activate(extraction_window)
            keys("alt+F4")
            wait("only the original archive windows after canceling extraction", lambda: (
                visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            ))
            assert set(selected.parent.iterdir()) == {selected}
            assert selected.read_bytes() == original_selected
            assert row(RENAMED) and row(SOUTH) and not row(INDEX)
            passed()

            step("Cancel closing a dirty window while the other document remains open")
            activate(first)
            keys("alt+F4")

            wait("the active GTK close question", lambda: active_dialog(first))
            capture(output, "02-dirty-window-close-question")
            keys("Escape")
            wait("the first document to remain open", lambda: active_window() == first
                 and xdotool("getwindowname", first) == f"*{TITLE}" and row(RENAMED))
            assert row(SOUTH) and not row(INDEX)
            passed()

            step("Close the minimized dirty window, which comes back to ask")
            minimize(first)
            close_from_the_taskbar(first)
            wait("the close question of the restored window", lambda: active_dialog(first))
            capture(output, "02b-minimized-window-close-question")
            keys("Escape")
            wait("the restored document to keep its staged change", lambda: active_window() == first
                 and xdotool("getwindowname", first) == f"*{TITLE}" and row(RENAMED))
            assert visible_windows(process.pid) == {first: f"*{TITLE}", second: TITLE}
            passed()

            step("Close a minimized window without changes beside a minimized dirty one")
            extra = output / "Third shelf" / "Third.zip"
            archive(extra, "Third.txt")
            subprocess.run([application, "--", extra], env=env,
                           stdout=log, stderr=log, check=True, timeout=10)
            third = wait("the third archive window", compression_workspace)
            wait("the row of the third archive", lambda: row("Third.txt"))
            minimize(first)
            minimize(third)
            close_from_the_taskbar(third)
            wait("the third window to go", lambda: subprocess.run(
                ["xwininfo", "-id", third], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5,
            ).returncode != 0)
            assert process.poll() is None
            assert visible_windows(process.pid) == {second: TITLE}
            activate(first)
            wait("the first document with its staged change", lambda: row(RENAMED)
                 and xdotool("getwindowname", first) == f"*{TITLE}")
            passed()

            step("Close the first window and keep the second window's search")
            keys("ctrl+z")
            wait("the first document to undo its staged change", lambda: xdotool("getwindowname", first) == TITLE
                 and row(NORTH) and not row(RENAMED))
            keys("alt+F4")
            wait("only the second document to remain visible", lambda: visible_windows(process.pid) == {second: TITLE})
            activate(second)
            assert row(SOUTH) and not row(INDEX)
            capture(output, "03-second-document-after-closing-first")
            keys("ctrl+f")
            wait("the second document's preserved search value", lambda: "South" in editor())
            keys("ctrl+a")
            keys("BackSpace")
            wait("the second document to clear its search", lambda: row(SOUTH) and row(INDEX))
            keys("alt+F4")
            assert process.wait(timeout=15) == 0
            assert north.read_bytes() == alias.read_bytes() == native_alias.read_bytes() == original_north
            assert south.read_bytes() == original_south
            passed()
            report["status"] = "passed"
        except Exception as error:
            report["error"] = str(error)
            report["visible_windows"] = visible_windows(process.pid)
            capture(output, "failure")
            raise
        finally:
            if process.poll() is None:
                try:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
                except PermissionError as error:
                    report["cleanup_error"] = str(error)
                    # The wrapper still shuts down this isolated X server.
            (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    assert os.environ.get("ARCFORGE_REPLAY_SESSION") == "x11", "Run on the isolated X11 replay desktop"
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
