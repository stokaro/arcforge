#!/usr/bin/env python3
"""Check Mac App Store credential inputs locally; never build, sign or upload.

This checks formats, private-key/certificate matching, identity labels, dates,
and the profile's app/team/certificate selection. It does not establish Apple's
certificate trust/revocation status, API permissions, agreements, or app readiness.
Credential payloads pass through pipes, never command arguments or output files.
"""

import argparse
import base64
import binascii
import datetime
import os
from pathlib import Path
import plistlib
import re
import ssl
import subprocess
import sys
import uuid


TEAM_ID = "G663WAP3L2"
BUNDLE_ID = "com.stokaro.arcforge"
FREE_BUNDLE_ID = "com.stokaro.arcforge.unpacker"
EDITIONS = {
    "paid": (BUNDLE_ID, "MAS_BUNDLE_ID", "MAS_PROVISIONING_PROFILE"),
    "free": (FREE_BUNDLE_ID, "MAS_FREE_BUNDLE_ID", "MAS_FREE_PROVISIONING_PROFILE"),
}
PLACEHOLDER_PREFIX = "PLACEHOLDER_REPLACE_WITH_"
PASSWORD_ENV = "ARCFORGE_MAS_PREFLIGHT_PASSWORD"
SIGNING_SECRETS = (
    "MAS_APP_CERT_P12",
    "MAS_APP_CERT_PASSWORD",
    "MAS_INSTALLER_CERT_P12",
    "MAS_INSTALLER_CERT_PASSWORD",
)
API_SECRETS = ("ASC_API_KEY", "ASC_API_KEY_ID", "ASC_API_ISSUER_ID")
SHARED_SECRETS = (*SIGNING_SECRETS, *API_SECRETS)
# Strip every edition's secrets from subprocesses, including an unused profile.
SECRETS = (*SHARED_SECRETS, "MAS_PROVISIONING_PROFILE", "MAS_FREE_PROVISIONING_PROFILE")
VARIABLES = ("MAS_BUNDLE_ID", "MAS_FREE_BUNDLE_ID", "MAS_TEAM_ID")
# The secret with an identity, the one with its password, and how the names of
# such certificates begin.
IDENTITIES = (
    ("MAS_APP_CERT_P12", "MAS_APP_CERT_PASSWORD", ("Apple Distribution:", "3rd Party Mac Developer Application:")),
    ("MAS_INSTALLER_CERT_P12", "MAS_INSTALLER_CERT_PASSWORD", ("3rd Party Mac Developer Installer:",)),
)
LIMITATIONS = (
    "These are local credential checks only. Apple certificate trust/revocation, "
    "App Store Connect access, agreements, the sandboxed app, packaging, "
    "TestFlight and review remain separate checks. Nothing was built or uploaded."
)


class CheckError(Exception):
    """A fixed, secret-free diagnostic suitable for CI logs."""


def command(args, payload=b"", password=None):
    # Do not expose credentials to unrelated tools or inherit Developer ID keys.
    environment = {
        key: value for key, value in os.environ.items()
        if key not in SECRETS and not key.startswith("APPLE_") and key != PASSWORD_ENV
    }
    environment["LC_ALL"] = "C"
    if password is not None:
        environment[PASSWORD_ENV] = password
    try:
        result = subprocess.run(
            args, input=payload, capture_output=True, check=False,
            env=environment, timeout=30,
        )
    except (OSError, subprocess.TimeoutExpired):
        raise CheckError("local validation tool is unavailable or timed out") from None
    if result.returncode:
        # Even malformed inputs or a child failure must not echo any payload.
        raise CheckError("local validation rejected the input; check format and password")
    return result.stdout


def decode_base64(value):
    try:
        decoded = base64.b64decode("".join(value.split()), validate=True)
    except (ValueError, binascii.Error):
        raise CheckError("must contain Base64-encoded file bytes") from None
    if not decoded:
        raise CheckError("must contain Base64-encoded file bytes")
    return decoded


