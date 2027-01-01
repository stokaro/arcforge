#!/usr/bin/env python3
"""Sign, check, validate and upload a Mac App Store package.

The steps are separate commands, and each has only the secrets it needs:

  sign      put both identities into a temporary keychain, build the signed
            installer package from the universal bundle, check it, and remove
            the keychain
  check     read a finished package again and check everything Apple requires
            that can be seen without Apple
  validate  ask App Store Connect whether it would accept the package
  upload    send the package to App Store Connect

None of them starts TestFlight, a review or a release. Those are decisions in
App Store Connect. The package is never an artifact of a workflow, because the
repository is public and the package is the paid app.
"""

import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import shlex
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time

import check_mas_public_api as public_api
import check_mas_readiness as readiness


ROOT = Path(__file__).resolve().parent.parent
ENTITLEMENTS = ROOT / "release/app-store/distribution"
RECORD = "STORE-PACKAGE.json"
PROFILE = "Contents/embedded.provisionprofile"
APPEX = "Contents/PlugIns/ArcForgeQuickLook.appex"
ARCHITECTURES = {"arm64", "x86_64"}
UPLOAD_SWITCH = "MAS_SUBMISSION_ENABLED"
APPLE_CHAIN = "anchor apple generic"
NOT_FROM_APPLE = "the application's certificate does not lead to Apple"
UNSIGNED_INSTALLER = "the installer package has no valid signature"
# For one tool. Building and checking the package and the upload take minutes.
TOOL_TIME = 40 * 60


class Product:
    """What one edition's package must hold: each executable, the bundle that
    is signed with it, its identifier and its entitlements."""

    def __init__(self, variant, minimum, bundle, identifier, icon, code):
        self.variant, self.minimum, self.bundle = variant, minimum, bundle
        self.identifier, self.icon, self.code = identifier, icon, code


PRODUCTS = {
    "paid": Product("app-store", "12.0", "ArcForge.app", readiness.BUNDLE_ID, "ArcForge.icns", (
        (f"{APPEX}/Contents/MacOS/arcforge-quicklook", APPEX, f"{readiness.BUNDLE_ID}.quicklook",
         "ArcForgeQuickLook.entitlements"),
        ("Contents/MacOS/arcforge", ".", readiness.BUNDLE_ID, "ArcForge.entitlements"),
    )),
    "free": Product("unpacker-free", "11.0", "ArcForge Unpacker.app", readiness.FREE_BUNDLE_ID,
                    "ArcForgeUnpackerFree.icns", (
        ("Contents/MacOS/arcforge", ".", readiness.FREE_BUNDLE_ID, "ArcForgeUnpackerFree.entitlements"),
    )),
}


class PackageError(Exception):
    """A sentence without a secret, for the person who started the workflow."""


def run(*arguments, payload=None, extra=None, check=True):
    """Run a tool without any credential in its environment. The error names
    the tool and what it said, never its arguments."""
    environment = {
        key: value for key, value in os.environ.items()
        if key not in readiness.SECRETS and not key.startswith("APPLE_")
    }
    environment.update(extra or {})
    name = f"{Path(str(arguments[0])).name} {arguments[1]}"
    try:
        result = subprocess.run(
            [str(value) for value in arguments], input=payload, capture_output=True, check=False, env=environment,
            timeout=TOOL_TIME,
        )
    except subprocess.TimeoutExpired:
        # Such as a question of the keychain that nobody can answer.
        raise PackageError(f"{name} did not finish within {TOOL_TIME // 60} minutes") from None
    if check and result.returncode:
        detail = (result.stderr or result.stdout).decode(errors="replace").strip()
        raise PackageError(f"{name} failed: {detail}")
    return result


def output(*arguments):
    return run(*arguments).stdout.decode(errors="replace")


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def private_file(path, contents):
    """A file that only this user can read, from its first byte on."""
    descriptor = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    with os.fdopen(descriptor, "wb") as target:
        target.write(contents)


