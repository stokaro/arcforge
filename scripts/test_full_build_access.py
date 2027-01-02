"""Guard the upload boundary even on builds without signing credentials."""
import unittest
from test_sealed_artifact import steps


class Distribution(unittest.TestCase):
    def test_only_linux_and_free_mac_leave_native_jobs_unencrypted(self):
        packages, = [s for s in steps("ci.yml") if "path: ${{ env.DIST }}/*" in s]
        self.assertIn("if: runner.os == 'Linux' || (runner.os == 'macOS' && !inputs.sign_macos)\n", packages)
        for step in steps("ci.yml"):
            if "uses: actions/upload-artifact@" not in step:
                continue
            if "name: sealed-" in step:
                self.assertRegex(step, r"(?m)^          path: [^\n*]+\.sealed$")
            self.assertNotRegex(step, r"(?im)^ +(?:path: )?(?!!)(?:\S*/)?(?:\*|arcforge-\S*)\.(?:msi|exe)$")

    def test_windows_verification_precedes_report_upload(self):
        native = steps("ci.yml")
        report, = [i for i, step in enumerate(native) if "path: ${{ runner.temp }}/windows-reports" in step]
        self.assertIn('verify-ci --target "$TARGET" --commit "$GITHUB_SHA"', native[report - 1])
        self.assertIn('cargo xtask verify-ci "${options[@]}"', ''.join(native))

    def test_test_builds_are_sealed_only_on_trusted_refs(self):
        sealing = [step for step in steps("ci.yml") if "sealed_artifact.py seal" in step]
        self.assertEqual(len(sealing), 3)
        for step in sealing:
            if "package-universal" in step or "universal-apple-darwin" in step:
                self.assertIn("inputs.sign_macos", step)
                continue
            self.assertIn("github.repository == 'stokaro/arcforge'", step)
            self.assertIn("github.ref == 'refs/heads/main'", step)
            if "unsigned.dmg" in step:
                self.assertIn("github.event_name == 'workflow_dispatch'", step)
            self.assertTrue("github.event_name != 'pull_request'" in step or "github.event_name == 'push'" in step)
        for name in ("ci.yml", "release.yml"):
            self.assertTrue(any("pattern: sealed-*\n" in step for step in steps(name)))


if __name__ == "__main__":
    unittest.main()
