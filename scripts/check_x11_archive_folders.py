"""Open a saved ZIP through the File menu in a disposable X11 session."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_go import keys, snapshot, wait, walk
from check_wayland_window_captions import capture
from check_x11_archive_open_scroll import xdotool
from check_x11_document_windows import visible_windows


def run(program, output, source):
    if (os.getenv("ARCFORGE_REPLAY_SESSION") != "x11"
            or Path(os.environ["XDG_RUNTIME_DIR"]) != output.parent / "runtime"
            or Path(os.environ["XDG_CONFIG_HOME"]) != output.parent / "config"
            or Path(os.environ["XDG_DATA_HOME"]) != output.parent / "data"):
        raise RuntimeError("Run through run_linux_desktop_replay.sh in a disposable X11 session")
    output.mkdir()
    # The frame check compares every pixel twice. A blinking GTK caret
    # can alternate between successive captures on the slower runners.
    gtk = output.parent / "config" / "gtk-4.0"
    gtk.mkdir(exist_ok=True)
    with (gtk / "settings.ini").open("x") as settings_file:
        settings_file.write("[Settings]\ngtk-cursor-blink=false\n")
    settings = output / "settings"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "favorites_visible": False, "inspector_visible": False,
        "window": {"width": 980, "height": 720},
    }) + "\n")
    archive = output / "Field Notes.zip"
    with zipfile.ZipFile(archive, "x") as fixture:
        for name in ["Budget.csv", "Notes.txt", "Schedule.txt", "Research/Guide.md"]:
            fixture.writestr(zipfile.ZipInfo(name, (2026, 8, 24, 10, 30, 0)),
                             f"Field Notes — {name}\n")
    before = archive.read_bytes()
    env = dict(os.environ, ARCFORGE_PORTABLE_HOME=str(settings), WINIT_UNIX_BACKEND="x11")
    env["PATH"] = str(program.parent) + os.pathsep + env["PATH"]
    desktop = pyatspi.Registry.getDesktop(0)

    def nodes():
        for app in desktop:
            if app.name == "arcforge":
                yield from walk(app)

    def find(name, role=None):
        for item in nodes():
            if role and item.getRoleName() != role:
                continue
            if (item.name or "").split(",")[0] == name:
                return item

    def point(name, role=None):
        item = find(name, role)
        if item is not None:
            box = item.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
            if box.width > 0 and box.height > 0:
                return str(box.x + box.width // 2), str(box.y + box.height // 2)

    def hover(name, role=None):
        xdotool("mousemove", *wait("menu item " + name, lambda: point(name, role)))

    def step(name):
        time.sleep(0.35)
        capture(output, name)
        print(name, flush=True)

    def diagnostics():
        (output / "controls.txt").write_text("\n".join(
            f"{item.getRoleName()} {item.name}" for item in nodes()))

    def manage(*args):
        data = subprocess.check_output([cli, "mount", "--json", *args],
                                       env=env, timeout=16, text=True)
        record = json.loads(data)
        assert record["kind"] == "mount" and record["schema_version"] == 2, record
        return record["data"]

    def folders():
        return manage("--list")["folders"]

    def opened(selected=archive):
        items = folders()
        if items:
            assert len(items) == 1, items
            first, = items
            assert first["read_only"] is True and first["archive"] == selected.name, items
            path = Path(first["path"])
            assert path.parent == Path(env["XDG_RUNTIME_DIR"]) / "arcforge"
            if (path / "Notes.txt").is_file():
                return path

    def files_window(folder):
        # The launcher owns a separate top-level window. It can recycle
        # one already showing the folder after another ShowFolders call.
        found = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--name", "^" + folder.name + "$"],
            text=True, capture_output=True, timeout=7)
        if found.returncode == 0:
            return found.stdout.splitlines()[-1]
        assert found.returncode == 1, found.stderr

    def close_files(folder):
        window = files_window(folder)
        if window:
            xdotool("windowactivate", "--sync", window)
            keys("ctrl+w")
            wait("leaving the open directory", lambda: not files_window(folder))

    def verify_names(folder):
        # GTK's grid items are deeper than the ArcForge table and some
        # GTK versions expose only the frame to AT-SPI. Read the actual
        # visible window, never the ArcForge listing in the background.
        frame = output / "files.png"
        subprocess.run(["import", "-window", files_window(folder), str(frame)],
                       check=True, timeout=8)
        text = subprocess.check_output([
            "tesseract", str(frame), "stdout", "--psm", "11"
        ], text=True, timeout=10)
        (output / "files.txt").write_text(text)
        folded = "".join(text.lower().split())
        return "notes.txt" in folded and "budget.csv" in folded

    def activate():
        xdotool("windowactivate", "--sync", window)
        wait("ArcForge focus", lambda: xdotool("getactivewindow") == window)

    def visit_menu(action):
        activate()
        keys("alt+f")
        hover("Mounted Archives")
        hover("Field Notes.zip", "menu item")
        hover(action)

    def inspect(folder, requests):
        assert (folder / "Research/Guide.md").read_text() == "Field Notes — Research/Guide.md\n"
        wait("ShowFolders on the session bus",
             lambda: (output / "show.log").read_text().count(folder.as_uri()) >= requests)
        wait("GNOME Files showing the archive", lambda: files_window(folder))
        wait("the names in Files", lambda: verify_names(folder))
        print("Verified the exact ShowFolders URI and two visible names in Files.", flush=True)

    def check_launcher():
        # Dispatch through GIO with a real desktop entry. The existing
        # document must receive the request via its own session bus.
        source_dir = Path(__file__).resolve().parents[1] / "assets/brand"
        launcher = source_dir / "org.stokaro.arcforge.folder.desktop"
        report = output / "show.log"
        child = output / "-Second 日本語.zip"
        with zipfile.ZipFile(child, "x") as archive_file:
            archive_file.writestr("Notes.txt", "Second document")
            archive_file.writestr("Budget.csv", "Total,5")
        original = child.read_bytes()

        def existing():
            return next((key for key, title in visible_windows(proc.pid).items()
                         if title == f"{child.name} — ArcForge"), None)

        # The second window must receive the command, even when the first
        # window has focus and already displays a different archive.
        subprocess.run([program, "--", child], env=env, timeout=16, check=True)
        second = wait("opening the second archive", existing)
        activate()
        previous = report.read_text().count("member=OpenAsFolder")
        subprocess.run(["gio", "launch", launcher, child], env=env, timeout=16, check=True)
        folder = wait("Open With in the existing window", lambda: opened(child))
        wait("a second launch routed to the original instance",
             lambda: report.read_text().count("member=OpenAsFolder") > previous)
        assert proc.poll() is None
        assert (folder / "Notes.txt").read_text() == "Second document"
        assert not (folder / "Schedule.txt").exists()
        wait("ShowFolders on the child", lambda: folder.as_uri() in report.read_text())
        wait("GNOME Files showing the child", lambda: files_window(folder))
        wait("files from the child", lambda: verify_names(folder))
        assert visible_windows(proc.pid)[window] == f"{archive.name} — ArcForge"
        assert existing() == second
        step("05-open-with-second-window")
        close_files(folder)
        assert manage("--unmount", folder)["unmounted"] == str(folder)
        wait("leaving the launched folder", lambda: not folders() and not folder.exists())
        xdotool("windowactivate", "--sync", second)
        keys("alt+F4")
        wait("the second archive to close", lambda: not existing())
        assert child.read_bytes() == original

    def check_consent():
        nonlocal proc, window
        from check_linux_file_transfer import HELPER, helper_running

        def active_question(phrase):
            try:
                owner = xdotool("getwindowpid", xdotool("getactivewindow"))
                task = Path("/proc") / owner
                if Path(os.readlink(task / "exe")).name != HELPER or not helper_running(proc):
                    return
                arguments = (task / "cmdline").read_bytes().split(b"\0")
                if any(phrase.encode() in arg for arg in arguments):
                    return arguments
            except (FileNotFoundError, PermissionError, subprocess.CalledProcessError):
                return

        def ask(stem):
            activate()
            keys("alt+f")
            hover("Open as Folder")
            xdotool("click", "1")
            wait("the folder consent question", lambda: active_question("for other apps?"))
            assert not folders()
            step(stem)

        def unlock(retry=False):
            args = wait("the private password field", lambda: active_question("for this folder."))
            assert not any(arg.startswith(b"--remember") for arg in args)
            assert (b"--retry=yes" in args) == retry
            assert not folders()

        def leave(folder):
            close_files(folder)
            assert manage("--unmount", folder)["unmounted"] == str(folder)
            wait("removing the protected mount", lambda: not folders() and not folder.exists())

        def retained(folder):
            # Report only matches in this isolated user's profile. Both data
            # locations are set by run_linux_desktop_replay.sh before D-Bus.
            recent = Path(env["XDG_DATA_HOME"]) / "recently-used.xbel"
            cache = Path(env["XDG_CACHE_HOME"]) / "thumbnails"
            marker = (folder.as_uri() + "/").encode()
            return dict(recent_files=recent.is_file() and marker in recent.read_bytes(),
                        thumbnails=sum(marker in f.read_bytes() for f in cache.rglob("*.png")
                                       if f.is_file()))

        sample = output / "Notes.txt"
        sample.write_text("Test entry for a protected folder.\n")
        picture = output / "Badge.svg"
        picture.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96">'
                           '<circle cx="48" cy="48" r="44" fill="#13765b"/></svg>')
        evidence = {}
        for suffix in ["zip", "7z"]:
            hidden = suffix == "7z"
            chosen = output / ("Private." + suffix)
            cmd = [cli, "create", chosen, sample, picture, "--format", suffix, "--password-stdin"]
            if hidden:
                cmd.append("--encrypt-names")
            # Synthetic data only. The password typed here is never a user credential.
            subprocess.run(cmd, input=b"sage\n", env=env, check=True, capture_output=True, timeout=30)
            original = chosen.read_bytes()
            proc = subprocess.Popen([program, "--", chosen], env=env, stdout=log, stderr=log)
            if hidden:
                wait("the initial 7z question", lambda: active_question("Enter the password"))
                time.sleep(0.35)
                keys(*"sage", "Return")
            wait("the protected listing", lambda: find("Notes.txt", "table row"))
            window = wait("the archive window", lambda: next(
                (key for key, title in visible_windows(proc.pid).items() if chosen.name in title), None))
            ask("09-protected-names" if hidden else "06-protected-contents")
            keys("Return" if hidden else "Escape")
            wait("canceling consent", lambda: not helper_running(proc))
            assert not folders()
            if not hidden:
                ask("06a-default")
                keys("Return")
                folder = wait("read-only public names", lambda: opened(chosen))
                wait("the locked folder in Files", lambda: files_window(folder))
                try:
                    (folder / sample.name).read_bytes()
                except PermissionError:
                    pass
                else:
                    raise AssertionError("ordinary consent exposed a protected entry")
                assert not helper_running(proc)
                leave(folder)
            ask("10-unlock-names" if hidden else "07-unlock-files")
            keys("alt+u")
            unlock()
            if not hidden:
                step("07a-folder-password")
                keys(*"wrong", "Return")
                wait("retry shown", lambda: active_question("--retry=yes"))
                unlock(retry=True)
                step("07b-retry")
            time.sleep(0.35)
            keys(*"sage", "Return")
            folder = wait("the authorized view", lambda: opened(chosen))
            wait("the unlocked folder in Files", lambda: files_window(folder))
            assert (folder / sample.name).read_bytes() == sample.read_bytes()
            assert (folder / picture.name).read_bytes() == picture.read_bytes()
            time.sleep(2)
            step("11-seven-zip-view" if hidden else "08-unlocked-view")
            assert not helper_running(proc)
            leave(folder)
            time.sleep(0.5)
            evidence[suffix] = retained(folder)
            assert chosen.read_bytes() == original
            activate()
            keys("alt+F4")
            assert proc.wait(timeout=12) == 0
            assert not folders()
        report = output / "replay.json"
        report.write_text(json.dumps({**json.loads(report.read_text()),
                                     "protected_after_unmount": evidence}, indent=2) + "\n")

    def check_stop():
        """Give up on a large archive while the folder still opens."""
        nonlocal proc, window
        large = output / "Field Records.zip"
        with zipfile.ZipFile(large, "x") as fixture:
            for number in range(150_000):
                fixture.writestr(f"Record {number:06}.txt", b"")
        proc = subprocess.Popen([program, "--", large], env=env, stdout=log, stderr=log)
        wait("the large listing", lambda: find("Record 000000.txt", "table row"))
        window = wait("the large archive window", lambda: next(
            (key for key, title in visible_windows(proc.pid).items() if large.name in title), None))
        activate()
        keys("alt+f")
        hover("Open as Folder")
        xdotool("click", "1")
        stop = wait("Stop beside the status", lambda: point("Stop"))
        # The spinner moves, so no two frames are equal.
        snapshot(output / "12-stop-opening.png")
        xdotool("mousemove", *stop, "click", "1")
        wait("the canceled opening", lambda: find("Opening the folder was canceled."))
        assert not folders()
        step("13-stopped")
        keys("alt+F4")
        assert proc.wait(timeout=12) == 0
        time.sleep(1)
        assert not folders()

    def check_live():
        folder = wait("the read-only mount", opened)
        inspect(folder, 1)
        time.sleep(0.8)
        step("02-archive-in-files")
        gio = subprocess.check_output(["gio", "mount", "-li"], text=True, timeout=10)
        advertised = str(folder) in gio or folder.as_uri() in gio
        print("Mount reported by gio mount:", advertised, flush=True)
        visit_menu("Open Folder")
        step("03-mounted-archives")
        xdotool("click", "1")
        inspect(folder, 2)
        assert opened() == folder
        close_files(folder)
        visit_menu("Unmount")
        step("04-unmount")
        xdotool("click", "1")
        wait("only the chosen mount to leave", lambda: not folders() and not folder.exists())
        check_launcher()
        activate()
        keys("alt+f")
        hover("Open as Folder")
        xdotool("click", "1")
        other = wait("the second mount", opened)
        inspect(other, 1)
        assert other != folder
        activate()
        keys("alt+F4")
        assert proc.wait(timeout=12) == 0
        assert opened() == other
        assert (other / "Notes.txt").read_text() == "Field Notes — Notes.txt\n"
        close_files(other)
        assert manage("--unmount", other)["unmounted"] == str(other)
        wait("the last folder to leave", lambda: not folders() and not other.exists())
        (output / "replay.json").write_text(json.dumps({
            "source": source, "file_manager": "GNOME Files", "show_folders_calls": 4,
            "mounted": 3, "open_with_running": True, "opened_existing": 1, "unmounted_by_menu": 1,
            "survived_window_close": True, "unmounted_by_cli": 2,
            "reported_by_gio": advertised,
        }, indent=2) + "\n")

    cli = program.with_name("afc")
    live = Path("/dev/fuse").is_char_device()
    if live:
        assert not folders()
    with (output / "app.log").open("wb") as log, (output / "show.log").open("wb") as calls:
        monitor = None
        if live:
            monitor = subprocess.Popen([
                "dbus-monitor", "--session", "type='method_call',"
                "interface='org.freedesktop.FileManager1',member='ShowFolders'",
                "type='method_call',member='OpenAsFolder'",
            ], stdout=calls, stderr=log)

        proc = subprocess.Popen([program, "--", archive], env=env, stdout=log, stderr=log)
        try:
            def loaded():
                if proc.poll() is not None:
                    raise RuntimeError("The application stopped. " + (output / "app.log").read_text()[-500:])
                return find("Notes.txt", "table row")

            wait("the saved ZIP", loaded)
            window = xdotool("getactivewindow")
            keys("alt+f")
            hover("Open as Folder")
            step("01-open-as-folder")
            xdotool("click", "1")
            if not live:
                time.sleep(1.5)
                step("02-missing-fuse")
                diagnostics()
                failure = subprocess.run([cli, "mount", "--json", "--", archive], env=env,
                                         capture_output=True, timeout=16)
                print(failure.returncode, failure.stdout, failure.stderr, flush=True)
                assert failure.returncode != 0
                why = json.loads(failure.stderr)["data"]["error"]["detail"]
                assert "/dev/fuse" in why and why in (output / "controls.txt").read_text()
            else:
                check_live()
                check_consent()
                check_stop()
        except Exception:
            import traceback
            traceback.print_exc()
            diagnostics()
            with (output / "windows.txt").open("w") as stream:
                for app in desktop:
                    print("application", app.name, file=stream)
                    for item in walk(app):
                        if item.name:
                            print(item.getRoleName(), item.name, file=stream)
            capture(output, "failed")
            raise
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            if monitor is not None:
                monitor.terminate()
                monitor.wait(timeout=5)
                for item in folders():
                    if item["archive"] in (archive.name, "-Second 日本語.zip", "Private.zip", "Private.7z"):
                        close_files(Path(item["path"]))
                        subprocess.run([cli, "mount", "--unmount", item["path"]], env=env, timeout=16)
    assert archive.read_bytes() == before


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
