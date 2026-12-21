"""Measure afc TAR creation from a reproducible tree without storing a manifest.

Every file is different. Compare the output against generated names and data
through Python's decoder, then extract with GNU tar and bsdtar separately and
inspect the resulting files. Only temporary directories owned by this script
are removed. Run on a local volume with room for two trees and the TAR.
"""

import argparse
import filecmp
import itertools
import json
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import time


def rows(count):
    """Yield the root and blocks of up to 1,000 entries in archive order."""
    epoch = 1641000000
    yield "data", "dir", 0o755, epoch, None
    for start in range(1, count, 1000):
        group = f"data/set-{start:07}"
        yield group, "dir", 0o750, epoch + start, None
        end = min(start + 1000, count)
        for i in range(start + 1, end):
            off = i - start - 1
            if off == 997:
                yield group + "/n0997-link", "link", 0o777, epoch + i, "n0000-a"
            else:
                extra = ["a", "Café", "project-" + "x" * 36, "z" * 117, "day.txt"][off % 5]
                name = group + f"/n{off:04}-{extra}"
                yield name, "file", 0o755 if i % 19 == 0 else 0o640, epoch + i, i.to_bytes(8, "little")


def check(ok, description):
    if not ok:
        raise ValueError(description)


def generate(root, count):
    directories = []
    kinds = {"dir": 0, "link": 0, "file": 0}
    lengths = []
    for name, kind, mode, mtime, value in rows(count):
        path = root / name
        kinds[kind] += 1
        if kind == "dir":
            path.mkdir()
            directories.append((path, mode, mtime))
            continue
        if kind == "link":
            path.symlink_to(value)
        else:
            if len(lengths) < 5:
                lengths.append(len(name.encode()))
            path.write_bytes(value)
            path.chmod(mode)
        os.utime(path, (mtime, mtime), follow_symlinks=False)
    for path, mode, mtime in reversed(directories):
        path.chmod(mode)
        os.utime(path, (mtime, mtime))
    return dict(counts=kinds, name_bytes=lengths)


def python_check(path, count):
    with tarfile.open(path, "r|") as archive:
        for entry, row in itertools.zip_longest(archive, rows(count)):
            check(entry and row, "different member count")
            name, kind, mode, mtime, value = row
            check(entry.name == name, f"wrong member {entry.name!r}, expected {name!r}")
            check(entry.mtime == mtime, f"time of {name}")
            check(entry.mode & 0o7777 == mode, f"mode of {name}")
            if kind == "dir":
                check(entry.isdir(), f"expected a folder for {name}")
            elif kind == "link":
                check(entry.issym() and entry.linkname == value, f"link target of {name}")
            else:
                check(entry.isfile() and archive.extractfile(entry).read() == value, f"contents of {name}")
            archive.members.clear()


def disk_check(root, count):
    observed = sum(len(dirs) + len(files) for _, dirs, files in os.walk(root))
    check(observed == count, f"got {observed} entries instead of {count}")
    for name, kind, mode, mtime, value in rows(count):
        path = root / name
        info = path.lstat()
        if kind == "dir":
            check(stat.S_ISDIR(info.st_mode), f"folder {name}")
        elif kind == "link":
            check(stat.S_ISLNK(info.st_mode) and os.readlink(path) == value, f"link {name}")
            # Link mode and link times are not portable extraction attributes.
            continue
        else:
            check(stat.S_ISREG(info.st_mode) and path.read_bytes() == value, f"file {name}")
        check(info.st_mtime_ns == mtime * 1_000_000_000, f"modified time {name}")
        check(stat.S_IMODE(info.st_mode) == mode, f"mode {name}")


