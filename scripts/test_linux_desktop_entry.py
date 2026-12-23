"""Verify the shipped Linux launcher with GIO in an isolated XDG profile."""

import hashlib
import io
import json
import os
from pathlib import Path
import signal
import subprocess
from tarfile import TarInfo, open as tar_open
import tempfile
import time
import unittest
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[1]
LAUNCHER = ROOT / "assets/brand/org.stokaro.arcforge.desktop"
FOLDER_LAUNCHER = LAUNCHER.with_name("org.stokaro.arcforge.folder.desktop")
DEFAULT_NAME = "org.stokaro.arcforge.TestArchiveHandler.desktop"


def declared_types(launcher):
    rows = launcher.read_text(encoding="utf-8").splitlines()
    types = next(row for row in rows if row.startswith("MimeType="))
    return tuple(types.partition("=")[2].strip(";").split(";"))


ARCHIVE_TYPES = declared_types(LAUNCHER)
FOLDER_TYPES = declared_types(FOLDER_LAUNCHER)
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
        self.folder_launcher = applications / FOLDER_LAUNCHER.name
        self.folder_launcher.write_bytes(FOLDER_LAUNCHER.read_bytes())
        (applications / DEFAULT_NAME).write_text(
            "[Desktop Entry]\nType=Application\nName=Test Archive Handler\n"
            "Exec=/usr/bin/true %f\nMimeType=" + ";".join(ARCHIVE_TYPES) + ";\n"
        )
        self.defaults = config / "mimeapps.list"
        self.defaults.write_text(
            "[Default Applications]\n"
            + "".join(f"{mime}={DEFAULT_NAME};\n" for mime in ARCHIVE_TYPES)
        )
        self.archive = root / "-Field Notes 日本語.zip"
        with ZipFile(self.archive, "w") as archive:
            archive.writestr("Guide.txt", "ArcForge desktop launcher fixture\n")
        self.tarball = root / "-Field Notes 日本語.tar.gz"
        contents = b"ArcForge desktop launcher fixture\n"
        with tar_open(self.tarball, "w:gz") as archive:
            member = TarInfo("Guide.txt")
            member.size = len(contents)
            archive.addfile(member, io.BytesIO(contents))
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
        self.command("desktop-file-validate", self.launcher, self.folder_launcher)
        self.command("update-desktop-database", applications)

    def command(self, *args):
        return subprocess.check_output(args, env=self.environment, encoding="utf-8", timeout=10)

    def test_arcforge_is_offered_without_replacing_the_explicit_default(self):
        previous_defaults = self.defaults.read_bytes()
        for mime in ARCHIVE_TYPES:
            with self.subTest(mime=mime):
                listing = self.command("gio", "mime", mime).splitlines()
                self.assertIn(DEFAULT_NAME, listing[0], listing)
                self.assertIn(LAUNCHER.name, [line.strip() for line in listing[1:]], listing)
                offered = [line.strip() for line in listing[1:]]
                self.assertEqual(FOLDER_LAUNCHER.name in offered, mime in FOLDER_TYPES, listing)
        self.assertEqual(self.defaults.read_bytes(), previous_defaults)

    def test_plasma_has_a_service_action_instead_of_two_equal_priority_handlers(self):
        # KService 6 gives installed handlers equal weight until the user picks one.
        self.assertIn("NotShowIn=KDE;", self.folder_launcher.read_text().splitlines())
        self.assertIn("NoDisplay=true", self.folder_launcher.read_text().splitlines())
        actions = LAUNCHER.with_name("org.stokaro.arcforge.folder-action.desktop").read_text()
        names = next(row for row in actions.splitlines() if row.startswith("Actions="))
        self.assertIn("openAsFolderWithArcForge", names.partition("=")[2].split(";"))
        _, action = actions.split("[Desktop Action openAsFolderWithArcForge]\n")
        command = "Exec=arcforge --open-as-folder -- %f"
        self.assertIn(command, action.split("\n[", 1)[0].splitlines())
        self.assertIn(command, self.folder_launcher.read_text().splitlines())

    def test_archive_launcher_wins_over_the_folder_option_in_a_clean_profile(self):
        self.defaults.unlink()
        (self.launcher.parent / DEFAULT_NAME).unlink()
        self.command("update-desktop-database", self.launcher.parent)
        for mime in ARCHIVE_TYPES:
            with self.subTest(mime=mime):
                listing = self.command("gio", "mime", mime).splitlines()
                self.assertIn(LAUNCHER.name, listing[0], listing)
                offered = [line.strip() for line in listing[1:]]
                self.assertEqual(FOLDER_LAUNCHER.name in offered, mime in FOLDER_TYPES, listing)
        self.assertFalse(self.defaults.exists())

    def test_removing_the_launcher_withdraws_only_arcforge(self):
        for mime in ("application/zip", "application/x-compressed-tar"):
            listing = self.command("gio", "mime", mime).splitlines()
            self.assertIn(LAUNCHER.name, [line.strip() for line in listing[1:]], listing)
        original_defaults = self.defaults.read_bytes()
        self.launcher.unlink()
        self.folder_launcher.unlink()
        self.command("update-desktop-database", self.launcher.parent)
        for mime in ARCHIVE_TYPES:
            with self.subTest(mime=mime):
                listing = self.command("gio", "mime", mime)
                self.assertIn(DEFAULT_NAME, listing.splitlines()[0], listing)
                self.assertNotIn(LAUNCHER.name, listing)
                self.assertNotIn(FOLDER_LAUNCHER.name, listing)
        self.assertEqual(self.defaults.read_bytes(), original_defaults)

    @unittest.skipUnless(NATIVE_APP, "requires the isolated native X11 capture session")
    def test_default_handler_opens_the_archive_in_arcforge(self):
        self.assertEqual(os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11"), "1")
        application = Path(NATIVE_APP).resolve(strict=True)
        report = Path(os.environ["ARCFORGE_ZIP_ASSOCIATION_REPORT"])

        self.executable.unlink()
        self.executable.symlink_to(application)
        root = self.archive.parent
        self.use_system_mime_types()
        self.environment.update(LC_ALL="C.UTF-8", WINIT_UNIX_BACKEND="x11")
        seven_zip = root / "-Field Notes 日本語.7z"
        seven_zip.write_bytes(bytes.fromhex((ROOT / "tests/fixtures/7zip-26.06-stored.hex").read_text()))

        with report.with_suffix(".log").open("xb") as log:
            zip_title = self.open_with_default(application, self.archive, "application/zip", log)
            seven_zip_title = self.open_with_default(
                application, seven_zip, "application/x-7z-compressed", log,
            )
            tar_title = self.open_with_default(
                application, self.tarball, "application/x-compressed-tar", log,
            )

        with report.open("x", encoding="utf-8") as evidence:
            json.dump({
                "status": "passed",
                "display": "X11",
                "launcher": self.launcher.name,
                "previous_default": DEFAULT_NAME,
                "active_default": self.launcher.name,
                "restored_default": DEFAULT_NAME,
                "launch_command": "gio open",
                "window_title": zip_title,
                "seven_zip_window_title": seven_zip_title,
                "tar_window_title": tar_title,
                "literal_native_argument_verified": True,
                "archive_sha256": hashlib.sha256(self.archive.read_bytes()).hexdigest(),
            }, evidence, indent=2)
            evidence.write("\n")

    def open_with_default(self, application, archive, mime, log):
        # ZIP and 7z deliberately share a display stem, but each cold launch
        # needs its own profile so it cannot forward to a previous process.
        portable = archive.with_name(f"{archive.name}.portable")
        portable.mkdir()
        self.environment["ARCFORGE_PORTABLE_HOME"] = str(portable)
        original_archive = archive.read_bytes()
        original_defaults = self.defaults.read_bytes()
        self.assertTrue(self.command("gio", "mime", mime).splitlines()[0].endswith(DEFAULT_NAME))
        try:
            self.command("gio", "mime", mime, self.launcher.name)
            default = self.command("gio", "mime", mime).splitlines()[0]
            self.assertTrue(default.endswith(self.launcher.name), default)
            # Keep each launch in its own process group so it can be cleaned
            # up even when the archive window fails to appear.
            launch = subprocess.Popen(
                ["gio", "open", archive], env=self.environment, start_new_session=True,
                stdout=log, stderr=subprocess.STDOUT,
            )
            try:
                title = self.wait_for_open_archive(application, archive, launch.pid)
            finally:
                try:
                    os.killpg(launch.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                launch.wait(timeout=5)
        finally:
            self.defaults.write_bytes(original_defaults)

        self.assertTrue(self.command("gio", "mime", mime).splitlines()[0].endswith(DEFAULT_NAME))
        self.assertEqual(archive.read_bytes(), original_archive)
        return title

    def wait_for_open_archive(self, application, archive, process_group):
        expected_title = f"{archive.name} — ArcForge"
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
                    self.assertEqual(arguments[1:], [b"--", os.fsencode(archive), b""])
                    return title
                except (ProcessLookupError, FileNotFoundError, subprocess.CalledProcessError):
                    # X11 window and process properties can disappear together.
                    continue
            time.sleep(0.05)
        self.fail(f"GIO did not open {archive.name!r} in the expected ArcForge window")

    def use_system_mime_types(self):
        system_data = Path(self.environment["XDG_DATA_DIRS"])
        system_data.mkdir()
        (system_data / "mime").symlink_to("/usr/share/mime", target_is_directory=True)

    def test_selecting_the_folder_handler_as_the_zip_default_affects_only_zip(self):
        self.use_system_mime_types()
        self.environment["LC_ALL"] = "C.UTF-8"
        self.command("gio", "mime", "application/zip", FOLDER_LAUNCHER.name)
        for mime in ARCHIVE_TYPES:
            expected = FOLDER_LAUNCHER.name if mime == "application/zip" else DEFAULT_NAME
            self.assertTrue(self.command("gio", "mime", mime).splitlines()[0].endswith(expected))
        self.command("gio", "open", self.archive)
        self.assert_folder_action(self.archive)

    def assert_folder_action(self, archive):
        deadline = time.monotonic() + 5
        while not self.record.is_file() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertEqual(
            self.record.read_bytes().split(b"\0"),
            [b"--open-as-folder", b"--", os.fsencode(archive), b""],
        )

    def test_folder_launcher_keeps_one_native_path_and_requests_the_folder_action(self):
        original = self.defaults.read_bytes()
        archive = self.archive.parent / os.fsdecode(b"-Field Notes \xfe.zip")
        archive.write_bytes(self.archive.read_bytes())
        self.command("gio", "launch", self.folder_launcher, archive)
        self.assert_folder_action(archive)
        self.assertEqual(self.defaults.read_bytes(), original)

    def test_open_with_keeps_multiple_native_paths_and_ends_options(self):
        original_defaults = self.defaults.read_bytes()
        raw_path = self.archive.parent / os.fsdecode(b"raw-\xfe.tar.gz")
        raw_path.write_bytes(self.tarball.read_bytes())
        archives = [self.archive, self.tarball, raw_path]
        self.command("gio", "launch", self.launcher, *archives)
        deadline = time.monotonic() + 5
        while not self.record.is_file() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertEqual(
            self.record.read_bytes().split(b"\0"),
            [b"--", *(os.fsencode(archive) for archive in archives), b""],
        )
        self.assertEqual(self.defaults.read_bytes(), original_defaults)


if __name__ == "__main__":
    unittest.main()
