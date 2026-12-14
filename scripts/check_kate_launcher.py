"""Replay a native drag from packaged ArcForge onto the pinned Kate launcher."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zipfile

from check_linux_file_transfer import Pointer, helper_running, keys, wait


def run(*args, **kwargs):
    kwargs.setdefault("check", True)
    return subprocess.run(args, timeout=15, **kwargs)


def frame(path):
    run("import", "-window", "root", str(path))


def ocr_point(path, word, region=None):
    cmd = ["tesseract", str(path), "stdout", "--psm", "11", "tsv"]
    lines = subprocess.run(cmd, check=True, text=True, capture_output=True, timeout=8).stdout
    for line in lines.splitlines()[1:]:
        data = line.split("\t")
        if len(data) == 12 and data[11] == word:
            x, y, width, height = (int(value) for value in data[6:10])
            if region is None or region(x, y):
                return x + width // 2, y + height // 2
    return None


def update_visible_question():
    import pyatspi

    for application in pyatspi.Registry.getDesktop(0):
        pending = [application]
        while pending:
            node = pending.pop()
            if node is None:
                continue
            try:
                if (node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                        and node.name == "Update"
                        and node.getState().contains(pyatspi.STATE_SHOWING)):
                    return node.queryAction().doAction(0)
                pending.extend(node)
            except (RuntimeError, LookupError):
                continue
    return False


def plasma_script(script):
    return run("gdbus", "call", "--session", "--dest", "org.kde.plasmashell",
               "--object-path", "/PlasmaShell", "--method", "org.kde.PlasmaShell.evaluateScript",
               script, capture_output=True, text=True).stdout


def pin_kate(output):
    # The shell registers its D-Bus service before loading the default panel.
    find_taskbar = """
        var task;
        for (const panel of panels()) {
            task = panel.widgets('org.kde.plasma.icontasks')[0];
            if (task) break;
        }
    """
    wait("Plasma loading the default icon task manager",
         lambda: "taskbar-ready" in plasma_script(find_taskbar + """
             if (task) print('taskbar-ready');
         """))
    result = plasma_script(find_taskbar + """
        task.currentConfigGroup = ['General'];
        task.writeConfig('launchers', ['applications:org.kde.kate.desktop']);
        task.reloadConfig();
        print(JSON.stringify(task.readConfig('launchers')));
    """)
    (output / "plasma-launchers.txt").write_text(result)
    assert "org.kde.kate.desktop" in result, result


def prepare(app, output, source):
    output.mkdir()
    (output / "profile").mkdir(mode=0o700)
    (output / "profile/settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 1080, "height": 720},
    }) + "\n")
    (output / "private").mkdir(mode=0o700)
    archive = output / "Launcher Sample.zip"
    payload = b"Archive member for the Kate launcher.\n"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as fixture:
        fixture.writestr("LauncherNote.txt", payload)
        fixture.writestr("Unselected.txt", b"Leave this member unchanged.\n")
    pin_kate(output)
    env = dict(os.environ, ARCFORGE_PORTABLE_HOME=str(output / "profile"),
               TMPDIR=str(output / "private"), WAYLAND_DEBUG="client",
               ARCFORGE_ALERT_GTK=str(app.with_name("arcforge-alert-gtk")))
    env.pop("DISPLAY", None)
    with (output / "arcforge.log").open("wb") as log:
        proc = subprocess.Popen([app, archive], env=env, stdout=log, stderr=subprocess.STDOUT)
    (output / "snapshot.json").write_text(json.dumps({"product_commit": source, "arcforge_pid": proc.pid}) + "\n")
    return proc, archive, payload


def find_launcher(pointer, output):
    if target := os.environ.get("KATE_LAUNCHER"):
        x, y = map(int, target.split(","))
        return x, y
    # Kate is the first pinned task on the default panel. Confirm its
    # native tooltip before acting.
    screen = run("xdotool", "getdisplaygeometry", capture_output=True, text=True)
    _, height = map(int, screen.stdout.split())
    for y in (height - 24, height - 33):
        for x in range(48, 169, 16):
            pointer.move((x, y))
            time.sleep(0.65)
            frame(output / "launcher.png")
            if ocr_point(output / "launcher.png", "Kate", lambda x, y: y > height - 180):
                return x, y
    raise AssertionError("Could not locate the native Kate task by its tooltip")


if __name__ == "__main__":
    app, output, source = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
    proc, archive, payload = prepare(app, output, source)
    try:
        def find_row():
            frame(output / "workspace.png")
            return ocr_point(output / "workspace.png", "LauncherNote.txt", lambda x, y: y < 800)
        row = wait("LauncherNote.txt in the packaged ArcForge archive table", find_row, 30)
        print(f"Archive entry center: {row}", flush=True)
        pointer = Pointer()
        target = find_launcher(pointer, output)
        print(f"Native Kate launcher center: {target}", flush=True)
        original = archive.read_bytes()
        pointer.move(target)
        frame(output / "launcher.png")
        pointer.press_and_move(row, target)
        frame(output / "held-before-escape.png")
        run("xdotool", "key", "Escape")
        pointer.release((900, 750))
        trace = output / "arcforge.log"
        wait("the canceled Wayland offer",
             lambda: ".cancelled(" in trace.read_text(errors="replace"))
        wait("the canceled drag cleaning up its files",
             lambda: not list((output / "private").rglob("copy-*")))
        assert run("pgrep", "-x", "kate", check=False).returncode == 1
        assert archive.read_bytes() == original
        print("Escape left no private copy and did not launch Kate.", flush=True)

        pointer.press_and_move(row, target)
        frame(output / "held-over-kate.png")
        pointer.release((900, 750))

        def received():
            copies = list((output / "private").rglob("LauncherNote.txt"))
            if len(copies) != 1 or copies[0].read_bytes() != payload:
                return None
            if not (copies[0].parent.parent / "copy.json").is_file():
                return None
            if str(copies[0]) not in run("ps", "-C", "kate", "-o", "args=", capture_output=True,
                                        text=True, check=False).stdout:
                return None
            return copies[0]
        copy = wait("Kate launched with the recorded copy and its original bytes", received)
        assert trace.read_text(errors="replace").count(".start_drag(") == 2
        assert archive.read_bytes() == original
        time.sleep(1)
        frame(output / "kate-open.png")
        print("Kate was launched by the pinned icon with the recorded copy.", flush=True)

        def kate_document():
            frame(output / "kate-open.png")
            return ocr_point(output / "kate-open.png", "member")
        document = wait("the original text in the Kate window", kate_document)
        pointer.click(document)
        keys("ctrl+a")
        new_text = "Updated from Kate on Wayland."
        run("xdotool", "type", "--clearmodifiers", new_text)
        keys("Return", "ctrl+s")
        edited = (new_text + "\n").encode()
        wait("Kate saving into the recorded copy", lambda: copy.read_bytes() == edited)
        wait("ArcForge asking to import the Kate save", lambda: helper_running(proc))
        assert archive.read_bytes() == original
        frame(output / "update-question.png")
        wait("the native GTK Update button accepting activation", update_visible_question)
        wait("the native question closing", lambda: not helper_running(proc))
        assert archive.read_bytes() == original
        frame(output / "staged.png")
        keys("ctrl+s")

        def archive_saved():
            with zipfile.ZipFile(archive) as result:
                return (result.testzip() is None
                        and sorted(result.namelist()) == ["LauncherNote.txt", "Unselected.txt"]
                        and result.read("LauncherNote.txt") == edited
                        and result.read("Unselected.txt") == b"Leave this member unchanged.\n")
        wait("ArcForge saving only the selected ZIP member", archive_saved)
        print("The Kate save staged one replacement and Save preserved the sibling.", flush=True)
        frame(output / "saved.png")
        (output / "report.json").write_text(json.dumps({
            "product_commit": source,
            "cancel_without_copy_or_launch": True,
            "kate_opened_recorded_copy": True,
            "update_staged_only": True,
            "save_preserved_unselected_zip_entry": True,
        }, indent=2) + "\n")
    finally:
        frame(output / "final.png")
        proc.terminate()
        proc.wait(timeout=10)
