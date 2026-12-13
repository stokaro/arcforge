"""Tests for the parts of check_macos_dmg_install.py that run anywhere."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_macos_dmg_install as check  # noqa: E402

# The value xtask/src/package/dmg.rs holds the same fixture to.
PARITY_DIGEST = "7e86f278328055daa7267b59458863fd36d2c026b8b7e01794da7df090813a12"


class TreeDigestTests(unittest.TestCase):
    def app(self, root: Path) -> Path:
        app = root / "ArcForge.app"
        for relative, content, mode in (
            ("Contents/Info.plist", "plist", 0o644),
            ("Contents/MacOS/arcforge", "binary", 0o755),
            ("Contents/Resources/licenses/MIT.txt", "MIT", 0o644),
            ("Contents/Resources/LICENSE", "license", 0o644),
        ):
            path = app / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
            path.chmod(mode)
        return app

    def test_matches_the_digest_xtask_records(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertEqual(check.tree_digest(self.app(Path(directory))), PARITY_DIGEST)

    def test_covers_modes_and_names_and_refuses_what_hfs_changes(self):
        with tempfile.TemporaryDirectory() as directory:
            app = self.app(Path(directory))
            (app / "Contents/Info.plist").chmod(0o755)
            self.assertNotEqual(check.tree_digest(app), PARITY_DIGEST)
            (app / "Contents/Info.plist").chmod(0o644)
            (app / "Contents/Ärger.txt").write_text("x")
            with self.assertRaises(check.Failure):
                check.tree_digest(app)
            (app / "Contents/Ärger.txt").unlink()
            (app / "Contents/link").symlink_to("Info.plist")
            with self.assertRaises(check.Failure):
                check.tree_digest(app)


class MissedDragTests(unittest.TestCase):
    def test_finds_the_app_where_a_missed_drag_can_drop_it(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            self.assertEqual(check.strays(home), [])
            for folder in ("Applications", "Desktop", "Downloads"):
                (home / folder / check.APP_NAME).mkdir(parents=True)
            (home / "Documents").mkdir()
            self.assertEqual(check.strays(home),
                             [home / "Desktop" / check.APP_NAME, home / "Downloads" / check.APP_NAME])


class RegistrationTests(unittest.TestCase):
    INSTALLER = "/System/Library/CoreServices/Installer.app"
    PACKAGE = "com.apple.installer-package-archive"
    ZIP = "public.zip-archive"

    def check_install(self, package_handlers, zip_handlers, previous_package_handlers=None):
        archive_utility = "/System/Library/CoreServices/Applications/Archive Utility.app"
        extension = str(check.INSTALLED / "Contents/PlugIns/ArcForgeQuickLook.appex")
        before = {
            "types": {
                self.PACKAGE: {
                    "known": True,
                    "default": self.INSTALLER,
                    "handlers": ([self.INSTALLER] if previous_package_handlers is None
                                 else previous_package_handlers),
                },
                self.ZIP: {"known": True, "default": archive_utility, "handlers": [archive_utility]},
            },
            "files": {},
        }
        after = {
            "types": {
                self.PACKAGE: {"known": True, "default": self.INSTALLER, "handlers": package_handlers},
                self.ZIP: {"known": True, "default": archive_utility, "handlers": zip_handlers},
            },
            "files": {},
            "quick_look_paths": [extension],
        }
        probe = object.__new__(check.Probe)
        probe.report = {"failures": []}
        probe.compare_registrations("registered", before, after, installed=True)
        return probe.report["failures"]

    def test_installer_only_for_pkg_is_valid_when_arcforge_is_registered_for_zip(self):
        self.assertEqual(self.check_install([self.INSTALLER], [str(check.INSTALLED)]), [])

    def test_installer_and_arcforge_can_both_be_offered_for_pkg(self):
        self.assertEqual(
            self.check_install([self.INSTALLER, str(check.INSTALLED)], [str(check.INSTALLED)]), []
        )

    def test_installer_only_requires_the_baseline_to_match(self):
        failures = self.check_install(
            [self.INSTALLER], [str(check.INSTALLED)], [self.INSTALLER, "/Applications/Reader.app"]
        )
        self.assertEqual(len(failures), 1)
        self.assertIn(self.PACKAGE, failures[0])

    def test_missing_handlers_still_fail_for_pkg_and_zip(self):
        failures = self.check_install([], [])
        self.assertEqual(len(failures), 2)
        self.assertTrue(any(self.PACKAGE in message for message in failures))
        self.assertTrue(any(self.ZIP in message for message in failures))


class SafetyTests(unittest.TestCase):
    def test_only_a_github_hosted_runner_or_a_marked_vm_is_disposable(self):
        self.assertTrue(check.disposable_mac({"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}))
        self.assertTrue(check.disposable_mac({"ARCFORGE_DISPOSABLE_MAC": "1"}))
        self.assertFalse(check.disposable_mac({"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"}))
        self.assertFalse(check.disposable_mac({"GITHUB_ACTIONS": "true"}))
        self.assertFalse(check.disposable_mac({"RUNNER_ENVIRONMENT": "github-hosted"}))
        self.assertFalse(check.disposable_mac({"ARCFORGE_DISPOSABLE_MAC": "true"}))
        self.assertFalse(check.disposable_mac({}))

    def test_refuses_to_run_outside_a_disposable_mac(self):
        environment = {key: value for key, value in os.environ.items()
                       if key not in ("GITHUB_ACTIONS", "RUNNER_ENVIRONMENT", "ARCFORGE_DISPOSABLE_MAC")}
        # A self-hosted runner sets GITHUB_ACTIONS too.
        environment.update(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="self-hosted")
        with tempfile.TemporaryDirectory() as directory:
            result = subprocess.run(
                [sys.executable, "-B", str(Path(check.__file__)), "--dmg", "missing.dmg",
                 "--output", str(Path(directory) / "report")],
                capture_output=True, text=True, env=environment,
            )
            self.assertEqual(result.returncode, 2)
            self.assertIn("disposable", result.stderr)
            self.assertFalse((Path(directory) / "report").exists())



class OpenAnywayTests(unittest.TestCase):
    def test_recognizes_a_translocated_launch(self):
        self.assertTrue(check.translocated(
            "/private/var/folders/kv/x0/T/AppTranslocation/153206A8-85CB/d/ArcForge.app/Contents/MacOS/arcforge"))
        self.assertFalse(check.translocated("/Applications/ArcForge.app/Contents/MacOS/arcforge"))
        self.assertFalse(check.translocated(
            "/private/var/folders/kv/x0/T/AppTranslocation/153206A8-85CB/d/Other.app/Contents/MacOS/other"))
        self.assertTrue(check.translocated(
            "/private/var/folders/kv/x0/T/AppTranslocation/153206A8-85CB/d/ArcForge.app/Contents/MacOS/arcforge -psn_0"))
        # The bundled CLI is not the app.
        self.assertFalse(check.translocated(
            "/private/var/folders/kv/x0/T/AppTranslocation/153206A8-85CB/d/ArcForge.app/Contents/MacOS/arcforge-cli"))

    def test_makes_an_option_safe_random_password(self):
        first, second = check.new_password(), check.new_password()
        self.assertNotEqual(first, second)
        for password in (first, second):
            self.assertEqual(len(password), 24)
            self.assertTrue(password.isascii() and password.isalnum())

    def test_resets_the_password_through_standard_input_only(self):
        probe = object.__new__(check.Probe)
        probe.report = {"failures": []}
        probe.resets_tried = []
        probe.password = None
        calls = []

        def secret_run(*arguments, timeout=60, env=None, stdin=None):
            calls.append((arguments, stdin))
            return subprocess.CompletedProcess(arguments, 0, "", "")

        probe.secret_run = secret_run
        # Open Directory accepts only what dscl set: the sysadminctl reset
        # is refused, as it may be for an account with a SecureToken.
        probe.verify_password = lambda user, password: calls[-1][0][2] == "dscl"
        with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}):
            self.assertTrue(probe.reset_password())
            self.assertFalse(probe.reset_password())
        self.assertEqual([arguments[2] for arguments, _ in calls], ["sysadminctl", "dscl"])
        self.assertEqual(calls[0][0][-2:], ("-newPassword", "-"))
        record = probe.report["password_reset"]
        self.assertEqual(record["method"], "dscl")
        self.assertEqual([attempt["verified"] for attempt in record["attempts"]], [False, True])
        for arguments, stdin in calls:
            password = stdin.split()[-1]
            self.assertFalse(any(password in str(argument) for argument in arguments))
        self.assertEqual(probe.password, calls[1][1].split()[-1])
        self.assertNotIn(probe.password, json.dumps(probe.report))

    def test_never_resets_a_password_outside_a_disposable_mac(self):
        probe = object.__new__(check.Probe)
        probe.report = {"failures": []}
        probe.resets_tried = []
        probe.secret_run = mock.Mock()
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertFalse(probe.reset_password())
        probe.secret_run.assert_not_called()

    def test_never_presses_move_to_trash(self):
        self.assertIsNone(check.confirm_button(["Move to Trash", "Done"], check.CONFIRM_OPEN))
        self.assertEqual(check.confirm_button(["Move to Trash", "Open Anyway"], check.CONFIRM_OPEN), "Open Anyway")
        self.assertEqual(check.confirm_button(["Cancel", "Modify Settings"], check.CONFIRM_PASSWORD),
                         "Modify Settings")
        self.assertNotIn("Move to Trash", check.CONFIRM_OPEN + check.CONFIRM_PASSWORD)


if __name__ == "__main__":
    unittest.main()
