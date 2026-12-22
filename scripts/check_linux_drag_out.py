"""Drag entries out of ArcForge to Thunar and Mousepad with real input in
the Openbox X11 session of run_linux_desktop_replay.sh (#540, #917).

ARCFORGE_X11_RECEIVER selects the destination. Use the same archive with
Files, Dolphin, Thunar and the Flatpak edition of GNOME Text Editor.

Run it as `DRIVER APP OUTPUT SOURCE` through run_linux_desktop_replay.sh x11.

1. A file dragged onto Thunar's folder is copied there with its bytes; the
   archive is unchanged. The cursor over Thunar is the theme's copy cursor.
2. Thunar asks before replacing a same-name file. Cancel preserves the
   existing bytes, and Replace copies the archive entry.
3. A folder dragged onto Thunar arrives with its contents.
4. Escape while the button is held writes nothing: no file in the folder
   and no new private copy.
5. A drag that comes back into the same ArcForge window adds nothing.
6. A file dragged onto Mousepad opens its private copy there. Saving in
   Mousepad asks "Do you want to update “Notes.txt” in “Drag.zip”?"; Update
   stages the change and ArcForge's Save writes it. Quitting keeps the copy
   Mousepad still has open.
7. Replace a watched file atomically, through both the dragged and the
   Open in Default App paths. Only Update followed by Save changes Drag.zip.
"""

import ctypes
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

import pyatspi
from gi.repository import GLib

import check_linux_file_transfer as base
from check_linux_file_transfer import Pointer, helper_running, keys, sha256, wait


class CursorImage(ctypes.Structure):
    _fields_ = [
        ("x", ctypes.c_short), ("y", ctypes.c_short),
        ("width", ctypes.c_ushort), ("height", ctypes.c_ushort),
        ("xhot", ctypes.c_ushort), ("yhot", ctypes.c_ushort),
        ("cursor_serial", ctypes.c_ulong),
        ("pixels", ctypes.POINTER(ctypes.c_ulong)),
        ("atom", ctypes.c_ulong),
        ("name", ctypes.c_char_p),
    ]


def cursor_name():
    """The name of the cursor X shows now, as Xcursor named it."""
    x11 = ctypes.CDLL("libX11.so.6")
    xfixes = ctypes.CDLL("libXfixes.so.3")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    x11.XFree.argtypes = [ctypes.c_void_p]
    xfixes.XFixesGetCursorImage.argtypes = [ctypes.c_void_p]
    xfixes.XFixesGetCursorImage.restype = ctypes.POINTER(CursorImage)
    display = x11.XOpenDisplay(None)
    assert display, "Unable to open the X11 display"
    try:
        image = xfixes.XFixesGetCursorImage(display)
        if not image:
            return None
        name = image.contents.name
        x11.XFree(image)
        return name.decode() if name else ""
    finally:
        x11.XCloseDisplay(display)


def copy_records():
    """The private copies ArcForge has recorded, by their folders."""
    root = Path(tempfile.gettempdir()).resolve() / f"arcforge-{os.getuid()}"
    return sorted(str(record.parent) for record in root.glob("session-*/*/copy.json"))


def copy_folders():
    """Every copy folder, recorded or not: ArcForge reserves folder numbers
    without touching the disk and writes a payload before its record."""
    root = Path(tempfile.gettempdir()).resolve() / f"arcforge-{os.getuid()}"
    return sorted(str(folder) for folder in root.glob("session-*/copy-*") if folder.is_dir())


def payload(record_folder, name):
    return next(Path(record_folder).rglob(name), None)


def thunar_conflict_button(name):
    """Find a visible button owned by Thunar through AT-SPI."""
    for application in pyatspi.Registry.getDesktop(0):
        if application.name.casefold() != "thunar":
            continue
        pending = list(application)
        while pending:
            node = pending.pop()
            if node is None:
                continue
            try:
                if (
                    node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                    and node.name.replace("_", "") == name
                    and node.getState().contains(pyatspi.STATE_SHOWING)
                ):
                    return node
                pending.extend(node)
            except GLib.Error:
                # GTK drops the dialog's accessibility objects as it closes.
                continue
    return None


