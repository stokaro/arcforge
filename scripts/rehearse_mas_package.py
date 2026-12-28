#!/usr/bin/env python3
"""Sign a real universal store bundle with test identities.

This runs the signing path of scripts/mas_package.py without Apple's
certificates. An authority that lives for this run issues an application and an
installer identity with the names that Apple uses, and signs a provisioning
profile. No Mac trusts it, and this does not change that. So the finished
package has to fail the check for exactly one reason, in each place where the
check asks for a certificate of Apple, and everything else has to be right:
entitlements, profile, versions, architectures, signing order and seal.

productbuild takes only a trusted installer certificate, so the installer stays
unsigned here. Its signature, the team in the application's signature and what
App Store Connect says show only in the first run with the real certificates.

Every wrong input that a person can put into the GitHub environment is tried,
too, and each has to stop with a sentence that names it. Nothing is sent to
Apple. It refuses to run elsewhere than on a disposable hosted runner.
"""

import argparse
import base64
import contextlib
import datetime
import io
import json
import os
from pathlib import Path
import plistlib
import shlex
import shutil
import subprocess
import sys
import tempfile

import check_mas_readiness as readiness
import mas_package


PASSWORD = "test-only-password-that-no-log-may-show"
VERSION, BUILD = "1.4.0", "23.1"
OPENSSL = "/usr/bin/openssl"


def say(sentence):
    print(sentence, file=sys.stderr, flush=True)


def openssl(*arguments, payload=None):
    return subprocess.run(
        [OPENSSL, *map(str, arguments)], input=payload, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        env={**os.environ, "TEST_PASSWORD": PASSWORD},
    ).stdout


class Authority:
    """A certificate authority for one run."""

    def __init__(self, folder):
        self.folder = folder
        self.certificate = folder / "authority.pem"
        self.key = folder / "authority.key"
        settings = folder / "authority.cnf"
        settings.write_text(
            "[req]\ndistinguished_name=name\nx509_extensions=authority\nprompt=no\n"
            "[name]\nCN=ArcForge Test Authority\n"
            "[authority]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n"
            "subjectKeyIdentifier=hash\n"
        )
        openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-config", settings,
                "-keyout", self.key, "-out", self.certificate)
        self.issued = 0

    def identity(self, name, team=readiness.TEAM_ID, usage="codeSigning"):
        """A certificate and its key as Base64 of a PKCS#12 file, and the DER."""
        self.issued += 1
        stem = self.folder / f"identity-{self.issued}"
        key, request, certificate = (stem.with_suffix(suffix) for suffix in (".key", ".csr", ".pem"))
        extensions = stem.with_suffix(".cnf")
        extensions.write_text(
            f"basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,{usage}\n"
        )
        openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", request,
                "-subj", f"/CN={name}: Test Only ({team})/OU={team}/O=Test Only")
        openssl("x509", "-req", "-in", request, "-CA", self.certificate, "-CAkey", self.key,
                "-set_serial", str(1000 + self.issued), "-days", "2", "-extfile", extensions, "-out", certificate)
        exported = openssl("pkcs12", "-export", "-inkey", key, "-in", certificate, "-passout", "env:TEST_PASSWORD")
        return base64.b64encode(exported).decode(), openssl("x509", "-in", certificate, "-outform", "DER")

    def profile(self, certificate, bundle_id, **changes):
        """A provisioning profile as Apple writes one, signed by this authority."""
        now = datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None, microsecond=0)
        contents = {
            "Name": "ArcForge test profile", "Platform": ["OSX"], "TeamIdentifier": [readiness.TEAM_ID],
            "ApplicationIdentifierPrefix": [readiness.TEAM_ID], "CreationDate": now,
            "ExpirationDate": now + datetime.timedelta(days=1), "DeveloperCertificates": [certificate],
            "Entitlements": {
                "com.apple.application-identifier": f"{readiness.TEAM_ID}.{bundle_id}",
                "com.apple.developer.team-identifier": readiness.TEAM_ID,
                "keychain-access-groups": [f"{readiness.TEAM_ID}.*"],
            },
            **changes,
        }
        signed = openssl("smime", "-sign", "-nodetach", "-binary", "-outform", "DER", "-signer", self.certificate,
                         "-inkey", self.key, payload=plistlib.dumps(contents))
        return base64.b64encode(signed).decode()