# MARK: The temporary keychain


def signing_identifier(listing, name):
    """Use the native codesign selector reported by security for this name.

    The isolated keychain contains only the two preflighted identities. The
    unfiltered rehearsal lists an identity twice if it is also valid. Reject
    ambiguous names. After signing, check_code compares the entire leaf DER
    against the certificate in the original export.
    """
    identities = {
        selector.upper()
        for selector, subject in re.findall(r'^\s*\d+\)\s+([0-9a-fA-F]{40})\s+"([^"\n]+)"', listing, re.MULTILINE)
        if subject == name
    }
    return identities.pop() if len(identities) == 1 else None


class SigningKeychain:
    """A keychain in a private folder with exactly the two store identities. It
    is in the search list only while the block runs, because codesign finds a
    key in no other way. The search list and everything else is as before when
    the block ends, also after an error or a stopped job."""

    def __init__(self, values, now=None, trusted=True):
        self.values = values
        # False only in the rehearsal, whose certificates nobody trusts.
        self.trusted = trusted
        self.now = now or datetime.datetime.now(datetime.timezone.utc)
        self.folder = self.path = self.searched = None
        self.certificates = {}
        self.identifiers = {}

    def __enter__(self):
        self.folder = Path(tempfile.mkdtemp(prefix="arcforge-store-signing-", dir=os.environ.get("RUNNER_TEMP")))
        self.path = self.folder / "signing.keychain-db"
        password = secrets.token_hex(32)
        try:
            self.searched = shlex.split(output("security", "list-keychains", "-d", "user"))
            run("security", "create-keychain", "-p", password, self.path)
            run("security", "set-keychain-settings", "-lut", "7200", self.path)
            run("security", "unlock-keychain", "-p", password, self.path)
            for name, password_name, prefixes in readiness.IDENTITIES:
                self.certificates[name] = self.add(name, password_name, prefixes)
            run("security", "list-keychains", "-d", "user", "-s", self.path, *self.searched)
            run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:", "-s", "-k", password,
                self.path)
            valid = output("security", "find-identity", *(["-v"] if self.trusted else []), self.path)
            for name, certificate in self.certificates.items():
                identifier = signing_identifier(valid, common_name(certificate))
                if identifier is None:
                    raise PackageError(
                        f"{name}: this Mac does not accept the certificate. Either Apple revoked it, or the Mac "
                        "lacks Apple's intermediate certificate (Worldwide Developer Relations), or there are "
                        "multiple matching identities."
                    )
                self.identifiers[name] = identifier
        except BaseException:
            self.__exit__()
            raise
        return self

    def add(self, name, password_name, prefixes):
        """Import one identity. Its export password stays in the environment
        of openssl: `security` would show it in the list of processes, so it
        gets a copy with a password that is made here."""
        exported = readiness.decode_base64(self.values[name])
        certificate = readiness.certificate(exported, self.values[password_name], prefixes, self.now)
        pem = readiness.command(
            ["/usr/bin/openssl", "pkcs12", "-nodes", "-passin", f"env:{readiness.PASSWORD_ENV}"],
            exported, self.values[password_name],
        )
        transfer = secrets.token_hex(32)
        # openssl reads this twice, for the key and for the certificate, so it
        # cannot come through a pipe.
        opened = self.folder / f"{name}.pem"
        private_file(opened, pem)
        try:
            copy = readiness.command(
                ["/usr/bin/openssl", "pkcs12", "-export", "-in", opened, "-passout", f"env:{readiness.PASSWORD_ENV}"],
                password=transfer,
            )
        finally:
            opened.unlink()
        identity = self.folder / f"{name}.p12"
        private_file(identity, copy)
        try:
            run("security", "import", identity, "-f", "pkcs12", "-P", transfer, "-k", self.path,
                "-T", "/usr/bin/codesign", "-T", "/usr/bin/productbuild", "-T", "/usr/bin/security")
        finally:
            identity.unlink()
        return certificate

    def __exit__(self, *_):
        # A canceled job gets a second signal while this runs, and has to finish it.
        handlers = {name: signal.signal(name, signal.SIG_IGN) for name in (signal.SIGINT, signal.SIGTERM)}
        try:
            if self.searched is not None:
                run("security", "list-keychains", "-d", "user", "-s", *self.searched)
        finally:
            try:
                if self.path is not None and self.path.exists():
                    run("security", "delete-keychain", self.path)
            finally:
                try:
                    if self.folder is not None:
                        shutil.rmtree(self.folder)
                finally:
                    for name, handler in handlers.items():
                        signal.signal(name, handler)


