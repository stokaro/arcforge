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
import plistlib
import re
import shlex
import shutil
import signal
import subprocess
import tempfile
import uuid
import zipfile


TEAM_ID = "G663WAP3L2"
REPORT = "MACOS-SIGNING.json"
APP = "ArcForge.app"
# The Quick Look extension is signed with its own entitlements after the
# bundled CLI and before the app that contains it.
APPEX = f"{APP}/Contents/PlugIns/ArcForgeQuickLook.appex"
# The Spotlight importer of the direct-download variants (#104): a CFPlugIn
# that Spotlight's own process loads, signed without entitlements before
# the app. The user copies it to ~/Library/Spotlight from the ArcForge menu.
IMPORTER = f"{APP}/Contents/PlugIns/ArcForgeSpotlight.mdimporter"
IMPORTER_EXECUTABLE = f"{IMPORTER}/Contents/MacOS/ArcForgeSpotlight"
# The Share extension of the direct-download variants (#645), sandboxed with
# the same entitlements in every signature, signed before the app.
SHARE = f"{APP}/Contents/PlugIns/ArcForgeShare.appex"
SHARE_EXECUTABLE = f"{SHARE}/Contents/MacOS/arcforge-share"
# The Shortcuts actions of the direct-download variants (#73): an App Intents
# extension, sandboxed like the Share extension and signed before the app.
SHORTCUTS = f"{APP}/Contents/Extensions/ArcForgeShortcuts.appex"
SHORTCUTS_EXECUTABLE = f"{SHORTCUTS}/Contents/MacOS/arcforge-shortcuts"
SOURCE = Path(__file__).resolve().parent.parent
APPEX_ENTITLEMENTS = SOURCE / "crates/quicklook-macos/ArcForgeQuickLook.entitlements"
DEVELOPER_APP_ENTITLEMENTS = SOURCE / "release/developer-id/ArcForge.entitlements"
DEVELOPER_APPEX_ENTITLEMENTS = SOURCE / "release/developer-id/ArcForgeQuickLook.entitlements"
SHARE_ENTITLEMENTS = SOURCE / "crates/share-macos/ArcForgeShare.entitlements"
SHORTCUTS_ENTITLEMENTS = SOURCE / "crates/shortcuts-macos/ArcForgeShortcuts.entitlements"
# The build variants (xtask/src/variant.rs). In the App Store one every
# executable is sandboxed.
FULL = "full"
FREE = "free"
APP_STORE = "app-store"
# ArcForge Unpacker (#643): the application alone, in the sandbox of
# the App Store application.
UNPACKER = "unpacker-free"
UNPACKER_APP = "ArcForge Unpacker.app"
APP_STORE_ENTITLEMENTS = SOURCE / "release/app-store"
# The same and what only the team's signature can have: the identifier and the
# team, which the embedded profile allows, and the App Group.
STORE_DISTRIBUTION_ENTITLEMENTS = APP_STORE_ENTITLEMENTS / "distribution"
EXTENSION = (
    f"{APPEX}/Contents/MacOS/arcforge-quicklook",
    f"{APPEX}/Contents/_CodeSignature/CodeResources",
)
SIGNATURE_FILES = (
    f"{APP}/Contents/_CodeSignature/CodeResources",
    f"{APP}/Contents/CodeResources",
)
PAYLOADS = (
    f"{APP}/Contents/MacOS/arcforge",
    f"{APP}/Contents/MacOS/afc",
    "afc",
)
# The executables and signatures of the bundles that a variant may leave out;
# the report hashes those that the staging holds.
OPTIONAL_HASHED = {
    IMPORTER: (IMPORTER_EXECUTABLE, f"{IMPORTER}/Contents/_CodeSignature/CodeResources"),
    SHARE: (SHARE_EXECUTABLE, f"{SHARE}/Contents/_CodeSignature/CodeResources"),
    SHORTCUTS: (SHORTCUTS_EXECUTABLE, f"{SHORTCUTS}/Contents/_CodeSignature/CodeResources"),
}


