"""Independent filesystem checks for CLI extraction on each native target."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import stat
import struct
import subprocess
import tarfile
import tempfile
import zipfile


BASE = 1_700_000_000
DATA = b"reviewed text\n" * 23
FILE = "Project/Notes/day.txt"
LINK = "Project/Notes/latest"
# The file is read-only. Special bits must not survive, and group write only
# where the exact modes are asked for.
ROWS = (("Project/", 0o2770, None), ("Project/Notes/", 0o750, None),
        (FILE, 0o4640, DATA), (LINK, 0o777, b"day.txt"))


UMASK = os.umask(0o022)
os.umask(UMASK)


def require(result, message):
    if not result:
        raise ValueError(message)


def make(path):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as out:
            for index, (name, mode, data) in enumerate(ROWS):
                item = zipfile.ZipInfo(name)
                item.create_system = 3
                kind = stat.S_IFDIR if data is None else stat.S_IFLNK if name == LINK else stat.S_IFREG
                item.external_attr = (kind | mode) << 16
                if data is None:
                    item.external_attr |= 0x10
                item.extra = struct.pack("<HHBI", 0x5455, 5, 1, BASE + index)
                out.writestr(item, data or b"", compress_type=zipfile.ZIP_DEFLATED)
        return
    with tarfile.open(path, "x:gz" if path.suffix == ".gz" else "x", format=tarfile.PAX_FORMAT) as out:
        for index, (name, mode, data) in enumerate(ROWS):
            item = tarfile.TarInfo(name)
            item.mtime = BASE + index
            item.mode = mode
            if name == LINK:
                item.type = tarfile.SYMTYPE
                item.linkname = "day.txt"
            elif data is None:
                item.type = tarfile.DIRTYPE
            else:
                item.size = len(data)
            out.addfile(item, io.BytesIO(data) if item.size else None)


def run(cli, source, *args, fail=False, exact=True):
    options = ["--preserve-metadata"] if exact else []
    result = subprocess.run([cli, "extract", *options, "--json",
                             *args, "--", source], capture_output=True, timeout=60)
    if fail:
        require(result.returncode != 0, "an existing file should block the extraction")
        return json.loads(result.stderr)["data"]["error"]
    require(result.returncode == 0, f"extract {source.name}: {result.stderr[:512]!r}")
    return json.loads(result.stdout)["data"]["report"]


def check(cli, source, root):
    make(source)
    digest = hashlib.sha256(source.read_bytes()).digest()
    output = root / "new"
    report = run(cli, source, "-o", output)
    require(report["metadata"]["modification_times_restored"] == 3, "wrong timestamp count")
    for index, (name, mode, data) in enumerate(ROWS[:-1]):
        item = output / name
        info = item.lstat()
        if data is None:
            require(stat.S_ISDIR(info.st_mode), f"missing folder {name}")
        else:
            require(stat.S_ISREG(info.st_mode) and item.read_bytes() == data, f"wrong data in {name}")
        require(info.st_mtime_ns == (BASE + index) * 1_000_000_000, f"wrong UTC time for {name}")
        if os.name == "posix":
            require(stat.S_IMODE(info.st_mode) == mode & 0o777, f"wrong mode for {name}")
    link = output / LINK
    if link.is_symlink():
        require(os.readlink(link) == "day.txt" and link.read_bytes() == DATA, "wrong link")
        link_result = "restored"
    else:
        require(os.name == "nt" and not os.path.lexists(link)
                and any(skip["reason"] == "link_not_created" for skip in report["skipped"]),
                "missing link without a recorded system refusal")
        link_result = "Windows refused link creation, reported as skipped"

    # Without an option, as other programs do it: the times of the archive, and
    # its modes without what the umask takes away.
    usual = root / "usual"
    run(cli, source, "-o", usual, exact=False)
    for index, (name, mode, data) in enumerate(ROWS[:-1]):
        info = (usual / name).lstat()
        if os.name == "posix":
            require(stat.S_IMODE(info.st_mode) == mode & 0o777 & ~UMASK, f"wrong usual mode for {name}")
        # Windows gives a folder the time of the extraction.
        if data is not None or os.name == "posix":
            require(info.st_mtime_ns == (BASE + index) * 1_000_000_000, f"wrong usual time for {name}")

    into = root / "existing"
    kept = into / FILE
    kept.parent.mkdir(parents=True)
    kept.write_bytes(b"keep this")
    os.utime(kept, (BASE - 39, BASE - 39))
    previous = kept.stat()
    folder_mode = stat.S_IMODE(kept.parent.stat().st_mode)
    error = run(cli, source, "--into", into, fail=True)
    require(error["kind"] == "output_conflicts" and error["detail"]["paths"] == [FILE],
            f"wrong conflict {error}")
    require(not os.path.lexists(into / LINK), "a blocked operation wrote another entry")
    require(kept.read_bytes() == b"keep this", "a blocked operation replaced a file")
    run(cli, source, "--into", into, "--if-exists", "skip")
    require(kept.read_bytes() == b"keep this" and kept.stat().st_mtime_ns == previous.st_mtime_ns
            and kept.stat().st_mode == previous.st_mode, "a skipped file changed")
    require(stat.S_IMODE(kept.parent.stat().st_mode) == folder_mode, "a merged folder changed mode")
    require(hashlib.sha256(source.read_bytes()).digest() == digest, "the input changed")
    return {"archive": source.name, "times_checked": 3, "modes_checked": 3 if os.name == "posix" else 0,
            "link": link_result, "collision": "blocked", "skipped_file": "preserved"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    args = parser.parse_args()
    for extension in ("tar", "tar.gz", "zip"):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            print(json.dumps(check(args.cli.resolve(), folder / ("notes." + extension), folder)))


if __name__ == "__main__":
    main()
