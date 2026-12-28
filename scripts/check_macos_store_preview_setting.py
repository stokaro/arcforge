#!/usr/bin/env python3
"""Verify that the store application's Quick Look extension sees a setting.

The application writes the list "Not archives" into an App Group, and the
extension reads it there. The development packages are signed ad hoc and have no
group, so this signs a copy with the entitlements of the signature for App Store
Connect, without the two that a provisioning profile must allow. Finder then
shows a ZIP, the list gets "zip" in Settings, and Finder shows it no longer.
"""

import argparse
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import time

import check_macos_quicklook as quicklook
from check_macos_store_quicklook import remove_test_app


ROOT = Path(__file__).resolve().parent.parent
GROUP = "G663WAP3L2.com.stokaro.arcforge.store-preview"
POLICY = Path.home() / "Library/Group Containers" / GROUP / "Library/Application Support/Preview Policy.json"


def group_entitlements(name: str, folder: Path) -> Path:
    entitlements = plistlib.loads((ROOT / "release/app-store/distribution" / name).read_bytes())
    for key in ("com.apple.application-identifier", "com.apple.developer.team-identifier"):
        entitlements.pop(key, None)
    if entitlements["com.apple.security.application-groups"] != [GROUP]:
        raise RuntimeError(f"{name} names another group")
    target = folder / name
    target.write_bytes(plistlib.dumps(entitlements))
    return target


def inspect(source: Path, output: Path) -> dict:
    installed = Path.home() / "Applications" / quicklook.APP_NAME
    if installed.exists():
        raise SystemExit("The hosted runner already has an ArcForge bundle in Applications")
    report = {"status": "failed"}
    with tempfile.TemporaryDirectory(prefix="arcforge-preview-setting-") as temporary:
        scratch = Path(temporary)
        fixture = scratch / "Store Preview.zip"
        fixture.write_bytes(bytes.fromhex("".join((ROOT / "tests/fixtures/native-preview.hex").read_text().split())))
        try:
            installed.parent.mkdir(exist_ok=True)
            shutil.copytree(source, installed, symlinks=True)
            for bundle, name in ((installed / quicklook.APPEX, "ArcForgeQuickLook.entitlements"),
                                 (installed, "ArcForge.entitlements")):
                quicklook.run("codesign", "--force", "--options", "runtime", "--sign", "-",
                              "--entitlements", group_entitlements(name, scratch), bundle)
            quicklook.run("codesign", "--verify", "--deep", "--strict", installed)
            helper = quicklook.build_helper(scratch)
            quicklook.run(quicklook.LSREGISTER, "-f", "-R", "-trusted", installed)
            quicklook.run("pluginkit", "-a", installed / quicklook.APPEX)
            quicklook.run("pluginkit", "-e", "use", "-i", quicklook.BUNDLE_ID)
            time.sleep(2)
            options = argparse.Namespace(timeout=35, settle=1.0)

            first = quicklook.show_in_finder(fixture, helper, options, allow_declined=True)
            report["before"] = {key: first.get(key) for key in ("status", "shown", "declined")}
            quicklook.run("osascript", "-e", 'tell application "System Events" to key code 53', check=False)
            if first["status"] != "shown" or first["declined"]:
                raise RuntimeError("Finder did not show the archive before the setting")

            driver = subprocess.run(
                ["xcrun", "swift", "scripts/capture_macos_settings_activity.swift", str(installed),
                 str(output / "setting"), "app-store-not-archives"], cwd=ROOT, check=False, timeout=600,
            )
            if driver.returncode:
                raise RuntimeError("The setting could not be changed in the application")
            report["policy_written"] = POLICY.is_file() and "zip" in POLICY.read_text(encoding="utf-8")
            if not report["policy_written"]:
                raise RuntimeError("The application did not write the list into the group")

            second = quicklook.show_in_finder(fixture, helper, options, allow_declined=True)
            report["after"] = {key: second.get(key) for key in ("status", "shown", "declined")}
            quicklook.failure_screenshot(output / "after-the-setting.png")
            quicklook.run("osascript", "-e", 'tell application "System Events" to key code 53', check=False)
            if not second["declined"] or second["status"] == "shown":
                raise RuntimeError("The extension did not follow the setting")
            report["status"] = "passed"
        except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as error:
            report["error"] = str(error)
            report["failure_capture"] = quicklook.failure_screenshot(output / "failure.png")
        finally:
            report["cleanup_errors"] = remove_test_app(installed)
    return report


def main() -> int:
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Use a disposable hosted macOS desktop")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    options = parser.parse_args()
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    report = {"package_source_commit": options.commit, **inspect(options.app.resolve(), output)}
    evidence = json.dumps(report, indent=2, sort_keys=True).replace(str(Path.home()), "~")
    (output / "report.json").write_text(evidence + "\n")
    print(evidence)
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main())
