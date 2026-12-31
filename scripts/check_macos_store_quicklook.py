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


def offered(probe: Path, fixture: Path, installed: Path) -> bool:
    """Check the concrete ZIP with NSWorkspace, including its default app."""
    result = json.loads(quicklook.run(probe, "files", fixture).stdout)
    record = result.get("files", {}).get(fixture.name, {})
    handlers = record.get("handlers")
    if result.get("status") != "observed" or not isinstance(handlers, list) or not handlers:
        raise RuntimeError("Could not observe the Open With list for the ZIP")
    return any(Path(path).resolve() == installed.resolve()
               for path in [*handlers, record.get("default")] if path)


def inactive(samples: list) -> bool:
    return len(samples) >= 2 and all(
        not sample["bundle_exists"] and not sample["offered"] and sample["providers"] == 0
        for sample in samples[-2:]
    )


def after_removal(probe: Path, fixture: Path, installed: Path, attempts: int = 20) -> list:
    """The provider can briefly reappear as its process exits."""
    observations = []
    for _ in range(attempts):
        if observations:
            time.sleep(1)
        observations.append({
            "bundle_exists": os.path.lexists(installed),
            "offered": offered(probe, fixture, installed),
            "providers": sum(p["id"] == quicklook.BUNDLE_ID for p in quicklook.providers()),
        })
        if inactive(observations):
            break
    return observations


def remove_test_app(installed: Path) -> list:
    """Attempt every cleanup step even if Finder stops responding."""
    errors = []
    commands = [("osascript", "-e", 'tell application "Finder" to close every window')]
    if installed.exists():
        commands.extend([
            ("pluginkit", "-r", installed / quicklook.APPEX),
            (quicklook.LSREGISTER, "-u", installed),
        ])
    for command in commands:
        try:
            quicklook.run(*command, timeout=30)
        except (OSError, subprocess.SubprocessError) as error:
            errors.append(str(error))
    if installed.exists():
        try:
            shutil.rmtree(installed)
        except OSError as error:
            errors.append(str(error))
    return errors


# Finder's scripting command "open ... using" can report that "(null)"
# lacks permission. Exercise the visible menu for the selected ZIP.
FINDER_OPEN = """on run argv
    set archiveItem to POSIX file (item 1 of argv) as alias
    tell application "Finder"
        activate
        set picked to selection
        if (count picked) is not 1 or (item 1 of picked as alias) is not archiveItem then error "ZIP selection changed"
    end tell
    tell application "System Events" to tell process "Finder"
        click menu bar item "File" of menu bar 1
        -- File can be visible before System Events exposes the menu bar
        -- again. Retry only the lookup, never a click or AXPress.
        repeat with attempt from 1 to 20
            try
                set openWith to menu item "Open With" of menu 1 of menu bar item "File" of menu bar 1
                exit repeat
            on error reasonText number reasonCode
                if reasonCode is not -1719 or (attempt as integer) is 20 then
                    try
                        perform action "AXCancel" of menu 1 of menu bar item "File" of menu bar 1
                    end try
                    error reasonText number reasonCode
                end if
                delay 0.1
            end try
        end repeat
        perform action "AXPress" of openWith
        repeat 50 times
            delay 0.2
            set choices to menu items of menu 1 of openWith whose name is "ArcForge" or name is "ArcForge.app"
            if (count choices) > 1 then error "Ambiguous ArcForge handlers"
            if (count choices) is 1 then
                set caption to name of item 1 of choices
                click item 1 of choices
                return caption
            end if
        end repeat
        error "Finder did not offer ArcForge in Open With"
    end tell
end run"""


