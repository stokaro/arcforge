"""Read-only native assessment of the two pinned, already notarized test ZIPs."""

import argparse
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import stat
import subprocess
import sys
import zipfile

import macos_sign


SOURCE_RUN = 47511941461
SOURCE_COMMIT = "cb047c9fc305a76413acf62bd267f54b44b78fef"
PINS = {
    "aarch64-apple-darwin": {
        "arch": "arm64",
        "job": 145649122717,
        "artifact": 15930578117,
        "artifact_sha256": "7b2bf304b6a3ea3ce269c1dc21e6c5608ffdc6d8bc784431ed44a290df3cc7d8",
        "notary_artifact": 15929649871,
        "notary_artifact_sha256": "e6c8935b7c4e091b1fb21bd4750a089619ff976e47029f084df950619d2e888b",
        "archive_sha256": "ca1a3e08f0fe4788777ee946d33e757ad6adfc630dca8fa237dd099f51492ad2",
        "submission_id": "a371c513-89d7-4439-a42b-e2b29f1e0abd",
    },
    "x86_64-apple-darwin": {
        "arch": "x86_64",
        "job": 145649122716,
        "artifact": 15930653365,
        "artifact_sha256": "c41ddaa2ec1acc4e28f240247d9a9bec27bff51bd967b8c97e6b32d9234d8d73",
        "notary_artifact": 15931595282,
        "notary_artifact_sha256": "d43e201d943356cc2da7abab1dccf57d88846d2f6c49d9553dc685ed650dfa90",
        "archive_sha256": "c1b43d8fe27fefb4bd3d288f1d2edb5134bb6601ba81abca0fb131a7f9d68bd8",
        "submission_id": "239d285f-cee7-494d-bb0c-bb0d7a44fe9a",
    },
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


class Recorder:
    def __init__(self, output):
        self.output = output
        self.output.mkdir(parents=True, exist_ok=True)
        self.commands = []

    def run(self, label, *args):
        argv = [str(arg) for arg in args]
        try:
            result = subprocess.run(
                argv, check=False, capture_output=True, text=True,
                stdin=subprocess.DEVNULL, timeout=300,
                env={key: value for key, value in os.environ.items()
                     if not key.startswith("APPLE_") and key not in ("GH_TOKEN", "GITHUB_TOKEN")},
            )
        except subprocess.TimeoutExpired as error:
            def decoded(value):
                return value.decode(errors="replace") if isinstance(value, bytes) else (value or "")
            result = subprocess.CompletedProcess(argv, 124, decoded(error.stdout),
                                                 decoded(error.stderr) + "\nCommand timed out after 300 seconds.\n")
        (self.output / (label + ".stdout.txt")).write_text(result.stdout)
        (self.output / (label + ".stderr.txt")).write_text(result.stderr)
        self.commands.append({"label": label, "argv": argv, "exit_code": result.returncode})
        write_json(self.output / "commands.json", self.commands)
        print(f"[{label}] exit {result.returncode}\n{result.stdout}{result.stderr}", flush=True)
        require(result.returncode == 0, f"{label} failed with exit {result.returncode}")
        return result.stdout + result.stderr


def check_archive(archive, target):
    pin = PINS[target]
    require(macos_sign.sha256(archive) == pin["archive_sha256"], "pinned archive checksum mismatch")
    require(archive.with_name(archive.name + ".sha256").read_text().split()
            == [pin["archive_sha256"], archive.name], "checksum sidecar mismatch")
    evidence = json.loads(archive.with_suffix(".evidence.json").read_text())
    with zipfile.ZipFile(archive) as package:
        names = package.namelist()
        require(len(names) == len(set(names)), "duplicate ZIP entries")
        for member in package.infolist():
            path = PurePosixPath(member.filename)
            require(not path.is_absolute() and ".." not in path.parts
                    and "\\" not in member.filename and len(path.parts) >= 2
                    and path.parts[0] == archive.stem, "unsafe ZIP member path")
            require(stat.S_IFMT(member.external_attr >> 16) in (0, stat.S_IFREG),
                    "unexpected ZIP member type")
        build = json.loads(package.read(archive.stem + "/BUILD-INFO.json"))
        app_build = json.loads(package.read(archive.stem + "/ArcForge.app/Contents/Resources/BUILD-INFO.json"))
    require(build["source_commit"] == SOURCE_COMMIT and build["source_dirty"] is False
            and build["target"] == target and build == app_build, "source provenance mismatch")
    require(evidence["build"] == build and evidence["archive"] == archive.name
            and evidence["archive_sha256"] == pin["archive_sha256"]
            and evidence["host_target"] == target
            and evidence["evidence_class"] == "native-command-smoke"
            and len(evidence["checks"]) == 20
            and all(check["exit_code"] == 0 for check in evidence["checks"]),
            "native source evidence mismatch")
    return build


def assess(staging, recorder):
    status = recorder.run("gatekeeper-status", "spctl", "--status")
    require(re.search(r"^assessments enabled\s*$", status, re.MULTILINE),
            "Gatekeeper assessments are not enabled")
    app = staging / macos_sign.APP
    recorder.run("app-signature", "codesign", "--verify", "--deep", "--strict", "--verbose=4", app)
    for index, relative in enumerate(macos_sign.PAYLOADS):
        binary = staging / relative
        recorder.run(f"payload-{index}-signature", "codesign", "--verify", "--strict", "--verbose=4", binary)
        details = recorder.run(f"payload-{index}-identity", "codesign", "--display", "--verbose=4", binary)
        require(f"TeamIdentifier={macos_sign.TEAM_ID}" in details
                and f"Authority=Developer ID Application: V-Media s.r.o. ({macos_sign.TEAM_ID})" in details
                and re.search(r"^Timestamp=.+", details, re.MULTILINE)
                and "runtime" in details, "unexpected signing identity or signature options")
    recorder.run("stapled-ticket", "xcrun", "stapler", "validate", app)
    recorder.run("distribution-policy", "syspolicy_check", "distribution", app)
    assessment = recorder.run("app-gatekeeper", "spctl", "--assess", "--type", "execute", "--verbose=4", app)
    require(re.search(r"^source=Notarized Developer ID\s*$", assessment, re.MULTILINE),
            "Gatekeeper did not identify Notarized Developer ID")
    recorder.run("cli-notarized", "codesign", "--verify", "--strict", "--verbose=4",
                 "-R=notarized", "--check-notarization", staging / "arcforge-cli")


def verify_delivery(target, source, notary, output):
    pin = PINS[target]
    archive = source / f"arcforge-0.1.0-dev-{target}.zip"
    recorder = Recorder(output)
    report = {
        "schema_version": 1, "target": target, "source_run": SOURCE_RUN,
        "source_commit": SOURCE_COMMIT, "source_artifact": pin["artifact"],
        "archive": archive.name, "archive_sha256": pin["archive_sha256"],
        "submission_id": pin["submission_id"], "gatekeeper_verification_passed": False,
        "verifier_commit": os.environ.get("GITHUB_SHA"),
        "verifier_run": os.environ.get("GITHUB_RUN_ID"),
        "scope": "Native command assessments of the extracted final ZIP; no quarantined GUI launch.",
    }
    try:
        require(platform.system() == "Darwin" and platform.machine() == pin["arch"], "native macOS target required")
        report["build"] = check_archive(archive, target)
        apple = json.loads((notary / "notarization-log.json").read_text())
        status = json.loads((notary / "status.json").read_text())
        submit = json.loads((notary / "submit.json").read_text())
        require(apple["jobId"] == status["id"] == submit["id"] == pin["submission_id"]
                and apple["status"] == status["status"] == "Accepted"
                and apple["statusCode"] == 0 and apple["issues"] is None,
                "Apple Accepted evidence mismatch")
        recorder.run("system-version", "sw_vers")
        recorder.run("native-architecture", "uname", "-m")
        extracted = output / "extracted"
        require(not extracted.exists(), "extraction destination already exists")
        recorder.run("extract", "ditto", "-x", "-k", archive, extracted)
        staging = extracted / archive.stem
        signing = macos_sign.validate_report(staging)
        require(signing["submission_id"] == pin["submission_id"]
                and signing["build"] == report["build"], "signing report provenance mismatch")
        assess(staging, recorder)
        macos_sign.validate_report(staging)
        require(macos_sign.sha256(archive) == pin["archive_sha256"], "original archive changed")
        report.update({"gatekeeper_verification_passed": True, "gatekeeper_enabled": True,
                       "app_assessment_source": "Notarized Developer ID", "cli_notarized_requirement": True,
                       "stapled_ticket_validated": True, "original_archive_unchanged": True,
                       "team_id": signing["team_id"], "signed_payload_sha256": signing["sha256"]})
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        write_json(output / "GATEKEEPER-VERIFICATION.json", report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=PINS)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--notary", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    verify_delivery(args.target, args.source, args.notary, args.output)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(f"Gatekeeper verification failed: {error}", file=sys.stderr)
        sys.exit(1)
