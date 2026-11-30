#!/usr/bin/env python3
"""Verify ZIP creation and ZIP64 rewrites with Python's independent ZIP reader."""

import argparse
import hashlib
import json
import os
import stat
import struct
import subprocess
import zipfile
import zlib
from pathlib import Path

CLASSIC_ENTRY_BYTES = (1 << 32) - 2
LARGE_ENTRY_BYTES = (1 << 32) + 17
ZIP64_ENTRY_COUNT = 1 << 16


def create(cli, destination, inputs=(), *, options=(), expected=0, separate=False):
    destination_option = "--separate-into" if separate else "--output"
    process = subprocess.run(
        [cli, "create", "--json", destination_option, destination, *options, "--", *inputs],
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


def edit(cli, command, source, *options, inputs=(), expected=0):
    args = [cli, command, source, "--json", *options]
    if inputs:
        args += ["--", *inputs]
    process = subprocess.run(args, capture_output=True, timeout=300, check=False)
    if process.returncode != expected:
        raise RuntimeError(
            f"{command} exited {process.returncode}, expected {expected}\n"
            f"{process.stderr.decode(errors='replace')}"
        )
    if expected:
        assert not process.stdout
        return json.loads(process.stderr)["data"]["error"]
    assert not process.stderr
    return json.loads(process.stdout)["data"]


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def read_large(archive, name, size):
    digest = hashlib.sha256()
    bytes_read = 0
    with zipfile.ZipFile(archive) as result:
        entry = result.getinfo(name)
        assert entry.file_size == size
        assert entry.compress_size < size // 16
        with result.open(entry) as stream:
            while chunk := stream.read(1024 * 1024):
                digest.update(chunk)
                bytes_read += len(chunk)
    assert bytes_read == size
    return digest.hexdigest()


def verify_large_rewrite(cli, archive, source, size, initial_digest):
    original = sha256_file(archive)
    copy = archive.with_name("renamed-zip64.zip")
    args = ("--entry", "0", "--name", "renamed.bin", "--output", copy)
    failure = edit(cli, "rename", archive, *args, expected=4)
    assert failure["kind"] == "limit_exceeded" and not copy.exists()
    limits = (
        "--max-entry-bytes", str(size),
        "--max-total-bytes", str(size),
        "--time-limit-seconds", "240",
    )
    report = edit(cli, "rename", archive, *args, *limits)
    assert report["entries_renamed"] == 1 and report["retained_crc32_verified"]
    assert sha256_file(archive) == original
    assert read_large(copy, "renamed.bin", size) == initial_digest

    # Replace the large entry with different bytes and publish in place.
    with source.open("r+b") as stream:
        stream.seek(-1, os.SEEK_END)
        stream.write(b"\xa5")
    replacement_digest = sha256_file(source)
    report = edit(cli, "update", archive, "--in-place", *limits, inputs=[source])["report"]
    assert report["publication"] == "replace_source" and report["files_replaced"] == 1
    assert report["retained_crc32_verified"]
    assert replacement_digest != initial_digest
    assert read_large(archive, source.name, size) == replacement_digest
    assert sha256_file(source) == replacement_digest
    return {"save_as_sha256": initial_digest, "in_place_and_input_sha256": replacement_digest}


def has_zip64_footer(path):
    with path.open("rb") as stream:
        stream.seek(-42, os.SEEK_END)
        return stream.read(4) == b"PK\x06\x07"


def verify_zip64_rewrite_count(cli, directory):
    # One archive with entries from an independent writer, without 65,536
    # filesystem inputs. This case also runs in the native Windows jobs.
    source = directory / "count-source.zip"
    with zipfile.ZipFile(source, "x", strict_timestamps=True) as archive:
        retained = zipfile.ZipInfo("a.txt", (2023, 11, 14, 12, 0, 0))
        retained.comment = b"raw comment \x82"
        retained.extra = b"UT\x05\x00\x01" + struct.pack("<I", 1_700_000_000)
        archive.writestr(retained, b"retained data")
        for index in range(ZIP64_ENTRY_COUNT - 1):
            archive.writestr(f"item-{index:05}.txt", b"")
    assert has_zip64_footer(source)
    original = sha256_file(source)
    copy = directory / "count-copy.zip"
    report = edit(cli, "delete", source, "--entry", str(ZIP64_ENTRY_COUNT - 1), "--output", copy)
    assert report["entries_removed"] == 1 and report["retained_crc32_verified"]
    assert report["entries_retained"] == ZIP64_ENTRY_COUNT - 1
    assert has_zip64_footer(copy)
    with zipfile.ZipFile(copy) as result:
        assert len(result.infolist()) == ZIP64_ENTRY_COUNT - 1
        entry = result.getinfo(retained.filename)
        assert entry.comment == retained.comment
        assert entry.extra == retained.extra
        assert entry.date_time == retained.date_time
        assert result.read(entry) == b"retained data"
        assert result.testzip() is None
    report = edit(cli, "delete", copy, "--entry", str(ZIP64_ENTRY_COUNT - 2), "--in-place")
    assert report["publication"] == "replace_source" and report["retained_crc32_verified"]
    assert not has_zip64_footer(copy)
    with zipfile.ZipFile(copy) as result:
        assert len(result.infolist()) == ZIP64_ENTRY_COUNT - 2
        assert result.read(retained.filename) == b"retained data"
        assert result.testzip() is None
    assert sha256_file(source) == original
    return {
        "source_entries": ZIP64_ENTRY_COUNT,
        "zip64_save_as_entries": ZIP64_ENTRY_COUNT - 1,
        "classic_in_place_entries": ZIP64_ENTRY_COUNT - 2,
        "raw_comment_and_extra": "verified",
    }


def verify_zip64_interop(cli, directory):
    data = b"retained payload"
    name = b"original"
    crc = zlib.crc32(data)
    size = len(data)
    for signed in (False, True):
        entry = struct.pack(
            "<4s5H3I2H", b"PK\x03\x04", 45, 8, 0, 0, 33, 0, 0, 0, len(name), 0
        ) + name + data
        descriptor = (b"PK\x07\x08" if signed else b"") + struct.pack("<IQQ", crc, size, size)
        extra = struct.pack("<HHQQ", 1, 16, size, size)
        central = struct.pack(
            "<4s6H3I5H2I", b"PK\x01\x02", 0x032D, 45, 8, 0, 0, 33, crc,
            0xFFFFFFFF, 0xFFFFFFFF, len(name), len(extra), 0, 0, 0, 0, 0,
        ) + name + extra
        footer = struct.pack(
            "<4s4H2IH", b"PK\x05\x06", 0, 0, 1, 1, len(central), len(entry + descriptor), 0
        )
        source = directory / f"descriptor-{signed}.zip"
        source.write_bytes(entry + descriptor + central + footer)
        with zipfile.ZipFile(source) as result:
            assert result.read(name.decode("ascii")) == data
        copy = directory / f"descriptor-{signed}-copy.zip"
        report = edit(cli, "rename", source, "--entry", "0", "--name", "renamed", "--output", copy)
        assert report["retained_crc32_verified"]
        with zipfile.ZipFile(copy) as result:
            assert result.read("renamed") == data and result.testzip() is None
        descriptor_start = 30 + len("renamed") + size
        assert copy.read_bytes()[descriptor_start:descriptor_start + len(descriptor)] == descriptor

    source = directory / "locator-comment.zip"
    comment = b"PK\x06\x07raw comment tail"
    retained = zipfile.ZipInfo("original")
    retained.comment = comment
    with zipfile.ZipFile(source, "x") as archive:
        archive.writestr(retained, data)
    written = source.read_bytes()
    end = len(written) - 22
    central_size, central_offset = struct.unpack_from("<2I", written, end + 12)
    zip64_end = struct.pack(
        "<4sQ2H2I4Q", b"PK\x06\x06", 44, 45, 45, 0, 0, 1, 1, central_size, central_offset
    )
    locator = struct.pack("<4sIQI", b"PK\x06\x07", 0, end, 1)
    source.write_bytes(written[:end] + zip64_end + locator + written[end:])
    with zipfile.ZipFile(source) as archive:
        assert archive.getinfo("original").comment == comment
    copy = directory / "locator-comment-copy.zip"
    report = edit(cli, "rename", source, "--entry", "0", "--name", "renamed", "--output", copy)
    assert report["retained_crc32_verified"] and has_zip64_footer(copy)
    with zipfile.ZipFile(copy) as archive:
        assert archive.getinfo("renamed").comment == comment
        assert archive.read("renamed") == data
    return {"signed_and_unsigned_wide_descriptors": "verified",
            "retained_locator_shaped_comment": "verified"}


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


def verify_separate(cli, directory):
    first = directory / "first"
    second = directory / "second"
    empty = directory / "Empty folder"
    destination = directory / "separate outputs"
    for folder in (first, second, empty, destination):
        folder.mkdir()
    one, two = first / "notes.txt", second / "notes.txt"
    one.write_bytes(b"first input\n")
    two.write_bytes(b"second input\n")
    inputs = (two, empty, one)
    names = ["Empty folder.zip", "notes.txt.zip", "notes.txt (2).zip"]
    preview = create(cli, destination, inputs, options=("--dry-run",), separate=True)
    assert preview["blocked"] is None
    assert [item["filename"] for item in preview["plan"]["archives"]] == names
    assert not list(destination.iterdir())

    collision = destination / names[-1]
    collision.write_bytes(b"existing output\n")
    failure = create(cli, destination, inputs, expected=4, separate=True)
    assert failure["kind"] == "destination_exists"
    assert list(destination.iterdir()) == [collision]
    assert collision.read_bytes() == b"existing output\n"
    collision.unlink()

    result = create(cli, destination, inputs, separate=True)
    assert result["skipped"] == 0 and result["destination_verified"]
    assert [Path(report["destination"]).name for report in result["archives"]] == names
    with zipfile.ZipFile(destination / names[0]) as archive:
        assert archive.namelist() == ["Empty folder/"]
        assert archive.getinfo("Empty folder/").is_dir()
    for name, content in zip(names[1:], (b"first input\n", b"second input\n")):
        with zipfile.ZipFile(destination / name) as archive:
            assert archive.namelist() == ["notes.txt"]
            assert archive.read("notes.txt") == content and archive.testzip() is None
    assert one.read_bytes() == b"first input\n" and two.read_bytes() == b"second input\n"
    assert empty.is_dir() and not list(empty.iterdir())
    return {"outputs": names, "late_name_preflight": "verified", "source_inputs": "unchanged"}


def verify_portable_cleanup(cli, directory):
    source = directory / "metadata-source.zip"
    destination = directory / "portable-copy.zip"
    retained = zipfile.ZipInfo("notes.txt", (2023, 11, 14, 12, 0, 0))
    retained.comment = b"raw comment \x82"
    retained.extra = b"UT\x05\x00\x01" + struct.pack("<I", 1_700_000_000)
    sidecar = struct.pack(">II16xHIII", 0x00051607, 0x00020000, 1, 2, 38, 4) + b"fork"
    with zipfile.ZipFile(source, "x") as archive:
        archive.comment = b"archive comment"
        archive.writestr(retained, b"document bytes")
        archive.writestr(".DS_Store", b"ordinary user file")
        archive.writestr("__MACOSX/", b"")
        archive.writestr("__MACOSX/._notes.txt", sidecar)
    original = source.read_bytes()
    plan = edit(cli, "portable-cleanup", source, "--dry-run")
    assert [entry["path"] for entry in plan["removals"]] == ["__MACOSX/", "__MACOSX/._notes.txt"]
    loss = plan["removals"][1]["metadata_loss"]
    assert loss == {"kind": "apple_double", "entry_ids": [2]}
    assert plan["retained_candidates"][0]["path"] == ".DS_Store"
    assert not destination.exists()
    report = edit(cli, "portable-cleanup", source, "--output", destination, "--expect-plan", plan["id"])
    assert report["report"]["entries_removed"] == 2
    with zipfile.ZipFile(destination) as archive:
        assert archive.namelist() == ["notes.txt", ".DS_Store"]
        assert archive.comment == b"archive comment"
        document = archive.getinfo("notes.txt")
        assert document.comment == retained.comment
        assert document.extra == retained.extra
        assert document.date_time == retained.date_time
        assert archive.read(document) == b"document bytes"
        assert archive.read(".DS_Store") == b"ordinary user file"
        assert archive.testzip() is None
    assert source.read_bytes() == original
    return {"verified_removals": 2, "raw_retained_metadata": "verified", "source_archive": "unchanged"}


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
    evidence = {"logical_bytes": size, "compressed_archive_bytes": destination.stat().st_size,
                "sha256": actual_hash.hexdigest()}
    if expected_format == "zip64":
        evidence["rewrite"] = verify_large_rewrite(
            cli, destination, source, size, actual_hash.hexdigest()
        )
    return evidence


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
    evidence = {
        "classic": "verified",
        "separate": verify_separate(cli, directory),
        "portable_cleanup": verify_portable_cleanup(cli, directory),
        "zip64_rewrite_count": verify_zip64_rewrite_count(cli, directory),
        "zip64_interop": verify_zip64_interop(cli, directory),
    }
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
