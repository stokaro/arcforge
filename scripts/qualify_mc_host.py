#!/usr/bin/env python3
"""Qualify one exact Midnight Commander and ArcForge CLI pair in disposable PTYs."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import pty
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time
import traceback
import zipfile

import probe_mc_extfs
from probe_mc_extfs import CASES, await_terminal, observed_unsafe, read_terminal, run_case
from probe_mc_extfs import stop_panel, validate_case


CALLBACK = Path(__file__).resolve().parents[1] / "integrations/midnight-commander/uarcforge"
SCHEMA = "arcforge.mc-host-qualification.v1"

DOWN = b"\x1bOB"
F3, F4, F5, F8, F10 = b"\x1bOR", b"\x1bOS", b"\x1b[15~", b"\x1b[19~", b"\x1b[21~"
ENTER = b"\r"


def quit_panel(child, master, trace):
    deadline = time.monotonic() + 5
    assert not wait_for_exit(child, master), "MC exited before it received F10"
    os.write(master, F10)
    while time.monotonic() < deadline:
        trace.extend(read_terminal(master, 0.2))
        if wait_for_exit(child, master):
            return
    raise AssertionError("MC did not exit after F10")


def wait_for_exit(child, master):
    pid, status = os.waitpid(child, os.WNOHANG)
    if pid:
        os.close(master)
        assert os.waitstatus_to_exitcode(status) == 0, "MC exited unsuccessfully"
    return bool(pid)


def cleanup_panel(child, master):
    try:
        stop_panel(child, master)
    except ChildProcessError:
        # A successful or failed exit may already have been reaped.
        pass


class Profile:
    def __init__(self, base, mc, cli, evidence):
        self.base = base
        self.mc = mc
        self.cli = cli
        self.evidence = evidence
        self.source = base / "source archive.zip"
        self.dest = base / "dest"
        self.views = base / "private views"
        self.plugin = base / "data" / "mc/extfs.d"
        self.plugin.mkdir(parents=True)
        for directory in (self.dest, self.views, base / "tmp", base / "bin"):
            directory.mkdir(mode=0o700)
        shutil.copy2(CALLBACK, self.plugin / "uarcforge")
        (base / "bin/arcforge-cli").symlink_to(self.cli)
        self.env = {
            "PATH": str(base/"bin") + ":" + os.defpath,
            "HOME": str(base),
            "XDG_DATA_HOME": str(base/"data"),
            "XDG_CONFIG_HOME": str(base/"config"),
            "XDG_CACHE_HOME": str(base/"cache"),
            "TMPDIR": str(base/"tmp"),
            "LC_ALL": "C.UTF-8" if sys.platform.startswith("linux") else "en_US.UTF-8",
            "TERM": "xterm-256color",
            "SHELL": "/bin/sh",
        }
        config = base / "config/mc"
        config.mkdir(parents=True)
        (config / "ini").write_text(
            "[Midnight-Commander]\nuse_internal_edit=false\nconfirm_exit=false\n",
        )
        editor = base / "bin/synthetic-editor"
        editor.write_text("""#!/bin/sh
for path do
  case "$path" in
"$MC_TMPDIR"/extfs*)
  printf 'REJECTED_EDIT_PAYLOAD\n' > "$path" || exit 7
  touch -t 200012312359 "$path" || exit 7
  printf 'wrote\n' > "$AF_TEST_MARKER"
  exit 0 ;;
  esac
