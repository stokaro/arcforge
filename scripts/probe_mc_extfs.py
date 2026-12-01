#!/usr/bin/env python3
"""Exercise real Midnight Commander extfs failure handling in isolated profiles."""

import argparse
import errno
import fcntl
import json
import os
from pathlib import Path
import platform
import pty
import re
import select
import shutil
import signal
import stat
import struct
import subprocess
import sys
import tempfile
import termios
import time


MEMBER = "member.txt"
LOCAL_SENTINEL = "local-panel-probe"
SOURCE = b"synthetic archive: no real user data\n"
PAYLOAD = b"verified MC probe\n"
PARTIAL = b"partial!"
CASES = (
    "list_empty_success",
    "list_empty_failure",
    "list_partial_failure",
    "list_stderr_failure",
    "list_helper_unstartable",
    "list_provider_absent",
    "view_success",
    "view_failure",
    "view_silent_failure",
    "copy_success",
    "copy_empty_success",
    "copy_silent_failure",
    "copy_missing_provider",
    "copy_missing_member",
    "copy_wrong_password",
    "copy_corrupt_partial",
    "copy_corrupt_partial_silent",
    "copy_disk_full",
    "copy_cancelled",
    "copy_killed",
    "copy_helper_disappears",
)


def helper(verb, source, *args):
    root = Path(os.environ["AF_PROBE_ROOT"])
    case = root.name
    assert Path(source).resolve() == (root / "fixture.arc").resolve()

    def record(event, **fields):
        with (root / "helper.jsonl").open("a", encoding="utf-8") as log:
            log.write(json.dumps({"event": event, **fields}) + "\n")

    def finish(code, diagnostic=None):
        if diagnostic:
            print(f"AF-PROBE {diagnostic}", file=sys.stderr, flush=True)
        record("exit", code=code, diagnostic=diagnostic)
        return code

    if verb == "list":
        record("list")
        if case in {"list_empty_success", "list_empty_failure", "list_stderr_failure"}:
            if case == "list_stderr_failure":
                return finish(7, "archive listing rejected")
            return finish(0 if case == "list_empty_success" else 7)
        size = 0 if case == "copy_empty_success" else len(PAYLOAD)
        print(f"-rw-r--r-- 1 root root {size} Jan  1  2025 {MEMBER}", flush=True)
        return finish(7 if case == "list_partial_failure" else 0)

    assert verb == "copyout" and len(args) == 2 and args[0] == MEMBER
    target = Path(args[1])
    assert target.resolve().is_relative_to(root.resolve())
    info = target.lstat()
    parent = target.parent.stat()
    record(
        "copyout",
        regular=stat.S_ISREG(info.st_mode),
        bytes=info.st_size,
        links=info.st_nlink,
        mode=oct(stat.S_IMODE(info.st_mode)),
        owned=info.st_uid == os.geteuid(),
        parent_mode=oct(stat.S_IMODE(parent.st_mode)),
        parent_owned=parent.st_uid == os.geteuid(),
    )
    assert stat.S_ISREG(info.st_mode) and info.st_size == 0 and info.st_nlink == 1
    if case in {"copy_success", "view_success"}:
        target.write_bytes(PAYLOAD)
        return finish(0)
    if case == "copy_empty_success":
        return finish(0)
    if case in {"view_silent_failure", "copy_silent_failure"}:
        return finish(7)
    if case in {"copy_corrupt_partial", "copy_corrupt_partial_silent"}:
        target.write_bytes(PARTIAL)
        diagnostic = "payload failed integrity verification" if case == "copy_corrupt_partial" else None
        return finish(4, diagnostic)
    if case == "copy_killed":
        record("signal", number=signal.SIGKILL)
        os.kill(os.getpid(), signal.SIGKILL)
    if case == "copy_disk_full":
        if Path("/dev/full").exists():
            try:
                # The device rejects the write without consuming filesystem space.
                Path("/dev/full").write_bytes(PAYLOAD)
            except OSError as error:
                assert error.errno == errno.ENOSPC
                record("write_error", errno=error.errno, injected=False)
            else:
                raise RuntimeError("/dev/full accepted a write")
        else:
            record("write_error", errno=errno.ENOSPC, injected=True)
        return finish(4, "destination write failed with ENOSPC")
    code, diagnostic = {
        "view_failure": (4, "preview payload rejected"),
        "copy_missing_provider": (127, "decoder is unavailable"),
        "copy_missing_member": (4, "member is unavailable"),
        "copy_wrong_password": (4, "password was rejected"),
        "copy_cancelled": (130, "export cancelled"),
    }[case]
    return finish(code, diagnostic)


