#!/usr/bin/env python3
"""Sign and notarize a completed ArcForge staging directory on a trusted Mac.

Credentials live only in a private temporary directory and keychain. This helper
does not publish releases or modify the source checkout. The release packager
archives the returned directory, then verifies it again after extraction.
"""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import signal
import subprocess
import tempfile
import uuid


TEAM_ID = "G663WAP3L2"
REPORT = "MACOS-SIGNING.json"
TEST_REPORT = "MACOS-SIGNED-TEST.json"
APP = "ArcForge.app"
SIGNATURE_FILES = (
    f"{APP}/Contents/_CodeSignature/CodeResources",
    f"{APP}/Contents/CodeResources",
)
PAYLOADS = (
    f"{APP}/Contents/MacOS/arcforge",
    f"{APP}/Contents/MacOS/arcforge-cli",
    "arcforge-cli",
)
SECRETS = (
    "APPLE_CERTIFICATE_BASE64",
    "APPLE_CERTIFICATE_PASSWORD",
    "APPLE_SIGNING_IDENTITY",
    "APPLE_TEAM_ID",
    "APPLE_API_KEY",
    "APPLE_API_KEY_ID",
    "APPLE_API_ISSUER_ID",
)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def command(*args, check=True):
    # Do not let a CalledProcessError display the password-bearing argv.
    result = subprocess.run(
        [str(arg) for arg in args],
        check=False,
        capture_output=True,
        text=True,
        stdin=subprocess.DEVNULL,
        env={key: value for key, value in os.environ.items() if key not in SECRETS},
    )
    if check and result.returncode:
        # Keychain passwords are generated here, so also redact password argv
        # values that are not GitHub secrets. Never include the complete argv.
        passwords = [str(args[index + 1]) for index, value in enumerate(args[:-1])
                     if value in ("-p", "-P") or (args[:2] == ("security", "set-key-partition-list") and value == "-k")]
        detail = sanitize(result.stderr, passwords).strip()
        raise RuntimeError(f"{args[0]} {args[1]} failed (exit {result.returncode}): {detail}")
    return result


def sanitize(text, additional=()):
    values = [os.environ.get(key, "") for key in SECRETS] + list(additional)
    for value in sorted(filter(None, values), key=len, reverse=True):
        text = text.replace(value, "[redacted]")
    return text


def retain_result(diagnostics, name, result):
    (diagnostics / f"{name}.json").write_text(sanitize(result.stdout))
    (diagnostics / f"{name}.stderr.txt").write_text(sanitize(result.stderr))


def validate_report(staging):
    report = json.loads((staging / REPORT).read_text())
    build = json.loads((staging / "BUILD-INFO.json").read_text())
    if (
        report.get("schema_version") != 1
        or report.get("team_id") != TEAM_ID
        or report.get("build") != build
        or report.get("status") != "Accepted"
        or report.get("stapled") is not True
    ):
        raise ValueError("invalid macOS signing report")
    uuid.UUID(report["submission_id"])
    expected = {*PAYLOADS, *SIGNATURE_FILES}
    if set(report["sha256"]) != expected:
        raise ValueError("macOS signing report has an unexpected file inventory")
    for relative in expected:
        path = staging / relative
        if path.is_symlink() or not path.is_file() or sha256(path) != report["sha256"][relative]:
            raise ValueError(f"signed payload changed: {relative}")
    if sha256(staging / PAYLOADS[1]) != sha256(staging / PAYLOADS[2]):
        raise ValueError("bundled and standalone CLI signatures differ")
    return report


def verify_identity(path):
    result = command("codesign", "--display", "--verbose=4", path)
    details = result.stdout + result.stderr
    if (
        f"TeamIdentifier={TEAM_ID}" not in details
        or "Authority=Developer ID Application:" not in details
        or not re.search(r"^Timestamp=.+", details, re.MULTILINE)
        or "runtime" not in details
    ):
        raise ValueError(f"not a timestamped hardened Developer ID signature: {path.name}")


def verify(staging):
    report = validate_report(staging)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / APP)
    for relative in PAYLOADS:
        command("codesign", "--verify", "--strict", "--verbose=2", staging / relative)
        verify_identity(staging / relative)
    command("xcrun", "stapler", "validate", staging / APP)
    # Bare command-line binaries have no stapling support; the app does.
    command("spctl", "--assess", "--type", "execute", "--verbose=4", staging / APP)
    print(f"Verified Developer ID signatures and stapled ticket: {report['submission_id']}")


def credentials(*, test_only=False):
    required = SECRETS[:4] if test_only else SECRETS
    missing = [key for key in required if not os.environ.get(key)]
    if missing:
        raise ValueError("Missing signing secrets: " + ", ".join(missing))
    values = {key: os.environ[key] for key in required}
    if values["APPLE_TEAM_ID"] != TEAM_ID:
        raise ValueError(f"APPLE_TEAM_ID must be the V-Media team {TEAM_ID}")
    return values