done
printf 'no matching argument\n' > "$AF_TEST_MARKER"
exit 7
""")
        editor.chmod(0o700)
        self.env["EDITOR"] = str(editor)
        self.env["AF_TEST_MARKER"] = str(base / "editor-called")
        with zipfile.ZipFile(self.source, "w") as archive:
            archive.writestr("same.txt", "ROOT_SAME_PAYLOAD")
            archive.writestr("nested/same.txt", "NESTED_SAME_PAYLOAD")
            archive.writestr("nested/Привет.txt", "UTF8_PAYLOAD")
            archive.writestr("nested/文", "PURE_UNICODE_PAYLOAD")
            archive.writestr("empty-case/empty.txt", b"")
            archive.writestr("empty-dir/", b"")
        self.before = self.source.read_bytes()
        self.vfs = self.prepare() + "/uarcforge://"

    def prepare(self, *choices):
        return subprocess.check_output(
            [self.cli, "mc", "prepare-view", self.views, self.source, *choices],
            env=self.env, cwd=self.base, text=True, timeout=10,
        ).strip()

    def panel(self, label, args, interact, *, qualified_launch=False):
        argv = [self.cli, *args] if qualified_launch else [self.mc, "-u", *args]
        cwd = self.dest if qualified_launch else self.base
        child, master = pty.fork()
        if child == 0:
            try:
                os.chdir(cwd)
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 240, 0, 0))
                os.execve(argv[0], argv, self.env)
            finally:
                os._exit(127)
        trace = bytearray()

        def feed(keys):
            os.write(master, keys)
            trace.extend(read_terminal(master, 0.5))

        def expect(text, since=0):
            deadline = time.monotonic() + 10
            while text not in trace[since:] and time.monotonic() < deadline:
                trace.extend(read_terminal(master, 0.4))
            assert text in trace[since:], (label, text)

        try:
            trace.extend(await_terminal(master, (b"\x1b]0;mc ", b"Raw", b"Cannot open")))
            interact(feed, expect, trace)
            quit_panel(child, master, trace)
        finally:
            cleanup_panel(child, master)
            if self.evidence:
                (self.evidence / f"{label}.pty").write_bytes(trace)

    def verify_view(self, label, member, payload):
        self.panel(label, ["-v", self.vfs+member], lambda _, expect, _trace: expect(payload))

    def verify_copy(self, label, folder, down_count, name, payload):
        output = self.dest / name
        existing = set(self.dest.iterdir())

        def interact(feed, expect, trace):
            for _ in range(down_count):
                feed(DOWN)
            since = len(trace)
            feed(F5)
            expect(b'Copy file "', since)
            feed(ENTER)
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                time.sleep(0.05)
                if output.is_file() and output.read_bytes() == payload:
                    return
            assert output.is_file() and output.read_bytes() == payload, label

        self.panel(label, [self.vfs+folder, str(self.dest)], interact)
        assert set(self.dest.iterdir()) == existing | {output}, label
        assert output.read_bytes() == payload, label


def reject_copy(feed, expect, trace, error):
    since = len(trace)
    feed(F5)
    expect(b'Copy file "', since)
    since = len(trace)
    feed(ENTER)
    expect(error, since)
    since = len(trace)
    feed(ENTER)
    expect(b"Cannot open source file", since)
    feed(b"i")  # Continue past the failed copy using MC's Ignore action.

def mutation_case(profile, key, label):
    def interact(feed, expect, trace):
        feed(DOWN)
        since = len(trace)
        feed(key)
        if key == F8:
            expect(b"Delete", since)
            feed(ENTER)
        expect(b"read-only", since)
        if key == F4:
            marker = profile.base / "editor-called"
            assert marker.is_file() and marker.read_text().startswith("wrote"), marker.read_text() if marker.is_file() else "external editor did not run"
        feed(ENTER)
        if b"Cannot delete" in trace[since:]:
            feed(ENTER)
        feed(b"\x1b\x1b")
        since = len(trace)
        feed(F3)
        expect(b"NESTED_SAME_PAYLOAD", since)
        assert b"REJECTED_EDIT_PAYLOAD" not in trace[since:]
        assert profile.source.read_bytes() == profile.before
        feed(F10)
    profile.panel(label, [profile.vfs+"nested", str(profile.dest)], interact)

def stale_cached_case(profile, action):
    replacement = profile.base / "replacement.zip"
    with zipfile.ZipFile(replacement, "w") as archive:
        archive.writestr("nested/same.txt", "NEW_BYTES_MUST_NOT_BE_EXPORTED")
    replacement_bytes = replacement.read_bytes()

    def interact(feed, expect, trace):
        feed(DOWN)
        feed(F3)
        expect(b"NESTED_SAME_PAYLOAD")
        feed(F10)
        replacement.replace(profile.source)
        since = len(trace)
        if action == F3:
            feed(F3)
            expect(b"source changed", since)
            error_dialog = len(trace)
            feed(ENTER)
            # MC renders the path across the dialog and may clip its message.
            expect(b"Error", error_dialog)
            feed(ENTER)
        else:
            reject_copy(feed, expect, trace, b"source changed")
        assert b"NESTED_SAME_PAYLOAD" not in trace[since:]
        assert not list(profile.dest.iterdir())
        assert profile.source.read_bytes() == replacement_bytes

    label = "stale-cached-f3" if action == F3 else "stale-cached-f5"
    profile.panel(label, [profile.vfs+"nested", str(profile.dest)], interact)
    assert not list(profile.dest.iterdir()), label

def concurrent_view_case(profile):
    with zipfile.ZipFile(profile.source, "w") as archive:
        archive.writestr("legacy-x.txt", "LEGACY_EXACT_PAYLOAD")
    archive_bytes = profile.source.read_bytes().replace(b"legacy-x.txt", b"legacy-\x9b.txt")
    profile.source.write_bytes(archive_bytes)
    viewers = []
    try:
        for codec, member in (("cp437", "legacy-¢.txt"), ("cp850", "legacy-ø.txt")):
            descriptor = profile.prepare("--filename-encoding", codec)
            env = dict(profile.env, XDG_CONFIG_HOME=str(profile.base / (codec+"-config")),
                       XDG_CACHE_HOME=str(profile.base / (codec+"-cache")))
            child, master = pty.fork()
            if child == 0:
                try:
                    os.chdir(profile.base)
                    fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 155, 0, 0))
                    os.execve(profile.mc, [profile.mc, "-u", "-v", descriptor+"/uarcforge://"+member], env)
                finally:
                    os._exit(127)
            viewers.append((child, master, codec, member, descriptor))
        assert len({viewer[4] for viewer in viewers}) == 2
        for child, master, codec, member, _descriptor in viewers:
            trace = bytearray()
            deadline = time.monotonic() + 8
            while b"LEGACY_EXACT_PAYLOAD" not in trace and time.monotonic() < deadline:
                trace.extend(read_terminal(master, 0.4))
            try:
                assert b"LEGACY_EXACT_PAYLOAD" in trace, codec
                assert os.fsencode(member) in trace, codec
                quit_panel(child, master, trace)
            finally:
                cleanup_panel(child, master)
                if profile.evidence:
                    (profile.evidence / f"concurrent-{codec}.pty").write_bytes(trace)
        assert profile.source.read_bytes() == archive_bytes
    finally:
        for child, master, *_ in viewers:
            cleanup_panel(child, master)


def corrupt_copy_case(profile):
    payload = b"STORED_CRC_FIXTURE"
    with zipfile.ZipFile(profile.source, "w") as archive:
        archive.writestr("crc.txt", payload, compress_type=zipfile.ZIP_STORED)
    original = profile.source.read_bytes()
    assert original.count(payload) == 1
    damaged = original.replace(payload, b"!" + payload[1:], 1)
    profile.source.write_bytes(damaged)
    vfs = profile.prepare() + "/uarcforge://"

    def interact(feed, expect, trace):
        feed(DOWN)
        reject_copy(feed, expect, trace, b"Invalid checksum")
        assert not list(profile.dest.iterdir()), "CRC failure published a destination"
        assert profile.source.read_bytes() == damaged

    profile.panel("copy-crc-rejected", [vfs, str(profile.dest)], interact)
    assert not list(profile.dest.iterdir()), "CRC failure left a destination after closing"


def verify_adapter(root, mc, cli, evidence):
    profile = Profile(root / "profile", mc, cli, evidence)
    profile.verify_view("nested-f3", "nested/same.txt", b"NESTED_SAME_PAYLOAD")
    profile.verify_view("utf8-f3", "nested/Привет.txt", b"UTF8_PAYLOAD")
    profile.verify_view("pure-unicode-f3", "nested/文", b"PURE_UNICODE_PAYLOAD")
    profile.verify_copy("nested-f5", "nested", 1, "same.txt", b"NESTED_SAME_PAYLOAD")
    profile.verify_copy("empty-f5", "empty-case", 1, "empty.txt", b"")
    assert profile.source.read_bytes() == profile.before
    mutation_case(profile, F8, "delete-then-f3")
    mutation_case(profile, F4, "rejected-edit-then-f3")
    stale_cached_case(Profile(root / "stale-f3", mc, cli, evidence), F3)
    stale_cached_case(Profile(root / "stale-f5", mc, cli, evidence), F5)
    concurrent_view_case(Profile(root / "concurrent", mc, cli, evidence))
    corrupt_copy_case(Profile(root / "corruption", mc, cli, evidence))
    return ["nested_f3", "utf8_f3", "pure_unicode_f3", "nested_f5", "empty_f5",
            "source_unchanged", "mutation_kept_original", "stale_cached_view_rejected",
            "concurrent_distinct_encodings", "copy_crc_rejected"]


def view_profiles():
    """Session profiles of `mc open-view`; the launcher keeps them in /tmp."""
    return set(Path("/tmp").glob("arcforge-mc-view-*"))


def start_view(profile, report):
    """Start a qualified session on the profile's archive in a new PTY."""
    report_path = profile.base / "candidate-report.json"
    report_path.write_text(json.dumps(report), encoding="utf-8")
    argv = [profile.cli, "mc", "open-view", profile.prepare(), "--mc", profile.mc,
            "--qualification", str(report_path)]
    before = view_profiles()
    child, master = pty.fork()
    if child == 0:
        try:
            os.chdir(profile.dest)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 240, 0, 0))
            os.execve(argv[0], argv, profile.env)
        finally:
            os._exit(127)
    trace = bytearray(await_terminal(master, (b"\x1b]0;mc ", b"Raw", b"Cannot open")))
    deadline = time.monotonic() + 10
    while b"same.txt" not in trace and time.monotonic() < deadline:
        trace.extend(read_terminal(master, 0.4))
    assert b"same.txt" in trace, "the qualified session did not list the view"
    created = view_profiles() - before
    assert len(created) == 1, "the session did not make exactly one profile"
    return child, master, created.pop()


