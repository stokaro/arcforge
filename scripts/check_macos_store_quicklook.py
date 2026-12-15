#!/usr/bin/env python3
"""Verify Finder Quick Look with the packaged Mac App Store extension."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

import check_macos_open_documents as open_documents
import check_macos_quicklook as quicklook


def inspect(source: Path, output: Path, commit: str) -> dict:
    installed = Path.home() / "Applications" / quicklook.APP_NAME
    if installed.exists():
        raise SystemExit("The hosted runner already has an ArcForge bundle in Applications")
    report = {"package_source_commit": commit, "status": "failed"}
    extension = installed / quicklook.APPEX
    try:
        with tempfile.TemporaryDirectory(prefix="arcforge-store-quicklook-") as temporary:
            scratch = Path(temporary)
            fixtures = scratch / "fixtures"
            fixtures.mkdir()
            fixture = fixtures / "Store Preview.zip"
            blocks = (quicklook.ROOT / "tests/fixtures/native-preview.hex").read_text().split()
            original = bytes.fromhex("".join(blocks))
            fixture.write_bytes(original)
            helper = quicklook.build_helper(scratch)
            installed.parent.mkdir(exist_ok=True)
            shutil.copytree(source, installed, symlinks=True)
            quicklook.run(quicklook.LSREGISTER, "-f", "-R", "-trusted", installed)
            quicklook.run("pluginkit", "-a", extension)
            quicklook.run("pluginkit", "-e", "use", "-i", quicklook.BUNDLE_ID)
            time.sleep(2)
            providers = [entry for entry in quicklook.providers() if entry["id"] == quicklook.BUNDLE_ID]
            report["registered_exact_extension"] = (
                len(providers) == 1 and Path(providers[0].get("Path", "")).resolve() == extension.resolve()
            )
            preview = quicklook.show_in_finder(fixture, helper, argparse.Namespace(timeout=35, settle=1.0))
            report["preview"] = preview
            panel = preview.get("panel")
            if preview.get("status") != "shown" or panel is None:
                raise RuntimeError("Finder did not show the App Store extension")
            button = quicklook.find_button(panel, output / "store-zip-in-finder.png", helper)
            report["button_observation"] = button
            quicklook.run("osascript", "-e", 'tell application "System Events" to key code 53')
            time.sleep(1)
            report["panel_closed"] = all(window.get("id") != panel["id"] for window in quicklook.screen_windows(helper))
            report["closed_logged"] = any("preview closed" in line for line in quicklook.log_lines(preview["since"]))
            report["source_unchanged"] = fixture.read_bytes() == original
            report["left_sidecars"] = sorted(path.name for path in fixtures.iterdir() if path != fixture)
            recognized = button["recognized"]
            accessibility = button["accessibility"]
            report["archive_rows_visible"] = isinstance(recognized, list) and any(
                "readme.txt" in text.casefold() for text in recognized
            )
            report["open_in_arcforge_absent"] = (
                report["archive_rows_visible"] and accessibility["status"] == "observed"
                and accessibility["trusted"] and accessibility["visited"] > 1 and button["rect"] is None
            )
            if all((report["registered_exact_extension"], report["open_in_arcforge_absent"],
                    preview["shown"][-1]["state"] == "Complete", report["panel_closed"],
                    report["closed_logged"], report["source_unchanged"], not report["left_sidecars"])):
                report["status"] = "passed"
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        report["error"] = str(error)
        report["failure_capture"] = quicklook.failure_screenshot(output / "failure.png")
    finally:
        quicklook.run("osascript", "-e", 'tell application "Finder" to close every window', check=False)
        if installed.exists():
            quicklook.run("pluginkit", "-r", extension, check=False)
            report["unregistered"] = open_documents.unregister(installed)
            shutil.rmtree(installed)
    return report


def main() -> int:
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Use a disposable hosted macOS desktop")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    options = parser.parse_args()
    options.output.mkdir(parents=True, exist_ok=True)
    report = inspect(options.app.resolve(), options.output.resolve(), options.commit)
    evidence = json.dumps(report, indent=2, sort_keys=True).replace(str(Path.home()), "~")
    (options.output / "report.json").write_text(evidence + "\n")
    if report["status"] == "passed":
        print("Finder Quick Look verification passed.")
        return 0
    print("Finder Quick Look verification failed. See the report artifact.")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
