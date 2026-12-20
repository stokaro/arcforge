#!/usr/bin/env python3
"""Follow the macOS part of the manual test #785 in a disposable test VM.

Runs `afc create --after-notify` in Terminal twice, records the screen and
the texts of Notification Center's windows while the banner would show,
opens Notification Center and System Settings > Notifications, and lists
the applications macOS keeps notification settings for. When macOS has not
allowed Script Editor's notifications, it then does what a person would:
runs `display notification` once in Script Editor, answers Allow to the
question that follows, and runs afc a third time. The clicks and keys go to
Notification Center, Script Editor and System Settings, so run it only in a
disposable VM (see docs/development.md, "macOS test VMs"):

    python3 scripts/macos_test_vm.py run 26 \
      --put arcforge-<version>-aarch64-apple-darwin-free.zip --put scripts --get out -- \
      'ditto -x -k arcforge-*.zip bundle && GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted \
         python3 -B scripts/check_macos_cli_notification.py --app bundle/arcforge-*/ArcForge.app --output out'

Python 3.8 or later; no third-party modules.
"""

import argparse
import json
import os
import plistlib
import shlex
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_EDITOR = "com.apple.ScriptEditor2"
BANNER_SECONDS = 9.0
# The "Allow notifications" bit of an application's flags.
ALLOWED = 1 << 25


def run(argv, check=False, timeout=60):
    result = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            text=True, timeout=timeout, check=False)
    if check and result.returncode != 0:
        raise RuntimeError(f"{argv[0]} failed ({result.returncode}): {result.stderr.strip()}")
    return result


def osascript(source, timeout=30):
    result = run(["/usr/bin/osascript", "-e", source], timeout=timeout)
    return result.stdout.strip() if result.returncode == 0 else f"error: {result.stderr.strip()}"


def notification_apps():
    """The applications macOS keeps notification settings for: bundle id
    to flags. macOS 26 keeps them in usernoted's group container, earlier
    versions in com.apple.ncprefs."""
    home = Path.home()
    places = [
        home / "Library/Group Containers/group.com.apple.usernoted/Library/Preferences/group.com.apple.usernoted.plist",
        home / "Library/Preferences/com.apple.ncprefs.plist",
    ]
    apps = {}
    for place in places:
        if not place.exists():
            continue
        try:
            with place.open("rb") as file:
                data = plistlib.load(file)
        except Exception as error:  # noqa: BLE001 - recorded, not fatal
            apps[f"unreadable {place.name}"] = str(error)
            continue
        for app in data.get("apps", []):
            bundle = app.get("bundle-id")
            if bundle:
                apps[bundle] = {"flags": app.get("flags"), "file": place.name}
    return apps


def focus_state():
    """Active Focus assertions; without the file no Focus is on."""
    place = Path.home() / "Library/DoNotDisturb/DB/Assertions.json"
    if not place.exists():
        return {"assertions_file": False}
    try:
        data = json.loads(place.read_text())
    except Exception as error:  # noqa: BLE001
        return {"assertions_file": True, "error": str(error)}
    records = []
    for entry in data.get("data", []):
        for record in entry.get("storeAssertionRecords", []):
            details = record.get("assertionDetails", {})
            records.append(details.get("assertionDetailsModeIdentifier"))
    return {"assertions_file": True, "active_modes": records}


# The texts of every window of a process, found by walking its
# accessibility tree; `entire contents` misses the notifications.
WALK = '''
global found
on walkTree(element, depth)
  tell application "System Events"
    try
      if (role of element) is "AXStaticText" then set end of found to (value of element) as text
    end try
    if depth < 12 then
      try
        repeat with child in (UI elements of element)
          my walkTree(child, depth + 1)
        end repeat
      end try
    end if
  end tell
end walkTree
set found to {}
tell application "System Events"
  if not (exists process "%(process)s") then return ""
  set targets to windows of process "%(process)s"
end tell
repeat with target in targets
  walkTree(target, 0)
end repeat
set AppleScript's text item delimiters to linefeed
return found as text
'''

# Answer Allow to macOS's question about an application's notifications.
ALLOW = '''
global done
on walkTree(element, depth)
  tell application "System Events"
    try
      repeat with candidate in (actions of element)
        if (name of candidate) starts with "Name:Allow" then
          perform candidate
          set done to true
          return
        end if
      end repeat
    end try
    if depth < 12 and not done then
      try
        repeat with child in (UI elements of element)
          my walkTree(child, depth + 1)
        end repeat
      end try
    end if
  end tell
end walkTree
set done to false
tell application "System Events" to set targets to windows of process "NotificationCenter"
repeat with target in targets
  walkTree(target, 0)
end repeat
return done
'''