def wait_for_terminal_end(master):
    """Read until every process has closed the terminal's other side."""
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        try:
            if not os.read(master, 4096):
                return
        except OSError:
            return
    raise AssertionError("the session kept its terminal open")


def closed_terminal_case(profile, report):
    """Closing the terminal ends MC; the launcher removes its profile."""
    child, master, created = start_view(profile, report)
    os.close(master)
    deadline = time.monotonic() + 10
    while not os.waitpid(child, os.WNOHANG)[0]:
        if time.monotonic() >= deadline:
            os.kill(child, 9)
            os.waitpid(child, 0)
            raise AssertionError("the launcher did not end with its terminal")
        time.sleep(0.05)
    assert not created.exists(), "a closed terminal left the session profile"


def killed_launcher_case(profile, report):
    """A launcher that is killed cannot clean up: the next launch must."""
    child, master, created = start_view(profile, report)
    os.kill(child, 9)
    os.waitpid(child, 0)
    try:
        os.write(master, F10)
    except OSError:
        pass  # MC may already have ended with its session leader.
    wait_for_terminal_end(master)
    os.close(master)
    assert created.exists(), "nothing was left to test: the profile is gone"
    # The next launch removes only a profile more than a minute old, so a
    # session that has just started is never mistaken for a leftover.
    old = time.time() - 120
    os.utime(created, (old, old))
    return created


