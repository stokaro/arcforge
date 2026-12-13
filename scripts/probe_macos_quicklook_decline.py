#!/usr/bin/env python3
"""Observe Finder when a view-based Quick Look extension returns an error."""

import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import zipfile

import check_macos_quicklook as quicklook
import check_macos_quicklook_lifecycle as lifecycle


def observe(path, probe, helper, options):
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("Notes.txt", "Synthetic Quick Look fixture\n")
    finder = quicklook.show_in_finder(path, helper, options)
    title = {}
    try:
        if panel := finder.get("panel"):
            title = quicklook.wait_for_title(
                helper, panel["pid"], options.output / f"{path.stem}.png", path.name, options.timeout,
                window_id=panel["id"],
            )
        _, lines = probe.extension_lines(finder["since"])
        requests = [line.split(lifecycle.COMPETITOR_PREFIX, 1)[1].strip() for line in lines]
    finally:
        lifecycle.osascript('tell application "System Events" to key code 53', timeout=30)
        lifecycle.osascript('tell application "Finder" to close every window', timeout=30)
    return {"finder": finder, "title": title, "provider_requests": requests}


def check(options):
    probe = lifecycle.Lifecycle(options)
    report = {"os": platform.mac_ver()[0], "machine": platform.machine(), "scenes": {}}
    try:
        registered = probe.pluginkit_entries("-p", lifecycle.QUICK_LOOK)
        watched = {lifecycle.EXTENSION_ID, lifecycle.COMPETITOR_ID}
        if lifecycle.INSTALLED.exists() or any(entry["id"] in watched for entry in registered):
            raise lifecycle.Failure("start without either test provider installed")
        helper = quicklook.build_helper(probe.work)
        if helper is None:
            raise lifecycle.Failure("could not compile the Finder panel capture helper")

        report["scenes"]["system"] = observe(probe.work / "System baseline.zip", probe, helper, options)
        probe.competitor = app = probe.build_competitor()
        lifecycle.run(lifecycle.LSREGISTER, "-f", "-R", "-trusted", app)
        lifecycle.run("pluginkit", "-a", app / "Contents/PlugIns/CompetitorPreview.appex")
        lifecycle.run("pluginkit", "-e", "use", "-i", lifecycle.COMPETITOR_ID)
        enabled = probe.wait(
            lambda: any(entry["id"] == lifecycle.COMPETITOR_ID and entry["election"] == "+"
                        for entry in probe.pluginkit_entries("-i", lifecycle.COMPETITOR_ID)),
            20,
        )
        if not enabled:
            raise lifecycle.Failure("the synthetic extension was not enabled")
        report["scenes"]["accepted"] = observe(probe.work / "Accepted.zip", probe, helper, options)
        report["scenes"]["declined"] = observe(probe.work / "Declined.zip", probe, helper, options)
        def targeted(scene):
            title = scene["title"]
            capture = title.get("capture", {})
            panel = scene["finder"].get("panel")
            return (
                panel is not None and title.get("shows") is True
                and capture.get("capture_kind") == "native-window" and capture.get("window_id") == panel["id"]
            )

        system, accepted, declined = (report["scenes"][name] for name in ("system", "accepted", "declined"))
        report["passed"] = (
            targeted(system) and not system["provider_requests"]
            and targeted(accepted) and "showing .zip" in accepted["provider_requests"]
            and quicklook.names(accepted["title"], "Test competitor preview")
            and "declining .zip" in declined["provider_requests"]
            and (targeted(declined) or declined["finder"].get("panel") is None)
        )
    except (OSError, ValueError, subprocess.SubprocessError, lifecycle.Failure) as error:
        report["error"] = str(error)
        report["passed"] = False
    finally:
        if probe.competitor is not None:
            lifecycle.run("pluginkit", "-e", "default", "-i", lifecycle.COMPETITOR_ID, check=False)
        probe.remove_competitor()
        # Only the sandboxed competitor, its temporary files and our output
        # were created by this probe. Leave any unrelated app alone.
        for path in probe.created:
            if path.exists():
                shutil.rmtree(path)
        shutil.rmtree(probe.work)
        applications = Path.home() / "Applications"
        if probe.created_user_applications and not any(applications.iterdir()):
            applications.rmdir()
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    if sys.platform != "darwin" or os.environ.get("GITHUB_ACTIONS") != "true" \
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("this Finder probe requires a disposable GitHub-hosted Mac")
    options.output.mkdir(parents=True)
    options.timeout, options.settle = 8, 1
    report = check(options)
    text = json.dumps(report, indent=2).replace(str(Path.home()), "~")
    (options.output / "report.json").write_text(text + "\n")
    print(text)
    return 0 if report.get("passed") else 1


if __name__ == "__main__":
    sys.exit(main())
