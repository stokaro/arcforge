"""Replay ZIP Portable Cleanup through File and its owned Wayland review."""

import json
import os
import platform
import struct
import subprocess
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_close import active_helper, click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, showing


COMMAND = "portable cleanup"
REVIEW_TEXT = ("portable cleanup", "2 archive entries", "1 unverified candidate", "resource fork", ".ds_store")
# Root coordinates for the two fixed nested desktops. OCR each dialog region
# independently so surrounding archive rows cannot be inserted into its text.
REVIEW_REGIONS = {
    "gnome": ((1060, 610, 760, 430), (1450, 1094, 340, 80)),
    "plasma": ((575, 228, 290, 323), (590, 551, 260, 50)),
}


def focused_names(root):
    return [node.name for node in walk(root) if node.name
            and node.getState().contains(pyatspi.STATE_SHOWING)
            and node.getState().contains(pyatspi.STATE_FOCUSED)]


def normalized(label):
    return label.strip().rstrip(".…").casefold()


def make_archive(fixture):
    sidecar = struct.pack(">II16xHIII", 0x00051607, 0x00020000, 1, 2, 38, 4) + b"fork"
    with ZipFile(fixture, "x") as archive:
        for name, body in [("notes.txt", b"document bytes"), (".DS_Store", b"ordinary user file"),
                           ("__MACOSX/", b""), ("__MACOSX/._notes.txt", sidecar)]:
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), body)


def review_text(frame, region, page_mode):
    x, y, width, height = region
    cropped = subprocess.check_output(
        ["convert", str(frame), "-crop", f"{width}x{height}+{x}+{y}", "+repage", "png:-"],
        timeout=6,
    )
    text = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", str(page_mode)],
                                   input=cropped, stderr=subprocess.DEVNULL, timeout=6)
    return " ".join(text.decode().casefold().split())


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("XDG_SESSION_TYPE") == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE,
        "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290},
    }) + "\n")
    archive = OUTPUT / "Portable Review.zip"
    make_archive(archive)
    original = archive.read_bytes()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    trace = OUTPUT / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{archive.name} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine(),
              "input": "XTEST to nested Wayland", "frames": [], "menu_focus": [], "helpers": []}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, archive], env=env, stdout=stream, stderr=subprocess.STDOUT)
    desktop_name = "plasma" if "kde" in report["desktop"].casefold() else "gnome"
    body_region, button_region = REVIEW_REGIONS[desktop_name]

    def rendered_review(scene):
        frame = OUTPUT / "last-review.png"
        subprocess.run(["import", "-window", "root", str(frame)], check=True, timeout=6)
        body = review_text(frame, body_region, 6)
        button = review_text(frame, button_region, 7)
        report["last_review"] = {"body": body, "button": button}
        if all(text in body for text in REVIEW_TEXT) and button == "stage removals":
            frame.replace(OUTPUT / f"{scene}.png")
            report["frames"].append(scene)
            return True
        return False

    def owner():
        # A staged edit adds an asterisk to the title. Focus belongs to the
        # original archive surface across both the title change and Undo.
        return any(state["surface"] == archive_surface and state["keyboard_focus"]
                   for state in window_state(trace).values())

    def helper():
        return next((name for name in ("arcforge-alert-kde", "arcforge-alert-gtk")
                     if active_helper(app, name)), None)

    try:
        state = wait("the archive's Wayland surface", lambda: window_state(trace).get(title))
        archive_surface = state["surface"]
        if not state["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
        wait("the archive owns keyboard input", owner)
        root = wait("the archive table and original rows", lambda: next(
            (program for program in desktop if showing(program, "Name", "column header")
             and showing(program, "notes.txt") and showing(program, "__MACOSX")), None))
        capture(OUTPUT, "01-original")
        report["frames"].append("01-original")

        def review(frame_menu, frame_alert):
            key("alt+f")
            wait("a visible File menu item", lambda: any(
                node.getRoleName() == "menu item" and node.getState().contains(pyatspi.STATE_SHOWING)
                for node in walk(root)))
            seen = []
            report["menu_focus"].append(seen)
            for _ in range(45):
                labels = focused_names(root)
                if not seen or labels != seen[-1]:
                    seen.append(labels)
                if any(normalized(label) == COMMAND for label in labels):
                    capture(OUTPUT, frame_menu)
                    report["frames"].append(frame_menu)
                    key("Return")
                    break
                key("Down")
                time.sleep(0.13)
            else:
                raise AssertionError(f"File did not focus Portable Cleanup: {seen}")
            report["helpers"].append(wait("the packaged native cleanup dialog helper", helper))
            wait("the rendered cleanup plan and Stage Removals button", lambda: rendered_review(frame_alert))

        review("02-cleanup-command", "03-review")
        key("Escape")
        wait("the cleanup review closes on Escape", lambda: helper() is None)
        wait("Escape restores archive keyboard focus", owner)
        wait("both original rows after cancel", lambda: showing(root, "__MACOSX") and showing(root, "notes.txt"))
        assert archive.read_bytes() == original
        capture(OUTPUT, "04-canceled")
        report["frames"].append("04-canceled")

        review("05-reopened-command", "06-review-for-stage")
        x, y, width, height = button_region
        click((x + width // 2, y + height // 2))
        wait("the owned review closes after Stage Removals", lambda: helper() is None)
        wait("the archive regains keyboard focus", owner)
        wait("the staged folder is absent and notes remain", lambda: (
            showing(root, "notes.txt") and showing(root, ".DS_Store") and showing(root, "__MACOSX") is None))
        capture(OUTPUT, "07-staged")
        report["frames"].append("07-staged")
        key("ctrl+z")
        wait("Undo restores the original folder", lambda: showing(root, "__MACOSX"))
        capture(OUTPUT, "08-undone")
        report["frames"].append("08-undone")
        assert archive.read_bytes() == original
        assert ".export_toplevel(" in trace.read_text(errors="replace")
        report.update(status="verified", escape_restores_focus=True, staging_is_undoable=True,
                      source_unchanged=True)
    except Exception as error:
        report["failure"] = str(error)
        if app.poll() is None:
            try:
                capture(OUTPUT, "failure")
            except (OSError, subprocess.SubprocessError):
                pass
        raise
    finally:
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)


if __name__ == "__main__":
    run()
