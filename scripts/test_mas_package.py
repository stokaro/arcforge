"""The store package's rules without Apple's tools: what stops, what is said,
and what the workflow may do. The signing itself is rehearsed with test
identities on a hosted Mac by scripts/rehearse_mas_package.py."""

import contextlib
import io
import json
from pathlib import Path
import plistlib
import re
import signal
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True

import check_mas_readiness as readiness  # noqa: E402
import mas_package  # noqa: E402
import rehearse_mas_package as rehearsal


ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github/workflows/mac-app-store-upload.yml").read_text()
API = {
    "ASC_API_KEY": "-----BEGIN PRIVATE KEY-----\nprivate-key-text\n-----END PRIVATE KEY-----",
    "ASC_API_KEY_ID": "ABCDE12345", "ASC_API_ISSUER_ID": "11111111-2222-3333-4444-555555555555",
    mas_package.UPLOAD_SWITCH: "true",
}


def answer(status=0, **contents):
    return subprocess.CompletedProcess(["xcrun"], status, json.dumps(contents).encode(), b"")


def refused(message, reason=""):
    return answer(1, **{"product-errors": [
        {"code": 90000, "message": message, "userInfo": {"NSLocalizedFailureReason": reason}}]})


class DeliveryTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.folder = Path(self.temporary.name) / "store-package"
        self.folder.mkdir()
        self.package = self.folder / "app-store-1.0.0-7.pkg"
        self.package.write_bytes(b"signed package")
        (self.folder / mas_package.RECORD).write_text(json.dumps({
            "edition": "paid", "bundle_id": readiness.BUNDLE_ID, "store_version": "1.0.0", "store_build": "7", "source_commit": "c" * 40,
            "package_sha256": mas_package.sha256(self.package), "architectures": ["arm64", "x86_64"],
            "minimum_macos": "11.0", "rehearsal": False,
        }))
        environment = patch.dict("os.environ", {"RUNNER_TEMP": self.temporary.name})
        environment.start()
        self.addCleanup(environment.stop)
        accepted = patch.object(readiness, "api_key")
        accepted.start()
        self.addCleanup(accepted.stop)

    def connect(self, operation, result, values=API):
        """Run the command with a stand-in for altool that keeps what it got."""
        seen = {}

        def tool(arguments, **options):
            seen["arguments"], seen["environment"] = arguments, options["env"]
            key = Path(arguments[arguments.index("--p8-file-path") + 1])
            seen["key"], seen["mode"], seen["path"] = key.read_text(), key.stat().st_mode & 0o777, key
            return result

        with patch.object(subprocess, "run", side_effect=tool):
            try:
                return mas_package.connect(self.folder, operation, values), seen
            finally:
                self.seen = seen

    def test_validation_and_upload_are_separate_and_recorded(self):
        for operation, flag, state in (("validate", "--validate-app", "validated"), ("upload", "--upload-app", "uploaded")):
            record, seen = self.connect(operation, answer(**{"success-message": "No errors"}))
            self.assertEqual(seen["arguments"][:3], ["xcrun", "altool", flag])
            self.assertIn(str(self.package), seen["arguments"])
            self.assertEqual(record["app_store_connect"]["state"], state)
            self.assertEqual(json.loads((self.folder / mas_package.RECORD).read_text()), record)
        self.assertIn("Nothing was submitted or released", mas_package.summary_text(record))

    def test_the_summary_names_what_the_review_still_needs(self):
        for edition in mas_package.PRODUCTS:
            with patch.object(mas_package.json, "loads", return_value={"support_url": "https://example.org/help"}):
                points = mas_package.before_the_review(edition)
            self.assertIn("privacy_policy_url", points[0])
            # Only ArcForge Unpacker leads to the page of ArcForge.
            self.assertEqual(points[1:], [point for point in points if "apple_id" in point])
            self.assertEqual(len(points), {"paid": 1, "free": 2}[edition])

    def test_review_summary_distinguishes_test_prices_and_a_published_draft(self):
        policy = "https://example.org/policy"
        listings = {"support_url": "https://example.org/help", "privacy_policy_url": policy,
                    "app_store_apple_id": "123", "in_app_purchases": [
                        {"product_id": "example.trial", "price": "free"},
                        {"product_id": "example.pro", "price": None}]}
        with tempfile.TemporaryDirectory() as directory:
            pages = Path(directory) / "appstore"
            pages.mkdir()
            for name in ("listing.json", "free-listing.json"):
                (pages / name).write_text(json.dumps(listings), encoding="utf-8")
            notice = pages / "privacy-policy.md"
            with patch.object(mas_package, "ROOT", Path(directory)):
                notice.write_text("**Draft for review.**", encoding="utf-8")
                paid = " ".join(mas_package.before_the_review("paid"))
                free = " ".join(mas_package.before_the_review("free"))
                self.assertIn("draft", paid)
                self.assertIn("draft", free)
                self.assertIn("example.pro", paid)
                self.assertNotIn("example.trial", paid)
                self.assertNotIn("example.pro", free)
                notice.write_text("Effective today", encoding="utf-8")
                self.assertEqual(mas_package.before_the_review("free"), [])

    def test_the_key_is_in_a_private_file_that_does_not_stay(self):
        _, seen = self.connect("validate", answer())
        self.assertIn("private-key-text", seen["key"])
        self.assertEqual(seen["mode"], 0o600)
        self.assertFalse(seen["path"].exists() or seen["path"].parent.exists())
        self.assertNotIn("private-key-text", " ".join(seen["arguments"]))
        self.assertFalse(set(readiness.SECRETS) & set(seen["environment"]))

    def test_the_key_does_not_stay_after_a_refusal_either(self):
        with self.assertRaises(mas_package.PackageError):
            self.connect("upload", refused("Something new"))
        self.assertFalse(self.seen["path"].parent.exists())
        self.assertNotIn("app_store_connect", json.loads((self.folder / mas_package.RECORD).read_text()))

    def test_each_known_refusal_says_what_to_do(self):
        for message, reason, sentence in (
            ("Asset validation failed", "The bundle version must be higher than the previously uploaded version: ‘7’.",
             "Build 7 of version 1.0.0, or a later one, was uploaded before. Start the workflow again with a higher"),
            ("The provided entity includes an attribute with a value that has already been used", "",
             "Build 7 of version 1.0.0, or a later one, was uploaded before."),
            ("Something that no sentence here knows", "", "App Store Connect refused the package."),
            ("ENTITY_ERROR.ATTRIBUTE.INVALID.DUPLICATE", "", "Build 7 of version 1.0.0"),
            ("Invalid Pre-Release Train", "The train version '1.0.0' is closed for new build submissions",
             "Version 1.0.0 is finished"),
            ("Cannot determine the Apple ID from Bundle ID 'com.stokaro.arcforge'", "", "has no app with the bundle ID"),
            ("Unable to authenticate", "status code 401", "does not accept the API key"),
            ("This request is forbidden", "FORBIDDEN.REQUIRED_AGREEMENTS_MISSING_OR_EXPIRED", "needs the role Developer"),
            ("Invalid Provisioning Profile", "", "Make a new one and replace the secret"),
            ("ITMS-90338: Non-public API usage", "", "private API"),
        ):
            with self.subTest(message=message), self.assertRaises(mas_package.PackageError) as caught:
                self.connect("upload", refused(message, reason))
            self.assertIn(sentence, str(caught.exception))
            # Apple's own words always follow.
            self.assertIn(message, str(caught.exception))

    def test_an_error_in_the_output_counts_although_altool_ended_well(self):
        result = refused("Unknown trouble")
        result.returncode = 0
        with self.assertRaisesRegex(mas_package.PackageError, "Unknown trouble"):
            self.connect("upload", result)

    def test_no_output_shows_the_ids_of_the_key(self):
        with self.assertRaises(mas_package.PackageError) as caught:
            self.connect("upload", refused(f"key {API['ASC_API_KEY_ID']} of {API['ASC_API_ISSUER_ID']}"))
        self.assertNotIn(API["ASC_API_KEY_ID"], str(caught.exception))
        self.assertNotIn(API["ASC_API_ISSUER_ID"], str(caught.exception))

    def test_uploading_needs_its_switch_and_validating_does_not(self):
        for value in ("", "false", "no"):
            with patch.object(subprocess, "run") as run, self.assertRaisesRegex(mas_package.PackageError, "switched off"):
                mas_package.connect(self.folder, "upload", {**API, mas_package.UPLOAD_SWITCH: value})
            run.assert_not_called()
        self.connect("validate", answer(), {**API, mas_package.UPLOAD_SWITCH: "false"})

    def test_a_placeholder_key_stops_before_altool(self):
        with patch.object(subprocess, "run") as run, self.assertRaises(mas_package.PackageError) as caught:
            mas_package.connect(self.folder, "upload", {**API, "ASC_API_KEY": "PLACEHOLDER_REPLACE_WITH_KEY"})
        run.assert_not_called()
        self.assertIn("ASC_API_KEY: replace the placeholder", str(caught.exception))

    def test_a_package_that_changed_after_the_check_is_not_sent(self):
        self.package.write_bytes(b"another package")
        with patch.object(subprocess, "run") as run, self.assertRaisesRegex(mas_package.PackageError, "not the one"):
            mas_package.connect(self.folder, "upload", API)
        run.assert_not_called()


    def test_a_rehearsal_is_not_sent(self):
        path = self.folder / mas_package.RECORD
        path.write_text(json.dumps({**json.loads(path.read_text()), "rehearsal": True}))
        for operation in ("validate", "upload"):
            with patch.object(subprocess, "run") as run, self.assertRaisesRegex(mas_package.PackageError, "is a rehearsal"):
                mas_package.connect(self.folder, operation, API)
            run.assert_not_called()


