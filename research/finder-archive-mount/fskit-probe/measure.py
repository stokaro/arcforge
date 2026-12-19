#!/usr/bin/env python3
"""Measure the probe in a disposable macOS VM. Never run it on a real Mac:
it mounts volumes, drives Finder and takes screenshots.

    python3 -I measure.py FIXTURES OUT [STEP ...]

FIXTURES holds the files of make_fixtures.py; OUT gets results.json, the
volume statistics and screenshots. Steps: mount (the default set), finder,
spotlight, change, eject, sandbox. Python 3.9, standard library only.
"""

import json
import os
import shutil
import subprocess
import sys
import time

APP = "/Applications/Archive Mount Probe.app"
TOOL = APP + "/Contents/MacOS/ArchiveMount"
HERE = os.path.dirname(os.path.abspath(__file__))


def sh(command, check=True):
    result = subprocess.run(command, shell=True, capture_output=True, text=True)
    if check and result.returncode != 0:
        raise RuntimeError(f"{command}: {result.returncode} {result.stdout} {result.stderr}")
    return result


def timed(command):
    started = time.monotonic()
    result = sh(command, check=False)
    return round(time.monotonic() - started, 4), result


def osa(script):
    result = subprocess.run(["osascript", "-"], input=script, capture_output=True, text=True)
    return (result.stdout + result.stderr).strip()


def stats(mountpoint):
    """Fresh counters from the root's extended attribute. The statistics
    file shows only the first snapshot: the kernel caches its data."""
    return json.loads(sh(f"xattr -p org.arcforge.probe.stats '{mountpoint}'").stdout)


def rss_kib(pid):
    out = sh(f"ps -o rss= -p {pid}", check=False).stdout.strip()
    return int(out) if out else None


def mount(archive, mountpoint):
    os.makedirs(mountpoint, exist_ok=True)
    seconds, result = timed(f"/sbin/mount -F -t arcforgefs -o rdonly,nosuid,nodev '{archive}' '{mountpoint}'")
    if result.returncode != 0:
        raise RuntimeError(f"mount {archive}: {result.stdout} {result.stderr}")
    return seconds


def unmount(mountpoint):
    sh(f"/sbin/umount '{mountpoint}'", check=False)


def screenshot(out, name):
    path = os.path.join(out, name + ".png")
    sh(f"screencapture -x '{path}'", check=False)
    return name + ".png"


def finder_close_all():
    osa('tell application "Finder" to close every window')


def counters(mountpoint):
    return stats(mountpoint)["counters"]


def finder_open(path, mountpoint, view="list", settle=1.5, limit=180):
    """Opens a folder in a Finder window with sidebar and toolbar. Returns
    the seconds until the volume saw its last directory enumeration or
    attribute request (no change for `settle` seconds), and the counters."""
    finder_close_all()
    time.sleep(0.5)
    before = counters(mountpoint)
    started = time.monotonic()
    script = f'''
    set f to (POSIX file "{os.path.realpath(path)}") as alias
    tell application "Finder"
        activate
        set w to make new Finder window to f
        set current view of w to {view} view
        set toolbar visible of w to true
        set statusbar visible of w to true
        set sidebar width of w to 180
        set bounds of w to {{160, 90, 1500, 900}}
    end tell
    '''
    error = osa(script)
    last_change, last = started, None
    while time.monotonic() - started < limit:
        now = counters(mountpoint)
        key = (now["enumeratedEntries"], now["attributeRequests"], now["lookups"], now["reads"])
        if key != last:
            last, last_change = key, time.monotonic()
        elif time.monotonic() - last_change > settle:
            break
        time.sleep(0.1)
    after = counters(mountpoint)
    delta = {k: after[k] - before[k] for k in after if isinstance(after[k], int)}
    return {"seconds_to_quiet": round(last_change - started, 3), "delta": delta, "script": error}


def finder_count(path):
    script = f'''
    set f to (POSIX file "{os.path.realpath(path)}") as alias
    tell application "Finder" to return count of items of f
    '''
    started = time.monotonic()
    answer = osa(script)
    return round(time.monotonic() - started, 3), answer