def hashed_files(staging):
    """The files whose hashes the signing report records."""
    optional = (name for bundle, files in OPTIONAL_HASHED.items() if (staging / bundle).exists() for name in files)
    return (*PAYLOADS, *EXTENSION, *SIGNATURE_FILES, *optional)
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
    expected = set(hashed_files(staging))
    if set(report["sha256"]) != expected:
        raise ValueError("macOS signing report has an unexpected file inventory")
    for relative in expected:
        path = staging / relative
        if path.is_symlink() or not path.is_file() or sha256(path) != report["sha256"][relative]:
            raise ValueError(f"signed payload changed: {relative}")
    if sha256(staging / PAYLOADS[1]) != sha256(staging / PAYLOADS[2]):
        raise ValueError("bundled and standalone CLI signatures differ")
    return report


def architectures(path):
    """The architectures of an executable. Each slice of a universal file is
    signed on its own: `codesign --verify` checks them all, but `--display`
    shows one unless it is told which."""
    names = command("lipo", "-archs", path).stdout.split()
    if not names:
        raise ValueError(f"lipo found no architecture in {path.name}")
    return names


def verify_identity(path):
    for architecture in architectures(path):
        result = command("codesign", "--display", "--architecture", architecture, "--verbose=4", path)
        details = result.stdout + result.stderr
        if (
            f"TeamIdentifier={TEAM_ID}" not in details
            or "Authority=Developer ID Application:" not in details
            or not re.search(r"^Timestamp=.+", details, re.MULTILINE)
            or "runtime" not in details
        ):
            raise ValueError(f"not a timestamped hardened Developer ID signature: {path.name} ({architecture})")


def verify_extension(staging, entitlements=APPEX_ENTITLEMENTS):
    """The extension's signature is valid and carries exactly the committed
    entitlements in every architecture: the App Sandbox, without which macOS
    does not load it, and nothing that was not reviewed."""
    command("codesign", "--verify", "--strict", "--verbose=2", staging / APPEX)
    verify_entitlements(staging / APPEX, staging / EXTENSION[0], entitlements, "the Quick Look extension")


def verify_entitlements(bundle, executable, entitlements, label):
    committed = plistlib.loads(entitlements.read_bytes())
    for architecture in architectures(executable):
        printed = command(
            "codesign", "--display", "--architecture", architecture, "--entitlements", "-", "--xml", bundle
        ).stdout
        try:
            signed = plistlib.loads(printed.encode())
        except Exception as error:  # plistlib raises several parser errors
            raise ValueError(
                f"codesign printed no {architecture} entitlements for {label}: {error}"
            ) from None
        if signed != committed:
            raise ValueError(
                f"the signed {architecture} entitlements differ from "
                f"{entitlements.relative_to(SOURCE)} for {label}"
            )


def sign_bundle(staging, identity, keychain=None):
    """Sign inside out: the bundled CLI, the Quick Look extension with its
    entitlements, the Spotlight importer and the Share and Shortcuts
    extensions when the bundle has them, then the app, which signs its main executable. The standalone CLI is a copy of
    the signed bundled one. Identity "-" signs ad hoc, without a keychain or
    timestamp, to check this path."""
    options = ["--force", "--options", "runtime"]
    developer_id = identity != "-"
    if developer_id:
        options += ["--timestamp", "--keychain", keychain]
    if not (staging / APPEX).is_dir():
        raise ValueError(f"missing Quick Look extension: {APPEX}")
    command("codesign", *options, "--sign", identity, staging / PAYLOADS[1])
    shutil.copy2(staging / PAYLOADS[1], staging / PAYLOADS[2])
    # A team-prefixed App Group requires the team's signature for prompt-free
    # access. An ad-hoc development bundle keeps the extension's defaults.
    extension = DEVELOPER_APPEX_ENTITLEMENTS if developer_id else APPEX_ENTITLEMENTS
    app_options = ["--entitlements", DEVELOPER_APP_ENTITLEMENTS] if developer_id else []
    command("codesign", *options, "--entitlements", extension, "--sign", identity, staging / APPEX)
    if (staging / IMPORTER).exists():
        command("codesign", *options, "--sign", identity, staging / IMPORTER)
    if (staging / SHARE).exists():
        command("codesign", *options, "--entitlements", SHARE_ENTITLEMENTS, "--sign", identity, staging / SHARE)
    if (staging / SHORTCUTS).exists():
        command("codesign", *options, "--entitlements", SHORTCUTS_ENTITLEMENTS, "--sign", identity,
                staging / SHORTCUTS)
    command("codesign", *options, *app_options, "--sign", identity, staging / APP)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / APP)
    verify_extension(staging, extension)
    if (staging / IMPORTER).exists():
        command("codesign", "--verify", "--strict", "--verbose=2", staging / IMPORTER)
    if (staging / SHARE).exists():
        verify_share(staging)
    if (staging / SHORTCUTS).exists():
        verify_shortcuts(staging)
    if developer_id:
        verify_entitlements(staging / APP, staging / PAYLOADS[0], DEVELOPER_APP_ENTITLEMENTS, "ArcForge")