def common_name(certificate):
    text = readiness.command(
        ["/usr/bin/openssl", "x509", "-inform", "DER", "-noout", "-subject", "-nameopt", "sep_multiline"], certificate,
    ).decode(errors="replace")
    found = re.search(r"^\s*CN\s*=\s*(.+)$", text, re.MULTILINE)
    if not found:
        raise PackageError("the signing certificate has no name")
    return found.group(1).strip()


# MARK: The finished package


def installer_certificate(package):
    """The certificate that signed the package, from the table of contents of
    its XAR container, or None. `pkgutil` judges the signature itself."""
    import xml.etree.ElementTree as ElementTree
    import zlib
    import base64

    with package.open("rb") as source:
        header = source.read(28)
        magic, size, _, compressed, _, _ = struct.unpack(">4sHHQQI", header)
        if magic != b"xar!" or compressed > 16 * 1024 * 1024:
            raise PackageError("the file is not an installer package")
        source.seek(size)
        contents = zlib.decompress(source.read(compressed))
    first = ElementTree.fromstring(contents).find("./toc/signature/{*}KeyInfo/{*}X509Data/{*}X509Certificate")
    return None if first is None else base64.b64decode("".join(first.text.split()))


def icon_types(path):
    """The picture types in an .icns file."""
    data = path.read_bytes()
    if data[:4] != b"icns":
        return set()
    types, offset = set(), 8
    while offset + 8 <= len(data):
        kind, size = data[offset:offset + 4], struct.unpack(">I", data[offset + 4:offset + 8])[0]
        if size < 8:
            break
        types.add(kind)
        offset += size
    return types


def version_tuple(text):
    return tuple(int(part) for part in text.split("."))


class Expected:
    """What the caller knows about a package. Certificates and the profile come
    from the secrets; a later check without them compares the rest."""

    def __init__(self, edition, version, build, app_certificate=None, installer=None, profile=None, apple=True):
        self.product = PRODUCTS[edition]
        self.version, self.build = version, build
        self.app_certificate, self.installer, self.profile = app_certificate, installer, profile
        # Only a certificate that Apple issued gives a signature the team.
        self.apple = apple


