"""Verify the shipped Linux launcher with GIO in an isolated XDG profile."""

import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time
import unittest
from zipfile import ZipFile


LAUNCHER = Path(__file__).resolve().parents[1] / "assets/brand/org.stokaro.arcforge.desktop"
DEFAULT_NAME = "org.stokaro.arcforge.TestArchiveHandler.desktop"
NATIVE_APP = os.environ.get("ARCFORGE_ZIP_ASSOCIATION_APP")


class DesktopEntryTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        applications = root / "data/applications"
        applications.mkdir(parents=True)
        config = root / "config"
        config.mkdir()
        binary_dir = root / "bin"
        binary_dir.mkdir()
        self.record = root / "arguments"
        self.launcher = applications / LAUNCHER.name
        self.launcher.write_bytes(LAUNCHER.read_bytes())
        (applications / DEFAULT_NAME).write_text(
            "[Desktop Entry]\nType=Application\nName=Test Archive Handler\n"
            "Exec=/usr/bin/true %f\nMimeType=application/zip;\n"
        )
        self.defaults = config / "mimeapps.list"
        self.defaults.write_text(f"[Default Applications]\napplication/zip={DEFAULT_NAME};\n")
        self.archive = root / "-Field Notes 日本語.zip"
        with ZipFile(self.archive, "w") as archive:
            archive.writestr("Guide.txt", "ArcForge desktop launcher fixture\n")
        self.executable = binary_dir / "arcforge"
        self.executable.write_text(
            "#!/bin/sh\n"
            """printf '%s\\0' "$@" > "$ARCFORGE_LAUNCH_RECORD.tmp"\n"""
            'mv "$ARCFORGE_LAUNCH_RECORD.tmp" "$ARCFORGE_LAUNCH_RECORD"\n'
        )
        self.executable.chmod(0o755)
        self.environment = {
            **os.environ,
            "PATH": f"{binary_dir}:{os.defpath}",
            "LC_ALL": "C",
            "XDG_DATA_HOME": str(applications.parent),
            "XDG_CONFIG_HOME": str(config),
            "XDG_DATA_DIRS": str(root / "system-data"),
            "XDG_CONFIG_DIRS": str(root / "system-config"),
            "ARCFORGE_LAUNCH_RECORD": str(self.record),
        }
        self.command("desktop-file-validate", self.launcher)
        self.command("update-desktop-database", applications)

    def command(self, *args):
        return subprocess.check_output(args, env=self.environment, encoding="utf-8", timeout=10)

    def test_zip_lists_arcforge_and_preserves_the_explicit_default(self):
        listing = self.command("gio", "mime", "application/zip").splitlines()
        self.assertIn(DEFAULT_NAME, listing[0], listing)
        self.assertIn(LAUNCHER.name, [line.strip() for line in listing[1:]], listing)

    @unittest.skipUnless(NATIVE_APP, "requires the isolated native X11 capture session")
    def test_default_handler_opens_the_archive_in_arcforge(self):
        self.assertEqual(os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11"), "1")
        application = Path(NATIVE_APP).resolve(strict=True)
        report = Path(os.environ["ARCFORGE_ZIP_ASSOCIATION_REPORT"])

        self.executable.unlink()
        self.executable.symlink_to(application)
        root = self.archive.parent
        system_data = Path(self.environment["XDG_DATA_DIRS"])
        system_data.mkdir()
        (system_data / "mime").symlink_to("/usr/share/mime", target_is_directory=True)
        portable = root / "portable"
        portable.mkdir()
        self.environment.update(
            LC_ALL="C.UTF-8", ARCFORGE_PORTABLE_HOME=str(portable), WINIT_UNIX_BACKEND="x11"
        )

        original_archive = self.archive.read_bytes()
        original_defaults = self.defaults.read_bytes()
        self.assertTrue(self.command("gio", "mime", "application/zip").splitlines()[0].endswith(DEFAULT_NAME))
        try:
            self.command("gio", "mime", "application/zip", self.launcher.name)
            default = self.command("gio", "mime", "application/zip").splitlines()[0]
            self.assertTrue(default.endswith(self.launcher.name), default)
            with report.with_suffix(".log").open("xb") as log:
                # The actual desktop entry launches the app. A new process group
                # owns the launcher and its child even if the window never opens.
                launch = subprocess.Popen(
                    ["gio", "open", self.archive], env=self.environment, start_new_session=True,
                    stdout=log, stderr=subprocess.STDOUT,
                )
                try:
                    title = self.wait_for_open_archive(application, launch.pid)
                finally:
                    try:
                        os.killpg(launch.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    launch.wait(timeout=5)
        finally:
            self.defaults.write_bytes(original_defaults)

        self.assertTrue(self.command("gio", "mime", "application/zip").splitlines()[0].endswith(DEFAULT_NAME))
        self.assertEqual(self.archive.read_bytes(), original_archive)
        with report.open("x", encoding="utf-8") as evidence:
            json.dump({
                "status": "passed",
                "display": "X11",
                "launcher": self.launcher.name,
                "previous_default": DEFAULT_NAME,
                "active_default": self.launcher.name,
                "restored_default": DEFAULT_NAME,
                "launch_command": "gio open",
                "window_title": title,
                "literal_native_argument_verified": True,
                "archive_sha256": hashlib.sha256(original_archive).hexdigest(),
            }, evidence, indent=2)
            evidence.write("\n")

    def wait_for_open_archive(self, application, process_group):
        expected_title = f"{self.archive.name} — ArcForge"
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            # Leave GIO unreaped until cleanup so its process group ID cannot be reused.
            opened = os.waitid(os.P_PID, process_group, os.WEXITED | os.WNOHANG | os.WNOWAIT)
            if opened is None:
                time.sleep(0.05)
                continue
            self.assertEqual((opened.si_code, opened.si_status), (os.CLD_EXITED, 0), "gio open failed")
            windows = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--name", "ArcForge$"],
                env=self.environment, encoding="utf-8", capture_output=True, timeout=5,
            )
            if windows.returncode not in (0, 1):
                self.fail(windows.stderr)
            for window in windows.stdout.splitlines():
                try:
                    pid = int(self.command("xdotool", "getwindowpid", window))
                    if os.getpgid(pid) != process_group:
                        continue
                    title = self.command("xdotool", "getwindowname", window).rstrip("\n")
                    if title != expected_title:
                        continue
                    process = Path("/proc") / str(pid)
                    self.assertTrue((process / "exe").samefile(application))
                    arguments = (process / "cmdline").read_bytes().split(b"\0")
                    self.assertEqual(arguments[1:], [b"--", os.fsencode(self.archive), b""])
                    return title
                except (ProcessLookupError, FileNotFoundError, subprocess.CalledProcessError):
                    # X11 window and process properties can disappear together.
                    continue
            time.sleep(0.05)
        self.fail(f"GIO did not open {self.archive.name!r} in the expected ArcForge window")

    def test_open_with_ends_options_and_passes_one_complete_native_path(self):
        original_defaults = self.defaults.read_bytes()
        self.command("gio", "launch", self.launcher, self.archive)
        deadline = time.monotonic() + 5
        while not self.record.is_file() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertEqual(self.record.read_bytes(), b"--\0" + os.fsencode(self.archive) + b"\0")
        self.assertEqual(self.defaults.read_bytes(), original_defaults)


if __name__ == "__main__":
    unittest.main()
