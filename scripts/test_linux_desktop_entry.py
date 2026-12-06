"""Verify the shipped Linux launcher with GIO in an isolated XDG profile."""

import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from zipfile import ZipFile


LAUNCHER = Path(__file__).resolve().parents[1] / "assets/brand/org.stokaro.arcforge.desktop"
DEFAULT_NAME = "org.stokaro.arcforge.TestArchiveHandler.desktop"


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
        executable = binary_dir / "arcforge"
        executable.write_text(
            "#!/bin/sh\n"
            """printf '%s\\0' "$@" > "$ARCFORGE_LAUNCH_RECORD.tmp"\n"""
            'mv "$ARCFORGE_LAUNCH_RECORD.tmp" "$ARCFORGE_LAUNCH_RECORD"\n'
        )
        executable.chmod(0o755)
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
        return subprocess.check_output(args, env=self.environment, text=True, timeout=10)

    def test_zip_lists_arcforge_and_preserves_the_explicit_default(self):
        listing = self.command("gio", "mime", "application/zip").splitlines()
        self.assertIn(DEFAULT_NAME, listing[0], listing)
        self.assertIn(LAUNCHER.name, [line.strip() for line in listing[1:]], listing)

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
