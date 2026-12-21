"""Exercise the ZIP64 count boundary with a serial CLI and an ordered CLI.

Use an empty temporary directory on a volume with at least 65,540 free inodes.
The root contains one directory, 65,536 files and no input archives.
"""
import argparse
import filecmp
import json
import os
from pathlib import Path
import platform
import stat
import struct
import subprocess
import tempfile
import zipfile


COUNT = 65536
WHEN = 1_700_000_000


def check(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def contents(i):
    if i % 1024 == 0:
        return b""
    return i.to_bytes(4, "little") + b"count crossing\n" * (i % 23)


def create(program, path, threads, classic=False):
    scratch = path.parent / "scratch"
    env = dict(os.environ, TMPDIR=str(scratch), TZ="UTC", COPYFILE_DISABLE="1",
               ARCFORGE_ZIP_THREADS=str(threads))
    result = subprocess.run([program, "create", path.name, "tree", "--size",
                             "classic" if classic else "auto"], cwd=path.parent, env=env,
                            stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if classic:
        check(result.returncode != 0 and not path.exists(), "classic published a ZIP64 archive")
        check("zip64" in result.stderr.lower() or "classic" in result.stderr.lower(), result.stderr)
    else:
        check(result.returncode == 0, result.stderr)
    # Session cleanup can retain one empty, per-user recovery root.
    items = list(scratch.rglob("*"))
    for item in items:
        check(item == scratch / f"arcforge-{os.geteuid()}" and item.is_dir()
              and not item.is_symlink(), f"unexpected scratch item {item.name}")


def verify(path):
    # Check count fields directly, independently of zipfile's ZIP64 fallback.
    with path.open("rb") as f:
        f.seek(-42, os.SEEK_END)
        locator = f.read(20)
        check(locator[:4] == b"PK\x06\x07", "missing ZIP64 locator")
        f.seek(struct.unpack_from("<Q", locator, 8)[0])
        end = f.read(56)
        check(end[:4] == b"PK\x06\x06", "missing ZIP64 end record")
        counts = struct.unpack_from("<QQ", end, 24)
        check(counts == (COUNT + 1, COUNT + 1), counts)
    methods = {}
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        check(len(entries) == COUNT + 1, "wrong entry count")
        check(entries[0].filename == "tree/" and entries[0].is_dir(), entries[0])
        for i, member in enumerate(entries[1:]):
            check(member.filename == f"tree/{i:05}.txt", member.filename)
            check(member.date_time == (2023, 11, 14, 22, 13, 20), member.date_time)
            check(stat.S_IMODE(member.external_attr >> 16) == 0o640, member.external_attr)
            check(archive.read(member) == contents(i), member.filename)
            method = member.compress_type
            methods[method] = methods.get(method, 0) + 1
        check(methods.get(zipfile.ZIP_DEFLATED, 0) >= COUNT - 64, methods)
    subprocess.run(["unzip", "-tqq", path], check=True)
    return methods


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "before", "cli"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.root) as directory:
        root = Path(directory).resolve()
        src = root / "tree"
        src.mkdir()
        (root / "scratch").mkdir(mode=0o700)
        for i in range(COUNT):
            p = src / f"{i:05}.txt"
            p.write_bytes(contents(i))
            p.chmod(0o640)
            os.utime(p, (WHEN, WHEN))
        os.utime(src, (WHEN, WHEN))
        original = root / "old.zip"
        current = root / "current.zip"
        create(args.before.resolve(), original, 1)
        create(args.cli.resolve(), current, 8)
        check(filecmp.cmp(original, current, shallow=False), "serial and parallel bytes differ")
        methods = verify(current)
        create(args.cli.resolve(), root / "classic.zip", 8, classic=True)
        check({p.name for p in root.iterdir()} == {"tree", "scratch", "old.zip", "current.zip"},
              "extra staging files")
        report = {"os": platform.system(), "machine": platform.machine(), "files": COUNT,
                  "zip64_entries": COUNT + 1, "bytes": current.stat().st_size,
                  "file_methods": methods, "identical": True, "classic_refused": True,
                  "python_zipfile": True, "unzip_test": True, "staging_files_left": 0}
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