def read_terminal(master, seconds=2.0):
    data = bytearray()
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        readable, _, _ = select.select([master], [], [], min(0.25, max(0, end - time.monotonic())))
        if not readable:
            if data:
                break
            continue
        try:
            chunk = os.read(master, 16384)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            break
        if not chunk:
            break
        data.extend(chunk)
    return bytes(data)


def await_terminal(master, markers, seconds=10, *, ready=None):
    """Keep reading through startup pauses until a usable screen arrives."""
    data = bytearray()
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        data.extend(read_terminal(master, 0.4))
        if any(marker in data for marker in markers) or (ready is not None and ready()):
            break
    return bytes(data)


def stop_panel(child, master):
    pid, status = os.waitpid(child, os.WNOHANG)
    if pid:
        os.close(master)
        return {"reason": "exited_before_shutdown", "code": os.waitstatus_to_exitcode(status)}
    # F10 may open a quit confirmation. The PTY is isolated and can be
    # closed if the UI is still occupied by a failure dialog.
    for key in (b"\x1b[21~", b"y"):
        try:
            os.write(master, key)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            break
    os.close(master)
    end = time.monotonic() + 2
    while time.monotonic() < end:
        pid, status = os.waitpid(child, os.WNOHANG)
        if pid:
            return {"reason": "harness_quit_or_closed_pty", "code": os.waitstatus_to_exitcode(status)}
        time.sleep(0.02)
    os.kill(child, signal.SIGKILL)
    return {"reason": "harness_killed", "code": os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])}