def step_mount(fixtures, out, results):
    """Mount every fixture, verify it, time listings and reads."""
    rows = {}
    for name in ["small.zip", "small.tar", "small.tar.gz", "big.zip", "big.tar", "big.tar.gz"]:
        archive = os.path.join(fixtures, name)
        mountpoint = f"/tmp/arcforge-measure/{name}"
        row = {"mount_seconds": mount(archive, mountpoint)}
        first = stats(mountpoint)
        row["index_seconds"] = round(first["load_seconds"], 4)
        row["pid"] = first["pid"]
        row["rss_kib_after_mount"] = rss_kib(first["pid"])
        if name.startswith("big"):
            row["ls_f_many"] = timed(f"ls -f '{mountpoint}/many' | wc -l")[0]
            row["ls_f_many_again"] = timed(f"ls -f '{mountpoint}/many' | wc -l")[0]
            row["ls_l_many"] = timed(f"ls -l '{mountpoint}/many' | wc -l")[0]
            row["ls_l_many_again"] = timed(f"ls -l '{mountpoint}/many' | wc -l")[0]
            row["find_all"] = timed(f"find '{mountpoint}' | wc -l")[0]
            row["read_last_txt"] = timed(f"cat '{mountpoint}/zz-last/last.txt' > /dev/null")[0]
            row["read_large_cold"] = timed(f"cat '{mountpoint}/large/large.bin' > /dev/null")[0]
            row["read_large_warm"] = timed(f"cat '{mountpoint}/large/large.bin' > /dev/null")[0]
            row["read_1000_small"] = timed(
                f"python3 -I -c 'import sys; [open(\"{mountpoint}/many/file-%06d.txt\" % i, \"rb\").read() "
                f"for i in range(0, 100000, 100)]'")[0]
            row["rss_kib_after_reads"] = rss_kib(first["pid"])
            after = stats(mountpoint)
            row["cached_bytes"] = after["cached_bytes"]
            row["live_items"] = after["live_items"]
            if "gzip_points" in after:
                row["gzip_points"] = after["gzip_points"]
                row["gzip_window_bytes"] = after["gzip_window_bytes"]
                row["gzip_decoded_for_reads"] = after["gzip_decoded_for_reads"]
            row["verify"] = "skipped (see verify_seconds)"
            seconds, result = timed(f"python3 -I '{HERE}/verify_mount.py' '{mountpoint}' '{archive}.json'")
            row["verify_seconds"] = seconds
            row["verify_problems"] = json.loads(result.stdout)["problems"][:5] if result.stdout else result.stderr
        else:
            result = sh(f"python3 -I '{HERE}/verify_mount.py' '{mountpoint}' '{archive}.json'", check=False)
            row["verify"] = json.loads(result.stdout) if result.stdout else result.stderr
        with open(os.path.join(out, f"stats-{name}.json"), "w") as stream:
            json.dump(stats(mountpoint), stream, indent=2)
        unmount(mountpoint)
        rows[name] = row
    results["mount"] = rows


def step_finder(fixtures, out, results):
    """What Finder asks of a small volume: icon view, thumbnails and Quick
    Look. Large folders are measured by finder_timeline.py."""
    rows = {}
    mountpoint = "/tmp/arcforge-finder/small"
    rows["mount_seconds"] = mount(os.path.join(fixtures, "small.zip"), mountpoint)
    rows["root_icon"] = finder_open(mountpoint, mountpoint, "icon", settle=3)
    rows["root_shot"] = screenshot(out, "finder-small-root")
    rows["images_icon"] = finder_open(mountpoint + "/Docs/Images", mountpoint, "icon", settle=4)
    rows["images_shot"] = screenshot(out, "finder-small-thumbnails")
    rows["docs_list"] = finder_open(mountpoint + "/Docs", mountpoint, "list", settle=2)
    before = counters(mountpoint)
    osa('tell application "Finder" to select item "Guide.md" of front window')
    time.sleep(0.5)
    osa('tell application "System Events" to keystroke space')
    time.sleep(3)
    rows["quick_look_shot"] = screenshot(out, "finder-quick-look")
    osa('tell application "System Events" to key code 53')
    time.sleep(1)
    after = counters(mountpoint)
    rows["quick_look_delta"] = {k: after[k] - before[k] for k in after if isinstance(after[k], int)}
    rows["counters_end"] = after
    finder_close_all()
    time.sleep(2)
    result = sh(f"/sbin/umount '{mountpoint}'", check=False)
    rows["umount_after_finder"] = {"status": result.returncode, "out": (result.stdout + result.stderr).strip()}
    if result.returncode != 0:
        rows["holders"] = sh(f"sudo -n lsof +f -- '{mountpoint}' 2>/dev/null | head -5", check=False).stdout.strip()
        sh(f"diskutil unmount force '{mountpoint}'", check=False)
    results["finder"] = rows


def step_spotlight(fixtures, out, results):
    mountpoint = "/tmp/arcforge-spotlight/big"
    mount(os.path.join(fixtures, "big.zip"), mountpoint)
    rows = {"mdutil": sh(f"mdutil -s '{mountpoint}'", check=False).stdout.strip()}
    before = stats(mountpoint)["counters"]
    time.sleep(60)
    rows["mdfind_first"] = sh(f"mdfind -onlyin '{mountpoint}' first.txt", check=False).stdout.strip()
    after = stats(mountpoint)["counters"]
    rows["reads_during_60s"] = after["reads"] - before["reads"]
    rows["bytes_during_60s"] = after["bytesRead"] - before["bytesRead"]
    rows["lookups_during_60s"] = after["lookups"] - before["lookups"]
    rows["enumerations_during_60s"] = after["enumerations"] - before["enumerations"]
    rows["miss_samples"] = after["missSamples"]
    rows["tmutil_isexcluded"] = sh(f"tmutil isexcluded '{mountpoint}'", check=False).stdout.strip()
    rows["df"] = sh(f"df -h '{mountpoint}'", check=False).stdout.strip()
    rows["diskutil_info"] = sh(f"diskutil info '{mountpoint}'", check=False).stdout.strip()
    unmount(mountpoint)
    results["spotlight"] = rows