class DragOut(base.Replay):
    def __init__(self, application, output, source, receiver):
        super().__init__(application, output, source)
        self.receiver = receiver
        self.report["receiver"] = receiver
        self.width, self.height = 1600, 1000
        self.top = 0
        self.archive = self.zip("Drag.zip", {
            "Guide café.txt": "guide\n",
            "Notes.txt": "first line\n",
            "Docs/Plan.txt": "plan\n",
            "Docs/Images/logo.png": "logo\n",
        })
        self.report["input"] = "XTEST pointer and xdotool keys on Xvfb with Openbox"

    def place(self, window, x, y, width, height):
        subprocess.run(["xdotool", "windowsize", window, str(width), str(height)], timeout=5, check=True)
        subprocess.run(["xdotool", "windowmove", window, str(x), str(y)], timeout=5, check=True)
        time.sleep(0.6)

    def geometry(self, window):
        shape = subprocess.run(["xdotool", "getwindowgeometry", "--shell", window],
                               capture_output=True, text=True, timeout=5).stdout
        values = dict(line.split("=", 1) for line in shape.split())
        return int(values["X"]), int(values["Y"]), int(values["WIDTH"]), int(values["HEIGHT"])

    def open_windows(self):
        """The destination on the left half, Drag.zip on the right."""
        command = {
            "nautilus": ["nautilus", "--new-window", str(self.inbox)],
            "dolphin": ["dolphin", str(self.inbox)],
            "thunar": ["thunar", str(self.inbox)],
            "flatpak": ["flatpak", "run", "--user", "org.gnome.TextEditor"],
        }[self.receiver]
        log = (self.output / f"{self.receiver}.log").open("wb")
        # Use the desktop's icon sizes in each file manager. Keep ArcForge
        # and the session portal on the same isolated X11 desktop.
        receiver_env = os.environ.copy()
        if self.receiver == "dolphin":
            receiver_env.update(XDG_CURRENT_DESKTOP="KDE", KDE_SESSION_VERSION="5")
        elif self.receiver == "nautilus" and Path("/usr/share/icons/Yaru").is_dir():
            config = self.output / "files-config"
            (config / "gtk-4.0").mkdir(parents=True)
            (config / "gtk-4.0" / "settings.ini").write_text("[Settings]\ngtk-icon-theme-name=Yaru\n")
            receiver_env["XDG_CONFIG_HOME"] = str(config)
        self.destination = subprocess.Popen(command, env=receiver_env, stdout=log, stderr=subprocess.STDOUT)
        self.processes.append(self.destination)
        title = "Text Editor|New Document|Draft" if self.receiver == "flatpak" else "Inbox"
        self.files_window = wait(f"the {self.receiver} window", lambda: self.window(title), 40)
        self.place(self.files_window, 0, 0, 660, 960)
        if self.receiver == "thunar":
            # Never change associations outside the disposable replay profile.
            assert Path(os.environ["XDG_CONFIG_HOME"]).resolve() == (self.output.parent / "config").resolve()
            # Mousepad also installs mousepad-settings.desktop.
            association = next(file.name for file in Path("/usr/share/applications").glob("*mousepad.desktop")
                               if "text/plain" in file.read_text())
            subprocess.run(["gio", "mime", "text/plain", association], check=True, timeout=5)
            default = subprocess.check_output(["gio", "mime", "text/plain"], text=True, timeout=5)
            assert default.splitlines()[0].endswith(association), default
            self.report["text_handler"] = association
        self.app = self.start(self.archive)
        self.app_window = self.archive_window(self.archive)
        # ArcForge is at least 900 points wide.
        self.place(self.app_window, 680, 0, 900, 760)
        self.activate(self.app_window)
        right = self.right = (680, 0, 1600, 760)
        self.rows = {
            name: wait(f"{name} in ArcForge", lambda name=name: self.locate(name, right), 40)
            for name in ("Guide", "Notes", "Docs")
        }
        x, y, width, height = self.geometry(self.files_window)
        self.drop_point = (x + width // 2, y + height * 2 // 3)
        self.report["points"] = {"rows": self.rows, self.receiver: self.drop_point}
        self.frame("x11-windows")
        return {}

    def drag(self, name, to, *, release=True):
        pointer = Pointer()
        pointer.press_and_move(self.rows[name], to)
        if release:
            pointer.release(self.rest())
        return pointer

    def reject_at_desktop(self):
        original = sha256(self.archive)
        before = copy_folders()
        self.activate(self.app_window)
        x, y, width, height = self.geometry(self.app_window)
        assert y + height < self.height - 30, "the release must be outside ArcForge"
        pointer = self.drag("Notes", self.drop_point, release=False)
        pointer.move((x + width // 2, self.height - 30))
        cursor = cursor_name()
        self.frame("x11-no-receiver")
        held = copy_folders()
        pointer.release(self.rest())
        time.sleep(1.0)
        assert before == held == copy_folders(), "a rejected drop created a private copy"
        assert not (self.inbox / "Notes.txt").exists()
        assert sha256(self.archive) == original
        return {"cursor": cursor}

    def release_file(self):
        original = sha256(self.archive)
        before = copy_folders()
        self.activate(self.app_window)
        pointer = self.drag("Guide", self.drop_point, release=False)
        time.sleep(0.8)
        cursor = cursor_name()
        self.frame("x11-drag-over-" + self.receiver)
        held = copy_folders()
        pointer.release(self.rest())
        assert held == before, "the held drag wrote a copy before release"
        received = self.inbox / "Guide café.txt"
        if self.receiver == "dolphin":
            # The normal Dolphin drop offers a choice of actions.
            wait("Dolphin's Copy Here menu", lambda: self.locate("Copy", (0, 0, 690, 990)), 12)
            self.frame("x11-dolphin-actions")
            keys("c")
        wait("the copy in Inbox", lambda: received.is_file() and received.read_bytes() == b"guide\n")
        assert sha256(self.archive) == original
        self.frame("x11-file-in-" + self.receiver)
        return {"cursor": cursor, "bytes": received.read_text()}

    def paste_folder(self):
        original = sha256(self.archive)
        self.activate(self.app_window)
        Pointer().click(self.rows["Docs"])
        keys("ctrl+c")
        time.sleep(1)
        assert not self.clipboard_files(), "files were offered while ArcForge was in front"
        self.focus_view(self.files_window)
        offered = wait("a file list on the clipboard", self.clipboard_files)
        assert len(offered) == 1 and offered[0].endswith("/Docs"), offered
        keys("ctrl+v")
        folder = self.inbox / "Docs"
        logo = folder / "Images" / "logo.png"
        wait("the nested clipboard copy", lambda: logo.is_file() and logo.read_bytes() == b"logo\n")
        assert (folder / "Plan.txt").read_bytes() == b"plan\n"
        assert sha256(self.archive) == original
        self.frame("x11-pasted-in-" + self.receiver)
        self.quit(self.app, self.app_window)
        assert not self.clipboard_files(), "ArcForge left files on the clipboard after quitting"
        assert logo.read_bytes() == b"logo\n" and (folder / "Plan.txt").read_bytes() == b"plan\n"
        return {"offered_one_folder": True, "cleared_at_quit": True}

    def drop_announcement(self):
        messages = {
            "Sent file paths. If a file opens empty, use Extract…",
            "Drop not confirmed. If a file opens empty, use Extract…",
        }
        for app in pyatspi.Registry.getDesktop(0):
            if app.get_process_id() != self.app.pid:
                continue
            pending = list(app)
            while pending:
                node = pending.pop()
                if node is None:
                    continue
                try:
                    if node.name in messages:
                        return node.name
                    pending.extend(node)
                except GLib.Error:
                    continue
        return None

    def release_to_editor(self):
        """A syntactically valid file URI cannot grant access to the host's /tmp."""
        self.activate(self.app_window)
        original = sha256(self.archive)
        before = set(copy_folders())
        pointer = self.drag("Notes", self.drop_point, release=False)
        time.sleep(0.8)
        self.frame("x11-over-editor")
        held = set(copy_folders())
        cursor = cursor_name()
        pointer.release(self.rest())
        assert before == held, "the held drag wrote a copy before release"
        time.sleep(3)
        self.frame("x11-after-editor-drop")
        new = set(copy_folders()) - before
        # The sandbox takes the URI. Its /tmp does not contain the host
        # payload. This must not be reported as a successful editor open.
        assert len(new) == 1, "the release did not deliver one URI"
        directory = new.pop()
        assert directory in copy_records()
        copy = payload(directory, "Notes.txt")
        assert copy is not None and copy.read_bytes() == b"first line\n"
        subprocess.run(["flatpak", "run", "--user", "--command=sh", "org.gnome.TextEditor",
                        "-c", 'test -f /.flatpak-info && test ! -e "$1"', "sh", str(copy)],
                       check=True, timeout=30)
        # A missing window or a crashed editor cannot count as a refusal.
        clients = subprocess.check_output(["flatpak", "ps", "--columns=application"], text=True, timeout=5)
        assert "org.gnome.TextEditor" in clients.split(), clients
        title = self.title(self.files_window)
        assert "Notes.txt" in title, "the editor never received the Notes.txt URI"
        message = wait("the accessible drop fallback", self.drop_announcement, 25)
        self.frame("x11-sandbox-fallback")
        assert not self.locate("first", (0, 0, 655, 995)), "the sandbox displayed the private file"
        assert sha256(self.archive) == original
        self.quit(self.app, self.app_window)
        return {"cursor": cursor, "host_copy": bool(held != set(copy_folders())),
                "displayed_contents": False, "editor_received_uri": True, "announcement": message}

    def copy_file_to_thunar(self):
        original = sha256(self.archive)
        before = copy_folders()
        pointer = Pointer()
        pointer.press_and_move(self.rows["Guide"], self.drop_point)
        time.sleep(0.8)
        over_thunar = cursor_name()
        self.frame("x11-drag-over-thunar")
        held = copy_folders()
        pointer.release(self.rest())
        assert held == before, f"the held drag wrote {held} before the release"
        received = self.inbox / "Guide café.txt"
        wait("Guide café.txt in Inbox", lambda: received.is_file() and received.read_bytes() == b"guide\n")
        assert sha256(self.archive) == original, "the drag changed Drag.zip"
        assert over_thunar and "copy" in over_thunar, f"the cursor over Thunar was {over_thunar!r}"
        # Thunar selects the new file: its white-on-blue label can defeat
        # Tesseract, so its status line counts as well.
        thunar = (0, 0, 660, 990)
        wait(
            "Thunar to show the file",
            lambda: any(self.locate(word, thunar) for word in ("Guide", "café", "bytes")),
            15,
        )
        self.frame("x11-file-in-thunar")
        return {"cursor_over_thunar": over_thunar, "bytes": received.read_text()}

    def resolve_thunar_name_conflict(self):
        destination = self.inbox / "Guide café.txt"
        previous = b"existing file in the drop folder\n"
        destination.write_bytes(previous)
        original = sha256(self.archive)

        def has_bytes(expected):
            try:
                return destination.read_bytes() == expected
            except FileNotFoundError:
                # Thunar can remove the old file before publishing its replacement.
                return False

        for choice, expected in (("Cancel", previous), ("Replace", b"guide\n")):
            self.activate(self.app_window)
            self.drag("Guide", self.drop_point)
            button = wait(f"Thunar's {choice} button", lambda: thunar_conflict_button(choice), 20)
            self.frame(f"x11-name-conflict-{choice.lower()}")
            assert destination.read_bytes() == previous, "Thunar replaced the existing file before confirmation"
            assert button.queryAction().doAction(0), f"Could not activate {choice}"
            wait(f"Thunar to close the {choice} question", lambda: not thunar_conflict_button(choice), 15)
            wait(f"destination bytes after {choice}", lambda: has_bytes(expected), 15)
            assert sorted(path.name for path in self.inbox.iterdir()) == [destination.name]
            assert sha256(self.archive) == original, f"{choice} changed the ZIP"
        self.frame("x11-name-conflict-replaced")
        return {"cancel_preserved_existing_bytes": True, "replace_wrote_entry_bytes": True, "zip_unchanged": True}

    def copy_folder_to_thunar(self):
        original = sha256(self.archive)
        self.drag("Docs", self.drop_point)
        folder = self.inbox / "Docs"
        wait("Docs in Inbox", lambda: (folder / "Images" / "logo.png").is_file()
             and (folder / "Images" / "logo.png").read_bytes() == b"logo\n")
        assert (folder / "Plan.txt").read_bytes() == b"plan\n"
        assert sha256(self.archive) == original, "the drag changed Drag.zip"
        self.frame("x11-folder-in-thunar")
        return {"folder": sorted(str(path.relative_to(self.inbox)) for path in folder.rglob("*"))}

    def escape_writes_nothing(self):
        # Escape goes to the window with the keyboard.
        self.activate(self.app_window)
        before = copy_folders()
        pointer = self.drag("Notes", self.drop_point, release=False)
        self.frame("x11-drag-before-escape")
        # A receiver may already have the planned paths but no files.
        held = copy_folders()
        if held != before:
            pointer.release(self.rest())
            raise AssertionError(f"the held drag wrote {held}")
        # Without --clearmodifiers, which would release the held button.
        subprocess.run(["xdotool", "key", "Escape"], check=True, timeout=5)
        time.sleep(0.6)
        pointer.release(self.rest())
        time.sleep(2.5)
        assert not (self.inbox / "Notes.txt").exists(), "the canceled drag wrote Notes.txt"
        assert copy_folders() == before, "the canceled drag wrote a private copy"
        return {}

    def own_window_refuses(self):
        original = sha256(self.archive)
        folders = copy_folders()
        before = sorted(path.name for path in self.inbox.iterdir())
        pointer = self.drag("Guide", self.drop_point, release=False)
        x, y, width, height = self.geometry(self.app_window)
        pointer.move((x + width // 2, y + height - 120))
        pointer.release(self.rest())
        for _ in range(10):
            assert self.app.poll() is None, "ArcForge exited on its own drop"
            assert not helper_running(self.app), "ArcForge offered to add its own entry"
            time.sleep(0.25)
        assert not self.staged(self.app_window), "the drop on ArcForge staged a change"
        assert sha256(self.archive) == original, "Drag.zip changed"
        after = sorted(path.name for path in self.inbox.iterdir())
        assert after == before, f"Inbox changed to {after}"
        assert copy_folders() == folders, "the self-drop wrote a private copy"
        return {}

    def helper_question(self):
        """The question the GTK alert helper shows, from its command line:
        the alert text of an ordinary file goes there."""
        for status in Path("/proc").glob("[0-9]*/cmdline"):
            try:
                arguments = status.read_bytes().split(b"\0")
            except OSError:
                continue
            if arguments and arguments[0].endswith(base.HELPER.encode()):
                return b" ".join(arguments).decode(errors="replace")
        return ""

    @staticmethod
    def replace_in_editor(copy):
        """Model saving to a sibling file and renaming it over the original."""
        original = copy.stat()
        changed = copy.read_bytes() + b"saved through a new file\n"
        with tempfile.NamedTemporaryFile(dir=copy.parent, delete=False) as sibling:
            sibling.write(changed)
        Path(sibling.name).replace(copy)
        assert original.st_ino != copy.stat().st_ino and copy.read_bytes() == changed
        return changed

    def compare_menu_copy(self, notes):
        """Exercise the context command with the real desktop association."""
        before = set(copy_records())
        original = sha256(self.archive)
        self.activate(self.app_window)
        guide = wait("Guide in ArcForge after Save", lambda: self.locate("Guide", self.right))
        Pointer().click(guide)
        subprocess.run(["xdotool", "click", "3"], check=True, timeout=5)
        command = wait("Open in Default App", lambda: self.locate("Default", self.right), 15)
        self.frame("x11-open-in-default-app")
        Pointer().click(command)
        wait("Mousepad to open the menu copy", lambda: self.window("Guide.*Mousepad"), 20)
        records = set(copy_records()) - before
        assert len(records) == 1, "the menu should hand off one copy"
        copy = payload(records.pop(), "Guide café.txt")
        assert copy and copy.read_bytes() == b"guide\n"
        changed = self.replace_in_editor(copy)
        wait("the update question for the menu copy", lambda: helper_running(self.app), 30)
        time.sleep(0.8)
        text = self.helper_question()
        assert "Do you want to update “Guide café.txt” in “Drag.zip”?" in text, text
        self.frame("x11-menu-update-question")
        keys("alt+u")
        wait("the menu update to be staged", lambda: self.staged(self.app_window), 20)
        assert sha256(self.archive) == original
        self.save(self.app_window, "Update from Open in Default App")
        with zipfile.ZipFile(self.archive) as archive:
            assert archive.read("Guide café.txt") == changed and archive.read("Notes.txt") == notes
        return {"same_update_question": True, "replaced_file_saved": True}

    def edit_in_mousepad(self):
        self.stop(self.destination)
        log = (self.output / "mousepad.log").open("wb")
        mousepad = subprocess.Popen(["mousepad"], stdout=log, stderr=subprocess.STDOUT)
        self.processes.append(mousepad)
        editor = wait("the Mousepad window", lambda: self.window("Mousepad"), 30)
        self.place(editor, 0, 0, 660, 960)
        before = set(copy_records())
        x, y, width, height = self.geometry(editor)
        self.drag("Notes", (x + width // 2, y + height // 2))
        opened = wait("Mousepad to open Notes.txt", lambda: self.window("Notes.txt"), 20)
        new = sorted(set(copy_records()) - before)
        assert len(new) == 1, f"the drop recorded {new}"
        copy = payload(new[0], "Notes.txt")
        assert copy is not None and copy.read_bytes() == b"first line\n", f"the private copy is {copy}"
        self.frame("x11-notes-in-mousepad")

        original = sha256(self.archive)
        self.activate(opened)
        keys("ctrl+End")
        subprocess.run(["xdotool", "type", "--delay", "40", "edited in Mousepad"], check=True, timeout=20)
        keys("Return", "ctrl+s")
        edited = b"first line\nedited in Mousepad\n"
        wait("Mousepad to save the copy", lambda: copy.is_file() and copy.read_bytes() == edited, 15)
        wait("ArcForge to ask about the change", lambda: helper_running(self.app), 30)
        time.sleep(0.8)
        question = self.helper_question()
        self.frame("x11-update-question")
        assert "Do you want to update “Notes.txt” in “Drag.zip”?" in question, question

        def edit(line):
            text = copy.read_bytes() + line.encode() + b"\n"
            self.activate(opened)
            keys("ctrl+End")
            subprocess.run(["xdotool", "type", "--delay", "40", line], check=True, timeout=20)
            keys("Return", "ctrl+s")
            wait("Mousepad to save the copy", lambda: copy.read_bytes() == text, 15)
            return text

        def asked(description, heading):
            wait(description, lambda: helper_running(self.app), 30)
            time.sleep(0.8)
            shown = self.helper_question()
            assert heading in shown, shown
            return shown

        # Not Now, then Quit: the quit question offers Update in Archive,
        # which stops quitting and stages the change.
        keys("alt+n")
        wait("the question to close", lambda: not helper_running(self.app), 15)
        self.activate(self.app_window)
        keys("ctrl+q")
        quitting = asked("ArcForge to ask when quitting", "Do you want to keep the changes made to “Notes.txt”?")
        assert "Update in Archive" in quitting, quitting
        self.frame("x11-quit-question")
        keys("alt+u")
        wait("the quit question to close", lambda: not helper_running(self.app), 15)
        time.sleep(1)
        assert self.app.poll() is None, "Update in Archive did not stop quitting"
        wait("the update to be staged", lambda: self.staged(self.app_window), 20)
        assert sha256(self.archive) == original, "Drag.zip changed before Save"

        # A newer change, Not Now, then Close Archive: the question before
        # closing offers Update in Archive, its default, which keeps the
        # archive open.
        second = edit("second edit")
        asked("ArcForge to ask about the newer change", "Do you want to update “Notes.txt” in “Drag.zip”?")
        keys("alt+n")
        wait("the question to close", lambda: not helper_running(self.app), 15)
        self.activate(self.app_window)
        keys("ctrl+w")
        before_closing = asked(
            "ArcForge to ask before closing",
            "Do you want to update “Notes.txt” in “Drag.zip” before closing it?",
        )
        self.frame("x11-before-closing-question")
        keys("Return")
        wait("the question to close", lambda: not helper_running(self.app), 15)
        time.sleep(1)
        assert self.staged(self.app_window), "the archive closed after Update in Archive"
        self.save(self.app_window, "Update save")
        with zipfile.ZipFile(self.archive) as archive:
            assert archive.read("Notes.txt") == second, "the save did not write the newer edit"
            assert archive.read("Guide café.txt") == b"guide\n"
        self.frame("x11-update-saved")

        # Save rewrote Drag.zip, and the copy follows its entry there: the
        # next change updates the saved archive in the same way.
        saved = sha256(self.archive)
        third = self.replace_in_editor(copy)
        asked("ArcForge to ask after Save", "Do you want to update “Notes.txt” in “Drag.zip”?")
        keys("alt+u")
        wait("the question to close", lambda: not helper_running(self.app), 15)
        wait("the update to be staged", lambda: self.staged(self.app_window), 20)
        # The last Save wrote the entry's modification time, and this one
        # writes the new time in its place, so there is nothing to review.
        assert sha256(self.archive) == saved
        self.save(self.app_window, "Update after save")
        assert not helper_running(self.app), "The save after Save asked for a review"
        with zipfile.ZipFile(self.archive) as archive:
            assert archive.read("Notes.txt") == third, "the save did not write the change made after Save"
        menu = self.compare_menu_copy(third)
        # A file opened from the menu, unlike a drag, can still be open
        # in the editor when ArcForge quits. Identify the exact question
        # before discarding the test copy we already verified in Drag.zip.
        self.activate(self.app_window)
        keys("ctrl+q")
        wait("exit or a decision about the menu copy",
             lambda: self.app.poll() is not None or helper_running(self.app), 20)
        if self.app.poll() is None:
            time.sleep(0.7)
            question_on_exit = self.helper_question()
            self.frame("x11-menu-copy-at-quit")
            assert "Do you want to keep the changes made to “Guide café.txt”?" in question_on_exit, question_on_exit
            assert "Delete" in question_on_exit and "Notes.txt" not in question_on_exit
            keys("alt+d")
        code = self.app.wait(timeout=20)
        assert code == 0, f"ArcForge quit with {code}"
        self.report.setdefault("exits", []).append(code)
        assert copy.read_bytes() == third, "quitting changed the copy Mousepad has open"
        return {
            "question": question.split(" ", 1)[-1][:200],
            "before_closing": before_closing.split(" ", 1)[-1][:200],
            "quitting": quitting.split(" ", 1)[-1][:300],
            "copy_kept_after_quit": True,
            "replaced_file_saved": True,
            "menu": menu,
        }

    def finish(self):
        for process in reversed(self.processes):
            self.stop(process)
        if not self.report["problems"]:
            self.report["status"] = "passed"
        (self.output / "report.json").write_text(base.json.dumps(self.report, indent=2) + "\n")
        print(base.json.dumps(self.report, indent=2))

    def run(self):
        try:
            self.step(f"{self.receiver} and ArcForge side by side", self.open_windows)
            if not self.report["problems"]:
                self.step("Escape during the drag writes nothing", self.escape_writes_nothing)
                self.step("A drop back on ArcForge adds nothing", self.own_window_refuses)
                self.step("A release over the desktop writes nothing", self.reject_at_desktop)
                if self.receiver == "thunar":
                    self.step("A file dragged to Thunar is copied there", self.copy_file_to_thunar)
                    self.step("Thunar resolves a same-name drop", self.resolve_thunar_name_conflict)
                    self.step("A folder dragged to Thunar arrives whole", self.copy_folder_to_thunar)
                    self.step("Mousepad edits update the archive on Save", self.edit_in_mousepad)
                elif self.receiver == "flatpak":
                    self.step("Check the sandbox boundary after release", self.release_to_editor)
                else:
                    self.step("Copy by dragging", self.release_file)
                    self.step("Copy a nested folder with the clipboard", self.paste_folder)
        finally:
            self.finish()
        return not self.report["problems"]


def main():
    if len(sys.argv) != 4:
        sys.exit("Usage: check_linux_drag_out.py APP OUTPUT SOURCE")
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        sys.exit("Run this only on a disposable GitHub-hosted runner")
    if os.environ.get("ARCFORGE_REPLAY_SESSION") != "x11":
        sys.exit("Run this in the x11 session")
    receiver = os.environ.get("ARCFORGE_X11_RECEIVER", "thunar")
    if receiver not in ("thunar", "nautilus", "dolphin", "flatpak"):
        sys.exit(f"Unknown X11 receiver: {receiver}")
    for tool in ("xdotool", receiver, "import", "tesseract", "xclip"):
        if not shutil.which(tool):
            sys.exit(f"{tool} is required")
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True)
    replay = DragOut(Path(sys.argv[1]).resolve(), output, sys.argv[3], receiver)
    sys.exit(0 if replay.run() else 1)


if __name__ == "__main__":
    main()