# Scroll each scroll area of System Settings to its end, where the list of
# applications is.
SCROLL_SETTINGS = '''
on walkTree(element, depth)
  tell application "System Events"
    try
      if (role of element) is "AXScrollArea" then set value of scroll bar 1 of element to 1.0
    end try
    if depth < 8 then
      try
        repeat with child in (UI elements of element)
          my walkTree(child, depth + 1)
        end repeat
      end try
    end if
  end tell
end walkTree
tell application "System Events" to set targets to windows of process "System Settings"
repeat with target in targets
  walkTree(target, 0)
end repeat
'''


def texts_of(process):
    raw = osascript(WALK % {"process": process}, timeout=30)
    return [line.strip() for line in raw.splitlines() if line.strip()]


def notification_texts():
    return texts_of("NotificationCenter")


def capture(path):
    run(["/usr/sbin/screencapture", "-x", str(path)], check=True)


def run_in_terminal(afc, work, output, name, archive):
    """Run afc as a person would, in a Terminal window, and watch the
    screen and Notification Center until the banner would be gone."""
    done = work / f"{name}.exit"
    for leftover in (done, work / archive):
        if leftover.exists():
            leftover.unlink()
    command = work / f"{name}.command"
    command.write_text(
        "#!/bin/zsh\n"
        f"cd {shlex.quote(str(work))}\n"
        f"{shlex.quote(str(afc))} create {shlex.quote(archive)} 'Field notes' --after-notify"
        f" > {shlex.quote(name + '.stdout')} 2> {shlex.quote(name + '.stderr')}\n"
        f"echo $? > {shlex.quote(done.name)}\n"
    )
    command.chmod(0o755)
    frames = []
    started = time.monotonic()
    run(["/usr/bin/open", "-a", "Terminal", str(command)], check=True)
    finished = None
    index = 0
    while time.monotonic() - started < 30:
        if finished is None and done.exists() and done.read_text().strip():
            finished = time.monotonic()
        if finished is not None and time.monotonic() - finished > BANNER_SECONDS:
            break
        index += 1
        frame = output / f"{name}-{index:02d}.png"
        capture(frame)
        texts = notification_texts()
        frames.append({"frame": frame.name, "seconds": round(time.monotonic() - started, 2),
                       "afc_finished": finished is not None, "notification_center": texts})
    result = {
        "command": f"afc create {archive} 'Field notes' --after-notify (in Terminal)",
        "exit_status": done.read_text().strip() if done.exists() else None,
        "stdout": (work / f"{name}.stdout").read_text() if (work / f"{name}.stdout").exists() else None,
        "stderr": (work / f"{name}.stderr").read_text() if (work / f"{name}.stderr").exists() else None,
        "frames": frames,
    }
    result["banner_seen"] = any(
        any("Archive created" in text for text in frame["notification_center"]) for frame in frames)
    result["banner_text"] = next((frame["notification_center"] for frame in frames
                                  if any("Archive created" in text for text in frame["notification_center"])), None)
    return result


def open_notification_center(output, report):
    clicked = osascript('tell application "System Events" to tell process "ControlCenter" to '
                        'click (first menu bar item of menu bar 1 whose description is "Clock")')
    time.sleep(2.5)
    capture(output / "notification-center.png")
    report["notification_center"] = {"click": clicked, "texts": notification_texts()}
    osascript('tell application "System Events" to key code 53')
    time.sleep(1)


def open_notification_settings(output, report, name):
    """System Settings > Notifications, scrolled to the list of
    applications, and on macOS 26 also Script Editor's own page."""
    entry = {}
    run(["/usr/bin/open", "x-apple.systempreferences:com.apple.Notifications-Settings.extension"])
    time.sleep(6)
    osascript(SCROLL_SETTINGS, timeout=60)
    time.sleep(1)
    capture(output / f"{name}-list.png")
    entry["list_frame"] = f"{name}-list.png"
    entry["list_texts"] = texts_of("System Settings")
    entry["script_editor_listed"] = any("Script Editor" in text for text in entry["list_texts"])
    osascript('tell application "System Settings" to quit')
    time.sleep(2)
    url = f"x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={SCRIPT_EDITOR}"
    run(["/usr/bin/open", url])
    time.sleep(6)
    capture(output / f"{name}-script-editor.png")
    entry["script_editor_frame"] = f"{name}-script-editor.png"
    entry["script_editor_texts"] = texts_of("System Settings")
    osascript('tell application "System Settings" to quit')
    time.sleep(2)
    report[name] = entry