def verify_share(staging):
    """The Share extension's signature is valid and carries exactly the
    committed entitlements: the App Sandbox, without which macOS does not
    load it."""
    command("codesign", "--verify", "--strict", "--verbose=2", staging / SHARE)
    verify_entitlements(staging / SHARE, staging / SHARE_EXECUTABLE, SHARE_ENTITLEMENTS, "the Share extension")


def verify_shortcuts(staging):
    """The same for the Shortcuts extension."""
    command("codesign", "--verify", "--strict", "--verbose=2", staging / SHORTCUTS)
    verify_entitlements(staging / SHORTCUTS, staging / SHORTCUTS_EXECUTABLE, SHORTCUTS_ENTITLEMENTS,
                        "the Shortcuts extension")


def sign_app_store(staging):
    """Sign the App Store variant ad hoc, inside out like `sign_bundle`. The
    sandbox is in the signature, so a disposable machine can test it without
    Apple's certificate, which is for the package of the release."""
    if any((staging / path).exists() for path in (*PAYLOADS[1:], IMPORTER, SHARE, SHORTCUTS, REPORT)):
        raise ValueError("this is a bundle of the full variant, not of the App Store variant")
    options = ["--force", "--options", "runtime", "--sign", "-", "--entitlements"]
    extension = APP_STORE_ENTITLEMENTS / "ArcForgeQuickLook.entitlements"
    command("codesign", *options, extension, staging / APPEX)
    command("codesign", *options, APP_STORE_ENTITLEMENTS / "ArcForge.entitlements", staging / APP)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / APP)
    verify_extension(staging, extension)


def sign_unpacker(staging):
    """Sign ArcForge Unpacker ad hoc. It has no command-line tool and
    no extension, so its signature is the application's alone."""
    if any((staging / path).exists() for path in (APP, PAYLOADS[2], REPORT)):
        raise ValueError("this is a bundle of ArcForge, not of ArcForge Unpacker")
    for code in ("Contents/MacOS/afc", "Contents/PlugIns", "Contents/Extensions"):
        if (staging / UNPACKER_APP / code).exists():
            raise ValueError(f"ArcForge Unpacker has no {code}")
    command("codesign", "--force", "--options", "runtime", "--sign", "-", "--entitlements",
            APP_STORE_ENTITLEMENTS / "ArcForgeUnpackerFree.entitlements", staging / UNPACKER_APP)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / UNPACKER_APP)


def sign_store(staging, variant, identity, keychain):
    """Sign a store application for App Store Connect, inside out. The identity
    is the SHA-1 of the certificate, the keychain a temporary one that
    scripts/mas_package.py made and removes. No secure timestamp: only
    Developer ID signatures need one."""
    if any((staging / path).exists() for path in (*PAYLOADS[1:], IMPORTER, SHARE, SHORTCUTS, REPORT)):
        raise ValueError("this is a bundle of the full variant, not of a store variant")
    if variant == APP_STORE:
        code = [(staging / APPEX, staging / EXTENSION[0], "ArcForgeQuickLook.entitlements"),
                (staging / APP, staging / PAYLOADS[0], "ArcForge.entitlements")]
    else:
        code = [(staging / UNPACKER_APP, staging / UNPACKER_APP / "Contents/MacOS/arcforge",
                 "ArcForgeUnpackerFree.entitlements")]
    app = code[-1][0]
    if not (app / "Contents/embedded.provisionprofile").is_file():
        raise ValueError("the application has no embedded provisioning profile")
    for bundle, _, entitlements in code:
        command("codesign", "--force", "--options", "runtime", "--keychain", keychain, "--sign", identity,
                "--entitlements", STORE_DISTRIBUTION_ENTITLEMENTS / entitlements, bundle)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", app)
    for bundle, executable, entitlements in code:
        verify_entitlements(bundle, executable, STORE_DISTRIBUTION_ENTITLEMENTS / entitlements, bundle.name)


