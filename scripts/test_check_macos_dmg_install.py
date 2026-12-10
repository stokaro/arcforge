"""Tests for the parts of check_macos_dmg_install.py that run anywhere."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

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


if __name__ == "__main__":
    unittest.main()