def run_case(mc, root, case, logs):
    sandbox = root / case
    sandbox.mkdir()
    profiles = {name: sandbox / name.lower() for name in ("CONFIG", "DATA", "CACHE")}
    for directory in (*profiles.values(), sandbox / "dest", sandbox / "tmp"):
        directory.mkdir(mode=0o700)
    archive = sandbox / "fixture.arc"
    archive.write_bytes(SOURCE)
    if case == "list_provider_absent":
        (sandbox / LOCAL_SENTINEL).touch()
        (sandbox / "dest" / LOCAL_SENTINEL).touch()
    plugin = profiles["DATA"] / "mc/extfs.d/af-probe"
    plugin.parent.mkdir(parents=True, mode=0o700)
    if case != "list_provider_absent":
        plugin.write_text(
            "#!/arcforge-probe-missing-interpreter\n"
            if case == "list_helper_unstartable"
            else '#!/bin/sh\nexec "$AF_PYTHON" "$AF_PROBE_SCRIPT" --helper "$@"\n',
            encoding="utf-8",
        )
        plugin.chmod(0o700)
    env = {
        **{f"XDG_{name}_HOME": str(path) for name, path in profiles.items()},
        "PATH": os.defpath,
        "HOME": str(sandbox),
        "SHELL": "/bin/sh",
        "TERM": "xterm-256color",
        "LC_ALL": "C",
        "TMPDIR": str(sandbox / "tmp"),
        "AF_PROBE_ROOT": str(sandbox),
        "AF_PROBE_SCRIPT": str(Path(__file__).resolve()),
        "AF_PYTHON": sys.executable,
    }
    view = f"{archive}/af-probe://"
    args = [mc, "-u", view, str(sandbox / "dest")]
    if case.startswith("view_"):
        args = [mc, "-u", "-v", view + MEMBER]
    child, master = pty.fork()
    if child == 0:
        try:
            os.chdir(sandbox)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 180, 0, 0))
            os.execve(mc, args, env)
        finally:
            os._exit(127)

    def destination_contents():
        return {
            entry.name: entry.read_bytes().hex() for entry in sorted((sandbox / "dest").iterdir())
        }

    trace = {}
    try:
        markers = (b"\x1b]0;mc ", b"EXTFS virtual file system", b"Cannot open")
        if case.startswith("view_"):
            markers += (b"Raw",)
        trace["initial"] = await_terminal(master, markers)
        last = trace["initial"]
        if case.startswith("copy_"):
            if case == "copy_helper_disappears":
                plugin.unlink()
            os.write(master, b"\x1bOB")  # Down selects the member below the parent row.
            trace["selection"] = read_terminal(master, 1)
            os.write(master, b"\x1b[15~")  # F5.
            trace["dialog"] = await_terminal(master, (b'Copy file "',))
            if b'Copy file "' in trace["dialog"]:
                os.write(master, b"\r")
                trace["after"] = await_terminal(
                    master, (b"EXTFS virtual file system", b"Cannot open"),
                    ready=lambda: any((sandbox / "dest").iterdir()),
                )
                last = trace["after"]
        # A diagnostic can suspend copying in a modal. Observe the actual
        # destination after the user acknowledges it.
        for index in range(3):
            if b"EXTFS virtual file system" not in last:
                break
            os.write(master, b"\r")
            last = trace[f"ack-{index + 1}"] = read_terminal(master)
        destinations = destination_contents()
    finally:
        panel_status = stop_panel(child, master)
        if logs:
            for step, data in trace.items():
                (logs / f"{case}-{step}.pty").write_bytes(data)

    helper_log = sandbox / "helper.jsonl"
    calls = [json.loads(line) for line in helper_log.read_text().splitlines()] if helper_log.exists() else []
    display = b"".join(trace.values())
    # MC updates the OSC window title with the directory it actually opened.
    # An error message may also contain the attempted VFS path.
    directories = re.findall(rb"\x1b\]0;mc \[[^\x07\x1b]*\]:([^\x07\x1b]*)(?:\x07|\x1b\\)", display)
    vfs_panel_shown = bool(directories and directories[-1].endswith(b"fixture.arc/af-probe://"))
    # Both the panel heading and an error can mention the attempted archive.
    error_words = (b"Cannot open", b"Cannot parse", b"EXTFS virtual file system", b"AF-PROBE")
    return {
        "case": case,
        "helper": calls,
        "member_shown": MEMBER.encode() in trace["initial"] and b"Cannot parse" not in display,
        "vfs_panel_shown": vfs_panel_shown,
        "local_panel_shown": LOCAL_SENTINEL.encode() in display,
        "launch_error_shown": any(marker in display for marker in (b"not found", b"No such file")),
        "visible_error_markers": [word.decode() for word in error_words if word in display],
        "copy_dialog": b'Copy file "' in trace.get("dialog", b""),
        "viewer_shown": b"Hex" in display and b"Raw" in display,
        "viewer_payload_shown": PAYLOAD.rstrip() in display,
        "destinations_hex": destinations,
        "destinations_after_shutdown_hex": destination_contents(),
        "archive_unchanged": archive.read_bytes() == SOURCE,
        "panel_shutdown": panel_status,
        "diagnostic_unsettled": b"EXTFS virtual file system" in last,
    }