def check_code(app, expected, folder):
    """Every executable: which there are, their architectures, signature,
    entitlements and minimum system."""
    problems = []
    found = {str(path.relative_to(app)) for path in public_api.executables(app)}
    wanted = {executable for executable, *_ in expected.product.code}
    problems += [f"{name} is code that the package may not have" for name in sorted(found - wanted)]
    problems += [f"{name} is missing" for name in sorted(wanted - found)]
    for executable, bundle, identifier, entitlements in expected.product.code:
        if executable not in found:
            continue
        architectures = set(output("lipo", "-archs", app / executable).split())
        if architectures != ARCHITECTURES:
            problems.append(f"{executable} runs on {', '.join(sorted(architectures))}, not on Intel and Apple silicon")
        committed = plistlib.loads((ENTITLEMENTS / entitlements).read_bytes())
        for architecture in sorted(architectures):
            place = f"{executable} ({architecture})"
            shown = run("codesign", "--display", "--architecture", architecture, "--verbose=4", app / bundle)
            details = (shown.stdout + shown.stderr).decode(errors="replace")
            if f"Identifier={identifier}\n" not in details:
                problems.append(f"{place} is not signed as {identifier}")
            if expected.apple and f"TeamIdentifier={readiness.TEAM_ID}\n" not in details:
                problems.append(f"{place} is not signed by the team {readiness.TEAM_ID}")
            printed = run("codesign", "--display", "--architecture", architecture, "--entitlements", "-", "--xml",
                          app / bundle).stdout
            signed = plistlib.loads(printed) if printed.strip() else {}
            if signed != committed:
                different = sorted(key for key in signed.keys() | committed.keys()
                                   if signed.get(key) != committed.get(key))
                problems.append(f"{place} has other entitlements than {entitlements}: {', '.join(different)}")
            build = output("vtool", "-arch", architecture, "-show-build", app / executable)
            minimum = re.search(r"^\s*(?:minos|version)\s+([0-9.]+)", build, re.MULTILINE)
            if not minimum or version_tuple(minimum.group(1)) > version_tuple(expected.product.minimum):
                problems.append(f"{place} needs a newer macOS than {expected.product.minimum}")
        if expected.app_certificate is not None:
            prefix = folder / f"certificate-{Path(executable).name}-"
            run("codesign", "--display", f"--extract-certificates={prefix}", app / bundle)
            leaf = Path(f"{prefix}0")
            if not leaf.is_file() or leaf.read_bytes() != expected.app_certificate:
                problems.append(f"{executable} is not signed with the certificate in MAS_APP_CERT_P12")
    return problems


def check_plists(app, expected):
    problems = []
    product = expected.product
    plists = [(app, product.identifier, "APPL")]
    if any(bundle == APPEX for _, bundle, *_ in product.code):
        plists.append((app / APPEX, f"{product.identifier}.quicklook", "XPC!"))
    for bundle, identifier, kind in plists:
        info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
        for key, value in (
            ("CFBundleIdentifier", identifier), ("CFBundlePackageType", kind),
            ("CFBundleShortVersionString", expected.version), ("CFBundleVersion", expected.build),
            ("LSMinimumSystemVersion", product.minimum),
        ):
            if info.get(key) != value:
                problems.append(f"{bundle.name}: {key} is {info.get(key)!r}, not {value!r}")
        problems += [f"{bundle.name}: {key} sets up an updater of its own" for key in info if key.startswith("SU")]
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    if info.get("LSApplicationCategoryType") != "public.app-category.utilities":
        problems.append("the application has no category, or another than its listing")
    icons = [info.get("CFBundleIconFile")] + [kind.get("CFBundleTypeIconFile")
                                              for kind in info.get("CFBundleDocumentTypes", [])]
    problems += [f"the icon {icon} is missing" for icon in sorted({str(icon) for icon in icons})
                 if not (app / "Contents/Resources" / icon).is_file()]
    if not info.get("CFBundleDocumentTypes"):
        problems.append("the application declares no document type, so Finder offers it for no archive")
    icon = app / "Contents/Resources" / product.icon
    # App Store Connect refuses a Mac app without the 512-point icon at 1x and 2x.
    if not icon.is_file() or not {b"ic09", b"ic10"} <= icon_types(icon):
        problems.append(f"{product.icon} lacks the 512 × 512 icon or its 2x version")
    return problems


def check_files(app):
    """What Apple refuses anywhere in the bundle, and what the licenses need."""
    problems = []
    for path in sorted(app.rglob("*")):
        name = path.relative_to(app)
        if path.is_symlink():
            problems.append(f"{name} is a link")
        elif not (path.is_file() or path.is_dir()):
            problems.append(f"{name} is not an ordinary file")
        elif path.stat().st_mode & 0o7000:
            problems.append(f"{name} has a set-user-ID, set-group-ID or sticky bit")
    marked = run("xattr", "-r", "-p", "com.apple.quarantine", app, check=False).stdout
    if marked.strip():
        problems.append("files have the com.apple.quarantine attribute, which App Store Connect refuses")
    for notice in ("LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md"):
        if not (app / "Contents/Resources" / notice).is_file():
            problems.append(f"the bundle does not carry {notice}")
    return problems


