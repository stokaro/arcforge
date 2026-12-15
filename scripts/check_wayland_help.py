"""Exercise Help commands in a disposable GNOME or Plasma Wayland desktop."""

from contextlib import suppress
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
from urllib.parse import parse_qs, unquote, urlsplit

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, pointer_position
from check_wayland_archive_availability import MENU_ROLES, SHORTCUT
from check_wayland_archive_go import keys, walk
from check_wayland_detached_preview import clipboard
from check_wayland_open_preview_save import wait
from check_wayland_pane_replay import App, Desktop, ocr
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from receive_wayland_help import TITLE as VIEWER_TITLE
from verify_internal_archive_edits import create, digest

DESKTOP_ID = "org.stokaro.ArcForge.HelpReplay.desktop"
ARCHIVE_NAME = "ArchiveHelpPrivateSentinel.zip"


def register_viewer(output, application):
    environment = {"XDG_DATA_HOME": "data", "XDG_CONFIG_HOME": "config", "XDG_RUNTIME_DIR": "runtime"}
    if not all(Path(os.environ[key]).resolve() == output.parent / name for key, name in environment.items()):
        raise SystemExit("Use the disposable profile from run_linux_desktop_replay.sh.")
    os.environ["ARCFORGE_HELP_BUNDLE"] = str(application.parent)
    applications = Path(os.environ["XDG_DATA_HOME"]) / "applications"
    applications.mkdir(exist_ok=True)
    receiver = Path(__file__).with_name("receive_wayland_help.py")
    types = ("x-scheme-handler/https", "text/markdown", "text/plain")
    with (applications / DESKTOP_ID).open("x") as entry:
        entry.write("[Desktop Entry]\nType=Application\nName=ArcForge Help receiver\n"
                    f'Exec="{sys.executable}" "{receiver}" %u\n'
                    f"Terminal=false\nStartupNotify=true\nMimeType={';'.join(types)};\n")
    with (Path(os.environ["XDG_CONFIG_HOME"]) / "mimeapps.list").open("a") as defaults:
        defaults.write("[Default Applications]\n" + "".join(f"{kind}={DESKTOP_ID};\n" for kind in types))
    subprocess.run(["update-desktop-database", str(applications)], check=True, timeout=10)
    for kind in types:
        selected = subprocess.check_output(["gio", "mime", kind], text=True, timeout=5).splitlines()[0]
        assert selected.rsplit(": ", 1)[-1] == DESKTOP_ID, (kind, selected)


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    register_viewer(output, application)
    archive = output / ARCHIVE_NAME
    create(archive)
    original = digest(archive)
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source": source, "binary_sha256": digest(application),
              "session": session, "fixture_sha256": original, "actions": {}}
    app = None

    def elements(root):
        return (node for node in walk(root) if node.getState().contains(pyatspi.STATE_SHOWING))

    def workspace_nodes():
        app.alive()
        root = next((node for node in accessibility if node.name == "arcforge"), None)
        return elements(root) if root is not None else ()

    def workspace():
        return next((state for title, state in window_state(app.trace).items()
                     if ARCHIVE_NAME in title and state.get("keyboard_focus") and state.get("surface")), None)

    def item_named(label):
        def in_help_popup(node):
            parent = node.parent
            while parent is not None:
                if parent.getRoleName() == "menu" and parent.name == "Help":
                    return True
                parent = parent.parent
            return False

        def matches(node):
            name = node.name or ""
            shortcut = name[len(label):].replace(" ", "")
            return name == label or (name.startswith(f"{label} ")
                                     and (SHORTCUT.fullmatch(shortcut) or shortcut == "F1"))

        return next((node for node in workspace_nodes() if node.getRoleName() in MENU_ROLES
                     and in_help_popup(node) and matches(node)), None)

    def trigger(command):
        report["stage"] = command
        keys("alt+h")
        # Release Notes identifies the popup even when the Help action has
        # the same accessible name as the top-level heading.
        wait("the open Help popup", lambda: item_named("Release Notes"))
        item = wait(f"the enabled {command} action", lambda: item_named(command))
        assert item.getState().contains(pyatspi.STATE_ENABLED), command
        rect = item.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (rect.x + rect.width // 2, rect.y + rect.height // 2)
        screen = tuple(value + offset for value, offset in zip(point, origin))
        visited = pointer_position(desktop, app, surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, visited)), (point, visited)
        xdotool("click", "1")

    def active_window(title):
        for root in accessibility:
            for node in root:
                if node.name == title and node.getState().contains(pyatspi.STATE_ACTIVE):
                    return node
        return None

    def save(name):
        desktop.frame().save(output / f"{name}.png")

    def check_private(text):
        forbidden = (str(output), str(archive), ARCHIVE_NAME, socket.gethostname(), "/home/", "/tmp/")
        assert all(value.casefold() not in text.casefold() for value in forbidden), "The report contains private identifiers."

    def open_help(command, label):
        receipt = output / "viewer.json"
        receipt.unlink(missing_ok=True)
        trigger(command)
        wait(f"the configured handler to receive {command}", receipt.is_file)
        wait("the handler window to be active", lambda: active_window(VIEWER_TITLE))
        received = json.loads(receipt.read_text())
        target = urlsplit(received["target"])
        if command in {"Release Notes", "License and Notices"}:
            document = Path(unquote(target.path)).resolve()
            assert document == application.parent / label, received
        else:
            assert (target.scheme, target.netloc) == ("https", "github.com"), received
            assert target.path == label, received
            if command == "Report an Issue…":
                issue_text = parse_qs(target.query)["body"][0]
                assert "What happened" in issue_text and "ArcForge" in issue_text and "x86_64" in issue_text, received
                check_private(issue_text)
        save(f"{len(report['actions']) + 1:02d}-handler")
        report["actions"][command] = {"active_handler": True, "target": label}
        keys("ctrl+q")
        wait("focus back in the archive after closing the handler", workspace)

    try:
        app = App(application, output / "application", desktop, archive)
        surface = wait("the archive workspace focused", workspace)["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(value - coordinate for value, coordinate in zip(ORIGIN_PROBE, anchor))
        open_help("Help", f"/stokaro/arcforge/blob/{source}/docs/zip-browser.md")
        open_help("Release Notes", "docs/release-notes.md")
        open_help("License and Notices", "THIRD_PARTY_NOTICES.md")
        open_help("Report an Issue…", "/stokaro/arcforge/issues/new")

        trigger("Copy Diagnostics")
        diagnostic = wait("the ArcForge diagnostics on the clipboard", clipboard).decode()
        check_private(diagnostic)
        assert "ArcForge" in diagnostic and source in diagnostic, "Diagnostics lack build identity."
        assert "System:" in diagnostic and "x86_64" in diagnostic and "Providers:" in diagnostic, (
            "Diagnostics lack system or provider information."
        )
        report["actions"]["Copy Diagnostics"] = {"redacted": True, "bytes": len(diagnostic.encode())}
        save("05-diagnostics-copied")

        trigger("Desktop Setup…")

        def setup_dialog():
            return next((node for root in accessibility for node in elements(root)
                         if node.name == "Copy Report" and node.getRoleName() in {"button", "push button"}), None)

        wait("the system Desktop Setup dialog", setup_dialog)
        save("06-desktop-setup")
        keys("Return")
        wait("workspace focus after Desktop Setup", workspace)
        report["actions"]["Desktop Setup…"] = {"dialog_observed": True, "focus_returned": True}

        trigger("Show Settings File")

        def selected_settings():
            for root in accessibility:
                if root.name.casefold() not in {"nautilus", "dolphin", "org.gnome.nautilus", "org.kde.dolphin"}:
                    continue
                for node in elements(root):
                    if node.name == "settings.json" and node.getState().contains(pyatspi.STATE_SELECTED):
                        return root.name
            if session == "gnome":
                # Nautilus shows a selection status even when its icon-view
                # items don't expose the selected state through AT-SPI.
                terms = [word["text"].strip('“”"').casefold() for word in ocr(desktop.frame())]
                if any(first == "settings.json" and second == "selected" for first, second in zip(terms, terms[1:])):
                    return "GNOME Files"
            return None

        manager = wait("the file manager to select settings.json", selected_settings)
        save("07-settings-in-file-manager")
        report["actions"]["Show Settings File"] = {"selected": "settings.json", "file_manager": manager}
        assert digest(archive) == original
        report["source_bytes_unchanged"] = True
        report["status"] = "passed"
        report.pop("stage")
    except Exception:
        with suppress(Exception):
            save("failure")
        raise
    finally:
        try:
            if app is not None:
                app.close()
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
