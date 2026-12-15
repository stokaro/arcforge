"""Use ordinary ZIP files to test the desktop extraction choices."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import sys
from zipfile import ZipFile, ZipInfo

ARCHIVE_TIME = 1768473000
OLDER = ARCHIVE_TIME - 86400
NEWER = ARCHIVE_TIME + 86400
ARCHIVE_NAME = "Extraction choices.zip"
MEMBERS = {
    "Reports/Older.txt": b"archive replaces the older report\n",
    "Reports/Newer.txt": b"archive version of the newer report\n",
    "Cover.txt": b"only Extract All writes this file\n",
}
EXISTING = {
    "Reports/Older.txt": (b"the preexisting older report\n", OLDER),
    "Reports/Newer.txt": (b"the preexisting newer report\n", NEWER),
    "Reports/Keep.txt": (b"an unrelated preexisting file\n", OLDER),
}
# The UI chooses these independently. The verifier derives the complete
# destination for each choice, including the files it must leave alone.
CASES = {
    "all-here-ask": ("all", "here", "ask", "merge", False),
    "selected-here-newer": ("selected", "here", "newer", "merge", False),
    "all-destination-replace": ("all", "destination", "replace", "merge", False),
    "selected-destination-both": ("selected", "destination", "both", "merge", False),
    "selected-destination-skip": ("selected", "destination", "skip", "merge", False),
    "all-here-folder-ask": ("all", "here", "ask", "ask", False),
    "all-destination-folder-both": ("all", "destination", "ask", "both", False),
    "all-destination-folder-skip": ("all", "destination", "ask", "skip", False),
    "selected-destination-metadata": ("selected", "destination", "both", "merge", True),
}


def paths(directory, location):
    source = directory / "Source"
    return source / ARCHIVE_NAME, source if location == "here" else directory / "Destination"


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def prepare(directory, case):
    scope, location, file_policy, folder_policy, metadata = CASES[case]
    archive, destination = paths(directory, location)
    archive.parent.mkdir(parents=True)
    (destination / "Reports").mkdir(parents=True)
    with ZipFile(archive, "x") as output:
        for name, content in {"Reports/": b"", **MEMBERS}.items():
            info = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            info.create_system = 3
            info.extra = struct.pack("<HHBI", 0x5455, 5, 1, ARCHIVE_TIME)
            info.external_attr = (0o40750 if info.is_dir() else 0o100640) << 16
            if info.is_dir():
                info.external_attr |= 0x10
            output.writestr(info, content)
    for name, (content, mtime) in EXISTING.items():
        existing = destination / name
        existing.write_bytes(content)
        os.utime(existing, (mtime, mtime))
    return {"archive_sha256": sha256(archive), "scope": scope, "location": location,
            "file_policy": file_policy, "folder_policy": folder_policy, "metadata": metadata}


def expected_outputs(scope, file_policy, folder_policy):
    duplicate = " 2" if sys.platform == "darwin" else " (2)"
    expected = {name: (content, mtime) for name, (content, mtime) in EXISTING.items()}
    written = {}
    if scope == "all":
        written["Cover.txt"] = MEMBERS["Cover.txt"]
    if folder_policy == "both":
        written.update({name.replace("Reports/", f"Reports{duplicate}/", 1): content
                        for name, content in MEMBERS.items() if name.startswith("Reports/")})
    elif folder_policy == "ask":
        # The review merges the existing folder. The same review must still
        # let the user make the two independent file decisions.
        written["Reports/Older.txt"] = MEMBERS["Reports/Older.txt"]
        written[f"Reports/Newer{duplicate}.txt"] = MEMBERS["Reports/Newer.txt"]
    elif folder_policy != "skip":
        older, newer = "Reports/Older.txt", "Reports/Newer.txt"
        if file_policy in {"ask", "replace", "newer"}:
            written[older] = MEMBERS[older]
        if file_policy == "replace":
            written[newer] = MEMBERS[newer]
        if file_policy in {"ask", "both"}:
            written[f"Reports/Newer{duplicate}.txt"] = MEMBERS[newer]
        if file_policy == "both":
            written[f"Reports/Older{duplicate}.txt"] = MEMBERS[older]
    return {name: record for name, record in expected.items() if name not in written}, written


def verify(directory, case, source_hash, canceled_review=False):
    scope, location, file_policy, folder_policy, metadata = CASES[case]
    archive, destination = paths(directory, location)
    assert sha256(archive) == source_hash, "Extraction modified the source ZIP."
    retained, written = expected_outputs(scope, file_policy, folder_policy)
    if canceled_review:
        retained, written = EXISTING, {}
    actual = {file.relative_to(destination).as_posix() for file in destination.rglob("*")
              if file.is_file() and file != archive}
    assert actual == set(retained) | set(written), (case, sorted(actual), sorted(set(retained) | set(written)))
    for name, (content, mtime) in retained.items():
        path = destination / name
        assert path.read_bytes() == content and int(path.stat().st_mtime) == mtime, name
    for name, content in written.items():
        path = destination / name
        assert path.read_bytes() == content, name
        assert (int(path.stat().st_mtime) == ARCHIVE_TIME) == metadata, name
        if metadata and os.name == "posix":
            assert stat.S_IMODE(path.stat().st_mode) == 0o640, name
    return {"source_bytes_unchanged": True, "outputs": sorted(written), "untouched": sorted(retained),
            "canceled_review": canceled_review, "restored_times": metadata and not canceled_review,
            "restored_file_modes": metadata and not canceled_review and os.name == "posix"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("prepare", "verify", "verify-canceled-review"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("case", choices=CASES)
    parser.add_argument("source_sha256", nargs="?")
    args = parser.parse_args()
    if args.command == "prepare":
        result = prepare(args.directory, args.case)
    else:
        if args.source_sha256 is None:
            parser.error("Verification requires the pre-extraction SHA-256.")
        result = verify(args.directory, args.case, args.source_sha256, args.command == "verify-canceled-review")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