def check_profile(app, expected, now=None):
    path = app / PROFILE
    if not path.is_file():
        return ["the application has no provisioning profile, so TestFlight cannot use it"]
    contents = path.read_bytes()
    problems = []
    if expected.profile is not None and contents != expected.profile:
        problems.append("the embedded provisioning profile is not the one in the secret")
    try:
        readiness.profile(contents, expected.app_certificate, now or datetime.datetime.now(datetime.timezone.utc),
                          expected.product.identifier)
    except readiness.CheckError as error:
        problems.append(f"the embedded provisioning profile: {error}")
    return problems


def check_package(package, expected, now=None):
    """Every reason why Apple would refuse this package, or why it is not the
    package that was asked for."""
    problems = []
    signature = run("pkgutil", "--check-signature", package, check=False)
    certificate = installer_certificate(package)
    if expected.apple and (certificate is None or signature.returncode):
        problems.append(UNSIGNED_INSTALLER)
    elif expected.installer is not None and certificate != expected.installer:
        problems.append("the installer package is not signed with the certificate in MAS_INSTALLER_CERT_P12")
    with tempfile.TemporaryDirectory(prefix="arcforge-store-check-", dir=os.environ.get("RUNNER_TEMP")) as name:
        folder = Path(name)
        run("pkgutil", "--expand-full", package, folder / "package")
        payload = folder / "package" / f"{expected.product.identifier}.pkg" / "Payload"
        app = payload / expected.product.bundle
        if not app.is_dir() or [path.name for path in payload.iterdir()] != [expected.product.bundle]:
            return [*problems, f"the package installs something else than {expected.product.bundle}"]
        if list(folder.glob("package/**/Scripts")):
            problems.append("the package runs scripts, which the Mac App Store does not allow")
        seal = run("codesign", "--verify", "--deep", "--strict", "--verbose=2", app, check=False)
        if seal.returncode:
            detail = seal.stderr.decode(errors="replace").strip().splitlines()
            problems.append(f"the application's signature is damaged: {detail[-1] if detail else 'no reason given'}")
        elif expected.apple and run("codesign", "--verify", f"-R={APPLE_CHAIN}", app, check=False).returncode:
            problems.append(NOT_FROM_APPLE)
        problems += check_profile(app, expected, now)
        problems += check_plists(app, expected)
        problems += check_files(app)
        problems += check_code(app, expected, folder)
        if not problems:
            sdk = Path(output("xcrun", "--sdk", "macosx", "--show-sdk-path").strip())
            problems += public_api.check(app, public_api.public_names(sdk), public_api.own_methods(),
                                         public_api.system_methods(sdk))
    return problems


# MARK: Commands


