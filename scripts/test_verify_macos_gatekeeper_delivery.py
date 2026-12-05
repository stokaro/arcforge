"""Reject disabled policy or weaker assessments even when tools return zero."""

import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import verify_macos_gatekeeper_delivery as proof


class GatekeeperTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.recorder = proof.Recorder(self.root / "proof")
        self.policy = "assessments enabled\n"
        self.source = "source=Notarized Developer ID\n"
        self.failure = None
        self.calls = []

    def native_tool(self, args, **kwargs):
        self.calls.append(args)
        self.assertFalse(any(key.startswith("APPLE_") for key in kwargs["env"]))
        self.assertNotIn("GH_TOKEN", kwargs["env"])
        self.assertNotIn("GITHUB_TOKEN", kwargs["env"])
        self.assertNotIn("notarytool", args)
        self.assertNotIn("--sign", args)
        if args[0] == self.failure:
            return subprocess.CompletedProcess(args, 3, "complete stdout\n", "complete stderr\n")
        text = ""
        if args == ["spctl", "--status"]:
            text = self.policy
        elif args[:2] == ["spctl", "--assess"]:
            text = str(self.root / "ArcForge.app") + ": accepted\n" + self.source
        elif args[:2] == ["codesign", "--display"]:
            text = ("TeamIdentifier=G663WAP3L2\n"
                    "Authority=Developer ID Application: V-Media s.r.o. (G663WAP3L2)\n"
                    "Timestamp=Dec 5, 2026\nflags=0x10000(runtime)\n")
        return subprocess.CompletedProcess(args, 0, "", text)

    def assess(self):
        with patch.object(subprocess, "run", side_effect=self.native_tool), contextlib.redirect_stdout(io.StringIO()):
            proof.assess(self.root, self.recorder)

    def test_native_assessment_requires_notarized_cli_and_uses_no_credentials(self):
        with patch.dict(os.environ, {"APPLE_API_KEY": "unused", "APPLE_CERTIFICATE_PASSWORD": "unused",
                                     "GH_TOKEN": "unused", "GITHUB_TOKEN": "unused"}):
            self.assess()
        self.assertTrue(any(args[:2] == ["syspolicy_check", "distribution"] for args in self.calls))
        self.assertTrue(any("-R=notarized" in args and "--check-notarization" in args
                            and args[-1] == str(self.root / "arcforge-cli") for args in self.calls))
        self.assertTrue(all(command["exit_code"] == 0 for command in self.recorder.commands))

    def test_disabled_gatekeeper_cannot_pass_on_exit_zero(self):
        self.policy = "assessments disabled\n"
        with self.assertRaisesRegex(ValueError, "not enabled"):
            self.assess()
        self.assertEqual(self.calls, [["spctl", "--status"]])
        self.assertEqual((self.recorder.output / "gatekeeper-status.stderr.txt").read_text(), self.policy)

    def test_non_notarized_assessment_cannot_pass_on_exit_zero(self):
        self.source = "source=Developer ID\n"
        with self.assertRaisesRegex(ValueError, "Notarized Developer ID"):
            self.assess()
        self.assertFalse(any("--check-notarization" in args for args in self.calls))

    def test_policy_failure_retains_complete_output_and_original_exit_status(self):
        self.failure = "syspolicy_check"
        with self.assertRaisesRegex(ValueError, "exit 3"):
            self.assess()
        self.assertEqual((self.recorder.output / "distribution-policy.stdout.txt").read_text(), "complete stdout\n")
        self.assertEqual((self.recorder.output / "distribution-policy.stderr.txt").read_text(), "complete stderr\n")
        self.assertEqual(json.loads((self.recorder.output / "commands.json").read_text())[-1]["exit_code"], 3)

    def test_timeout_retains_partial_diagnostics_and_fails(self):
        failure = subprocess.TimeoutExpired(["spctl", "--status"], 300,
                                            output=b"partial output", stderr=b"partial error")
        with patch.object(subprocess, "run", side_effect=failure), contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(ValueError, "exit 124"):
                self.recorder.run("status", "spctl", "--status")
        self.assertEqual((self.recorder.output / "status.stdout.txt").read_text(), "partial output")
        self.assertIn("partial error", (self.recorder.output / "status.stderr.txt").read_text())

    def test_wrong_archive_is_rejected_before_extraction_or_execution(self):
        archive = self.root / "wrong.zip"
        archive.write_bytes(b"not the pinned archive")
        with patch.object(subprocess, "run") as native:
            with self.assertRaisesRegex(ValueError, "pinned archive checksum mismatch"):
                proof.check_archive(archive, "aarch64-apple-darwin")
        native.assert_not_called()


if __name__ == "__main__":
    unittest.main()
