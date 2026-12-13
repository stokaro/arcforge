#!/usr/bin/env python3
"""Exercise real BetterZip and ArcForge Quick Look providers on a disposable Mac."""

import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys

import check_macos_quicklook as quicklook
import check_macos_quicklook_lifecycle as lifecycle

BETTERZIP = Path("/Applications/BetterZip.app")
APP_ID = "com.macitbetter.betterzip"
TEAM = "79RR9LPM2N"
EXTENSION_ID = f"{APP_ID}.Quick-Look-Extension"
BETTERZIP_APPEX = BETTERZIP / "Contents/PlugIns/Quick Look Extension.appex"
WATCHED = {lifecycle.EXTENSION_ID, EXTENSION_ID}


def stop_and_unregister(app, extension):
    lifecycle.run("pluginkit", "-e", "default", "-i", extension, check=False)
    lifecycle.run(lifecycle.LSREGISTER, "-u", app, check=False)


def install_betterzip(options, probe):
    digest = lifecycle.install.file_digest(options.betterzip)
    if digest != options.betterzip_sha256:
        raise lifecycle.Failure(f"hash mismatch for the BetterZip download: {digest}")
    folder = probe.work / "vendor"
    lifecycle.run("ditto", "-x", "-k", options.betterzip, folder, timeout=120)
    app = folder / BETTERZIP.name
    requirement = f'anchor apple generic and identifier "{APP_ID}" and certificate leaf[subject.OU] = "{TEAM}"'
    lifecycle.run("codesign", "--verify", "--deep", "--strict", app)
    lifecycle.run("codesign", "--verify", "--strict", "-R", f"={requirement}", app)
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    version = info["CFBundleShortVersionString"]
    if version != options.betterzip_version:
        raise lifecycle.Failure(f"expected BetterZip {options.betterzip_version}, downloaded {version}")
    extension = plistlib.loads((app / BETTERZIP_APPEX.relative_to(BETTERZIP) / "Contents/Info.plist").read_bytes())
    if extension["CFBundleIdentifier"] != EXTENSION_ID:
        raise lifecycle.Failure("the downloaded BetterZip has a different Quick Look extension")
    probe.report["betterzip"] = {
        "version": version, "build": info["CFBundleVersion"], "team": TEAM,
        "identifier": EXTENSION_ID,
        "types": extension["NSExtension"]["NSExtensionAttributes"]["QLSupportedContentTypes"],
        "download_sha256": digest,
    }
    lifecycle.run("ditto", app, BETTERZIP, timeout=120)
    lifecycle.run("open", "-a", BETTERZIP)
    if not probe.wait(lambda: probe.election(EXTENSION_ID) is not None, 45):
        raise lifecycle.Failure("the installed BetterZip extension did not register")
    lifecycle.osascript(f'tell application id "{APP_ID}" to quit', timeout=30)


def registration(probe):
    return probe.pluginkit_entries("-p", lifecycle.QUICK_LOOK)


def switch(probe, scene, extension, on):
    label = "BetterZip" if extension == EXTENSION_ID else "ArcForge"
    result = probe.settings(on, f"{scene}-settings", extension_name=label, extension_id=extension)
    mark = "+" if on else "-"
    probe.require(scene, result.get("switch_after") == ("1" if on else "0")
                  and result.get("election_after") == mark, f"{label} did not reach election {mark}")
    return result


def observed_provider(finder, title, launched):
    panel = finder.get("panel") or {}
    capture = title.get("capture", {})
    if not (panel and title.get("shows") and capture.get("capture_kind") == "native-window"
            and capture.get("window_id") == panel["id"]):
        return "unobserved"
    entry_visible = quicklook.names(title, "source.txt") or quicklook.names(title, "Notes")
    if entry_visible and any(request["state"] == "Complete" for request in finder.get("shown", [])):
        return "arcforge"
    if entry_visible and EXTENSION_ID in launched:
        return "betterzip"
    if not entry_visible and quicklook.names(title, "Last modified"):
        return "system"
    return "unidentified"


def observe(probe, helper, scene, kind, expected):
    options = probe.options
    path = probe.fixtures / lifecycle.FIXTURES[kind]
    png = options.output / f"{scene}-{kind}.png"
    finder = quicklook.show_in_finder(path, helper, options)
    title = {}
    try:
        if panel := finder.get("panel"):
            title = quicklook.wait_for_title(
                helper, panel["pid"], png, path.name, options.timeout, window_id=panel["id"],
            )
        launched = lifecycle.launched_extensions(
            probe.host_lines(finder["since"], ("Finder", "QuickLookUIService")),
        )
    finally:
        lifecycle.osascript('tell application "System Events" to key code 53', timeout=30)
        lifecycle.osascript('tell application "Finder" to close every window', timeout=30)
    provider = observed_provider(finder, title, launched)
    probe.require(scene, provider in ("arcforge", "betterzip", "system"), f"{kind}: {provider}")
    if expected is not None:
        probe.require(scene, provider == expected, f"{kind}: expected {expected}, observed {provider}")
    return {"finder": finder, "title": title, "launched": launched, "provider": provider}


def previews(probe, helper, scene, expected=None):
    state = {"registrations": registration(probe)}
    state["previews"] = {
        kind: observe(probe, helper, scene, kind, expected) for kind in lifecycle.FIXTURES
    }
    probe.report["scenes"][scene] = state
    return state