def scratch_bytes(pid, scratch):
    """Linux-only lower bound, sampled from this child's private files."""
    folder = Path(f"/proc/{pid}/fd")
    seen = set()
    size = 0
    try:
        for fd in folder.iterdir():
            try:
                if not os.readlink(fd).startswith(str(scratch) + os.sep):
                    continue
                info = fd.stat()
                key = info.st_dev, info.st_ino
                if stat.S_ISREG(info.st_mode) and key not in seen:
                    size += info.st_size
                    seen.add(key)
            except FileNotFoundError:
                continue
    except (FileNotFoundError, PermissionError):
        # The directory may disappear or be inaccessible while exec or exit
        # is in progress. Never count an unavailable sample as zero bytes.
        return None
    return size


def launch(binary, name, root):
    scratch = root / (name + "-temporary")
    scratch.mkdir(mode=0o700)
    path = root / (name + ".tar")
    env = dict(os.environ, TMPDIR=str(scratch), LC_ALL="C", COPYFILE_DISABLE="1")
    sample = sys.platform == "linux"
    peak = None
    missing = 0
    started = time.monotonic_ns()
    with subprocess.Popen([binary, "create", path.name, "data"], cwd=root,
                          stdout=subprocess.DEVNULL, env=env) as command:
        while True:
            pid, status, usage = os.wait4(command.pid, os.WNOHANG if sample else 0)
            if pid:
                elapsed = time.monotonic_ns() - started
                command.returncode = os.waitstatus_to_exitcode(status)
                check(command.returncode == 0, f"{name} exited with {command.returncode}")
                break
            current = scratch_bytes(command.pid, scratch)
            if current is None:
                missing += 1
            else:
                peak = max(peak or 0, current)
            time.sleep(0.01)
    remaining = [entry for entry in scratch.rglob("*")
                 if entry.is_file() or entry.is_symlink() or entry.name.startswith("session-")]
    check(not remaining, f"{name} left {len(remaining)} scratch items")
    return dict(wall_ns=elapsed, user_s=usage.ru_utime, system_s=usage.ru_stime,
                rss_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
                scratch_sample_bytes=peak, scratch_unavailable=missing if sample else None,
                scratch_items_left=len(remaining), archive_bytes=path.stat().st_size)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--entries", type=int, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    check(2 <= args.entries <= 1_000_000, "choose 2 to 1,000,000 entries")
    check(not args.output.exists(), "choose a fresh result path")
    tools = [shutil.which("gtar") or shutil.which("tar"),
             shutil.which("bsdtar") or ("/usr/bin/tar" if sys.platform == "darwin" else None)]
    check(all(tools), "GNU tar and bsdtar are required")
    versions = [subprocess.check_output([tool, "--version"], text=True).splitlines()[0] for tool in tools]
    check("GNU tar" in versions[0] and "bsdtar" in versions[1], "wrong independent readers")
    report = dict(entries=args.entries, system=platform.system(), cpu=platform.machine(),
                  readers=[platform.python_version(), *versions])
    with tempfile.TemporaryDirectory(dir=args.root) as scratch:
        root = Path(scratch).resolve()
        report.update(generate(root, args.entries))
        print("input", report["counts"], flush=True)
        if args.before:
            report["before"] = launch(args.before.resolve(), "previous", root)
            print("previous", report["before"], flush=True)
        report["current"] = launch(args.cli.resolve(), "current", root)
        print("current", report["current"], flush=True)
        path = root / "current.tar"
        if args.before:
            check(filecmp.cmp(root / "previous.tar", path, shallow=False), "TAR bytes changed")
            report["identical"] = True
        python_check(path, args.entries)
        print("Python checked every entry", flush=True)
        for tool, version in zip(tools, versions):
            with tempfile.TemporaryDirectory(dir=root) as work:
                subprocess.run([tool, "-xpf", path, "-C", work], check=True,
                               env=dict(os.environ, COPYFILE_DISABLE="1"))
                disk_check(Path(work), args.entries)
            print(version, "checked", flush=True)
        report["verified"] = True
    with args.output.open("x") as out:
        json.dump(report, out, indent=2)
        out.write("\n")


if __name__ == "__main__":
    main()