def sign(staging, diagnostics, *, test_only=False):
    (staging / REPORT).unlink(missing_ok=True)
    (staging / TEST_REPORT).unlink(missing_ok=True)
    values = credentials(test_only=test_only)
    build = json.loads((staging / "BUILD-INFO.json").read_text())
    if build.get("source_dirty") is not False:
        raise ValueError("refusing to sign a dirty source snapshot")
    if not build.get("target", "").endswith("-apple-darwin"):
        raise ValueError("signing requires a macOS package")
    for relative in PAYLOADS:
        path = staging / relative
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"missing regular executable: {relative}")
    diagnostics.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="arcforge-signing-", dir=os.environ.get("RUNNER_TEMP")))
    keychain = work / "signing.keychain-db"
    keychain_password = uuid.uuid4().hex + uuid.uuid4().hex
    created = False
    original_keychains = None
    try:
        # Capture before create-keychain, which can itself change the search
        # list. Explicit registration is required for codesign's key lookup;
        # --keychain alone is insufficient on hosted runners.
        original_keychains = shlex.split(command("security", "list-keychains", "-d", "user").stdout)
        certificate = work / "certificate.p12"
        certificate.write_bytes(base64.b64decode("".join(values["APPLE_CERTIFICATE_BASE64"].split()), validate=True))
        certificate.chmod(0o600)
        command("security", "create-keychain", "-p", keychain_password, keychain)
        created = True
        command("security", "list-keychains", "-d", "user", "-s", keychain, *original_keychains)
        command("security", "set-keychain-settings", "-lut", "21600", keychain)
        command("security", "unlock-keychain", "-p", keychain_password, keychain)
        command("security", "import", certificate, "-P", values["APPLE_CERTIFICATE_PASSWORD"], "-k", keychain, "-T", "/usr/bin/codesign", "-T", "/usr/bin/security")
        command("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:", "-s", "-k", keychain_password, keychain)
        identity = values["APPLE_SIGNING_IDENTITY"]
        identities = command("security", "find-identity", "-v", "-p", "codesigning", keychain).stdout
        if identity not in identities or "Developer ID Application:" not in identities:
            raise ValueError("requested Developer ID signing identity is not in the imported keychain")
        # The current release contract has two executables in the .app. Sign
        # the helper first, copy its exact signed bytes to the standalone CLI,
        # then sign the outer bundle (which signs its main executable).
        command("codesign", "--force", "--options", "runtime", "--timestamp", "--keychain", keychain, "--sign", identity, staging / PAYLOADS[1])
        shutil.copy2(staging / PAYLOADS[1], staging / PAYLOADS[2])
        command("codesign", "--force", "--options", "runtime", "--timestamp", "--keychain", keychain, "--sign", identity, staging / APP)
        command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / APP)
        for relative in PAYLOADS:
            verify_identity(staging / relative)
        if test_only:
            for relative in PAYLOADS:
                command("codesign", "--verify", "--strict", "--verbose=2", staging / relative)
            (staging / TEST_REPORT).write_text(json.dumps({
                "schema_version": 1,
                "kind": "developer-id-signed-test",
                "build": build,
                "team_id": TEAM_ID,
                "notarization_status": "not_requested",
                "stapled": False,
                "gatekeeper_assessed": False,
                "release_ready": False,
                "sha256": {name: sha256(staging / name) for name in (*PAYLOADS, SIGNATURE_FILES[0])},
            }, indent=2) + "\n")
            (staging / "DEVELOPMENT-BUNDLE.txt").write_text(
                "ArcForge Developer ID signed test build.\n"
                "The application and CLI have verified hardened-runtime signatures and secure timestamps.\n"
                "Notarization was not requested. No stapled ticket or Gatekeeper acceptance is claimed.\n"
                "This test archive is not a verified release bundle.\n"
            )
            print("Developer ID test signing passed. No notarization was requested.")
            return
        submission = work / "submission.zip"
        command("ditto", "-c", "-k", "--keepParent", staging, submission)
        # Apple's key loader requires a regular file. Restrict its lifetime to
        # this validated import into the encrypted temporary keychain; remove
        # it before any upload, polling, or log request. The private directory
        # is mode 0700 and the file is atomically created with mode 0600.
        private_key = work / "AuthKey.p8"
        profile = "arcforge-notary"
        try:
            descriptor = os.open(private_key, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            with os.fdopen(descriptor, "w") as key_file:
                key_file.write(values["APPLE_API_KEY"])
            command("xcrun", "notarytool", "store-credentials", profile, "--key", private_key, "--key-id", values["APPLE_API_KEY_ID"], "--issuer", values["APPLE_API_ISSUER_ID"], "--keychain", keychain)
        finally:
            private_key.unlink(missing_ok=True)
        auth = ("--keychain-profile", profile, "--keychain", keychain)
        result = command("xcrun", "notarytool", "submit", submission, *auth, "--output-format", "json", check=False)
        retain_result(diagnostics, "submit", result)
        if result.returncode:
            raise RuntimeError("notarytool submit failed; check the submission diagnostics")
        submitted = json.loads(result.stdout)
        submission_id = str(uuid.UUID(submitted["id"]))
        print(f"Notarization submitted: {submission_id}", flush=True)
        result = command("xcrun", "notarytool", "wait", submission_id, *auth, "--timeout", "60m", "--output-format", "json", check=False)
        retain_result(diagnostics, "status", result)
        log = command("xcrun", "notarytool", "log", submission_id, *auth, check=False)
        retain_result(diagnostics, "notarization-log", log)
        if result.returncode or json.loads(result.stdout).get("status") != "Accepted":
            raise RuntimeError(f"notarization did not reach Accepted within 60 minutes: {submission_id}")
        command("xcrun", "stapler", "staple", staging / APP)
        command("xcrun", "stapler", "validate", staging / APP)
        # Signing and stapling add regular files, preserved by xtask's stored
        # ZIP writer. The final archive is extracted and checked again.
        report = {
            "schema_version": 1,
            "team_id": TEAM_ID,
            "build": build,
            "submission_id": submission_id,
            "status": "Accepted",
            "stapled": True,
            "sha256": {name: sha256(staging / name) for name in (*PAYLOADS, *SIGNATURE_FILES)},
        }
        (staging / REPORT).write_text(json.dumps(report, indent=2) + "\n")
        (staging / "DEVELOPMENT-BUNDLE.txt").write_text(
            "ArcForge portable development bundle.\n"
            "macOS application and CLI signed by V-Media s.r.o. and notarized by Apple.\n"
            "The application has a stapled ticket; the standalone CLI uses Apple's online ticket lookup.\n"
            "No installer, file associations or shell extensions are installed.\n"
        )
        verify(staging)
    except BaseException:
        (staging / REPORT).unlink(missing_ok=True)
        (staging / TEST_REPORT).unlink(missing_ok=True)
        raise
    finally:
        try:
            if original_keychains is not None:
                command("security", "list-keychains", "-d", "user", "-s", *original_keychains)
        finally:
            try:
                if created:
                    command("security", "delete-keychain", keychain)
            finally:
                shutil.rmtree(work)


def smoke(directory, diagnostics):
    staging = directory / "arcforge-signing-smoke"
    app = staging / APP / "Contents"
    (app / "MacOS").mkdir(parents=True)
    (app / "Resources").mkdir()
    source = directory / "probe.c"
    source.write_text('#include <stdio.h>\nint main(void) { puts("ArcForge signing probe"); return 0; }\n')
    command("xcrun", "clang", source, "-o", app / "MacOS/arcforge")
    shutil.copy2(app / "MacOS/arcforge", app / "MacOS/arcforge-cli")
    shutil.copy2(app / "MacOS/arcforge", staging / "arcforge-cli")
    import plistlib
    (app / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.stokaro.arcforge.signing-probe",
        "CFBundleName": "ArcForge Signing Probe",
        "CFBundleExecutable": "arcforge",
        "CFBundlePackageType": "APPL",
        "CFBundleVersion": "1",
        "CFBundleShortVersionString": "1.0",
    }))
    build = {"target": "aarch64-apple-darwin", "source_commit": os.environ.get("GITHUB_SHA"), "source_dirty": False, "signing_probe": True}
    (staging / "BUILD-INFO.json").write_text(json.dumps(build))
    sign(staging, diagnostics)
    import zipfile
    archive_path = directory / "signed-probe.zip"
    with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_STORED) as archive:
        for path in sorted(staging.rglob("*")):
            if path.is_file():
                archive.write(path, path.relative_to(staging))
    restored = directory / "restored"
    with zipfile.ZipFile(archive_path) as archive:
        archive.extractall(restored)
    for relative in PAYLOADS:
        (restored / relative).chmod(0o755)
    verify(restored)
    for relative in PAYLOADS:
        command(restored / relative, "--version")
    print("Signing smoke passed, including a stored-ZIP round trip. No product release created.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("sign", "sign-test", "verify", "smoke"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("--diagnostics", type=Path)
    args = parser.parse_args()
    if platform.system() != "Darwin":
        parser.error("macOS signing and verification require macOS")
    def terminate(_signal, _frame):
        raise SystemExit(143)
    signal.signal(signal.SIGTERM, terminate)
    directory = args.directory.resolve()
    try:
        if args.operation == "verify":
            verify(directory)
        else:
            diagnostics = args.diagnostics or Path(os.environ.get("RUNNER_TEMP", tempfile.gettempdir())) / "arcforge-notarization"
            if args.operation in ("sign", "sign-test"):
                sign(directory, diagnostics, test_only=args.operation == "sign-test")
            else:
                directory.mkdir(parents=True, exist_ok=True)
                smoke(directory, diagnostics)
    except (ValueError, KeyError, OSError, RuntimeError) as error:
        parser.exit(1, f"macOS signing: {error}\n")


if __name__ == "__main__":
    main()