def step_change(fixtures, out, results):
    """The archive is renamed, rewritten in place, replaced or deleted while mounted."""
    rows = {}
    work = "/tmp/arcforge-change"
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    cases = {
        "renamed": "mv '{a}' '{a}.moved'",
        "replaced_by_rename": "cp '{other}' '{a}.new' && mv '{a}.new' '{a}'",
        "rewritten_in_place": "cat '{other}' > '{a}'",
        "deleted": "rm '{a}'",
        "truncated": ": > '{a}'",
    }
    for case, action in cases.items():
        archive = os.path.join(work, f"{case}.zip")
        shutil.copy(os.path.join(fixtures, "small.zip"), archive)
        mountpoint = os.path.join(work, f"mnt-{case}")
        mount(archive, mountpoint)
        sh(f"cat '{mountpoint}/Docs/Guide.md' > /dev/null")
        sh(action.format(a=archive, other=os.path.join(fixtures, "small.tar")), check=False)
        row = {}
        for label, path in [("read_open_before", "Docs/Guide.md"), ("read_not_read_before", "bin/run.sh"),
                            ("list", "Docs")]:
            command = f"ls '{mountpoint}/{path}'" if label == "list" else f"shasum -a 256 '{mountpoint}/{path}'"
            result = sh(command, check=False)
            row[label] = {"status": result.returncode, "out": (result.stdout + result.stderr).strip()[:200]}
        row["mount_listed"] = mountpoint in sh("mount", check=False).stdout
        rows[case] = row
        unmount(mountpoint)
    results["change"] = rows


def step_eject(fixtures, out, results):
    rows = {}
    for how, command in [
        ("umount", "/sbin/umount '{m}'"),
        ("diskutil", "diskutil unmount '{m}'"),
        ("finder_eject", "osascript -e 'tell application \"Finder\" to eject disk \"small\"'"),
        ("busy_umount", "(sleep 30 < '{m}/Docs/Guide.md' &) ; sleep 1; /sbin/umount '{m}'"),
    ]:
        mountpoint = f"/tmp/arcforge-eject/{how}/small"
        mount(os.path.join(fixtures, "small.zip"), mountpoint)
        pid = stats(mountpoint)["pid"]
        seconds, result = timed(command.format(m=mountpoint))
        time.sleep(1)
        rows[how] = {
            "seconds": seconds,
            "status": result.returncode,
            "out": (result.stdout + result.stderr).strip()[:300],
            "still_mounted": mountpoint in sh("mount", check=False).stdout,
            "extension_alive": rss_kib(pid) is not None,
        }
        unmount(mountpoint)
    results["eject"] = rows


def step_sandbox(fixtures, out, results):
    """The host app in the App Sandbox runs mount(8) as a child process."""
    rows = {}
    sandboxed = os.path.expanduser("~/probe/sandbox/Archive Mount Probe.app/Contents/MacOS/ArchiveMount")
    archive = os.path.join(fixtures, "small.zip")
    seconds, result = timed(f"'{sandboxed}' mount '{archive}'")
    rows["direct_child_mount"] = {"seconds": seconds, "status": result.returncode,
                                  "out": (result.stdout + result.stderr).strip()[:400]}
    rows["sandbox_log"] = sh("/usr/bin/log show --last 1m --style compact --predicate "
                             "'eventMessage CONTAINS \"deny\" AND (eventMessage CONTAINS \"mount\" OR "
                             "eventMessage CONTAINS \"fskit\")' | tail -8", check=False).stdout.strip()
    seconds, result = timed(f"'{TOOL}' mount '{archive}'")
    rows["unsandboxed_mount"] = {"seconds": seconds, "status": result.returncode,
                                 "out": (result.stdout + result.stderr).strip()[:400]}
    if result.returncode == 0:
        unmount(json.loads(result.stdout)["mountpoint"])
    results["sandbox"] = rows


STEPS = {"mount": step_mount, "finder": step_finder, "spotlight": step_spotlight, "change": step_change,
         "eject": step_eject, "sandbox": step_sandbox}


def main():
    fixtures, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    steps = sys.argv[3:] or ["mount"]
    os.makedirs(out, exist_ok=True)
    path = os.path.join(out, "results.json")
    results = json.load(open(path)) if os.path.exists(path) else {}
    results["macos"] = sh("sw_vers -productVersion").stdout.strip() + " " + sh("sw_vers -buildVersion").stdout.strip()
    results["hardware"] = sh("sysctl -n hw.ncpu hw.memsize machdep.cpu.brand_string", check=False).stdout.split("\n")
    for step in steps:
        print(f"step {step}", file=sys.stderr, flush=True)
        STEPS[step](fixtures, out, results)
        with open(path, "w") as stream:
            json.dump(results, stream, indent=2)
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