class SigningTests(unittest.TestCase):
    def test_the_copy_of_an_identity_has_its_key_and_its_certificate(self):
        """With the real openssl, but without a keychain."""
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            exported, certificate = rehearsal.Authority(folder).identity("Apple Distribution")
            keychain = mas_package.SigningKeychain({"P12": exported, "PASSWORD": rehearsal.PASSWORD})
            keychain.folder, keychain.path = folder / "signing", folder / "signing.keychain-db"
            keychain.folder.mkdir()
            copies = []

            def tool(*arguments, **_):
                self.assertEqual(arguments[:2], ("security", "import"))
                copies.append((Path(arguments[2]).read_bytes(), arguments[arguments.index("-P") + 1]))

            with patch.object(mas_package, "run", side_effect=tool):
                self.assertEqual(keychain.add("P12", "PASSWORD", ("Apple Distribution",)), certificate)
            (copy, password), = copies
            opened = readiness.command(
                ["/usr/bin/openssl", "pkcs12", "-nodes", "-passin", f"env:{readiness.PASSWORD_ENV}"], copy, password)
            self.assertIn(b"PRIVATE KEY", opened)
            self.assertIn(b"BEGIN CERTIFICATE", opened)
            self.assertEqual(list(keychain.folder.iterdir()), [], "a key stays on the disk")

    def test_a_placeholder_stops_before_any_tool_and_any_file(self):
        with tempfile.TemporaryDirectory() as name:
            target = Path(name) / "package"
            with patch.object(subprocess, "run") as run, self.assertRaises(mas_package.PackageError) as caught:
                mas_package.sign("paid", "1.0.0", "1", Path(name), target, {
                    "MAS_APP_CERT_P12": "PLACEHOLDER_REPLACE_WITH_CERT", "MAS_TEAM_ID": readiness.TEAM_ID})
            run.assert_not_called()
            self.assertFalse(target.exists())
        self.assertIn("nothing was signed", str(caught.exception))
        self.assertIn("MAS_APP_CERT_P12: replace the placeholder", str(caught.exception))
        self.assertIn("MAS_PROVISIONING_PROFILE: missing", str(caught.exception))

    def test_the_keychain_goes_and_the_search_list_returns_after_a_failure(self):
        calls = []

        def tool(arguments, **options):
            calls.append(arguments)
            if arguments[1] == "create-keychain":
                Path(arguments[-1]).write_bytes(b"keychain")
            if arguments[1] == "delete-keychain":
                Path(arguments[-1]).unlink()
            shown = b'    "/Users/test/login.keychain-db"\n    "/Library/a b.keychain"\n'
            return subprocess.CompletedProcess(arguments, 0, shown if arguments[1:] == ["list-keychains", "-d", "user"] else b"", b"")

        with tempfile.TemporaryDirectory() as name, patch.dict("os.environ", {"RUNNER_TEMP": name}), \
                patch.object(subprocess, "run", side_effect=tool), \
                patch.object(mas_package.SigningKeychain, "add", side_effect=mas_package.PackageError("bad certificate")):
            with self.assertRaisesRegex(mas_package.PackageError, "bad certificate"):
                with mas_package.SigningKeychain({}):
                    self.fail("the block must not run")
            self.assertEqual(list(Path(name).iterdir()), [])
        self.assertEqual(calls[-2], ["security", "list-keychains", "-d", "user", "-s",
                                     "/Users/test/login.keychain-db", "/Library/a b.keychain"])
        self.assertEqual(calls[-1][:2], ["security", "delete-keychain"])
        self.assertFalse(any("default-keychain" in call for call in calls))

    def test_a_canceled_job_deletes_the_keychain(self):
        """The runner sends SIGINT, and later SIGTERM, to the shell of the step."""
        steps = {}
        for step in re.split(r"(?m)^      - ", WORKFLOW):
            if command := re.search(r"scripts/mas_package\.py (\w+)", step):
                steps[command.group(1)] = re.search(r"\n        run: (?:\|\n)?(.*)", step, re.S).group(1)
        self.assertEqual(list(steps), ["sign", "validate", "upload"])
        for command, script in steps.items():
            for signals in ((signal.SIGINT,), (signal.SIGTERM,), (signal.SIGINT, signal.SIGTERM)):
                with self.subTest(command=command, signals=signals), tempfile.TemporaryDirectory() as name:
                    self.cancel(Path(name), script, signals)

    def test_second_signal_while_entering_cleanup_still_restores_the_search_list(self):
        # A busy runner can deliver SIGTERM between the first interrupt
        # and the very first instruction of the keychain cleanup.
        with tempfile.TemporaryDirectory() as name:
            self.cancel(Path(name), 'exec python3 -B scripts/mas_package.py upload "$RUNNER_TEMP/store-package"',
                        (signal.SIGINT,), interrupt_exit=True)

    def cancel(self, folder, script, signals, *, interrupt_exit=False):
        tools, private = folder / "tools", folder / "runner"
        tools.mkdir()
        private.mkdir()
        log = folder / "log"
        # `security` answers slowly when it cleans up, so that the second signal
        # comes meanwhile.
        (tools / "security").write_text(f"""#!/bin/sh
echo "$*" >> "{log}"
case "$*" in
  "list-keychains -d user") echo '    "/Users/test/login.keychain-db"' ;;
  create-keychain*) for path; do :; done; echo keychain > "$path" ;;
  delete-keychain*) sleep 0.5; rm "$2" ;;
esac
""")
        (tools / "python3").write_text(f"""#!{sys.executable}
import signal, sys, time
sys.dont_write_bytecode = True
sys.path.insert(0, {str(ROOT / "scripts")!r})
import mas_package
class Keychain(mas_package.SigningKeychain):
    def add(self, *_):
        return b""
    def __exit__(self, *exc):
        if {interrupt_exit!r}:
            signal.raise_signal(signal.SIGTERM)
        super().__exit__(*exc)
mas_package.common_name = lambda _: "Mock identity"
mas_package.output = lambda *arguments, show=mas_package.output: (
    '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Mock identity"' if arguments[1] == "find-identity" else show(*arguments))
def work(*_, **__):
    with Keychain({{}}):
        print("ready", flush=True)
        time.sleep(60)
mas_package.sign = mas_package.connect = work
sys.exit(mas_package.main(sys.argv[sys.argv.index("scripts/mas_package.py") + 1:]))
""")
        for tool in tools.iterdir():
            tool.chmod(0o755)
        environment = {
            "PATH": f"{tools}:/usr/bin:/bin", "RUNNER_TEMP": str(private), "GITHUB_STEP_SUMMARY": str(folder / "summary"),
            "EDITION": "paid", "VARIANT": "app-store", "VERSION": "1.0.0", "BUILD": "1",
        }
        file = folder / "step.sh"
        file.write_text(script)
        step = subprocess.Popen(["/bin/bash", "-e", str(file)], env=environment, cwd=ROOT, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE)
        try:
            self.assertEqual(step.stdout.readline(), b"ready\n", step.stderr.read() if step.poll() is not None else "")
            for name in signals:
                step.send_signal(name)
                time.sleep(0.2)
            step.wait(10)
            self.assertNotEqual(step.returncode, 0, "a canceled step must not report success")
            calls = log.read_text().splitlines()
            self.assertEqual(calls[-2], "list-keychains -d user -s /Users/test/login.keychain-db")
            self.assertTrue(calls[-1].startswith("delete-keychain "), calls[-1])
            self.assertEqual(list(private.iterdir()), [], "a keychain or a key stays")
        finally:
            step.kill()
            step.communicate()

    def test_only_one_native_identifier_can_match_the_entire_certificate_name(self):
        name = "Apple Distribution: Example (ABCDEFGHIJ)"
        identity = "AB" * 20
        other = "CD" * 20
        line = f'  1) {identity} "{name}"\n'
        find = mas_package.signing_identifier
        self.assertEqual(find(line + line, name), identity)
        self.assertEqual(find(line + f'  2) {other} "{name} 2"\n', name), identity)
        self.assertIsNone(find(line + f'  2) {other} "{name}"\n', name))
        self.assertIsNone(find(line, "Apple Distribution"))
        self.assertIsNone(find(line.replace(identity, "----"), name))

    def test_an_identity_that_the_mac_does_not_accept_is_named(self):
        with tempfile.TemporaryDirectory() as name, patch.dict("os.environ", {"RUNNER_TEMP": name}), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, b"0 valid identities", b"")), \
                patch.object(mas_package, "common_name", return_value="Mock identity"), \
                patch.object(mas_package.SigningKeychain, "add", return_value=b"certificate"):
            with self.assertRaisesRegex(mas_package.PackageError, "MAS_APP_CERT_P12: this Mac does not accept"):
                with mas_package.SigningKeychain({}):
                    self.fail("the block must not run")

    def test_the_entitlements_are_the_sandbox_and_what_the_profile_allows(self):
        for product in mas_package.PRODUCTS.values():
            for _, bundle, _, name in product.code:
                entitlements = plistlib.loads((mas_package.ENTITLEMENTS / name).read_bytes())
                self.assertIs(entitlements["com.apple.security.app-sandbox"], True)
                self.assertFalse([key for key in entitlements if "temporary-exception" in key or "network" in key
                                  or "get-task-allow" in key])
                if bundle == ".":
                    self.assertEqual(entitlements["com.apple.application-identifier"],
                                     f"{readiness.TEAM_ID}.{product.identifier}")
                    self.assertEqual(entitlements["com.apple.developer.team-identifier"], readiness.TEAM_ID)
                else:
                    # An extension without a restricted entitlement needs no
                    # profile and no App ID of its own.
                    self.assertFalse([key for key in entitlements if not key.startswith("com.apple.security.")])

    def test_the_group_is_the_one_that_the_application_asks_for(self):
        source = (ROOT / "crates/core/src/settings/preview_policy.rs").read_text()
        group = re.search(r'BuildVariant::AppStore => "([^"]+)"', source).group(1)
        for name in ("ArcForge.entitlements", "ArcForgeQuickLook.entitlements"):
            entitlements = plistlib.loads((mas_package.ENTITLEMENTS / name).read_bytes())
            self.assertEqual(entitlements["com.apple.security.application-groups"], [group])

    def test_icon_pictures_are_read_from_the_file(self):
        with tempfile.TemporaryDirectory() as name:
            path = Path(name) / "a.icns"
            pictures = b"".join(kind + struct.pack(">I", 8 + 3) + b"png" for kind in (b"ic09", b"ic10"))
            path.write_bytes(b"icns" + struct.pack(">I", 8 + len(pictures)) + pictures)
            self.assertEqual(mas_package.icon_types(path), {b"ic09", b"ic10"})
            path.write_bytes(b"not an icon")
            self.assertEqual(mas_package.icon_types(path), set())

    def test_the_command_line_ends_with_an_error_and_a_summary(self):
        with tempfile.TemporaryDirectory() as name:
            summary = Path(name) / "summary.md"
            output = io.StringIO()
            with patch.dict("os.environ", {}, clear=True), contextlib.redirect_stderr(output):
                status = mas_package.main(["sign", "--edition", "free", "--store-version", "1.0.0", "--store-build", "1",
                                           "--directory", name, "--output", f"{name}/package", "--summary", str(summary)])
            self.assertEqual(status, 1)
            self.assertIn("MAS_FREE_PROVISIONING_PROFILE: missing", output.getvalue())
            self.assertIn("## Stopped", summary.read_text())