def verify_qualified_launch(profile, report):
    payload = b"QUALIFIED_SESSION_PAYLOAD"
    member = "qualified.txt"
    with zipfile.ZipFile(profile.source, "w") as archive:
        archive.writestr(member, payload)
    source = profile.source.read_bytes()
    descriptor = profile.prepare()
    report_path = profile.base / "candidate-report.json"
    report_path.write_text(json.dumps(report), encoding="utf-8")
    caller_tmp = profile.base / "caller's temporary directory"
    caller_tmp.mkdir()
    profile.env["TMPDIR"] = str(caller_tmp)
    output = profile.dest / member

    def caller_settings():
        return {
            entry: entry.read_bytes() if entry.is_file() else None
            for directory in ("config", "cache", "data")
            for entry in (profile.base / directory).rglob("*")
        }

    original_settings = caller_settings()

    def interact(feed, expect, trace):
        expect(member.encode())
        feed(DOWN)
        since = len(trace)
        feed(F3)
        expect(payload, since)
        feed(F10)
        since = len(trace)
        feed(F5)
        expect(b'Copy file "qualified.txt"', since)
        feed(ENTER)
        deadline = time.monotonic() + 10
        while not output.exists() and time.monotonic() < deadline:
            time.sleep(0.05)

    profile.panel(
        "qualified-launch",
        ["mc", "open-view", descriptor, "--mc", profile.mc, "--qualification", report_path],
        interact,
        qualified_launch=True,
    )
    assert output.read_bytes() == payload
    assert profile.source.read_bytes() == source
    assert caller_settings() == original_settings
    assert not list(caller_tmp.iterdir())


