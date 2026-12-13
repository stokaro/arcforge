#!/usr/bin/env python3
"""Check packaged Windows CLI cancellation and closed output pipes."""

import argparse
import ctypes
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import tempfile
import time
import zipfile

MIB = 1 << 20


def attach_console():
    kernel = ctypes.WinDLL("Kernel32", use_last_error=True)
    processes = (ctypes.c_ulong * 1)()
    if not kernel.GetConsoleProcessList(processes, len(processes)) and not kernel.AllocConsole():
        raise ctypes.WinError(ctypes.get_last_error())


def wait_for_spool(process, temporary):
    deadline = time.monotonic() + 30
    while process.poll() is None and time.monotonic() < deadline:
        for path in temporary.glob("**/session-*/work-*/*"):
            try:
                written = path.stat().st_size
            except FileNotFoundError:
                continue
            if written >= MIB and path.is_file():
                return written
        time.sleep(0.01)
    raise RuntimeError("CLI did not leave an active decoded spool before the deadline")


def check_closed_output(cli, root, source, environment):
    damaged = root / "damaged.zip"
    payload = b"Unique stored bytes for the closed-stdout check."
    with zipfile.ZipFile(damaged, "w") as archive:
        archive.writestr("payload.txt", payload)
    record = damaged.read_bytes()
    if record.count(payload) != 1:
        raise RuntimeError("could not identify the stored ZIP payload")
    damaged.write_bytes(record.replace(payload, b"x" + payload[1:]))
    cases = (
        (["commands", "--json"], 0),
        (["list", "--json", source], 0),
        (["test", "--json", damaged], 10),
    )
    outcomes = []
    for args, expected in cases:
        read_end, write_end = os.pipe()
        os.close(read_end)
        with os.fdopen(write_end, "wb") as writer:
            result = subprocess.run(
                [cli, *args], env=environment, cwd=root, stdin=subprocess.DEVNULL,
                stdout=writer, stderr=subprocess.PIPE, timeout=30,
            )
        if result.returncode != expected or result.stderr:
            raise RuntimeError(f"{args[0]} with closed stdout: {result.returncode} {result.stderr!r}")
        outcomes.append({"command": args[0], "exit_code": result.returncode, "stderr_empty": True})
    return outcomes


def run(cli, report):
    attach_console()
    with tempfile.TemporaryDirectory(prefix="arcforge-cli-interrupt-") as directory:
        root = Path(directory)
        temporary = root / "temporary"
        destination = root / "destination"
        temporary.mkdir()
        destination.mkdir()
        source = root / "source.bin.gz"
        with gzip.open(source, "wb", compresslevel=1) as archive:
            chunk = bytes(MIB)
            for _ in range(1024):
                archive.write(chunk)
        original = hashlib.sha256(source.read_bytes()).hexdigest()
        environment = dict(os.environ, PATH="", TEMP=str(temporary), TMP=str(temporary),
                           ARCFORGE_PORTABLE_HOME=str(root / "settings"))
        with subprocess.Popen(
            [cli, "convert", "--json", "--to", "tar", "--output", destination / "converted.tar", "--", source],
            env=environment, cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP,
        ) as process:
            try:
                report["decoded_before_signal"] = wait_for_spool(process, temporary)
                process.send_signal(signal.CTRL_BREAK_EVENT)
                stdout, stderr = process.communicate(timeout=30)
            except (OSError, RuntimeError, subprocess.SubprocessError):
                if process.poll() is None:
                    process.kill()
                stdout, stderr = process.communicate(timeout=10)
                report.update(exit_code=process.returncode, stdout=stdout.decode(errors="replace"),
                              stderr=stderr.decode(errors="replace"))
                raise
            report.update(exit_code=process.returncode, stdout=stdout.decode(errors="replace"),
                          stderr=stderr.decode(errors="replace"))
        report["source_unchanged"] = hashlib.sha256(source.read_bytes()).hexdigest() == original
        report["destination_empty"] = not any(destination.iterdir())
        report["private_sessions"] = len(list(temporary.glob("**/session-*")))
        document = json.loads(stderr)
        data = document["data"]
        report["error_document"] = document
        if not (process.returncode == 130 and stdout == b"" and document["schema_version"] == 1
                and document["kind"] == "error" and data["exit_code"] == 130
                and data["error"]["kind"] == "cancelled" and report["source_unchanged"]
                and report["destination_empty"] and report["private_sessions"] == 0):
            raise RuntimeError("Ctrl+Break did not produce the expected terminal result and cleanup")
        report["closed_stdout"] = check_closed_output(cli, root, source, environment)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--package-run", type=int, required=True)
    parser.add_argument("--output", type=Path, required=True)
    options = parser.parse_args()
    if os.name != "nt":
        parser.error("this replay requires the Windows console API")
    cli = options.cli.resolve()
    options.output.mkdir(parents=True)
    report = {
        "status": "failed", "event": "CTRL_BREAK_EVENT", "os": platform.platform(),
        "machine": platform.machine(), "target": options.target, "package_run": options.package_run,
        "observer_commit": os.environ.get("GITHUB_SHA"), "target_revision": None,
    }
    try:
        build = json.loads((cli.parent / "BUILD-INFO.json").read_bytes())
        if build["target"] != options.target or build["source_dirty"] or not build["source_commit"]:
            raise RuntimeError("the bundle does not identify a clean build for the requested target")
        report["target_revision"] = build["source_commit"]
        report["cli_sha256"] = hashlib.sha256(cli.read_bytes()).hexdigest()
        run(cli, report)
        report["status"] = "passed"
    except (OSError, RuntimeError, ValueError, KeyError, subprocess.SubprocessError) as error:
        report["failure"] = str(error)
    text = json.dumps(report, indent=2).replace(str(Path.home()), "~")
    (options.output / "report.json").write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main())