def allow_script_editor(output, report):
    """Run `display notification` in Script Editor, which makes macOS ask
    whether Script Editor may show notifications, and answer Allow."""
    entry = {}
    run(["/usr/bin/open", "-a", "Script Editor"])
    time.sleep(4)
    osascript('with timeout of 10 seconds\ntell application "Script Editor" to make new document\nend timeout', timeout=20)
    time.sleep(2)
    entry["typed"] = osascript('''
tell application "Script Editor" to activate
delay 1
tell application "System Events"
  keystroke "display notification " & quote & "Script Editor may show notifications" & quote & " with title " & quote & "ArcForge test" & quote
  delay 1
  keystroke "r" using command down
end tell''')
    question = None
    started = time.monotonic()
    while time.monotonic() - started < 15:
        texts = notification_texts()
        if any("Script Editor" in text and "Notifications" in text for text in texts):
            question = texts
            break
        time.sleep(0.5)
    time.sleep(1)
    capture(output / "allow-question.png")
    entry["question_frame"] = "allow-question.png"
    entry["question"] = question
    entry["allowed"] = osascript(ALLOW, timeout=30)
    time.sleep(2)
    capture(output / "allow-answered.png")
    entry["answered_frame"] = "allow-answered.png"
    osascript('tell application "Script Editor" to quit saving no', timeout=20)
    time.sleep(2)
    entry["settings_after"] = notification_apps().get(SCRIPT_EDITOR)
    report["allow_script_editor"] = entry


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    # As for the click helper of the Quick Look check: only where these say
    # that the desktop is disposable.
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        sys.exit("Run this only on a disposable desktop: a test VM or a hosted runner.")
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    afc = (options.app / "Contents/MacOS/afc").resolve()
    work = Path.home() / "Notify"
    (work / "Field notes").mkdir(parents=True, exist_ok=True)
    for index in range(1, 4):
        (work / "Field notes" / f"Day {index}.txt").write_text(f"Field notes, day {index}.\n" * 20)

    report = {
        "macos": run(["/usr/bin/sw_vers"]).stdout.strip(),
        "architecture": run(["/usr/bin/uname", "-m"]).stdout.strip(),
        "afc": run([str(afc), "--version"]).stdout.strip(),
        "focus_before": focus_state(),
    }
    build_info = options.app / "Contents/Resources/BUILD-INFO.json"
    if build_info.exists():
        report["build_info"] = json.loads(build_info.read_text())
    apps = notification_apps()
    report["script_editor_settings_before"] = apps.get(SCRIPT_EDITOR)
    report["notification_apps_before"] = sorted(apps)

    report["first"] = run_in_terminal(afc, work, output, "first", "Field notes.zip")
    report["script_editor_settings_after_first"] = notification_apps().get(SCRIPT_EDITOR)
    report["second"] = run_in_terminal(afc, work, output, "second", "Field notes 2.zip")
    report["focus_after"] = focus_state()
    open_notification_center(output, report)
    open_notification_settings(output, report, "settings")
    report["script_editor_settings_after"] = notification_apps().get(SCRIPT_EDITOR)
    flags = (report["script_editor_settings_after"] or {}).get("flags") or 0
    report["script_editor_allowed"] = bool(flags & ALLOWED)
    exit_statuses = [report["first"]["exit_status"], report["second"]["exit_status"]]
    if not report["script_editor_allowed"]:
        allow_script_editor(output, report)
        report["third"] = run_in_terminal(afc, work, output, "third", "Field notes 3.zip")
        exit_statuses.append(report["third"]["exit_status"])
        open_notification_settings(output, report, "settings-after-allow")
        report["script_editor_settings_end"] = notification_apps().get(SCRIPT_EDITOR)
    (output / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({key: report.get(key) for key in ("macos", "script_editor_settings_before",
                                                       "script_editor_settings_after", "script_editor_allowed")}, indent=2))
    print("banner seen:", [report[name]["banner_seen"] for name in ("first", "second", "third") if name in report])
    return 0 if all(status == "0" for status in exit_statuses) else 1


if __name__ == "__main__":
    sys.exit(main())