def validate_case(result):
    case = result["case"]
    phase = case.split("_", maxsplit=1)[0]
    if result["diagnostic_unsettled"] or result["panel_shutdown"]["reason"] == "harness_killed":
        return "panel did not settle after acknowledging the diagnostic"
    shutdown = result["panel_shutdown"]
    if shutdown["code"] not in (0, 1, -signal.SIGHUP):
        return "panel terminated with an unexpected exit status"
    if shutdown["reason"] == "exited_before_shutdown":
        if shutdown["code"] not in (0, 1) or not (
            phase == "view" and case != "view_success" and result["visible_error_markers"]
        ):
            return "panel exited unexpectedly"
    if not result["archive_unchanged"]:
        return "synthetic archive changed"
    if result["destinations_hex"] != result["destinations_after_shutdown_hex"]:
        return "destination changed while the harness was closing the panel"
    if phase == "copy" and not result["copy_dialog"]:
        return "copy confirmation was not observed"
    if case in {"list_provider_absent", "list_helper_unstartable", "copy_helper_disappears"}:
        expected = ["list", "exit"] if phase == "copy" else []
        if case == "list_provider_absent" and not result["local_panel_shown"]:
            return "the fallback local panel was not observed"
        if case != "list_provider_absent" and not result["launch_error_shown"]:
            return "the shell launch error was not observed"
    elif phase == "list":
        expected = ["list", "exit"]
    else:
        expected = ["list", "exit", "copyout"]
        if case == "copy_disk_full":
            expected.append("write_error")
        expected.append("signal" if case == "copy_killed" else "exit")
    if [event["event"] for event in result["helper"]] != expected:
        return f"expected helper events {expected}"
    if case == "copy_success" and result["destinations_hex"] != {MEMBER: PAYLOAD.hex()}:
        return "the positive copy control did not match the fixture"
    if case == "copy_empty_success" and result["destinations_hex"] != {MEMBER: ""}:
        return "the empty-file copy control did not match the fixture"
    if case == "view_success" and not (result["viewer_payload_shown"] and result["viewer_shown"]):
        return "the positive viewer control did not show the fixture"
    if case == "list_empty_success" and (
        not result["vfs_panel_shown"] or result["visible_error_markers"]
    ):
        return "the empty listing control did not open a valid VFS panel"
    return None


def observed_unsafe(result):
    case = result["case"]
    if case.endswith("_success"):
        return False
    if case == "list_provider_absent":
        return result["vfs_panel_shown"]
    if (
        (case.startswith("list_") and result["vfs_panel_shown"])
        or result["viewer_shown"]
        or (case.startswith("copy_") and result["destinations_hex"])
    ):
        return True
    return not result["visible_error_markers"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mc", default="mc", help="path or name of a Midnight Commander executable")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--case", action="append", choices=CASES, help="run selected cases only")
    parser.add_argument("--terminal-logs", type=Path, help="write raw PTY output here")
    mode.add_argument(
        "--require-fail-closed", action="store_true", help="fail if a probe observes an unsafe result"
    )
    args = parser.parse_args()
    mc = shutil.which(args.mc)
    if mc is None:
        parser.error("Midnight Commander was not found")
    mc = str(Path(mc).resolve())
    if args.terminal_logs:
        args.terminal_logs.mkdir(parents=True, exist_ok=True)
    os_release = Path("/etc/os-release")
    with tempfile.TemporaryDirectory(prefix="af-extfs-", dir="/tmp") as directory:
        root = Path(directory).resolve()
        version_env = dict(
            os.environ,
            HOME=str(root),
            XDG_CONFIG_HOME=str(root / "version-config"),
            XDG_DATA_HOME=str(root / "version-data"),
            XDG_CACHE_HOME=str(root / "version-cache"),
            LC_ALL="C",
            TERM="xterm-256color",
        )
        version = subprocess.run(
            [mc, "--version"], env=version_env, capture_output=True, encoding="utf-8"
        )
        if version.returncode:
            parser.error(f"mc --version returned {version.returncode}\n{version.stdout}{version.stderr}")
        machine = {
            "platform": platform.system(),
            "architecture": platform.machine(),
            "os": os_release.read_text().splitlines() if os_release.exists() else platform.mac_ver()[0],
            "mc": version.stdout.splitlines(),
        }
        results = [run_case(mc, root, case, args.terminal_logs) for case in (args.case or CASES)]
    unsafe = [result["case"] for result in results if observed_unsafe(result)]
    invalid = {
        result["case"]: reason for result in results if (reason := validate_case(result)) is not None
    }
    print(json.dumps(
        {"machine": machine, "invalid_cases": invalid, "unsafe_cases": unsafe, "results": results},
        indent=2,
    ))
    if invalid:
        return 1
    return 2 if args.require_fail_closed and unsafe else 0


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--helper":
        sys.exit(helper(*sys.argv[2:]))
    sys.exit(main())