def unrelated_registrations(scene):
    return lifecycle.unrelated([entry for entry in scene["registrations"] if entry["id"] not in WATCHED])


def check(probe):
    options = probe.options
    probe.report["environment"] = {
        "macos": platform.mac_ver()[0], "build": lifecycle.run("sw_vers", "-buildVersion").stdout.strip(),
        "machine": platform.machine(), "observer_commit": os.environ.get("GITHUB_SHA"),
        "arcforge_source_commit": options.arcforge_source, "arcforge_ci_run": options.arcforge_run,
        "session": "same GUI login", "after_logout": "unverified",
    }
    helper = quicklook.build_helper(probe.work)
    if helper is None:
        raise lifecycle.Failure("could not compile the Finder panel capture helper")
    probe.fixtures_and_types()
    install_betterzip(options, probe)
    if probe.election(EXTENSION_ID) == "-":
        probe.report["betterzip"]["enabled_before_baseline"] = switch(probe, "baseline", EXTENSION_ID, True)
    baseline = previews(probe, helper, "01-betterzip-only", "betterzip")

    probe.report["install"] = probe.install_from_image("install", before_open=False)
    if not probe.wait(lambda: probe.election() is not None, 30):
        raise lifecycle.Failure("the installed ArcForge extension did not register")
    previews(probe, helper, "02-installed")
    arcforge_on = switch(probe, "03-arcforge-on", lifecycle.EXTENSION_ID, True)
    previews(probe, helper, "03-arcforge-on")["settings"] = arcforge_on
    betterzip_off = switch(probe, "04-betterzip-off", EXTENSION_ID, False)
    previews(probe, helper, "04-betterzip-off", "arcforge")["settings"] = betterzip_off
    betterzip_on = switch(probe, "05-betterzip-on", EXTENSION_ID, True)
    previews(probe, helper, "05-betterzip-on")["settings"] = betterzip_on

    probe.quit_app()
    lifecycle.osascript(
        f'tell application "Finder" to delete (POSIX file "{lifecycle.INSTALLED}" as alias)', timeout=120,
    )
    if lifecycle.INSTALLED.exists():
        raise lifecycle.Failure("Finder did not move ArcForge to the Trash")
    lifecycle.osascript('tell application "Finder" to empty trash', timeout=120)
    if not probe.wait(lambda: not probe.arcforge_entries(), 90):
        raise lifecycle.Failure("ArcForge remained registered after uninstall")
    removed = previews(probe, helper, "06-arcforge-uninstalled", "betterzip")
    before = unrelated_registrations(baseline)
    after = unrelated_registrations(removed)
    probe.require("uninstall", before == after, "unrelated Quick Look registrations changed")
    probe.require("uninstall", probe.election(EXTENSION_ID) == "+", "BetterZip's election changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dmg", required=True, type=Path)
    parser.add_argument("--betterzip", required=True, type=Path)
    parser.add_argument("--betterzip-version", required=True)
    parser.add_argument("--betterzip-sha256", required=True)
    parser.add_argument("--arcforge-source", required=True)
    parser.add_argument("--arcforge-run", required=True, type=int)
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    if sys.platform != "darwin" or os.environ.get("GITHUB_ACTIONS") != "true" \
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("this replay installs two applications and requires a disposable GitHub-hosted Mac")
    if lifecycle.INSTALLED.exists() or BETTERZIP.exists() or Path(f"/Volumes/{lifecycle.VOLUME}").exists():
        parser.error("start without either application or the ArcForge disk image already installed")
    if not re.fullmatch(r"[a-f0-9]{40}", options.arcforge_source):
        parser.error("record the full ArcForge source revision")
    options.output.mkdir(parents=True)
    options.timeout, options.settle = 12, 2
    probe = lifecycle.Lifecycle(options)
    clean_start = False
    try:
        if WATCHED & {entry["id"] for entry in registration(probe)}:
            raise lifecycle.Failure("start without either Quick Look provider registered")
        trash = lifecycle.osascript('tell application "Finder" to count items in trash', timeout=30)
        if trash.returncode or trash.stdout.strip() != "0":
            raise lifecycle.Failure("start with an empty Trash")
        clean_start = True
        check(probe)
    except (lifecycle.Failure, OSError, ValueError, subprocess.SubprocessError) as error:
        probe.report["failures"].append(str(error))
    finally:
        try:
            if clean_start:
                if BETTERZIP.exists():
                    lifecycle.osascript(f'tell application id "{APP_ID}" to quit', timeout=30)
                    stop_and_unregister(BETTERZIP, EXTENSION_ID)
                    lifecycle.run("pluginkit", "-r", BETTERZIP_APPEX, check=False)
                    shutil.rmtree(BETTERZIP)
                if lifecycle.INSTALLED.exists():
                    stop_and_unregister(lifecycle.INSTALLED, lifecycle.EXTENSION_ID)
                probe.cleanup()
            else:
                shutil.rmtree(probe.work)
        except (lifecycle.Failure, OSError, subprocess.SubprocessError) as error:
            probe.report["failures"].append(f"cleanup: {error}")
        text = json.dumps(probe.report, indent=2, sort_keys=True).replace(str(Path.home()), "~")
        (options.output / "report.json").write_text(text + "\n")
    for failure in probe.report["failures"]:
        print(f"FAILED {failure}", file=sys.stderr)
    return 1 if probe.report["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
