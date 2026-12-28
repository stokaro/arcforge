"""Exercise the Apple-tool boundary without certificates or network access."""

import base64
import json
import os
import plistlib
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import macos_sign


SUBMISSION_ID = "5e1fc3a3-37d1-4cc7-989f-098ae0257b71"


class SigningTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.staging = self.root / "package"
        self.staging.mkdir()
        self.diagnostics = self.root / "diagnostics"
        for name in (*macos_sign.PAYLOADS, *macos_sign.EXTENSION):
            path = self.staging / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"executable")
        self.build = {"target": "aarch64-apple-darwin", "source_dirty": False, "source_commit": "a" * 40}
        (self.staging / "BUILD-INFO.json").write_text(json.dumps(self.build))
        self.values = {
            "RUNNER_TEMP": str(self.root),
            "APPLE_CERTIFICATE_BASE64": base64.b64encode(b"test certificate").decode(),
            "APPLE_CERTIFICATE_PASSWORD": "private-test-password",
            "APPLE_SIGNING_IDENTITY": f"Developer ID Application: V-Media s.r.o. ({macos_sign.TEAM_ID})",
            "APPLE_TEAM_ID": macos_sign.TEAM_ID,
            "APPLE_API_KEY": "test-private-api-key",
            "APPLE_API_KEY_ID": "ABC1234567",
            "APPLE_API_ISSUER_ID": "7d51a9b5-a8d2-48aa-9b59-1ce147401c88",
        }
        self.environment = patch.dict(os.environ, self.values)
        self.environment.start()
        self.addCleanup(self.environment.stop)
        self.failure = None
        self.commands = []
        self.submitted_hashes = None
        self.original_keychains = ["/Users/runner/Library/Keychains/login.keychain-db", "/Users/runner/Library/Keychains/path with spaces.keychain-db"]
        self.keychains = self.original_keychains.copy()
        self.cleanup_failure = None
        self.notary_operations = []
        self.import_key_path = None

    def run_apple_tool(self, args, **kwargs):
        self.commands.append(args)
        self.assertFalse(set(kwargs["env"]) & set(macos_sign.SECRETS))
        self.assertEqual(kwargs.get("stdin"), subprocess.DEVNULL)
        if args[0] == "security" and self.import_key_path is not None:
            self.assertFalse(self.import_key_path.exists())
        if args[:2] == ["xcrun", "notarytool"]:
            self.notary_operations.append(args[2])
            self.assertNotIn(self.values["APPLE_API_KEY"], args)
            if args[2] == "store-credentials":
                path = Path(args[args.index("--key") + 1])
                self.import_key_path = path
                self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
                self.assertEqual(stat.S_IMODE(path.parent.stat().st_mode), 0o700)
                self.assertEqual(path.read_text(), self.values["APPLE_API_KEY"])
                self.assertIn(args[args.index("--keychain") + 1], self.keychains)
            else:
                self.assertEqual(args[args.index("--keychain-profile") + 1], "arcforge-notary")
                self.assertNotIn("--key", args)
                self.assertIsNotNone(self.import_key_path)
                self.assertFalse(self.import_key_path.exists())
                for path in self.root.rglob("*"):
                    if path.is_file():
                        self.assertNotIn(self.values["APPLE_API_KEY"].encode(), path.read_bytes(), str(path))
        operation = args[1]
        if args[0] == "xcrun":
            operation = args[2]
        if operation == self.failure:
            return subprocess.CompletedProcess(args, 1, "", "deliberate tool failure")
        output = ""
        if args[:2] == ["security", "list-keychains"]:
            if "-s" in args:
                requested = args[args.index("-s") + 1:]
                if requested == self.original_keychains and self.cleanup_failure == "restore":
                    return subprocess.CompletedProcess(args, 1, "", "deliberate restore failure")
                self.keychains = requested
            else:
                output = "\n".join(json.dumps(path) for path in self.keychains)
        elif args[:2] == ["security", "delete-keychain"] and self.cleanup_failure == "delete":
            return subprocess.CompletedProcess(args, 1, "", "deliberate delete failure")
        elif args[:2] == ["security", "find-identity"]:
            output = f'1) {"a" * 40} "{self.values["APPLE_SIGNING_IDENTITY"]}"\n1 valid identities found'
        elif args[0] == "codesign" and "--sign" in args:
            if args[args.index("--keychain") + 1] not in self.keychains:
                return subprocess.CompletedProcess(args, 1, "", "error: The specified item could not be found in the keychain.")
            path = Path(args[-1])
            if path.name == Path(macos_sign.APPEX).name:
                self.assertEqual(args[args.index("--entitlements") + 1], str(macos_sign.DEVELOPER_APPEX_ENTITLEMENTS))
                (path / "Contents/MacOS/arcforge-quicklook").write_bytes(b"signed extension")
                (path / "Contents/_CodeSignature").mkdir(exist_ok=True)
                (path / "Contents/_CodeSignature/CodeResources").write_bytes(b"extension seal")
            elif path.name == macos_sign.APP:
                self.assertEqual(args[args.index("--entitlements") + 1], str(macos_sign.DEVELOPER_APP_ENTITLEMENTS))
                (path / "Contents/MacOS/arcforge").write_bytes(b"signed main")
                resources = path / "Contents/_CodeSignature/CodeResources"
                resources.parent.mkdir()
                resources.write_bytes(b"resource seal")
            else:
                path.write_bytes(b"signed helper")
        elif args[:2] == ["xcrun", "clang"]:
            Path(args[args.index("-o") + 1]).write_bytes(b"probe")
        elif args[:2] == ["lipo", "-archs"]:
            output = "arm64\n"
        elif args[:2] == ["codesign", "--display"] and "--entitlements" in args:
            path = Path(args[-1])
            template = macos_sign.DEVELOPER_APP_ENTITLEMENTS if path.name == macos_sign.APP else macos_sign.DEVELOPER_APPEX_ENTITLEMENTS
            output = template.read_text()
        elif args[:2] == ["codesign", "--display"]:
            output = f"TeamIdentifier={macos_sign.TEAM_ID}\nAuthority=Developer ID Application: V-Media\nTimestamp=now\nflags=0x10000(runtime)\n"
        elif args[:3] == ["xcrun", "notarytool", "submit"]:
            self.submitted_hashes = {name: macos_sign.sha256(self.staging / name) for name in macos_sign.PAYLOADS}
            output = json.dumps({"id": SUBMISSION_ID})
        elif args[:3] == ["xcrun", "notarytool", "wait"]:
            output = json.dumps({"id": SUBMISSION_ID, "status": "Invalid" if self.failure == "rejected" else "Accepted"})
        elif args[:3] == ["xcrun", "notarytool", "log"]:
            output = json.dumps({"jobId": SUBMISSION_ID, "issues": []})
        elif args[:3] == ["xcrun", "stapler", "staple"]:
            (self.staging / macos_sign.SIGNATURE_FILES[1]).write_bytes(b"Apple ticket")
        return subprocess.CompletedProcess(args, 0, output, "")

    def assert_credentials_removed(self):
        self.assertEqual(list(self.root.glob("arcforge-signing-*")), [])
        self.assertTrue(any(args[:2] == ["security", "delete-keychain"] for args in self.commands))
        self.assertIn(["security", "list-keychains", "-d", "user", "-s", *self.original_keychains], self.commands)
        if self.cleanup_failure != "restore":
            self.assertEqual(self.keychains, self.original_keychains)

    def test_accepted_submission_binds_exact_final_payloads_and_cleans_credentials(self):
        with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
            macos_sign.sign(self.staging, self.diagnostics)
        report = macos_sign.validate_report(self.staging)
        self.assertEqual(report["submission_id"], SUBMISSION_ID)
        self.assertEqual(report["build"], self.build)
        self.assertEqual(report["sha256"][macos_sign.PAYLOADS[1]], report["sha256"][macos_sign.PAYLOADS[2]])
        self.assertEqual(self.submitted_hashes, {name: report["sha256"][name] for name in macos_sign.PAYLOADS})
        self.assertTrue((self.diagnostics / "submit.json").is_file())
        self.assertTrue((self.diagnostics / "notarization-log.json").is_file())
        self.assert_credentials_removed()

    def test_failures_never_leave_success_evidence_and_always_remove_private_files(self):
        for failure in ("import", "store-credentials", "submit", "wait", "rejected", "staple", "--assess"):
            with self.subTest(failure=failure):
                self.failure = failure
                self.commands = []
                signature_dir = self.staging / macos_sign.APP / "Contents/_CodeSignature"
                if signature_dir.exists():
                    import shutil
                    shutil.rmtree(signature_dir)
                with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
                    with self.assertRaises((RuntimeError, ValueError)) as caught:
                        macos_sign.sign(self.staging, self.diagnostics)
                self.assertNotIn(self.values["APPLE_CERTIFICATE_PASSWORD"], str(caught.exception))
                self.assertFalse((self.staging / macos_sign.REPORT).exists())
                self.assert_credentials_removed()

    def test_the_credential_smoke_signs_and_verifies_everything_a_package_has(self):
        directory = self.root / "smoke"
        directory.mkdir()
        self.staging = directory / "arcforge-signing-smoke"
        with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
            macos_sign.smoke(directory, self.diagnostics)
        self.assertEqual(self.notary_operations, ["store-credentials", "submit", "wait", "log"])
        self.assertEqual(macos_sign.validate_report(self.staging)["submission_id"], SUBMISSION_ID)
        restored = directory / "restored"
        self.assertEqual(macos_sign.validate_report(restored)["submission_id"], SUBMISSION_ID)
        self.assertIn(["codesign", "--verify", "--strict", "--verbose=2", str(restored / macos_sign.APPEX)], self.commands)
        self.assert_credentials_removed()

    def test_missing_secret_fails_before_any_apple_command(self):
        os.environ.pop("APPLE_CERTIFICATE_BASE64")
        with patch.object(subprocess, "run") as run:
            with self.assertRaisesRegex(ValueError, "APPLE_CERTIFICATE_BASE64"):
                macos_sign.sign(self.staging, self.diagnostics)
        run.assert_not_called()

    def test_wait_timeout_retains_pending_submission_without_stapling_or_success_evidence(self):
        pending = {"id": SUBMISSION_ID, "status": "In Progress"}
        diagnostic = "Timed out waiting for notarization."

        def wait_timeout(args, **kwargs):
            result = self.run_apple_tool(args, **kwargs)
            if args[:3] == ["xcrun", "notarytool", "wait"]:
                return subprocess.CompletedProcess(args, 1, json.dumps(pending), diagnostic)
            return result

        with patch.object(subprocess, "run", side_effect=wait_timeout):
            with self.assertRaisesRegex(RuntimeError, f"did not reach Accepted within 60 minutes: {SUBMISSION_ID}"):
                macos_sign.sign(self.staging, self.diagnostics)
        wait = next(args for args in self.commands if args[:3] == ["xcrun", "notarytool", "wait"])
        self.assertEqual(wait[wait.index("--timeout") + 1], "60m")
        self.assertEqual(json.loads((self.diagnostics / "submit.json").read_text())["id"], SUBMISSION_ID)
        self.assertEqual(json.loads((self.diagnostics / "status.json").read_text()), pending)
        self.assertEqual((self.diagnostics / "status.stderr.txt").read_text(), diagnostic)
        self.assertTrue((self.diagnostics / "notarization-log.json").is_file())
        self.assertFalse(any(args[:2] == ["xcrun", "stapler"] for args in self.commands))
        self.assertFalse((self.staging / macos_sign.REPORT).exists())
        self.assert_credentials_removed()

    def test_api_key_is_private_only_during_import_and_absent_during_notarization(self):
        with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
            macos_sign.sign(self.staging, self.diagnostics)
        self.assertEqual(self.notary_operations, ["store-credentials", "submit", "wait", "log"])
        self.assertFalse(self.import_key_path.exists())
        self.assert_credentials_removed()

    def test_credential_import_failure_removes_plaintext_key_before_keychain_cleanup(self):
        self.failure = "store-credentials"
        with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
            with self.assertRaises(RuntimeError):
                macos_sign.sign(self.staging, self.diagnostics)
        self.assertFalse(self.import_key_path.exists())
        self.assertEqual(self.notary_operations, ["store-credentials"])
        self.assert_credentials_removed()

    def test_handled_termination_during_import_removes_plaintext_key(self):
        def terminate_during_import(args, **kwargs):
            result = self.run_apple_tool(args, **kwargs)
            if args[:3] == ["xcrun", "notarytool", "store-credentials"]:
                # The CLI's SIGTERM handler raises SystemExit(143).
                raise SystemExit(143)
            return result
        with patch.object(subprocess, "run", side_effect=terminate_during_import):
            with self.assertRaises(SystemExit) as caught:
                macos_sign.sign(self.staging, self.diagnostics)
        self.assertEqual(caught.exception.code, 143)
        self.assertFalse(self.import_key_path.exists())
        self.assert_credentials_removed()

    def test_keychain_cleanup_attempts_all_steps_even_when_restore_or_delete_fails(self):
        for cleanup_failure in ("restore", "delete"):
            with self.subTest(cleanup_failure=cleanup_failure):
                self.cleanup_failure = cleanup_failure
                self.failure = "import"
                self.commands = []
                self.keychains = self.original_keychains.copy()
                with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
                    with self.assertRaises(RuntimeError):
                        macos_sign.sign(self.staging, self.diagnostics)
                self.assert_credentials_removed()

    def test_tampering_is_rejected_before_native_verification(self):
        with patch.object(subprocess, "run", side_effect=self.run_apple_tool):
            macos_sign.sign(self.staging, self.diagnostics)
        (self.staging / "afc").write_bytes(b"replaced after notarization")
        with patch.object(subprocess, "run") as run:
            with self.assertRaisesRegex(ValueError, "signed payload changed"):
                macos_sign.verify(self.staging)
        run.assert_not_called()

    def test_the_report_binds_the_share_extension_and_the_importer_when_present(self):
        for name in (*macos_sign.SIGNATURE_FILES,
                     *(name for files in macos_sign.OPTIONAL_HASHED.values() for name in files)):
            path = self.staging / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"signed")
        names = macos_sign.hashed_files(self.staging)
        self.assertIn(macos_sign.SHARE_EXECUTABLE, names)
        self.assertIn(macos_sign.IMPORTER_EXECUTABLE, names)
        self.assertIn(macos_sign.SHORTCUTS_EXECUTABLE, names)
        report = {
            "schema_version": 1, "team_id": macos_sign.TEAM_ID, "build": self.build,
            "submission_id": SUBMISSION_ID, "status": "Accepted", "stapled": True,
            "sha256": {name: macos_sign.sha256(self.staging / name) for name in names},
        }
        (self.staging / macos_sign.REPORT).write_text(json.dumps(report))
        macos_sign.validate_report(self.staging)
        (self.staging / macos_sign.SHARE_EXECUTABLE).write_bytes(b"swapped after notarization")
        with self.assertRaisesRegex(ValueError, "signed payload changed"):
            macos_sign.validate_report(self.staging)
        # A report made without the extension does not cover a package that has it.
        del report["sha256"][macos_sign.SHARE_EXECUTABLE]
        (self.staging / macos_sign.REPORT).write_text(json.dumps(report))
        with self.assertRaisesRegex(ValueError, "unexpected file inventory"):
            macos_sign.validate_report(self.staging)

    def test_dirty_source_is_not_signed(self):
        self.build["source_dirty"] = True
        (self.staging / "BUILD-INFO.json").write_text(json.dumps(self.build))
        with patch.object(subprocess, "run") as run:
            with self.assertRaisesRegex(ValueError, "dirty"):
                macos_sign.sign(self.staging, self.diagnostics)
        run.assert_not_called()

    def test_the_extension_carries_exactly_the_committed_entitlements(self):
        committed = plistlib.loads(macos_sign.APPEX_ENTITLEMENTS.read_bytes())
        printed = {}

        def run(args, **kwargs):
            if args[:2] == ["lipo", "-archs"]:
                return subprocess.CompletedProcess(args, 0, "arm64\n", "")
            if args[:2] == ["codesign", "--display"]:
                self.assertEqual(args[2:5], ["--architecture", "arm64", "--entitlements"])
                return subprocess.CompletedProcess(args, 0, printed["xml"], "")
            return subprocess.CompletedProcess(args, 0, "", "")

        # codesign prints the plist in its own layout; the values decide.
        printed["xml"] = plistlib.dumps(committed, fmt=plistlib.FMT_XML).decode().replace("\n", "")
        with patch.object(subprocess, "run", side_effect=run):
            macos_sign.verify_extension(self.staging)
        for changed in (
            {**committed, "com.apple.security.network.client": True},
            {key: value for key, value in committed.items() if key != "com.apple.security.files.user-selected.read-only"},
            {"com.apple.security.app-sandbox": True, "com.apple.security.files.user-selected.read-write": True},
        ):
            printed["xml"] = plistlib.dumps(changed).decode()
            with patch.object(subprocess, "run", side_effect=run):
                with self.assertRaisesRegex(ValueError, "differ"):
                    macos_sign.verify_extension(self.staging)
        printed["xml"] = "Executable=/somewhere\n"
        with patch.object(subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(ValueError, "no arm64 entitlements"):
                macos_sign.verify_extension(self.staging)

    def test_only_the_full_variant_is_signed_with_developer_id(self):
        for variant in (macos_sign.FREE, macos_sign.APP_STORE, macos_sign.UNPACKER):
            self.build["variant"] = variant
            (self.staging / "BUILD-INFO.json").write_text(json.dumps(self.build))
            with patch.object(subprocess, "run") as run:
                with self.assertRaisesRegex(ValueError, "full variant only"):
                    macos_sign.sign(self.staging, self.diagnostics)
            run.assert_not_called()

    def test_the_free_variant_is_signed_ad_hoc_like_the_full_one(self):
        # Not in the sandbox, with the CLI beside the application.
        command = ["macos_sign.py", "ad-hoc", str(self.staging), "--variant", macos_sign.FREE]
        with patch.object(sys, "argv", command), \
                patch.object(macos_sign.platform, "system", return_value="Darwin"), \
                patch.object(macos_sign.signal, "signal"), \
                patch.object(macos_sign, "sign_bundle") as full, \
                patch.object(macos_sign, "sign_app_store") as store:
            macos_sign.main()
        full.assert_called_once_with(self.staging.resolve(), "-")
        store.assert_not_called()

    def test_only_developer_id_signatures_claim_the_direct_preview_policy_group(self):
        key = "com.apple.security.application-groups"
        unentitled = plistlib.loads(macos_sign.APPEX_ENTITLEMENTS.read_bytes())
        app = plistlib.loads(macos_sign.DEVELOPER_APP_ENTITLEMENTS.read_bytes())
        extension = plistlib.loads(macos_sign.DEVELOPER_APPEX_ENTITLEMENTS.read_bytes())
        group = [f"{macos_sign.TEAM_ID}.com.stokaro.arcforge.preview"]
        self.assertEqual(app, {key: group})
        self.assertEqual(extension.pop(key), group)
        self.assertEqual(extension, unentitled)

        with patch.object(macos_sign, "command") as command, patch.object(macos_sign, "verify_extension"):
            macos_sign.sign_bundle(self.staging, "-")
        signing = [args for args, _ in command.call_args_list if "--sign" in args]
        self.assertNotIn("--entitlements", signing[0])
        self.assertIn(macos_sign.APPEX_ENTITLEMENTS, signing[1])
        self.assertNotIn("--entitlements", signing[2])

    def test_the_spotlight_importer_is_signed_before_the_app_without_entitlements(self):
        importer = self.staging / macos_sign.IMPORTER_EXECUTABLE
        importer.parent.mkdir(parents=True)
        importer.write_bytes(b"library")
        with patch.object(macos_sign, "command") as command, patch.object(macos_sign, "verify_extension"):
            macos_sign.sign_bundle(self.staging, "-")
        signing = [args for args, _ in command.call_args_list if "--sign" in args]
        self.assertEqual([args[-1] for args in signing[2:]], [self.staging / macos_sign.IMPORTER, self.staging / macos_sign.APP])
        self.assertNotIn("--entitlements", signing[2])
        self.assertIn(("codesign", "--verify", "--strict", "--verbose=2", self.staging / macos_sign.IMPORTER),
                      [args for args, _ in command.call_args_list])
        with self.assertRaisesRegex(ValueError, "not of the App Store variant"):
            macos_sign.sign_app_store(self.staging)

    def test_the_share_extension_is_signed_sandboxed_before_the_app(self):
        share = self.staging / macos_sign.SHARE_EXECUTABLE
        share.parent.mkdir(parents=True)
        share.write_bytes(b"extension")
        with patch.object(macos_sign, "command") as command, \
                patch.object(macos_sign, "verify_extension"), \
                patch.object(macos_sign, "verify_entitlements") as entitlements:
            macos_sign.sign_bundle(self.staging, "-")
        signing = [args for args, _ in command.call_args_list if "--sign" in args]
        self.assertEqual([args[-1] for args in signing[2:]], [self.staging / macos_sign.SHARE, self.staging / macos_sign.APP])
        self.assertIn(macos_sign.SHARE_ENTITLEMENTS, signing[2])
        entitlements.assert_called_once_with(self.staging / macos_sign.SHARE, share,
                                             macos_sign.SHARE_ENTITLEMENTS, "the Share extension")
        with self.assertRaisesRegex(ValueError, "not of the App Store variant"):
            macos_sign.sign_app_store(self.staging)

    def test_the_shortcuts_extension_is_signed_sandboxed_before_the_app(self):
        shortcuts = self.staging / macos_sign.SHORTCUTS_EXECUTABLE
        shortcuts.parent.mkdir(parents=True)
        shortcuts.write_bytes(b"extension")
        with patch.object(macos_sign, "command") as command, \
                patch.object(macos_sign, "verify_extension"), \
                patch.object(macos_sign, "verify_entitlements") as entitlements:
            macos_sign.sign_bundle(self.staging, "-")
        signing = [args for args, _ in command.call_args_list if "--sign" in args]
        self.assertEqual([args[-1] for args in signing[2:]],
                         [self.staging / macos_sign.SHORTCUTS, self.staging / macos_sign.APP])
        self.assertIn(macos_sign.SHORTCUTS_ENTITLEMENTS, signing[2])
        entitlements.assert_called_once_with(self.staging / macos_sign.SHORTCUTS, shortcuts,
                                             macos_sign.SHORTCUTS_ENTITLEMENTS, "the Shortcuts extension")
        with self.assertRaisesRegex(ValueError, "not of the App Store variant"):
            macos_sign.sign_app_store(self.staging)

    def test_the_unpacker_is_signed_alone_in_the_sandbox(self):
        signed = []

        def run(args, **kwargs):
            if "--sign" in args:
                self.assertEqual(args[args.index("--sign") + 1], "-")
                entitlements = Path(args[args.index("--entitlements") + 1])
                signed.append((Path(args[-1]).name, entitlements))
            return subprocess.CompletedProcess(args, 0, "", "")

        # A bundle with ArcForge.app is another variant's.
        with patch.object(subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(ValueError, "bundle of ArcForge"):
                macos_sign.sign_unpacker(self.staging)
        unpacker = self.root / "unpacker"
        executable = unpacker / macos_sign.UNPACKER_APP / "Contents/MacOS/arcforge"
        executable.parent.mkdir(parents=True)
        executable.write_bytes(b"executable")
        cli = executable.with_name("afc")
        cli.write_bytes(b"executable")
        with patch.object(subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(ValueError, "has no Contents/MacOS/afc"):
                macos_sign.sign_unpacker(unpacker)
        cli.unlink()
        with patch.object(subprocess, "run", side_effect=run):
            macos_sign.sign_unpacker(unpacker)
        self.assertEqual(signed, [(macos_sign.UNPACKER_APP, macos_sign.APP_STORE_ENTITLEMENTS / "ArcForgeUnpackerFree.entitlements")])
        command = ["macos_sign.py", "ad-hoc", str(unpacker), "--variant", macos_sign.UNPACKER]
        with patch.object(sys, "argv", command), \
                patch.object(macos_sign.platform, "system", return_value="Darwin"), \
                patch.object(macos_sign.signal, "signal"), \
                patch.object(macos_sign, "sign_unpacker") as sign, \
                patch.object(macos_sign, "sign_app_store") as store:
            macos_sign.main()
        sign.assert_called_once_with(unpacker.resolve())
        store.assert_not_called()

    def test_a_store_application_is_signed_inside_out_with_the_given_identity(self):
        identity, keychain = "ab" * 20, self.root / "signing.keychain-db"
        for variant, bundle, expected in (
            (macos_sign.APP_STORE, macos_sign.APP, ["ArcForgeQuickLook.entitlements", "ArcForge.entitlements"]),
            (macos_sign.UNPACKER, macos_sign.UNPACKER_APP, ["ArcForgeUnpackerFree.entitlements"]),
        ):
            with self.subTest(variant=variant):
                staging = self.root / f"store-{variant}"
                contents = staging / bundle / "Contents"
                contents.mkdir(parents=True)
                signed = []

                def run(args, **kwargs):
                    output = ""
                    if "--sign" in args:
                        self.assertEqual(args[args.index("--sign") + 1], identity)
                        self.assertEqual(args[args.index("--keychain") + 1], str(keychain))
                        signed.append(Path(args[args.index("--entitlements") + 1]))
                    elif args[:2] == ["lipo", "-archs"]:
                        output = "x86_64 arm64"
                    elif "--entitlements" in args:
                        index = 0 if args[-1].endswith(".appex") else -1
                        output = signed[index].read_text()
                    return subprocess.CompletedProcess(args, 0, output, "")

                with patch.object(subprocess, "run", side_effect=run):
                    with self.assertRaisesRegex(ValueError, "no embedded provisioning profile"):
                        macos_sign.sign_store(staging, variant, identity, keychain)
                    self.assertEqual(signed, [])
                    (contents / "embedded.provisionprofile").write_bytes(b"profile")
                    macos_sign.sign_store(staging, variant, identity, keychain)
                self.assertEqual([path.name for path in signed], expected)
                self.assertTrue(all(path.parent == macos_sign.STORE_DISTRIBUTION_ENTITLEMENTS for path in signed))

    def test_store_signing_takes_no_ad_hoc_identity_and_no_other_variant(self):
        for arguments in (
            ["--variant", "app-store", "--identity", "-", "--keychain", "k"],
            ["--variant", "app-store", "--identity", "ab" * 20],
            ["--variant", "full", "--identity", "ab" * 20, "--keychain", "k"],
        ):
            with self.subTest(arguments=arguments), patch.object(sys, "argv", ["macos_sign.py", "store", "d", *arguments]), \
                    patch.object(sys, "stderr"), self.assertRaises(SystemExit) as caught:
                macos_sign.main()
            self.assertEqual(caught.exception.code, 2)

    def test_every_executable_of_the_app_store_variant_is_sandboxed(self):
        signed = []

        def run(args, **kwargs):
            if "--sign" in args:
                self.assertEqual(args[args.index("--sign") + 1], "-")
                entitlements = plistlib.loads(Path(args[args.index("--entitlements") + 1]).read_bytes())
                signed.append((Path(args[-1]).name, entitlements))
            output = ""
            if args[:2] == ["lipo", "-archs"]:
                output = "arm64"
            elif "codesign" in args and "--display" in args and "--entitlements" in args:
                output = (macos_sign.APP_STORE_ENTITLEMENTS / "ArcForgeQuickLook.entitlements").read_text()
            return subprocess.CompletedProcess(args, 0, output, "")

        # A bundle with the CLI beside the app is the full one.
        with patch.object(subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(ValueError, "bundle of the full variant"):
                macos_sign.sign_app_store(self.staging)
        self.assertEqual(signed, [])
        (self.staging / macos_sign.PAYLOADS[2]).unlink()
        with patch.object(subprocess, "run", side_effect=run):
            with self.assertRaisesRegex(ValueError, "bundle of the full variant"):
                macos_sign.sign_app_store(self.staging)
        self.assertEqual(signed, [])
        (self.staging / macos_sign.PAYLOADS[1]).unlink()
        with patch.object(subprocess, "run", side_effect=run):
            macos_sign.sign_app_store(self.staging)
        # Inside out: the application's signature seals the extension.
        self.assertEqual([name for name, _ in signed], ["ArcForgeQuickLook.appex", "ArcForge.app"])
        sandbox = "com.apple.security.app-sandbox"
        for name, entitlements in signed:
            self.assertIs(entitlements[sandbox], True, name)
            self.assertFalse([key for key in entitlements if "temporary-exception" in key], name)

    def test_every_architecture_of_a_universal_file_is_checked(self):
        committed = macos_sign.APPEX_ENTITLEMENTS.read_text()
        valid = f"TeamIdentifier={macos_sign.TEAM_ID}\nAuthority=Developer ID Application: V-Media\nTimestamp=now\nflags=0x10000(runtime)\n"
        signatures = {}
        entitlements = {}

        def run(args, **kwargs):
            output = ""
            if args[:2] == ["lipo", "-archs"]:
                output = "x86_64 arm64\n"
            elif args[:2] == ["codesign", "--display"]:
                architecture = args[args.index("--architecture") + 1]
                output = (entitlements if "--entitlements" in args else signatures)[architecture]
            return subprocess.CompletedProcess(args, 0, output, "")

        path = self.staging / macos_sign.PAYLOADS[0]
        with patch.object(subprocess, "run", side_effect=run):
            signatures.update(x86_64=valid, arm64=valid)
            entitlements.update(x86_64=committed, arm64=committed)
            macos_sign.verify_identity(path)
            macos_sign.verify_extension(self.staging)
            for architecture in ("x86_64", "arm64"):
                with self.subTest(architecture=architecture):
                    signatures.update(x86_64=valid, arm64=valid)
                    signatures[architecture] = "Signature=adhoc\nflags=0x10002(adhoc,runtime)\n"
                    with self.assertRaisesRegex(ValueError, rf"Developer ID signature: arcforge \({architecture}\)"):
                        macos_sign.verify_identity(path)
                    entitlements.update(x86_64=committed, arm64=committed)
                    entitlements[architecture] = plistlib.dumps({"com.apple.security.app-sandbox": True}).decode()
                    with self.assertRaisesRegex(ValueError, f"signed {architecture} entitlements differ"):
                        macos_sign.verify_extension(self.staging)


if __name__ == "__main__":
    unittest.main()
