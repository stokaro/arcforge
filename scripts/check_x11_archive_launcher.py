"""Drop an archive member onto a real Xfce launcher in the disposable X11 session."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

from check_linux_drag_out import DragOut, copy_folders, copy_records, cursor_name, payload, sha256, wait


class LauncherReplay(DragOut):
    def open_launcher(self):
        config = Path(os.environ["XDG_CONFIG_HOME"]).resolve()
        assert config == self.output.parent / "config"
        # Keep the application title and Files pane free of runner paths.
        os.environ["GSETTINGS_BACKEND"] = "keyfile"
        subprocess.run(["gsettings", "set", "org.xfce.mousepad.preferences.window", "path-in-title", "false"],
                       check=True, timeout=5)
        settings_path = self.home / "settings.json"
        settings = json.loads(settings_path.read_text())
        settings["favorites_visible"] = False
        settings_path.write_text(json.dumps(settings) + "\n")
        entry = config / "xfce4" / "panel" / "launcher-1" / "mousepad.desktop"
        entry.parent.mkdir(parents=True)
        entry.write_text("[Desktop Entry]\nType=Application\nName=Mousepad\n"
                         "Exec=mousepad %f\nIcon=accessories-text-editor\nTerminal=false\n")
        settings = (
            ("/configver", "int", "2", False),
            ("/panels", "int", "1", True),
            ("/panels/panel-1/position", "string", "p=10;x=0;y=0", False),
            ("/panels/panel-1/size", "uint", "48", False),
            ("/panels/panel-1/length", "uint", "1", False),
            ("/panels/panel-1/position-locked", "bool", "true", False),
            ("/panels/panel-1/length-adjust", "bool", "true", False),
            ("/panels/panel-1/plugin-ids", "int", "1", True),
            ("/plugins/plugin-1", "string", "launcher", False),
            ("/plugins/plugin-1/items", "string", entry.name, True),
        )
        for name, kind, value, array in settings:
            command = ["xfconf-query", "-c", "xfce4-panel", "-p", name, "-n", "-t", kind, "-s", value]
            if array:
                command.append("-a")
            subprocess.run(command, check=True, timeout=5)

        with (self.output / "xfce4-panel.log").open("wb") as log:
            panel = subprocess.Popen(["xfce4-panel", "--disable-wm-check"], stdout=log, stderr=subprocess.STDOUT)
        self.processes.append(panel)

        def dock_bounds():
            ids = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "xfce4-panel"],
                                 capture_output=True, text=True, timeout=5).stdout.split()
            for window in ids:
                kind = subprocess.run(["xprop", "-id", window, "_NET_WM_WINDOW_TYPE"],
                                      capture_output=True, text=True, timeout=5).stdout
                if "_NET_WM_WINDOW_TYPE_DOCK" in kind:
                    x, y, width, height = self.geometry(window)
                    if 35 <= width <= 150 and 35 <= height <= 60:
                        return x, y, width, height
            return None

        x, y, width, height = wait("the single-item Xfce launcher dock", dock_bounds, 30)
        self.launcher = (x + width // 2, y + height // 2)
        self.app = self.start(self.archive)
        self.app_window = self.archive_window(self.archive)
        self.place(self.app_window, 250, 40, 1000, 780)
        self.activate(self.app_window)
        self.rows = {"Notes": wait("Notes.txt in ArcForge", lambda: self.locate("Notes", (250, 40, 1280, 830)), 30)}
        self.frame("01-source-and-launcher")
        return {"launcher": "Mousepad in Xfce Panel", "launcher_point": self.launcher}

    def escape_on_launcher(self):
        original = sha256(self.archive)
        before = copy_folders()
        pointer = self.drag("Notes", self.launcher, release=False)
        try:
            wait("the Xfce launcher to accept XDND copy", lambda: "copy" in (cursor_name() or ""), 10)
            assert copy_folders() == before and not self.window("Mousepad")
            self.frame("02-over-launcher-before-escape")
            subprocess.run(["xdotool", "key", "Escape"], check=True, timeout=5)
            time.sleep(0.6)
        finally:
            pointer.release(self.rest())
        time.sleep(2.5)
        assert copy_folders() == before and not self.window("Mousepad")
        assert sha256(self.archive) == original

    def drop_on_launcher(self):
        original = sha256(self.archive)
        before = set(copy_records())
        assert not self.window("Mousepad")
        self.drag("Notes", self.launcher)
        wait("Mousepad opened the file from the launcher", lambda: self.window("Notes.txt"), 20)
        new = wait("one new recorded copy", lambda: sorted(set(copy_records()) - before), 10)
        assert len(new) == 1
        copy = payload(new[0], "Notes.txt")
        assert copy and copy.read_bytes() == b"first line\n"
        assert sha256(self.archive) == original
        self.frame("03-mousepad-opened-the-recorded-copy")
        return {"entry": "Notes.txt", "recorded_copies": len(new), "archive_unchanged": True}

    def run(self):
        try:
            self.step("The real launcher and ArcForge are visible", self.open_launcher)
            if not self.report["problems"]:
                self.step("Escape over the launcher neither writes a copy nor starts Mousepad", self.escape_on_launcher)
            if not self.report["problems"]:
                self.step("Dropping on the launcher opens the recorded copy", self.drop_on_launcher)
        finally:
            self.finish()
        return not self.report["problems"]


def main():
    if (os.environ.get("GITHUB_ACTIONS"), os.environ.get("RUNNER_ENVIRONMENT"),
            os.environ.get("ARCFORGE_REPLAY_SESSION")) != ("true", "github-hosted", "x11"):
        raise SystemExit("Run in the disposable GitHub-hosted X11 replay session.")
    for tool in ("xfconf-query", "xfce4-panel", "mousepad"):
        if not shutil.which(tool):
            raise SystemExit(f"{tool} is required")
    app, output, source = sys.argv[1:]
    output = Path(output).resolve()
    recovery = output / "temporary-copies"
    recovery.mkdir(parents=True, mode=0o700)
    os.environ["TMPDIR"] = str(recovery)
    raise SystemExit(0 if LauncherReplay(Path(app).resolve(), output, source).run() else 1)


if __name__ == "__main__":
    main()