def verify(staging):
    report = validate_report(staging)
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", staging / APP)
    verify_extension(staging, DEVELOPER_APPEX_ENTITLEMENTS)
    verify_entitlements(staging / APP, staging / PAYLOADS[0], DEVELOPER_APP_ENTITLEMENTS, "ArcForge")
    importer = (IMPORTER_EXECUTABLE,) if (staging / IMPORTER).exists() else ()
    share = (SHARE_EXECUTABLE,) if (staging / SHARE).exists() else ()
    if share:
        verify_share(staging)
    shortcuts = (SHORTCUTS_EXECUTABLE,) if (staging / SHORTCUTS).exists() else ()
    if shortcuts:
        verify_shortcuts(staging)
    for relative in (*PAYLOADS, EXTENSION[0], *importer, *share, *shortcuts):
        command("codesign", "--verify", "--strict", "--verbose=2", staging / relative)
        verify_identity(staging / relative)
    command("xcrun", "stapler", "validate", staging / APP)
    # Bare command-line binaries have no stapling support; the app does.
    command("spctl", "--assess", "--type", "execute", "--verbose=4", staging / APP)
    print(f"Verified Developer ID signatures and stapled ticket: {report['submission_id']}")


def credentials():
    missing = [key for key in SECRETS if not os.environ.get(key)]
    if missing:
        raise ValueError("Missing signing secrets: " + ", ".join(missing))
    values = {key: os.environ[key] for key in SECRETS}
    if values["APPLE_TEAM_ID"] != TEAM_ID:
        raise ValueError(f"APPLE_TEAM_ID must be the V-Media team {TEAM_ID}")
    return values


def sign(staging, diagnostics):
    (staging / REPORT).unlink(missing_ok=True)
    values = credentials()
    build = json.loads((staging / "BUILD-INFO.json").read_text())
    if build.get("source_dirty") is not False:
        raise ValueError("refusing to sign a dirty source snapshot")
    if not build.get("target", "").endswith("-apple-darwin"):
        raise ValueError("signing requires a macOS package")
    if build.get("variant", FULL) != FULL:
        raise ValueError("Developer ID signing is for the full variant only")
    for relative in (*PAYLOADS, EXTENSION[0]):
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
        sign_bundle(staging, identity, keychain)
        for relative in (*PAYLOADS, EXTENSION[0]):
            verify_identity(staging / relative)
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
            "sha256": {name: sha256(staging / name) for name in hashed_files(staging)},
        }
        (staging / REPORT).write_text(json.dumps(report, indent=2) + "\n")
        (staging / "DEVELOPMENT-BUNDLE.txt").write_text(
            "ArcForge portable development bundle.\n"
            "macOS application and CLI signed by V-Media s.r.o. and notarized by Apple.\n"
            "The application has a stapled ticket; the standalone CLI uses Apple's online ticket lookup.\n"
            "No installer or file associations are installed. The app contains a Quick Look extension for archives"
            + ("; a Share extension, off until turned on in System Settings" if (staging / SHARE).exists() else "")
            + ("; ArcForge actions for Shortcuts" if (staging / SHORTCUTS).exists() else "")
            + ("; a Spotlight importer that the ArcForge menu installs" if (staging / IMPORTER).exists() else "")
            + ".\n"
        )
        verify(staging)
    except BaseException:
        (staging / REPORT).unlink(missing_ok=True)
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


