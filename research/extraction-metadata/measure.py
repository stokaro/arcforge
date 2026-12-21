"""Count Linux filesystem operations for two equivalent afc extractions.

Only generated inputs and fresh outputs are used. Run outside a sandbox that
blocks strace. Timing trials run without tracing, including CLI startup.
"""

import argparse
import collections
import hashlib
import io
import json
from pathlib import Path
import platform
import re
import stat
import statistics
import struct
import subprocess
import tarfile
import tempfile
import time
import zipfile


def members(groups, children):
    for i in range(groups):
        parent = f"project-{i:04d}/"
        yield parent, None
        for j in range(children):
            directory = f"{parent}folder-{j:02d}/"
            yield directory, None
            for k in range(4):
                name = f"{directory}notes-{k}.txt"
                yield name, (name + "\n").encode() * 2


def fixture(path, entries):
    if path.suffix == ".tar":
        output = tarfile.open(path, "w", format=tarfile.USTAR_FORMAT)
    else:
        output = zipfile.ZipFile(path, "w")
    with output as archive:
        for i, (name, data) in enumerate(entries):
            mode = 0o750 if data is None else 0o440
            stamp = 1_700_000_000 + i
            if isinstance(archive, tarfile.TarFile):
                info = tarfile.TarInfo(name)
                info.type = tarfile.DIRTYPE if data is None else tarfile.REGTYPE
                info.mode = mode
                info.mtime = stamp
                info.size = len(data or b"")
                archive.addfile(info, io.BytesIO(data) if data is not None else None)
            else:
                record = zipfile.ZipInfo(name)
                record.create_system = 3
                kind = stat.S_IFDIR if data is None else stat.S_IFREG
                record.external_attr = (kind | mode) << 16
                if data is None:
                    record.external_attr |= 0x10
                record.extra = struct.pack("<HHBI", 0x5455, 5, 1, stamp)
                archive.writestr(record, data or b"")


def verify(root, entries, preserve):
    if len(list(root.rglob("*"))) != len(entries):
        raise ValueError("unexpected files or staging folders")
    for i, (name, data) in enumerate(entries):
        path = root / name
        info = path.lstat()
        if data is None:
            ok = stat.S_ISDIR(info.st_mode)
        else:
            ok = stat.S_ISREG(info.st_mode) and path.read_bytes() == data
        if not ok:
            raise ValueError(f"{name} has the wrong type or content")
        if preserve:
            if info.st_mtime_ns != (1_700_000_000 + i) * 1_000_000_000:
                raise ValueError(f"{name} has mtime {info.st_mtime_ns}")
            if stat.S_IMODE(info.st_mode) != (0o750 if data is None else 0o440):
                raise ValueError(f"{name} has mode {info.st_mode:o}")


def completed_calls(lines):
    """Join interleaved strace -f records before inspecting return values."""
    pending = {}
    for line in lines:
        unfinished = re.fullmatch(r"(?:(\d+)\s+)?(\w+)(\(.*)<unfinished \.\.\.>", line)
        if unfinished:
            pid, name, args = unfinished.groups()
            pending[pid, name] = name + args.rstrip()
            continue
        resumed = re.fullmatch(r"(?:(\d+)\s+)?<\.\.\. (\w+) resumed>(.*)", line)
        if resumed:
            pid, name, rest = resumed.groups()
            prefix = pending.pop((pid, name), None)
            if prefix is None:
                continue
            line = prefix + rest
        yield line