def open_after_preview(fixture: Path, installed: Path) -> str:
    """I15. Open With in Finder must deliver the same ZIP to the Store app."""
    executable = installed / "Contents/MacOS/arcforge"
    if open_documents.executable_processes(executable):
        raise RuntimeError("The Store app was running before Finder opened the ZIP")
    choice = quicklook.run("osascript", "-e", FINDER_OPEN, fixture, timeout=35, check=False)
    if choice.returncode:
        raise RuntimeError(f"Finder Open With failed. {choice.stderr.strip()}")
    caption = choice.stdout.strip()
    if caption not in ("ArcForge", "ArcForge.app"):
        raise RuntimeError("Finder did not choose ArcForge in Open With")
    pid = open_documents.wait_for(
        "the installed Store app to start", lambda: open_documents.executable_processes(executable), 35,
    )[0]
    try:
        quicklook.wait_for_panel_archives(pid, [fixture], 35)
        if open_documents.executable_processes(executable) != [pid]:
            raise RuntimeError("Finder did not open the ZIP in one Store app")
    finally:
        quit_status = open_documents.quit_application(pid, 20)
    if quit_status != "quit (asked)":
        raise RuntimeError(f"The Store app did not quit cleanly: {quit_status}")
    return caption


def inspect(source: Path, output: Path, commit: str) -> dict:
    installed = Path.home() / "Applications" / quicklook.APP_NAME
    if installed.exists():
        raise SystemExit("The hosted runner already has an ArcForge bundle in Applications")
    report = {"package_source_commit": commit, "status": "failed"}
    extension = installed / quicklook.APPEX
    with tempfile.TemporaryDirectory(prefix="arcforge-store-quicklook-") as temporary:
        try:
            scratch = Path(temporary)
            fixtures = scratch / "fixtures"
            fixtures.mkdir()
            fixture = fixtures / "Store Preview.zip"
            blocks = (quicklook.ROOT / "tests/fixtures/native-preview.hex").read_text().split()
            original = bytes.fromhex("".join(blocks))
            fixture.write_bytes(original)
            helper = quicklook.build_helper(scratch)
            probe = scratch / "install-probe"
            quicklook.run("xcrun", "swiftc", quicklook.ROOT / "scripts/macos_install_probe.swift",
                          "-o", probe, timeout=300)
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
            report["offered_before_removal"] = offered(probe, fixture, installed)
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
            recognized = button["recognized"]
            accessibility = button["accessibility"]
            report["archive_rows_visible"] = isinstance(recognized, list) and any(
                "readme.txt" in text.casefold() for text in recognized
            )
            report["open_in_arcforge_absent"] = (
                report["archive_rows_visible"] and accessibility["status"] == "observed"
                and accessibility["trusted"] and accessibility["visited"] > 1 and button["rect"] is None
            )
            if not (report["panel_closed"] and report["open_in_arcforge_absent"] and report["closed_logged"]):
                raise RuntimeError("The Store extension did not finish its read-only preview")
            if fixture.read_bytes() != original or set(fixtures.iterdir()) != {fixture}:
                raise RuntimeError("The preview changed the ZIP or left other files behind")
            report["finder_menu_item"] = open_after_preview(fixture, installed)
            report["opened_in_store_app_from_finder"] = True
            report["source_unchanged"] = fixture.read_bytes() == original
            report["left_sidecars"] = sorted(path.name for path in fixtures.iterdir() if path != fixture)
            if all((report["registered_exact_extension"], report["offered_before_removal"],
                    report["open_in_arcforge_absent"],
                    preview["shown"][-1]["state"] == "Complete", report["panel_closed"],
                    report["closed_logged"], report["source_unchanged"], not report["left_sidecars"])):
                report["preview_verified"] = True
        except (open_documents.CheckFailed, RuntimeError, ValueError, OSError, subprocess.SubprocessError) as error:
            report["error"] = str(error)
            report["failure_capture"] = quicklook.failure_screenshot(output / "failure.png")
        finally:
            report["cleanup_errors"] = remove_test_app(installed)
        if report.get("preview_verified"):
            try:
                # A Launch Services dump can retain the deleted path even after
                # Finder stops offering the app. Keep that evidence separate.
                paths = open_documents.registered_bundles()
                if not paths:
                    raise RuntimeError("Launch Services returned no registration data")
                report["launch_services_after_removal"] = {
                    "app_listed": str(installed) in paths,
                    "extension_listed": str(extension) in paths,
                }
                samples = after_removal(probe, fixture, installed)
                report["after_removal"] = samples
                if not report["cleanup_errors"] and inactive(samples):
                    report["status"] = "passed"
            except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as error:
                report["cleanup_errors"].append(str(error))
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