def sign(edition, version, build, directory, target, values=None, apple=True):
    """Make the signed package in the new folder `target`. Nothing is signed
    before every input is right, and nothing is kept when a check fails.

    Without `apple` this is the rehearsal with certificates that nobody trusts.
    productbuild takes no such certificate, so the installer stays unsigned, and
    the record says that the package is not for the upload."""
    values = os.environ if values is None else values
    issues = readiness.validate(values, edition=edition, api=False)
    if issues:
        raise PackageError("nothing was signed:\n" + "\n".join(f"- {issue}" for issue in issues))
    if target.exists():
        raise PackageError(f"{target} exists already")
    product = PRODUCTS[edition]
    profile = readiness.decode_base64(values[readiness.EDITIONS[edition][2]])
    try:
        with SigningKeychain(values, trusted=apple) as keychain:
            private_file(keychain.folder / "store.provisionprofile", profile)
            app_certificate = keychain.certificates["MAS_APP_CERT_P12"]
            installer = keychain.certificates["MAS_INSTALLER_CERT_P12"]
            signing = keychain.folder / "signing.json"
            private_file(signing, json.dumps({
                "application_identity": keychain.identifiers["MAS_APP_CERT_P12"],
                "installer_identity": common_name(installer) if apple else None,
                "keychain": str(keychain.path),
                "profile": str(keychain.folder / "store.provisionprofile"),
            }).encode())
            print(f"Signing {product.bundle} {version} ({build})", flush=True)
            run("cargo", "xtask", "package-store-installer", "--variant", product.variant, "--store-version", version,
                "--store-build", build, "--store-signing", signing, "--directory", directory, "--report", target)
        package = single_package(target)
        expected = Expected(edition, version, build, app_certificate, installer if apple else None, profile, apple)
        problems = check_package(package, expected)
        if problems:
            raise PackageError("the finished package is not right:\n" + "\n".join(f"- {problem}" for problem in problems))
        made = json.loads((target / "INSTALLER-INFO.json").read_text())
        if made["installer"]["sha256"] != sha256(package):
            raise PackageError("the package changed after it was made")
        record = {
            "schema_version": 1,
            "rehearsal": not apple,
            "edition": edition,
            "bundle_id": product.identifier,
            "store_version": version,
            "store_build": build,
            "architectures": sorted(ARCHITECTURES),
            "minimum_macos": product.minimum,
            "source_commit": made["input"]["build"]["source_commit"],
            "universal_bundle_sha256": made["input"]["sha256"],
            "package_sha256": sha256(package),
            "slices": made["slices"],
            "entitlements": {
                executable: sorted(plistlib.loads((ENTITLEMENTS / name).read_bytes()))
                for executable, _, _, name in product.code
            },
        }
        (target / RECORD).write_text(json.dumps(record, indent=2) + "\n")
    except BaseException:
        shutil.rmtree(target, ignore_errors=True)
        raise
    return package


def single_package(folder):
    packages = sorted(folder.glob("*.pkg"))
    if len(packages) != 1:
        raise PackageError(f"{folder} must have exactly one package")
    return packages[0]


def recorded(folder):
    """The package in `folder` and its record, after comparing their bytes."""
    package = single_package(folder)
    record = json.loads((folder / RECORD).read_text())
    if record["rehearsal"] is not False:
        raise PackageError("this package is a rehearsal. It is not signed for App Store Connect")
    if record["package_sha256"] != sha256(package):
        raise PackageError("the package is not the one that was checked")
    return package, record


# What App Store Connect answers, by a part of its text, and what to do then.
# The original text always follows, because Apple changes it now and then.
ANSWERS = (
    (r"bundle version .*(?:must be higher|has already been used)|value that has already been used|already been uploaded|redundant binary|"
     r"ENTITY_ERROR\.ATTRIBUTE\.INVALID\.DUPLICATE|previousBundleVersion",
     "Build {build} of version {version}, or a later one, was uploaded before. Start the workflow again with a higher "
     "build number."),
    (r"train version .* is closed|closed for new build submissions|must contain a higher version than that of the "
     r"previously approved",
     "Version {version} is finished in App Store Connect. Start the workflow again with a higher version."),
    (r"cannot determine the apple id|no suitable application records|could not find .*app(?:lication)? record",
     "App Store Connect has no app with the bundle ID {bundle}. Create its record first, or give the API key's team "
     "access to it."),
    (r"NOT_AUTHORIZED|authentication credentials are missing or invalid|status code(?: is|:)? 401",
     "App Store Connect does not accept the API key. Check ASC_API_KEY, ASC_API_KEY_ID and ASC_API_ISSUER_ID, and that "
     "the key was not revoked."),
    (r"FORBIDDEN|does not allow this (?:request|operation)|status code(?: is|:)? 403",
     "The API key may not do this. It needs the role Developer or higher, and the latest agreements must be accepted in "
     "App Store Connect under Business."),
    (r"agreement", "An agreement is missing or expired. The Account Holder accepts it in App Store Connect under Business."),
    (r"provisioning profile", "Apple does not accept the provisioning profile. Make a new one and replace the secret."),
    (r"non-public api|ITMS-90338", "Apple found private API in the app."),
)