def trace_counts(path):
    counts = collections.Counter()
    for line in completed_calls(path.read_text().splitlines()):
        call = re.match(r"(?:\d+\s+)?([a-z0-9_]+)\(", line)
        if not call:
            continue
        counts[call.group(1)] += 1
        if call.group(1) == "statx" and "STATX_MNT_ID" in line:
            request = line.split("{", 1)[0]
            if "STATX_MODE" in request and "STATX_GID" in request:
                counts["mount_and_inheritance"] += 1
        payload = re.search(r"^\s*(?:\d+\s+)?\w+\(\d+<[^>]+/notes-\d+\.txt>", line)
        if payload and call.group(1) in ("statx", "fstat", "newfstatat"):
            counts["payload_readback"] += 1
        if payload and "F_DUPFD" in line:
            counts["payload_duplicate"] += 1
        if (call.group(1) == "openat2" and "O_EXCL" in line
                and "RESOLVE_BENEATH" in line and "RESOLVE_NO_SYMLINKS" in line
                and re.search(r'"project-\d+/folder-\d+/notes-\d+\.txt"', line)
                and re.search(r"\)\s+=\s+\d+(?:<.*>)?$", line)):
            counts["created_beneath"] += 1
        if "F_DUPFD" in line:
            counts["duplicate"] += 1
            if re.search(r"\d+<[^>]+/folder-\d+>", line):
                counts["leaf_duplicate"] += 1
        if call.group(1) in ("mkdir", "mkdirat") and '".arcforge-folder-' in line:
            counts["folder_stage"] += 1
    return dict(counts)


def run(cli, source, entries, preserve, repeats):
    times = []
    counts = {}
    for trial in range(-1, repeats):
        with tempfile.TemporaryDirectory(dir=source.parent) as tmp:
            root = Path(tmp) / "output"
            command = [cli, "extract", source, "-o", root]
            if preserve:
                command.append("--preserve-metadata")
            if trial == -1:
                trace = Path(tmp) / "operations"
                command = ["strace", "-f", "-qq", "-yy", "-e",
                           "trace=openat2,mkdir,mkdirat,renameat2,unlinkat,fcntl,statx,newfstatat,fstat,fchmod,utimensat",
                           "-o", trace, *command]
            start = time.monotonic_ns()
            subprocess.run(command, check=True, stdout=subprocess.DEVNULL, timeout=120)
            elapsed = time.monotonic_ns() - start
            verify(root, entries, preserve)
            if trial == -1:
                counts = trace_counts(trace)
            else:
                times.append(elapsed)
    return dict(calls=counts, median_ms=round(statistics.median(times) / 1e6, 3),
                elapsed_ns=times)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--groups", type=int, default=24)
    parser.add_argument("--children", type=int, default=8)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if min(args.groups, args.children, args.repeats) < 1:
        parser.error("counts must be positive")
    entries = list(members(args.groups, args.children))
    directories = sum(data is None for _, data in entries)
    log = dict(machine=platform.machine(), kernel=platform.release(), files=len(entries) - directories,
               directories=directories, cases={})
    with tempfile.TemporaryDirectory() as tmp:
        for kind in ("tar", "zip"):
            source = Path(tmp) / f"notes.{kind}"
            fixture(source, entries)
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            log["cases"][kind] = dict(sha256=digest)
            for key, preserve in (("normal", False), ("preserved", True)):
                log["cases"][kind][key] = run(args.cli.resolve(), source, entries, preserve, args.repeats)
            if hashlib.sha256(source.read_bytes()).hexdigest() != digest:
                raise ValueError("archive changed")
    print(json.dumps(log, indent=2, sort_keys=True))
    if args.check:
        for kind, case in log["cases"].items():
            after = case["preserved"]["calls"]
            if after.get("fchmod", 0) < len(entries):
                raise ValueError("trace did not cover metadata restoration")
            if after.get("folder_stage", 0) != 1:
                raise ValueError("expected one shared stage on an eligible private filesystem")
            if (kind == "tar"
                    and after.get("created_beneath", 0) != len(entries) - directories):
                raise ValueError("expected exclusive creation beneath the root for each TAR file")
            if after.get("mount_and_inheritance", 0) != directories * 2:
                raise ValueError("expected one combined mount, mode and group query per side of each rename")
            if after.get("payload_duplicate", 0):
                raise ValueError("restoring metadata still duplicates a regular file handle")
            if after.get("leaf_duplicate", 0):
                raise ValueError("a pinned leaf folder is still duplicated")
            # Each file is written through a fresh handle. For TAR the
            # identity for later links is part of the same observation.
            if after.get("payload_readback") != len(entries) - directories:
                raise ValueError("expected one metadata read per written file")


if __name__ == "__main__":
    main()