def certificate(pkcs12, password, identity_prefixes, now):
    password_option = ["-passin", f"env:{PASSWORD_ENV}"]
    pem = command(
        ["/usr/bin/openssl", "pkcs12", "-clcerts", "-nokeys", *password_option],
        pkcs12, password,
    )
    if pem.count(b"-----BEGIN CERTIFICATE-----") != 1:
        raise CheckError("export exactly one signing identity, including its private key")
    key = command(
        ["/usr/bin/openssl", "pkcs12", "-nocerts", "-nodes", *password_option],
        pkcs12, password,
    )
    if len(re.findall(rb"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----", key)) != 1:
        raise CheckError("PKCS#12 must include exactly one private key")
    key_public = command(["/usr/bin/openssl", "pkey", "-pubout", "-outform", "DER"], key)
    certificate_public_pem = command(["/usr/bin/openssl", "x509", "-pubkey", "-noout"], pem)
    certificate_public = command(
        ["/usr/bin/openssl", "pkey", "-pubin", "-outform", "DER"], certificate_public_pem,
    )
    if key_public != certificate_public:
        raise CheckError("the private key does not match the signing certificate")
    details = command(
        ["/usr/bin/openssl", "x509", "-noout", "-subject", "-dates", "-nameopt", "sep_multiline"],
        pem,
    ).decode("utf-8", errors="replace")
    fields = dict(re.findall(r"^\s*(CN|OU|notBefore|notAfter)\s*=\s*(.+)$", details, re.MULTILINE))
    if fields.get("OU") != TEAM_ID:
        raise CheckError("certificate must belong to the configured V-Media team")
    if not fields.get("CN", "").startswith(identity_prefixes):
        raise CheckError("use the App Store distribution identity, not Developer ID or development")
    try:
        starts = ssl.cert_time_to_seconds(fields["notBefore"])
        expires = ssl.cert_time_to_seconds(fields["notAfter"])
    except (KeyError, ValueError, OverflowError):
        raise CheckError("certificate validity dates could not be checked") from None
    if not starts <= now.timestamp() < expires:
        raise CheckError("certificate is expired or is not valid yet")
    return command(["/usr/bin/openssl", "x509", "-outform", "DER"], pem)


def api_key(pem):
    stripped = pem.strip()
    lines = stripped.splitlines()
    if not lines or lines[0] != "-----BEGIN PRIVATE KEY-----" or lines[-1] != "-----END PRIVATE KEY-----":
        raise CheckError("use the original raw PKCS#8 .p8 file text, not Base64")
    public_key = command(["/usr/bin/openssl", "pkey", "-pubout"], stripped.encode())
    der = command(
        ["/usr/bin/openssl", "ec", "-pubin", "-pubout", "-param_enc", "named_curve",
         "-conv_form", "uncompressed", "-outform", "DER"], public_key,
    )
    # Canonical RFC 5480 SubjectPublicKeyInfo: id-ecPublicKey (1.2.840.10045.2.1),
    # secp256r1 (1.2.840.10045.3.1.7), then an uncompressed 32-byte X/Y point.
    # Human-readable OpenSSL/LibreSSL curve labels are not a stable interface.
    prefix = bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d03010703420004")
    if len(der) != len(prefix) + 64 or not der.startswith(prefix):
        raise CheckError("App Store Connect requires an EC P-256 API private key")


def profile(cms, app_certificate, now, bundle_id=BUNDLE_ID):
    # Apple's tool accepts stdin when -i is omitted; no profile file is created.
    decoded = command(["/usr/bin/security", "cms", "-D"], cms)
    try:
        data = plistlib.loads(decoded)
    except Exception:
        raise CheckError("the decoded provisioning profile is not a valid property list") from None
    if not isinstance(data, dict):
        raise CheckError("the provisioning profile must contain a dictionary")
    if data.get("Platform") != ["OSX"] or data.get("TeamIdentifier") != [TEAM_ID]:
        raise CheckError("use a macOS profile for the configured V-Media team")
    expires = data.get("ExpirationDate")
    if not isinstance(expires, datetime.datetime):
        raise CheckError("profile expiration date is missing")
    if expires.tzinfo is None:
        expires = expires.replace(tzinfo=datetime.timezone.utc)
    if expires <= now:
        raise CheckError("provisioning profile is expired")
    entitlements = data.get("Entitlements")
    if not isinstance(entitlements, dict):
        raise CheckError("profile entitlements are missing")
    prefixes = data.get("ApplicationIdentifierPrefix")
    if not isinstance(prefixes, list) or not prefixes or any(not isinstance(value, str) for value in prefixes):
        raise CheckError("profile application identifier prefix is missing")
    app_id = entitlements.get("com.apple.application-identifier")
    if app_id not in {f"{prefix}.{bundle_id}" for prefix in prefixes}:
        raise CheckError(f"use the explicit {bundle_id} App ID, not a wildcard or another app")
    if entitlements.get("com.apple.developer.team-identifier") != TEAM_ID:
        raise CheckError("profile entitlement team does not match the configured team")
    if (
        "ProvisionedDevices" in data or data.get("ProvisionsAllDevices") is True
        or entitlements.get("get-task-allow") is True
        or entitlements.get("com.apple.security.get-task-allow") is True
    ):
        raise CheckError("use an App Store Connect distribution profile, not a development or direct-distribution profile")
    if app_certificate is not None and app_certificate not in data.get("DeveloperCertificates", []):
        raise CheckError("profile does not include MAS_APP_CERT_P12's certificate; regenerate it with that identity")


