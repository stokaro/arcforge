"""Shared fixture and log check for the three native Activity replays.

Prepare once per host. Only Test Archive reads the large streams. The
replay never extracts them or needs a password, a user file or a delay in
the application. Each appearance has its own empty portable home.
"""

import argparse
import json
import os
from pathlib import Path
from zipfile import ZIP_BZIP2, ZipFile, ZipInfo

CANARY = "ArcForge synthetic activity marker 833"


def make_archive(path, parts=128):
    # A repeated short block keeps the on-disk fixture small. BZIP2 takes
    # long enough to verify even on a release build with a fast disk.
    block = bytes(range(256)) * (64 * 1024)
    date = (2026, 1, 15, 10, 30, 0)
    with ZipFile(path, "x") as archive:
        archive.comment = CANARY.encode()
        archive.writestr(ZipInfo("Notes.txt", date), CANARY + "\n")
        for number in range(1, parts + 1):
            entry = ZipInfo(f"Survey/Pass {number:03}.bin", date)
            archive.writestr(entry, block, compress_type=ZIP_BZIP2, compresslevel=1)


def verify(archive, log):
    lines = log.read_text(encoding="utf-8").splitlines()
    if len(lines) != 1:
        raise ValueError("Expected one new activity record")
    entry = json.loads(lines[0])
    # Allowlist the entire record, including the native source. A check for
    # the marker alone would miss unrelated file names or unexpected reports.
    if not isinstance(entry, dict):
        raise ValueError("Malformed activity record")
    started, finished = entry.get("started"), entry.get("finished")
    if type(started) is not int or type(finished) is not int or not 0 < started <= finished:
        raise ValueError("Unexpected activity timestamps")
    path = str(archive)
    if os.name == "nt":
        source = {"encoding": "windows-wide-le-hex", "value": path.encode("utf-16le").hex()}
    else:
        source = {"encoding": "unix-bytes-hex", "value": os.fsencode(path).hex()}
    if CANARY in lines[0] or entry != {
        "version": 1, "kind": "test", "outcome": "canceled", "source": source,
        "started": started, "finished": finished,
        "summary": f"The test of “{archive.name}” was canceled.",
    }:
        raise ValueError("Expected only the canceled test, its source, times and summary")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ("make", "verify"):
        command = commands.add_parser(action)
        command.add_argument("archive", type=Path)
        if action == "verify":
            command.add_argument("log", type=Path)
    args = parser.parse_args()
    if args.action == "make":
        make_archive(args.archive)
    else:
        verify(args.archive, args.log)