def executable(argument):
    path = shutil.which(argument)
    if path is None or not Path(path).is_file():
        raise argparse.ArgumentTypeError(f"not an executable file: {argument!r}")
    return Path(path).resolve()


def identities(mc, cli):
    digests = {}
    for key, path in [("host", mc), ("cli", cli), ("callback", CALLBACK),
                      ("qualifier", Path(__file__)), ("matrix_probe", Path(probe_mc_extfs.__file__))]:
        with path.open("rb") as file:
            digest = hashlib.sha256()
            for chunk in iter(lambda: file.read(65536), b""):
                digest.update(chunk)
            digests[key] = digest.hexdigest()
    return digests


def qualify(root, mc, cli, evidence):
    original_identities = identities(mc, cli)
    probe_home = root / "version-profile"
    probe_home.mkdir()
    version_env = dict(
        HOME=str(probe_home), XDG_CONFIG_HOME=str(probe_home / "config"),
        XDG_DATA_HOME=str(probe_home / "data"), XDG_CACHE_HOME=str(probe_home / "cache"),
        LC_ALL="C", TERM="xterm-256color", PATH=os.defpath,
    )
    version = subprocess.run([mc, "--version"], env=version_env, check=True,
                             capture_output=True, text=True, timeout=10).stdout.splitlines()
    results = [run_case(str(mc), root, case, evidence) for case in CASES]
    invalid = {result["case"]: reason for result in results
               if (reason := validate_case(result)) is not None}
    unsafe = [result["case"] for result in results if observed_unsafe(result)]
    adapter_checks, adapter_error = [], None
    if not invalid and not unsafe:
        try:
            adapter_checks = verify_adapter(root, mc, cli, evidence)
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            traceback.print_exc()
            adapter_error = str(error)
    linux_release = platform.freedesktop_os_release().get("PRETTY_NAME") if sys.platform == "linux" else None
    result = {"schema": SCHEMA, "qualified": not (invalid or unsafe or adapter_error is not None),
              "system": platform.system(), "architecture": platform.machine(),
              "os_release": linux_release or platform.mac_ver()[0] or platform.release(),
              "mc_version": version,
              "sha256": original_identities, "invalid_cases": invalid,
              "unsafe_cases": unsafe, "adapter_checks": adapter_checks,
              "adapter_error": adapter_error, "matrix": results}
    if result["qualified"]:
        try:
            before = view_profiles()
            closed_terminal_case(Profile(root / "closed-terminal", mc, cli, evidence), result)
            leftover = killed_launcher_case(Profile(root / "killed-launcher", mc, cli, evidence),
                                            result)
            verify_qualified_launch(Profile(root / "qualified-launch", mc, cli, evidence), result)
            assert not leftover.exists(), "the next launch kept a profile no session held"
            assert not view_profiles() - before, "a session left its profile"
            adapter_checks.extend(["qualified_frontend_launch", "closed_terminal_profile_removed",
                                   "leftover_profile_removed"])
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            traceback.print_exc()
            result.update(qualified=False, adapter_error=str(error))
    if identities(mc, cli) != original_identities:
        result.update(qualified=False, adapter_error="An executable changed during qualification.")
    print(json.dumps(result, indent=2))
    if invalid:
        return 1
    return 0 if result["qualified"] else 2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mc", default="mc", type=executable)
    parser.add_argument("--arcforge-cli", required=True, type=executable)
    parser.add_argument("--terminal-logs", type=Path, help="write synthetic PTY evidence here")
    args = parser.parse_args()
    if not __debug__:
        parser.error("qualification requires Python assertions; run without -O")
    try:
        if args.terminal_logs:
            args.terminal_logs.mkdir(parents=True)
        with tempfile.TemporaryDirectory(prefix="af-mc-qualify-", dir="/tmp") as name:
            return qualify(Path(name).resolve(), args.mc, args.arcforge_cli, args.terminal_logs)
    except (OSError, subprocess.SubprocessError) as error:
        print(f"MC host qualification failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