class WorkflowTests(unittest.TestCase):
    """The workflow is the only place that sees the secrets, so its rules are
    checked as text."""

    def test_installer_evidence_is_separate_from_signing_secrets(self):
        workflow = (ROOT / ".github/workflows/mac-app-store-candidate.yml").read_text()
        report = re.search(r'--report "\$RUNNER_TEMP/([^"/]+)"', workflow).group(1)
        self.assertIn("/" + report + "/INSTALLER-INFO.json", workflow)
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder / report).mkdir()
            (folder / "arcforge-store-signing-test").mkdir()
            self.assertEqual(rehearsal.leftovers(folder), ["arcforge-store-signing-test"])

    def test_only_a_person_starts_it_and_only_from_main(self):
        events = WORKFLOW[WORKFLOW.index("\non:\n"):WORKFLOW.index("\npermissions:\n")]
        self.assertEqual(re.findall(r"^  (\w+):$", events, re.MULTILINE), ["workflow_dispatch"])
        self.assertIn('"$GITHUB_REF" != refs/heads/main', WORKFLOW)
        self.assertIn("default: sign and check only", events)

    def test_one_job_has_the_secrets_and_only_those_of_the_store(self):
        job = WORKFLOW.index("\n  package:\n")
        self.assertNotIn("secrets.", WORKFLOW[:job])
        self.assertEqual(WORKFLOW.count("environment: mac-app-store"), 1)
        self.assertEqual(set(re.findall(r"secrets\.(\w+)", WORKFLOW)), set(readiness.SECRETS))

    def test_the_credentials_are_checked_before_anything_is_signed(self):
        steps = [WORKFLOW.index(text) for text in (
            "scripts/check_mas_readiness.py", "scripts/mas_package.py sign", "scripts/mas_package.py validate",
            "scripts/mas_package.py upload")]
        self.assertEqual(steps, sorted(steps))

    def test_signing_does_not_see_the_api_key_and_sending_not_the_certificates(self):
        blocks = re.split(r"\n      - ", WORKFLOW)
        sign = next(block for block in blocks if "mas_package.py sign" in block)
        self.assertNotIn("ASC_", sign)
        for command in ("validate", "upload"):
            block = next(block for block in blocks if f"mas_package.py {command}" in block)
            self.assertNotIn("secrets.MAS_", block)

    def test_the_package_never_becomes_an_artifact(self):
        for path in re.findall(r"          path: (?:\|\n((?:            .*\n)+)|(.*))", WORKFLOW):
            self.assertNotIn(".pkg", "".join(path))
        self.assertIn("path: ${{ runner.temp }}/store-package/STORE-PACKAGE.json", WORKFLOW)

    def test_nothing_submits_or_releases(self):
        source = (ROOT / "scripts/mas_package.py").read_text()
        for word in ("reviewSubmissions", "appStoreVersionReleaseRequests", "betaGroups", "--app-store-text"):
            self.assertNotIn(word, WORKFLOW + source)


if __name__ == "__main__":
    unittest.main()