def keychains():
    """The user's search list and default keychain, which must not change."""
    listed = subprocess.run(["security", "list-keychains", "-d", "user"], check=True, capture_output=True, text=True)
    default = subprocess.run(["security", "default-keychain", "-d", "user"], check=True, capture_output=True, text=True)
    return shlex.split(listed.stdout), shlex.split(default.stdout)


def leftovers(folder):
    return sorted(path.name for path in folder.glob("arcforge-store-*"))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--edition", choices=mas_package.PRODUCTS, required=True)
    parser.add_argument("--directory", type=Path, required=True, help="the universal bundle and both slices")
    parser.add_argument("--report", type=Path, required=True, help="a new JSON file for the evidence")
    args = parser.parse_args(argv)
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("this changes the search list of the keychains while it signs; run it only on a disposable hosted runner")
    temporary = Path(os.environ["RUNNER_TEMP"])
    other = {"paid": "free", "free": "paid"}[args.edition]
    bundle_id, bundle_variable, profile_secret = readiness.EDITIONS[args.edition]
    other_id = readiness.EDITIONS[other][0]
    before = keychains()
    log = io.StringIO()
    report = {"edition": args.edition, "refused": {}, "passed": []}

    def attempt(values, name, apple=False):
        """Sign with `values` into a new folder. Return the package or the
        sentence that stopped it."""
        target = temporary / f"rehearsal-{name}"
        with contextlib.redirect_stdout(log), contextlib.redirect_stderr(log):
            try:
                return mas_package.sign(args.edition, VERSION, BUILD, args.directory, target, values, apple=apple), None
            except (mas_package.PackageError, readiness.CheckError) as error:
                return None, str(error)

    def require(condition, sentence):
        if not condition:
            raise SystemExit(f"rehearsal failed: {sentence}\n{log.getvalue()[-6000:]}")

    with tempfile.TemporaryDirectory(prefix="store-rehearsal-", dir=temporary) as name:
        authority = Authority(Path(name))
        application, certificate = authority.identity("Apple Distribution")
        installer, _ = authority.identity(
            "3rd Party Mac Developer Installer", usage="1.2.840.113635.100.4.9")
        values = {
            "MAS_APP_CERT_P12": application, "MAS_APP_CERT_PASSWORD": PASSWORD,
            "MAS_INSTALLER_CERT_P12": installer, "MAS_INSTALLER_CERT_PASSWORD": PASSWORD,
            "MAS_TEAM_ID": readiness.TEAM_ID, bundle_variable: bundle_id,
            profile_secret: authority.profile(certificate, bundle_id),
        }
        second, second_certificate = authority.identity("Apple Distribution")
        developer_id, developer_certificate = authority.identity("Developer ID Application")
        foreign, foreign_certificate = authority.identity("Apple Distribution", team="OTHER12345")
        past = datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None) - datetime.timedelta(minutes=1)
        wrong = {
            "placeholder": ({"MAS_APP_CERT_P12": f"{readiness.PLACEHOLDER_PREFIX}APP_CERT"},
                            "MAS_APP_CERT_P12: replace the placeholder"),
            "missing-profile": ({profile_secret: ""}, f"{profile_secret}: missing"),
            "wrong-password": ({"MAS_INSTALLER_CERT_PASSWORD": "wrong"}, "MAS_INSTALLER_CERT_PASSWORD"),
            "developer-id": ({"MAS_APP_CERT_P12": developer_id,
                              profile_secret: authority.profile(developer_certificate, bundle_id)},
                             "use the App Store distribution identity"),
            "swapped-certificates": ({"MAS_INSTALLER_CERT_P12": application},
                                     "use the App Store distribution identity"),
            "another-team": ({"MAS_APP_CERT_P12": foreign,
                              profile_secret: authority.profile(foreign_certificate, bundle_id)},
                             "certificate must belong to the configured V-Media team"),
            "profile-of-another-team": (
                {profile_secret: authority.profile(certificate, bundle_id, TeamIdentifier=["OTHER12345"])},
                "use a macOS profile for the configured V-Media team"),
            "profile-of-the-other-app": ({profile_secret: authority.profile(certificate, other_id)},
                                         f"use the explicit {bundle_id} App ID"),
            "profile-of-another-certificate": ({"MAS_APP_CERT_P12": second},
                                               "profile does not include MAS_APP_CERT_P12's certificate"),
            "expired-profile": ({profile_secret: authority.profile(certificate, bundle_id, ExpirationDate=past)},
                                "provisioning profile is expired"),
        }
        for name, (changes, sentence) in wrong.items():
            say(f"Trying a wrong input: {name}")
            package, stopped = attempt({**values, **changes}, name)
            require(package is None and sentence in stopped, f"{name}: {stopped or 'was signed'}")
            require(not (temporary / f"rehearsal-{name}").exists(), f"{name} left files")
            report["refused"][name] = stopped.splitlines()

        # The path for App Store Connect takes no certificate that nobody trusts.
        package, stopped = attempt(values, "untrusted", apple=True)
        require(package is None and "MAS_APP_CERT_P12: this Mac does not accept the certificate" in stopped,
                f"untrusted: {stopped or 'was signed'}")
        require(not (temporary / "rehearsal-untrusted").exists(), "untrusted left files")
        report["refused"]["untrusted-certificate"] = stopped.splitlines()

        say("Signing with the right inputs")
        package, stopped = attempt(values, "right")
        require(package is not None, stopped)
        record = json.loads((package.parent / mas_package.RECORD).read_text())
        report["record"] = record
        report["passed"].append("signed, packaged and checked")

        # The check has to see what it is for: the same package judged as
        # another version, build, certificate and profile.
        profile = readiness.decode_base64(values[profile_secret])
        good = dict(app_certificate=certificate, profile=profile, apple=False)
        require(mas_package.check_package(package, mas_package.Expected(args.edition, VERSION, BUILD, **good)) == [],
                "a second check of the same package differs")
        for name, version, build, changes, sentence in (
            ("another-version", "1.4.1", BUILD, {}, "CFBundleShortVersionString is '1.4.0', not '1.4.1'"),
            ("another-build", VERSION, "24", {}, "CFBundleVersion is '23.1', not '24'"),
            ("another-application-certificate", VERSION, BUILD, {"app_certificate": second_certificate},
             "is not signed with the certificate in MAS_APP_CERT_P12"),
            ("another-profile", VERSION, BUILD, {"profile": b"another"},
             "the embedded provisioning profile is not the one in the secret"),
        ):
            say(f"Checking the package as {name}")
            expected = mas_package.Expected(args.edition, version, build, **{**good, **changes})
            problems = mas_package.check_package(package, expected)
            require(any(sentence in problem for problem in problems), f"{name}: {problems}")
            report["refused"][name] = problems

        # Judged as a package for Apple, only what an untrusted certificate
        # cannot give may be wrong.
        say("Checking the package as one for App Store Connect")
        problems = mas_package.check_package(
            package, mas_package.Expected(args.edition, VERSION, BUILD, **{**good, "apple": True}))
        allowed = {mas_package.UNSIGNED_INSTALLER, mas_package.NOT_FROM_APPLE} | {
            f"{executable} ({architecture}) is not signed by the team {readiness.TEAM_ID}"
            for executable, *_ in mas_package.PRODUCTS[args.edition].code for architecture in mas_package.ARCHITECTURES
        }
        require(set(problems) == allowed, f"as a package for Apple: {problems}")
        report["only_missing_without_apple"] = problems

        try:
            mas_package.recorded(package.parent)
        except mas_package.PackageError as error:
            report["refused"]["upload-of-a-rehearsal"] = [str(error)]
        else:
            require(False, "a rehearsal was accepted for the upload")

        shutil.rmtree(package.parent)

    require(keychains() == before, "the search list or the default keychain changed")
    report["passed"].append("search list and default keychain as before")
    require(leftovers(temporary) == [], f"left in the temporary folder: {leftovers(temporary)}")
    report["passed"].append("no keychain, key or profile left")
    text = log.getvalue() + json.dumps(report)
    require(PASSWORD not in text and "PRIVATE KEY" not in text, "a secret is in the output")
    report["passed"].append("no secret in the output")
    args.report.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