def probe_bundle(directory):
    """A small bundle with every code file that `sign` requires: the app, both
    CLIs and the Quick Look extension."""
    staging = directory / "arcforge-signing-smoke"
    app = staging / APP / "Contents"
    (app / "Resources").mkdir(parents=True)
    source = directory / "probe.c"
    source.write_text('#include <stdio.h>\nint main(void) { puts("ArcForge signing probe"); return 0; }\n')
    program = directory / "probe"
    command("xcrun", "clang", source, "-o", program)
    for relative in (*PAYLOADS, EXTENSION[0]):
        (staging / relative).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(program, staging / relative)
    identifier = "com.stokaro.arcforge.signing-probe"
    versions = {"CFBundleVersion": "1", "CFBundleShortVersionString": "1.0"}
    (app / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": identifier,
        "CFBundleName": "ArcForge Signing Probe",
        "CFBundleExecutable": Path(PAYLOADS[0]).name,
        "CFBundlePackageType": "APPL",
        **versions,
    }))
    # No NSExtension entry: the probe is signed, never loaded by Quick Look.
    (staging / APPEX / "Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": f"{identifier}.quicklook",
        "CFBundleName": "ArcForge Signing Probe Extension",
        "CFBundleExecutable": Path(EXTENSION[0]).name,
        "CFBundlePackageType": "XPC!",
        **versions,
    }))
    build = {"target": "aarch64-apple-darwin", "source_commit": os.environ.get("GITHUB_SHA"), "source_dirty": False, "signing_probe": True}
    (staging / "BUILD-INFO.json").write_text(json.dumps(build))
    return staging


def zip_round_trip(staging, directory):
    """The bundle as a user unpacks it from a stored ZIP."""
    archive_path = directory / "signed-probe.zip"
    with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_STORED) as archive:
        for path in sorted(staging.rglob("*")):
            if path.is_file():
                archive.write(path, path.relative_to(staging))
    restored = directory / "restored"
    with zipfile.ZipFile(archive_path) as archive:
        archive.extractall(restored)
    for relative in (*PAYLOADS, EXTENSION[0], IMPORTER_EXECUTABLE, SHARE_EXECUTABLE, SHORTCUTS_EXECUTABLE):
        if (restored / relative).exists():
            (restored / relative).chmod(0o755)
    return restored


def smoke(directory, diagnostics):
    staging = probe_bundle(directory)
    sign(staging, diagnostics)
    restored = zip_round_trip(staging, directory)
    verify(restored)
    for relative in PAYLOADS:
        command(restored / relative, "--version")
    print("Signing smoke passed, including a stored-ZIP round trip. No product release created.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("sign", "verify", "smoke", "ad-hoc", "store"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("--diagnostics", type=Path)
    parser.add_argument("--variant", choices=(FULL, FREE, APP_STORE, UNPACKER), default=FULL,
                        help="the bundle's build variant, for ad-hoc and store")
    parser.add_argument("--identity", help="for store: the SHA-1 of the Apple Distribution certificate")
    parser.add_argument("--keychain", type=Path, help="for store: the temporary keychain that has the identity")
    args = parser.parse_args()
    if args.variant != FULL and args.operation not in ("ad-hoc", "store"):
        parser.error("only ad-hoc and store sign another variant than the full one")
    if args.operation == "store" and (
        args.variant not in (APP_STORE, UNPACKER) or not args.keychain
        or not re.fullmatch(r"[0-9A-Fa-f]{40}", args.identity or "")
    ):
        parser.error("store needs --variant app-store or unpacker-free, --keychain, and --identity with a SHA-1")
    if platform.system() != "Darwin":
        parser.error("macOS signing and verification require macOS")
    def terminate(_signal, _frame):
        raise SystemExit(143)
    signal.signal(signal.SIGTERM, terminate)
    directory = args.directory.resolve()
    try:
        if args.operation == "verify":
            verify(directory)
        elif args.operation == "store":
            sign_store(directory, args.variant, args.identity, args.keychain)
            print("Signed the store application and its nested code for App Store Connect.")
        elif args.operation == "ad-hoc":
            # The signing order and checks of `sign`, with no credentials:
            # for a development bundle, not for distribution.
            if args.variant == APP_STORE:
                sign_app_store(directory)
            elif args.variant == UNPACKER:
                sign_unpacker(directory)
            else:
                sign_bundle(directory, "-")
            app = UNPACKER_APP if args.variant == UNPACKER else APP
            print(f"Signed ad hoc and verified: {directory / app}")
        else:
            diagnostics = args.diagnostics or Path(os.environ.get("RUNNER_TEMP", tempfile.gettempdir())) / "arcforge-notarization"
            if args.operation == "sign":
                sign(directory, diagnostics)
            else:
                directory.mkdir(parents=True, exist_ok=True)
                smoke(directory, diagnostics)
    except (ValueError, KeyError, OSError, RuntimeError) as error:
        parser.exit(1, f"macOS signing: {error}\n")


if __name__ == "__main__":
    main()