def explain(text, record):
    for pattern, sentence in ANSWERS:
        if re.search(pattern, text, re.IGNORECASE | re.DOTALL):
            return sentence.format(build=record["store_build"], version=record["store_version"],
                                   bundle=record["bundle_id"])
    return "App Store Connect refused the package."


def refusal(result):
    """Apple's own words from the output of altool."""
    text = result.stdout.decode(errors="replace")
    try:
        errors = json.loads(text[text.index("{"):]).get("product-errors", [])
        lines = []
        for error in errors:
            details = error.get("userInfo", {})
            reason = details.get("NSLocalizedFailureReason") or details.get("detail") or ""
            lines.append(": ".join(filter(None, (str(error.get("message", "")), str(reason)))))
        return "\n".join(filter(None, lines)) or text
    except (ValueError, AttributeError):
        return text + result.stderr.decode(errors="replace")


def altool(operation, package, record, values):
    """Run Apple's upload tool with the API key in a private file. The key goes
    into no argument, and no output shows the key's IDs."""
    folder = Path(tempfile.mkdtemp(prefix="arcforge-store-connect-", dir=os.environ.get("RUNNER_TEMP")))
    key = folder / f"AuthKey_{values['ASC_API_KEY_ID']}.p8"
    try:
        private_file(key, (values["ASC_API_KEY"].replace("\r\n", "\n").strip() + "\n").encode())
        subject = (operation, package) if operation == "--validate-app" else (operation, "-f", package)
        result = run(
            "xcrun", "altool", *subject, "-t", "macos", "--api-key", values["ASC_API_KEY_ID"],
            "--api-issuer", values["ASC_API_ISSUER_ID"], "--p8-file-path", key, "--output-format", "json", check=False,
        )
    finally:
        shutil.rmtree(folder)
    said = refusal(result)
    for name in ("ASC_API_KEY_ID", "ASC_API_ISSUER_ID"):
        said = said.replace(values[name], "[hidden]")
    # altool has ended with 0 and an error in its output before.
    if result.returncode or b'"product-errors"' in result.stdout:
        raise PackageError(f"{explain(said, record)}\nApple's answer:\n{said.strip()}")


def connect(folder, operation, values=None, now=time.time):
    values = os.environ if values is None else values
    if operation == "upload" and values.get(UPLOAD_SWITCH, "").strip().lower() != "true":
        raise PackageError(
            f"uploading is switched off. Set the variable {UPLOAD_SWITCH} of the environment mac-app-store to true."
        )
    issues = readiness.validate(values, signing=False)
    if issues:
        raise PackageError("nothing was sent to Apple:\n" + "\n".join(f"- {issue}" for issue in issues))
    package, record = recorded(folder)
    altool("--validate-app" if operation == "validate" else "--upload-app", package, record, values)
    record["app_store_connect"] = {
        "state": "validated" if operation == "validate" else "uploaded",
        "at": datetime.datetime.fromtimestamp(now(), datetime.timezone.utc).isoformat(timespec="seconds"),
    }
    (folder / RECORD).write_text(json.dumps(record, indent=2) + "\n")
    return record