def unfilled(values, names):
    """The names whose value is missing or still a placeholder."""
    issues = []
    for name in names:
        value = values.get(name, "")
        if not value.strip():
            issues.append(f"{name}: missing")
        elif value.strip().startswith(PLACEHOLDER_PREFIX):
            issues.append(f"{name}: replace the placeholder")
    return issues


def signing_format(values, edition):
    """What is wrong with the signing inputs before any tool reads them, and
    their decoded files."""
    bundle_id, bundle_variable, profile_secret = EDITIONS[edition]
    issues = []
    if values["MAS_TEAM_ID"] != TEAM_ID:
        issues.append("MAS_TEAM_ID: must be G663WAP3L2")
    if values[bundle_variable] != bundle_id:
        issues.append(f"{bundle_variable}: must be {bundle_id}")
    decoded = {}
    for name in ("MAS_APP_CERT_P12", "MAS_INSTALLER_CERT_P12", profile_secret):
        try:
            decoded[name] = decode_base64(values[name])
        except CheckError as error:
            issues.append(f"{name}: {error}")
    return issues, decoded


def api_format(values):
    issues = []
    if not re.fullmatch(r"[A-Z0-9]{10}", values["ASC_API_KEY_ID"]):
        issues.append("ASC_API_KEY_ID: expected a 10-character App Store Connect key ID")
    try:
        uuid.UUID(values["ASC_API_ISSUER_ID"])
    except ValueError:
        issues.append("ASC_API_ISSUER_ID: expected the team API issuer UUID")
    return issues


def signing_contents(values, decoded, now, edition):
    bundle_id, _, profile_secret = EDITIONS[edition]
    issues = []
    now = now or datetime.datetime.now(datetime.timezone.utc)
    app_certificate = None
    for name, password, prefixes in IDENTITIES:
        try:
            der = certificate(decoded[name], values[password], prefixes, now)
            if name == "MAS_APP_CERT_P12":
                app_certificate = der
        except CheckError as error:
            issues.append(f"{name} / {password}: {error}")
    try:
        profile(decoded[profile_secret], app_certificate, now, bundle_id)
    except CheckError as error:
        issues.append(f"{profile_secret}: {error}")
    return issues


def api_contents(values):
    try:
        api_key(values["ASC_API_KEY"])
    except CheckError as error:
        return [f"ASC_API_KEY: {error}"]
    return []


def validate(values, now=None, *, edition="paid", signing=True, api=True):
    """What is wrong with the inputs, as fixed sentences that never hold a
    supplied value. `signing` are both identities and the edition's profile,
    `api` is the App Store Connect key."""
    if edition not in EDITIONS:
        return ["edition: choose paid or free"]
    _, bundle_variable, profile_secret = EDITIONS[edition]
    names = (*(SIGNING_SECRETS if signing else ()), *(API_SECRETS if api else ()))
    if signing:
        names = (*names, profile_secret, bundle_variable, "MAS_TEAM_ID")
    # Do not invoke any tool if even one required input is still a placeholder.
    issues = unfilled(values, names)
    if issues:
        return issues
    decoded = {}
    if signing:
        issues, decoded = signing_format(values, edition)
    if api:
        issues = issues + api_format(values)
    if issues:
        return issues
    if signing:
        issues = signing_contents(values, decoded, now, edition)
    if api:
        issues = issues + api_contents(values)
    return issues


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--edition", choices=EDITIONS, default="paid", help="select the app/profile to check (default: paid)")
    parser.add_argument("--summary", type=Path, help="write a secret-free Markdown check summary")
    args = parser.parse_args(argv)
    try:
        issues = validate(os.environ, edition=args.edition)
    except Exception:
        # Unexpected parser/tool errors must not print credential-bearing traces.
        issues = ["Preflight could not complete; no credential payloads were logged."]
    state = "Inputs need attention" if issues else "Local credential checks passed"
    lines = [f"## Mac App Store credential preflight ({args.edition})", "", f"**{state}**", ""]
    if issues:
        lines.extend(f"- {issue}" for issue in issues)
        lines.append("")
    else:
        lines.extend([
            "Checked the configured app/team, both PKCS#12 identities and private keys,",
            "certificate dates, profile selection/expiration, and EC P-256 API key format.",
            "",
        ])
    lines.append(LIMITATIONS)
    summary = "\n".join(lines) + "\n"
    print(summary, end="")
    if args.summary:
        args.summary.write_text(summary, encoding="utf-8")
    return 1 if issues else 0


if __name__ == "__main__":
    sys.exit(main())
