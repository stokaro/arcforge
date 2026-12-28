"""Exercise preflight rejection and real OpenSSL parsing without Apple secrets.

Temporary, self-signed test identities verify format checks only. The Apple CMS
decoder boundary is replaced with a synthetic profile; trust is not asserted.
"""

import base64
import contextlib
import copy
import datetime
import io
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import check_mas_readiness as checker


class PreflightTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temporary = tempfile.TemporaryDirectory()
        cls.root = Path(cls.temporary.name)
        cls.password = "temporary-test-only-password"
        cls.identities = {}
        for kind, prefix in (
            ("app", "Apple Distribution"),
            ("installer", "3rd Party Mac Developer Installer"),
        ):
            key = cls.root / f"{kind}.key"
            certificate = cls.root / f"{kind}.pem"
            cls.openssl(
                "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
                # LibreSSL defaults to explicit parameters; Apple .p8 keys use named curves.
                "-pkeyopt", "ec_param_enc:named_curve",
                "-nodes", "-days", "2", "-subj", f"/CN={prefix}: Test Only/OU={checker.TEAM_ID}",
                "-keyout", str(key), "-out", str(certificate),
            )
            pkcs12 = cls.openssl(
                "pkcs12", "-export", "-inkey", str(key), "-in", str(certificate),
                "-passout", "env:TEST_P12_PASSWORD",
            )
            der = cls.openssl("x509", "-in", str(certificate), "-outform", "DER")
            cls.identities[kind] = (pkcs12, der)
        cls.api_pem = cls.openssl(
            "pkcs8", "-topk8", "-nocrypt", "-in", str(cls.root / "app.key"),
        ).decode()
        cls.now = datetime.datetime.now(datetime.timezone.utc)

    @classmethod
    def tearDownClass(cls):
        cls.temporary.cleanup()

    @classmethod
    def openssl(cls, *args):
        return subprocess.run(
            ["/usr/bin/openssl", *args], check=True, capture_output=True,
            env={**os.environ, "TEST_P12_PASSWORD": cls.password},
        ).stdout

    def setUp(self):
        self.values = {
            "MAS_APP_CERT_P12": base64.b64encode(self.identities["app"][0]).decode(),
            "MAS_APP_CERT_PASSWORD": self.password,
            "MAS_INSTALLER_CERT_P12": base64.b64encode(self.identities["installer"][0]).decode(),
            "MAS_INSTALLER_CERT_PASSWORD": self.password,
            "MAS_PROVISIONING_PROFILE": base64.b64encode(b"synthetic CMS boundary").decode(),
            "ASC_API_KEY": self.api_pem,
            "ASC_API_KEY_ID": "ABC1234567",
            "ASC_API_ISSUER_ID": "132de205-c3d5-4de5-8ac1-91d79e0de092",
            "MAS_TEAM_ID": checker.TEAM_ID,
            "MAS_BUNDLE_ID": checker.BUNDLE_ID,
        }
        self.profile = {
            "Platform": ["OSX"],
            "TeamIdentifier": [checker.TEAM_ID],
            "ApplicationIdentifierPrefix": [checker.TEAM_ID],
            "ExpirationDate": (self.now + datetime.timedelta(days=1)).replace(tzinfo=None),
            "Entitlements": {
                "com.apple.application-identifier": f"{checker.TEAM_ID}.{checker.BUNDLE_ID}",
                "com.apple.developer.team-identifier": checker.TEAM_ID,
                "get-task-allow": False,
            },
            "DeveloperCertificates": [self.identities["app"][1]],
        }
        self.free_profile = copy.deepcopy(self.profile)
        self.free_profile["Entitlements"]["com.apple.application-identifier"] = (
            f"{checker.TEAM_ID}.{checker.FREE_BUNDLE_ID}"
        )
        self.real_command = checker.command

    def add_free_inputs(self):
        self.values.update({
            "MAS_FREE_BUNDLE_ID": checker.FREE_BUNDLE_ID,
            "MAS_FREE_PROVISIONING_PROFILE": base64.b64encode(b"synthetic free CMS boundary").decode(),
        })

    def local_command(self, args, payload=b"", password=None):
        if args == ["/usr/bin/security", "cms", "-D"]:
            profiles = {
                b"synthetic CMS boundary": self.profile,
                b"synthetic free CMS boundary": self.free_profile,
            }
            self.assertIn(payload, profiles)
            return plistlib.dumps(profiles[payload])
        return self.real_command(args, payload, password)

    def validate(self, edition="paid"):
        with patch.object(checker, "command", side_effect=self.local_command):
            return checker.validate(self.values, now=self.now, edition=edition)

    def test_missing_and_placeholder_values_never_invoke_tools(self):
        for values in (
            {},
            {name: checker.PLACEHOLDER_PREFIX + name for name in (*checker.SECRETS, *checker.VARIABLES)},
        ):
            with self.subTest(values=bool(values)), patch.object(checker, "command") as command:
                issues = checker.validate(values)
                self.assertEqual(len(issues), 10)
                command.assert_not_called()

    def test_developer_id_secrets_do_not_satisfy_store_inputs(self):
        with patch.object(checker, "command") as command:
            issues = checker.validate({"APPLE_CERTIFICATE_BASE64": "already configured"})
        self.assertIn("MAS_APP_CERT_P12: missing", issues)
        command.assert_not_called()

    def test_the_signing_and_the_api_inputs_can_be_checked_alone(self):
        signing = {name: value for name, value in self.values.items() if not name.startswith("ASC_")}
        api = {name: value for name, value in self.values.items() if name.startswith("ASC_")}
        with patch.object(checker, "command", side_effect=self.local_command):
            self.assertEqual(checker.validate(signing, self.now, api=False), [])
            self.assertEqual(checker.validate(api, self.now, signing=False), [])
        with patch.object(checker, "command") as command:
            self.assertEqual(len(checker.validate(signing, self.now)), 3)
            self.assertEqual(len(checker.validate(api, self.now)), 7)
        command.assert_not_called()

    def test_wrong_team_bundle_or_invalid_encoded_inputs_fail_before_tools(self):
        self.values.update({
            "MAS_TEAM_ID": "WRONG12345", "MAS_BUNDLE_ID": "com.other.app",
            "MAS_APP_CERT_P12": "not base64!", "ASC_API_KEY_ID": "wrong",
            "ASC_API_ISSUER_ID": "not-a-uuid",
        })
        with patch.object(checker, "command") as command:
            self.assertEqual(len(checker.validate(self.values)), 5)
        command.assert_not_called()

    def test_matching_local_credential_inputs_pass_real_openssl_checks(self):
        self.assertEqual(self.validate(), [])

    def test_free_edition_needs_no_paid_profile_or_bundle_variable(self):
        self.add_free_inputs()
        del self.values["MAS_PROVISIONING_PROFILE"]
        del self.values["MAS_BUNDLE_ID"]
        self.assertEqual(self.validate("free"), [])

    def test_nonselected_edition_placeholders_do_not_block(self):
        self.add_free_inputs()
        original = self.values.copy()
        for edition, unused_names in (
            ("paid", ("MAS_FREE_PROVISIONING_PROFILE", "MAS_FREE_BUNDLE_ID")),
            ("free", ("MAS_PROVISIONING_PROFILE", "MAS_BUNDLE_ID")),
        ):
            with self.subTest(edition=edition):
                self.values = original.copy()
                for name in unused_names:
                    self.values[name] = checker.PLACEHOLDER_PREFIX + name
                self.assertEqual(self.validate(edition), [])

    def test_free_inputs_cannot_fall_back_to_valid_paid_inputs(self):
        self.add_free_inputs()
        for name in ("MAS_FREE_PROVISIONING_PROFILE", "MAS_FREE_BUNDLE_ID"):
            for value in ("", checker.PLACEHOLDER_PREFIX + name):
                with self.subTest(name=name, placeholder=bool(value)):
                    values = {**self.values, name: value}
                    with patch.object(checker, "command") as command:
                        issues = checker.validate(values, edition="free")
                    self.assertEqual(len(issues), 1)
                    self.assertTrue(issues[0].startswith(f"{name}:"))
                    command.assert_not_called()

    def test_free_bundle_variable_cannot_point_to_paid_app(self):
        self.add_free_inputs()
        self.values["MAS_FREE_BUNDLE_ID"] = checker.BUNDLE_ID
        with patch.object(checker, "command") as command:
            issues = checker.validate(self.values, edition="free")
        self.assertEqual(issues, [f"MAS_FREE_BUNDLE_ID: must be {checker.FREE_BUNDLE_ID}"])
        command.assert_not_called()

    def test_profiles_cannot_be_swapped_between_editions(self):
        self.add_free_inputs()
        original = self.values.copy()
        for edition, selected_name, wrong_name, bundle in (
            ("paid", "MAS_PROVISIONING_PROFILE", "MAS_FREE_PROVISIONING_PROFILE", checker.BUNDLE_ID),
            ("free", "MAS_FREE_PROVISIONING_PROFILE", "MAS_PROVISIONING_PROFILE", checker.FREE_BUNDLE_ID),
        ):
            with self.subTest(edition=edition):
                self.values = {**original, selected_name: original[wrong_name]}
                issues = self.validate(edition)
                self.assertEqual(len(issues), 1)
                self.assertTrue(issues[0].startswith(f"{selected_name}:"))
                self.assertIn(f"explicit {bundle} App ID", issues[0])

    def test_unknown_edition_fails_before_tools(self):
        with patch.object(checker, "command") as command:
            self.assertEqual(checker.validate(self.values, edition="other"), ["edition: choose paid or free"])
        command.assert_not_called()

    def test_base64_with_export_line_breaks_is_accepted(self):
        self.values["MAS_APP_CERT_P12"] = "\n".join(
            self.values["MAS_APP_CERT_P12"][index:index + 64]
            for index in range(0, len(self.values["MAS_APP_CERT_P12"]), 64)
        )
        self.assertEqual(self.validate(), [])

    def test_wrong_password_is_reported_without_echoing_it(self):
        self.values["MAS_APP_CERT_PASSWORD"] = "do-not-log-this-wrong-password"
        issues = self.validate()
        self.assertEqual(len(issues), 1)
        self.assertIn("MAS_APP_CERT_P12 / MAS_APP_CERT_PASSWORD", issues[0])
        self.assertNotIn(self.values["MAS_APP_CERT_PASSWORD"], "\n".join(issues))

    def test_app_certificate_cannot_be_used_as_installer_identity(self):
        self.values["MAS_INSTALLER_CERT_P12"] = self.values["MAS_APP_CERT_P12"]
        issues = self.validate()
        self.assertEqual(len(issues), 1)
        self.assertIn("MAS_INSTALLER_CERT_P12", issues[0])
        self.assertIn("distribution identity", issues[0])

    def test_export_without_private_key_is_rejected(self):
        certificate_only = self.openssl(
            "pkcs12", "-export", "-nokeys", "-in", str(self.root / "app.pem"),
            "-passout", "env:TEST_P12_PASSWORD",
        )
        self.values["MAS_APP_CERT_P12"] = base64.b64encode(certificate_only).decode()
        issues = self.validate()
        self.assertTrue(any("MAS_APP_CERT_P12" in issue for issue in issues))

    def test_expired_certificates_are_rejected(self):
        with patch.object(checker, "command", side_effect=self.local_command):
            issues = checker.validate(self.values, self.now + datetime.timedelta(days=3))
        self.assertEqual(sum("certificate is expired" in issue for issue in issues), 2)

    def test_wildcard_app_profile_is_rejected(self):
        self.profile["Entitlements"]["com.apple.application-identifier"] = f"{checker.TEAM_ID}.*"
        self.assertIn("explicit com.stokaro.arcforge", self.validate()[0])

    def test_historical_app_id_prefix_can_differ_from_team_id(self):
        self.profile["ApplicationIdentifierPrefix"] = ["OLD1234567"]
        self.profile["Entitlements"]["com.apple.application-identifier"] = f"OLD1234567.{checker.BUNDLE_ID}"
        self.assertEqual(self.validate(), [])

    def test_development_or_direct_distribution_profiles_are_rejected(self):
        for name, value in (("ProvisionedDevices", []), ("ProvisionsAllDevices", True)):
            with self.subTest(name=name):
                self.profile[name] = value
                self.assertIn("App Store Connect distribution profile", self.validate()[0])
                del self.profile[name]
        self.profile["Entitlements"]["com.apple.security.get-task-allow"] = True
        self.assertIn("App Store Connect distribution profile", self.validate()[0])

    def test_profile_for_another_team_is_rejected(self):
        self.profile["TeamIdentifier"] = ["OTHER12345"]
        self.assertIn("V-Media team", self.validate()[0])

    def test_profile_for_another_certificate_is_rejected(self):
        self.profile["DeveloperCertificates"] = [self.identities["installer"][1]]
        self.assertIn("does not include MAS_APP_CERT_P12", self.validate()[0])

    def test_expired_profile_is_rejected(self):
        self.profile["ExpirationDate"] = (self.now - datetime.timedelta(seconds=1)).replace(tzinfo=None)
        self.assertIn("profile is expired", self.validate()[0])

    def test_invalid_decoded_profile_does_not_echo_payload(self):
        with patch.object(checker, "command", return_value=b"private-input-do-not-log"):
            with self.assertRaises(checker.CheckError) as caught:
                checker.profile(b"cms", self.identities["app"][1], self.now)
        self.assertNotIn("private-input-do-not-log", str(caught.exception))

    def test_api_key_must_be_raw_p8_text(self):
        self.values["ASC_API_KEY"] = base64.b64encode(self.api_pem.encode()).decode()
        self.assertIn("original raw PKCS#8 .p8 file text", self.validate()[0])

    def test_api_key_allows_crlf_line_endings(self):
        self.values["ASC_API_KEY"] = self.api_pem.replace("\n", "\r\n")
        self.assertEqual(self.validate(), [])

    def test_api_key_does_not_depend_on_diagnostic_curve_labels(self):
        def alternative_diagnostic(args, payload=b"", password=None):
            if "-text" in args:
                # A human-readable label is not a portable key-format contract.
                return b"Public-Key: (256 bit)\nNIST CURVE: P-256\n"
            return self.real_command(args, payload, password)

        with patch.object(checker, "command", side_effect=alternative_diagnostic):
            checker.api_key(self.api_pem)

    def test_api_key_accepts_compressed_p256_public_representation(self):
        compressed = self.real_command(
            ["/usr/bin/openssl", "ec", "-param_enc", "named_curve", "-conv_form", "compressed"], self.api_pem.encode(),
        )
        pkcs8 = self.real_command(
            ["/usr/bin/openssl", "pkcs8", "-topk8", "-nocrypt"], compressed,
        )
        checker.api_key(pkcs8.decode())

    def test_api_key_must_use_p256(self):
        self.values["ASC_API_KEY"] = self.openssl(
            "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:secp384r1",
            "-pkeyopt", "ec_param_enc:named_curve",
        ).decode()
        self.assertIn("EC P-256", self.validate()[0])

    def test_api_key_rejects_another_256_bit_curve(self):
        key = self.openssl(
            "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:secp256k1",
            "-pkeyopt", "ec_param_enc:named_curve",
        ).decode()
        with self.assertRaisesRegex(checker.CheckError, "EC P-256"):
            checker.api_key(key)

    def test_api_key_rejects_rsa(self):
        key = self.openssl("genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048").decode()
        with self.assertRaises(checker.CheckError):
            checker.api_key(key)

    def test_child_process_gets_no_unrelated_credentials_and_errors_are_private(self):
        result = subprocess.CompletedProcess(["tool"], 1, b"private-stdout", b"private-stderr")
        self.add_free_inputs()
        environment = {**self.values, "APPLE_API_KEY": "direct-channel-private-key"}
        with patch.dict(os.environ, environment), patch.object(subprocess, "run", return_value=result) as run:
            with self.assertRaises(checker.CheckError) as caught:
                checker.command(["tool"], b"private-payload", "one-password")
        kwargs = run.call_args.kwargs
        self.assertEqual(kwargs["input"], b"private-payload")
        self.assertFalse(set(checker.SECRETS) & set(kwargs["env"]))
        self.assertNotIn("APPLE_API_KEY", kwargs["env"])
        self.assertEqual(kwargs["env"][checker.PASSWORD_ENV], "one-password")
        self.assertNotIn("private-", str(caught.exception))
        self.assertNotIn("one-password", str(caught.exception))

    def test_cli_selects_free_and_keeps_paid_default(self):
        self.add_free_inputs()
        for edition, args, unused_names in (
            ("paid", [], ("MAS_FREE_PROVISIONING_PROFILE", "MAS_FREE_BUNDLE_ID")),
            ("free", ["--edition", "free"], ("MAS_PROVISIONING_PROFILE", "MAS_BUNDLE_ID")),
        ):
            with self.subTest(edition=edition):
                values = {name: value for name, value in self.values.items() if name not in unused_names}
                summary = self.root / f"summary-{edition}.md"
                output = io.StringIO()
                with patch.dict(os.environ, values, clear=True), \
                        patch.object(checker, "command", side_effect=self.local_command), \
                        contextlib.redirect_stdout(output):
                    self.assertEqual(checker.main([*args, "--summary", str(summary)]), 0)
                self.assertEqual(summary.read_text(), output.getvalue())
                self.assertIn(f"credential preflight ({edition})", output.getvalue())
                self.assertNotIn("BEGIN PRIVATE KEY", output.getvalue())

    def test_unexpected_error_does_not_leak_into_summary_or_logs(self):
        summary = self.root / "summary.md"
        output = io.StringIO()
        with patch.object(checker, "validate", side_effect=ValueError(self.api_pem)), contextlib.redirect_stdout(output):
            self.assertEqual(checker.main(["--summary", str(summary)]), 1)
        self.assertEqual(summary.read_text(), output.getvalue())
        self.assertNotIn("BEGIN PRIVATE KEY", output.getvalue())
        self.assertIn("Nothing was built or uploaded", output.getvalue())


if __name__ == "__main__":
    unittest.main()