def before_the_review(edition):
    """What the listing still lacks. Testing with TestFlight can start without
    it, and the review cannot."""
    name = {"paid": "listing.json", "free": "free-listing.json"}[edition]
    listing = json.loads((ROOT / "appstore" / name).read_text(encoding="utf-8"))
    fields = {
        "support_url": "the address of the support page",
        "privacy_policy_url": "the address of the privacy policy, which Help > Privacy Policy opens",
    }
    missing = [f"{text} (`{field}` in `appstore/{name}`)" for field, text in fields.items() if not listing.get(field)]
    if listing.get("privacy_policy_url"):
        policy = (ROOT / "appstore/privacy-policy.md").read_text(encoding="utf-8")
        if "**Draft for review.**" in policy:
            missing.append("the effective date and approval of the draft privacy policy for the signed build")
    if edition == "paid":
        for product in listing.get("in_app_purchases", []):
            if product.get("price") is None:
                missing.append(f"confirm pricing for `{product['product_id']}` in App Store Connect. "
                               "The local test store uses sample prices.")
    if edition == "free":
        # ArcForge Unpacker leads to the page of ArcForge in the App Store.
        arcforge = json.loads((ROOT / "appstore/listing.json").read_text(encoding="utf-8"))
        if not arcforge.get("app_store_apple_id"):
            missing.append("the number of ArcForge in the App Store, for the links to it "
                           "(`app_store_apple_id` in `appstore/listing.json` and `crates/ui-egui/src/arcforge_page.rs`)")
    return missing


def summary_text(record):
    state = record.get("app_store_connect", {}).get("state", "signed and checked, not sent to Apple")
    lines = [
        f"## {record['bundle_id']} {record['store_version']} ({record['store_build']}): {state}", "",
        f"- Source commit: `{record['source_commit']}`",
        f"- Package SHA-256: `{record['package_sha256']}`",
        f"- Architectures: {', '.join(record['architectures'])}, from macOS {record['minimum_macos']}",
        "",
    ]
    if state == "uploaded":
        lines += ["Apple processes the build now and sends an email. TestFlight, the review and the release are "
                  "separate decisions in App Store Connect. Nothing was submitted or released."]
    missing = before_the_review(record["edition"])
    if missing:
        lines += ["## Remaining review preparation", "", *(f"- {point}" for point in missing)]
    return "\n".join(lines) + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("sign", "check"):
        command = commands.add_parser(name)
        command.add_argument("--edition", choices=PRODUCTS, required=True)
        command.add_argument("--store-version", required=True)
        command.add_argument("--store-build", required=True)
        if name == "sign":
            command.add_argument("--directory", type=Path, required=True, help="the universal bundle and both slices")
            command.add_argument("--output", type=Path, required=True, help="a new folder for the package")
        else:
            command.add_argument("package", type=Path)
    for name in ("validate", "upload"):
        commands.add_parser(name).add_argument("folder", type=Path, help="the output folder of sign")
    for command in commands.choices.values():
        command.add_argument("--summary", type=Path, help="add a Markdown summary without secrets to this file")
    args = parser.parse_args(argv)

    stopping = False

    def terminate(number, _frame):
        # A runner can deliver SIGTERM as the first interrupt unwinds
        # the stack, before SigningKeychain.__exit__ can protect cleanup.
        nonlocal stopping
        if stopping:
            return
        stopping = True
        if number == signal.SIGINT:
            raise KeyboardInterrupt
        raise SystemExit(143)

    handlers = {name: signal.signal(name, terminate) for name in (signal.SIGINT, signal.SIGTERM)}
    try:
        if args.command == "sign":
            sign(args.edition, args.store_version, args.store_build, args.directory, args.output)
            record = recorded(args.output)[1]
        elif args.command == "check":
            problems = check_package(args.package, Expected(args.edition, args.store_version, args.store_build))
            if problems:
                raise PackageError("the package is not right:\n" + "\n".join(f"- {problem}" for problem in problems))
            print("The package is right.")
            return 0
        else:
            record = connect(args.folder, args.command)
        text = summary_text(record)
        print(text, end="")
        if args.summary:
            with args.summary.open("a", encoding="utf-8") as target:
                target.write(text)
    except (PackageError, readiness.CheckError, public_api.CheckError, OSError, KeyError, ValueError) as error:
        message = f"{args.command}: {error}"
        print(message, file=sys.stderr)
        if args.summary:
            with args.summary.open("a", encoding="utf-8") as target:
                target.write(f"## Stopped\n\n{message}\n")
        return 1
    finally:
        for name, handler in handlers.items():
            signal.signal(name, handler)
    return 0


if __name__ == "__main__":
    sys.exit(main())
