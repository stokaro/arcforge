#!/usr/bin/env python3
"""Verify newly created ZIPs with Python's independent ZIP reader."""

import argparse
import hashlib
import json
import os
import stat
import struct
import subprocess
import zipfile
from pathlib import Path

CLASSIC_ENTRY_BYTES = (1 << 32) - 2
LARGE_ENTRY_BYTES = (1 << 32) + 17
ZIP64_ENTRY_COUNT = 1 << 16


def create(cli, destination, inputs=(), *, options=(), expected=0):
    process = subprocess.run(
        [cli, "create", "--json", "--output", destination, *options, "--", *inputs],
        capture_output=True,
        timeout=300,
        check=False,
    )
    if process.returncode != expected:
        raise RuntimeError(
            f"create exited {process.returncode}, expected {expected}\n"
            f"{process.stderr.decode(errors='replace')}"
        )
    if expected:
        assert not process.stdout
        return json.loads(process.stderr)["data"]["error"]
    assert not process.stderr
    return json.loads(process.stdout)["data"]


def verify_small(cli, directory):
    source = directory / "input folder"
    source.mkdir()
    content = source / "café.txt"
    content.write_bytes(b"ArcForge ZIP creation\n")
    if os.name != "nt":
        content.chmod(0o640)
    os.utime(content, (1_700_000_000, 1_700_000_000))
    (source / "empty").mkdir()
    destination = directory / "new.zip"

    options = ("--compression", "stored", "--size", "classic")
    preview = create(cli, destination, [source], options=(*options, "--dry-run"))
    assert preview["summary"]["added"] == 3
    assert not destination.exists()
    report = create(cli, destination, [source], options=options)["report"]
    assert report["format"] == "zip" and report["files"] == 1 and report["folders"] == 2
    with zipfile.ZipFile(destination) as result:
        assert result.testzip() is None
        assert result.namelist() == ["input folder/", "input folder/café.txt", "input folder/empty/"]
        entry = result.getinfo("input folder/café.txt")
        assert entry.compress_type == zipfile.ZIP_STORED
        if os.name != "nt":
            assert stat.S_IMODE(entry.external_attr >> 16) == 0o640
        assert b"UT\x05\x00\x01" + struct.pack("<I", 1_700_000_000) in entry.extra
        assert result.read(entry) == b"ArcForge ZIP creation\n"
        assert result.getinfo("input folder/empty/").is_dir()

    original = destination.read_bytes()
    failure = create(cli, destination, [source], options=options, expected=4)
    assert failure["kind"] == "destination_exists"
    assert destination.read_bytes() == original
    assert content.read_bytes() == b"ArcForge ZIP creation\n"
    empty = directory / "empty.zip"
    assert create(cli, empty)["report"]["files"] == 0
    with zipfile.ZipFile(empty) as result:
        assert result.namelist() == []


def verify_large_entry(cli, directory, size, expected_format):
    source = directory / f"{expected_format}-large.bin"
    with source.open("xb") as stream:
        stream.truncate(size)
    assert source.stat().st_blocks * 512 < size // 16, "sparse input is required"
    destination = directory / f"{expected_format}-large.zip"
    options = (
        "--compression", "deflate", "--level", "1",
        "--max-entry-bytes", str(size),
        "--max-total-bytes", str(size),
        "--time-limit-seconds", "240",
    )
    assert create(cli, destination, [source], options=options)["report"]["format"] == expected_format
    with zipfile.ZipFile(destination) as result:
        entry = result.getinfo(source.name)
        assert entry.file_size == size
        assert entry.compress_size < size // 16
        expected_hash = hashlib.sha256()
        actual_hash = hashlib.sha256()
        bytes_read = 0
        zeroes = bytes(1024 * 1024)
        with result.open(entry) as stream:
            while chunk := stream.read(len(zeroes)):
                actual_hash.update(chunk)
                expected_hash.update(zeroes[:len(chunk)])
                bytes_read += len(chunk)
        assert bytes_read == size and actual_hash.digest() == expected_hash.digest()
    assert source.stat().st_size == size
    return {"logical_bytes": size, "compressed_archive_bytes": destination.stat().st_size,
            "sha256": actual_hash.hexdigest()}


def verify_entry_count(cli, directory):
    inputs = directory / "many"
    inputs.mkdir()
    for index in range(ZIP64_ENTRY_COUNT):
        (inputs / f"item-{index:05}.txt").touch(exist_ok=False)
    destination = directory / "many.zip"
    options = ("--compression", "stored", "--time-limit-seconds", "240")
    failure = create(cli, destination, [inputs], options=(*options, "--size", "classic"), expected=4)
    assert failure["kind"] == "limit_exceeded"
    assert not destination.exists()
    report = create(cli, destination, [inputs], options=options)["report"]
    assert report["format"] == "zip64" and report["files"] == ZIP64_ENTRY_COUNT
    with zipfile.ZipFile(destination) as result:
        assert len(result.infolist()) == ZIP64_ENTRY_COUNT + 1
        assert result.getinfo("many/").is_dir()
        assert result.read("many/item-00000.txt") == b""
        assert result.read(f"many/item-{ZIP64_ENTRY_COUNT - 1:05}.txt") == b""
        assert result.testzip() is None
    return {"files": ZIP64_ENTRY_COUNT, "entries": ZIP64_ENTRY_COUNT + 1,
            "archive_bytes": destination.stat().st_size}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True, help="new evidence directory")
    parser.add_argument("--large-entry", action="store_true", help="run sparse inputs on both sides of the 4 GiB boundary")
    parser.add_argument("--entry-count", action="store_true", help="run the 65,536-file input case")
    args = parser.parse_args()
    if args.large_entry and os.name == "nt":
        parser.error("--large-entry requires a verified sparse-file fixture on this platform")
    cli = args.cli.resolve(strict=True)
    directory = args.directory.absolute()
    directory.mkdir()
    verify_small(cli, directory)
    evidence = {"classic": "verified"}
    if args.large_entry:
        evidence["classic_boundary_entry"] = verify_large_entry(
            cli, directory, CLASSIC_ENTRY_BYTES, "zip"
        )
        evidence["zip64_entry"] = verify_large_entry(
            cli, directory, LARGE_ENTRY_BYTES, "zip64"
        )
    if args.entry_count:
        evidence["zip64_count"] = verify_entry_count(cli, directory)
    text = json.dumps(evidence, indent=2) + "\n"
    (directory / "evidence.json").write_text(text, encoding="utf-8")
    print(text, end="")


if __name__ == "__main__":
    main()
