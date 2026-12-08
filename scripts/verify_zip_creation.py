#!/usr/bin/env python3
"""Verify ZIP creation and ZIP64 rewrites with Python's independent ZIP reader."""

import argparse
import hashlib
from itertools import takewhile
import json
import os
import platform
import shutil
import stat
import struct
import subprocess
import warnings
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


def edit(cli, command, source, *options, inputs=(), expected=0, empty_path=False,
         failure_key="error"):
    args = [cli, command, source, "--json", *options]
    if inputs:
        args += ["--", *inputs]
    env = {**os.environ, "PATH": ""} if empty_path else None
    process = subprocess.run(args, capture_output=True, timeout=300, check=False, env=env)
    if process.returncode != expected:
        raise RuntimeError(
            f"{command} exited {process.returncode}, expected {expected}\n"
            f"{process.stderr.decode(errors='replace')}"
        )
    if expected:
        assert not process.stdout
        return json.loads(process.stderr)["data"][failure_key]
    assert not process.stderr
    return json.loads(process.stdout)["data"]


def sha256_stream(stream):
    digest = hashlib.sha256()
    while chunk := stream.read(1024 * 1024):
        digest.update(chunk)
    return digest.hexdigest()


def sha256_file(path):
    with path.open("rb") as stream:
        return sha256_stream(stream)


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


def verify_wide_descriptor(path, name, data, descriptor, zip64_sizes):
    with zipfile.ZipFile(path) as archive, path.open("rb") as raw:
        assert archive.namelist() == [name]
        entry = archive.getinfo(name)
        assert archive.read(entry) == data and archive.testzip() is None
        raw.seek(entry.header_offset)
        local = raw.read(30)
        assert local[:4] == b"PK\x03\x04"
        assert struct.unpack_from("<H", local, 6)[0] & 8
        assert struct.unpack_from("<3I", local, 14) == (0, 0, 0)
        name_len, extra_len = struct.unpack_from("<2H", local, 26)
        assert raw.read(name_len) == name.encode("ascii")
        assert all(field != 1 for field, _ in zip_extra_fields(raw.read(extra_len)))
        raw.seek(entry.compress_size, os.SEEK_CUR)
        assert raw.read(len(descriptor)) == descriptor
        assert raw.tell() == archive.start_dir
        central = raw.read(46)
        assert central[:4] == b"PK\x01\x02"
        assert struct.unpack_from("<H", central, 6)[0] >= 45
        assert struct.unpack_from("<H", central, 8)[0] & 8
        assert struct.unpack_from("<3I", central, 16) == (entry.CRC, 0xFFFFFFFF, 0xFFFFFFFF)
        name_len, extra_len = struct.unpack_from("<2H", central, 28)
        assert raw.read(name_len) == name.encode("ascii")
        assert [value for field, value in zip_extra_fields(raw.read(extra_len)) if field == 1] == [
            zip64_sizes
        ]


def verify_small_replacement(path, name, data):
    with zipfile.ZipFile(path) as archive, path.open("rb") as raw:
        assert archive.namelist() == [name]
        entry = archive.getinfo(name)
        assert archive.read(entry) == data and archive.testzip() is None
        assert entry.header_offset == 0
        sizes = (entry.CRC, entry.compress_size, len(data))
        raw.seek(entry.header_offset)
        local = raw.read(30)
        assert local[:4] == b"PK\x03\x04"
        assert struct.unpack_from("<H", local, 6)[0] & 8 == 0
        assert struct.unpack_from("<3I", local, 14) == sizes
        name_len, extra_len = struct.unpack_from("<2H", local, 26)
        assert raw.read(name_len) == name.encode("ascii")
        assert all(field != 1 for field, _ in zip_extra_fields(raw.read(extra_len)))
        assert raw.tell() + entry.compress_size == archive.start_dir
        raw.seek(archive.start_dir)
        central = raw.read(46)
        assert central[:4] == b"PK\x01\x02"
        assert struct.unpack_from("<H", central, 8)[0] & 8 == 0
        assert struct.unpack_from("<3I", central, 16) == sizes
        assert struct.unpack_from("<I", central, 42)[0] == 0
        name_len, extra_len = struct.unpack_from("<2H", central, 28)
        assert raw.read(name_len) == name.encode("ascii")
        assert all(field != 1 for field, _ in zip_extra_fields(raw.read(extra_len)))


def verify_raw_export(cli, directory):
    case = directory / "raw-export"
    case.mkdir()
    source = case / "duplicate.zip"
    name = "duplicate.bin"
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", message=r"Duplicate name:", category=UserWarning)
        with zipfile.ZipFile(source, "x", compression=zipfile.ZIP_DEFLATED) as fixture:
            fixture.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), b"\xff\x00first\r\n")
            fixture.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)),
                             b"\x80\x00second\r\n", compress_type=zipfile.ZIP_DEFLATED)
    original = sha256_file(source)
    with zipfile.ZipFile(source) as fixture:
        members = fixture.infolist()
        assert [(member.filename, member.compress_type) for member in members] == [
            (name, zipfile.ZIP_STORED), (name, zipfile.ZIP_DEFLATED),
        ]
        expected = [fixture.read(member) for member in members]
    inventory = json.loads(subprocess.check_output(
        [cli, "inventory", source], env={**os.environ, "PATH": ""}, timeout=15,
    ))
    assert inventory["schema"] == "arcforge.archive-inventory" and inventory["version"] == 1
    view = inventory["view_revision"]
    assert isinstance(view, str) and len(view) == 64
    assert [(entry["id"], entry["name"]["display"]) for entry in inventory["entries"]] == [
        (0, name), (1, name),
    ]

    exports = []
    for entry_id, expected_bytes in enumerate(expected):
        output = case / f"export-{entry_id}.bin"
        report = edit(cli, "export-entry", source, "--entry", str(entry_id),
                      "--view-revision", view, "--output", output, empty_path=True)
        assert report["entry_id"] == entry_id and report["view_revision"] == view
        assert report["bytes_written"] == len(expected_bytes) and report["crc32_verified"] is True
        assert output.read_bytes() == expected_bytes
        exports.append({"entry_id": entry_id, "bytes": len(expected_bytes),
                        "sha256": sha256_file(output), "crc32_verified": True})

    invalid = ("1" if view.startswith("0") else "0") + view[1:]
    stale_output = case / "stale.bin"
    stale = edit(cli, "export-entry", source, "--entry", "1", "--view-revision", invalid,
                 "--output", stale_output, expected=4, empty_path=True)
    assert stale["kind"] == "source_changed" and not stale_output.exists()
    occupied = case / "export-0.bin"
    rejected = edit(cli, "export-entry", source, "--entry", "1", "--view-revision", view,
                    "--output", occupied, expected=4, empty_path=True)
    assert rejected["kind"] == "destination_exists" and occupied.read_bytes() == expected[0]
    assert sha256_file(source) == original
    assert {path.name for path in case.iterdir()} == {source.name, "export-0.bin", "export-1.bin"}
    return {"operation": "export-entry", "byte_domain": "uncompressed_entry",
            "source_sha256": original, "source_unchanged": True, "empty_path": True,
            "entries": exports, "rejected": [stale["kind"], rejected["kind"]]}


def verify_split_zip(cli, directory):
    root = Path(__file__).resolve().parents[1]
    fixture = json.loads((root / "release/zip-fixtures.json").read_text(encoding="utf-8"))["split_zip"]
    contents = (root / fixture["fixture"]).read_text(encoding="utf-8")

    original = directory / "split-zip"
    original.mkdir()
    volumes = []
    for expected in fixture["volumes"]:
        _, marker, encoded = contents.partition(expected["name"] + "\n")
        assert marker, f"Missing split ZIP volume {expected['name']}"
        packed = bytes.fromhex("".join(takewhile(lambda line: "." not in line, encoded.splitlines())))
        inflater = zlib.decompressobj(wbits=-15)
        payload = inflater.decompress(packed, expected["size"] + 1)
        assert inflater.eof and len(payload) == expected["size"]
        assert hashlib.sha256(payload).hexdigest() == expected["sha256"]
        path = original / expected["name"]
        path.write_bytes(payload)
        volumes.append(path)
    first, middle, last = volumes

    listings = [edit(cli, "list", part, empty_path=True)["entries"] for part in volumes]
    assert len(listings[0]) == fixture["entry_count"] and listings[0] == listings[1] == listings[2]
    selected = fixture["entry"]
    listed_entry = next(item for item in listings[0] if item["id"] == selected["id"])
    assert listed_entry["name"]["display"] == selected["path"] and listed_entry["size"] == selected["size"]
    entry_id = str(selected["id"])
    preview = edit(cli, "preview", last, "--entry", entry_id, empty_path=True)["preview"]
    assert preview["entry_id"] == selected["id"] and preview["crc32_verified"] is True
    assert hashlib.sha256(bytes.fromhex(preview["data_hex"])).hexdigest() == selected["sha256"]

    extracted = directory / "split-zip-extracted"
    report = edit(cli, "extract", first, "--entry", entry_id, "--output", str(extracted),
                  empty_path=True)["report"]
    assert report["status"] == "completed" and report["files_written"] == 1
    assert hashlib.sha256((extracted / selected["path"]).read_bytes()).hexdigest() == selected["sha256"]

    # A missing middle disk can be supplied explicitly from another directory.
    external = directory / "moved ZIP volume.bin"
    middle.rename(external)
    missing = edit(cli, "list", last, expected=17, empty_path=True, failure_key="open_failure")
    assert missing["kind"] == "missing_sidecar" and missing["reference"] == middle.name
    assert missing["sidecar_kind"] == "volume 2"
    mismatch = edit(cli, "list", last, "--sidecar", f"{middle.name}={first}",
                    expected=18, empty_path=True, failure_key="open_failure")
    assert mismatch["kind"] == "sidecar_denied" and mismatch["reference"] == middle.name
    assert mismatch["selectable"] is False
    resumed = edit(cli, "test", first, "--sidecar", f"{middle.name}={external}",
                   empty_path=True)["report"]
    assert resumed["outcome"] == "verified" and resumed["whole_archive"] is True
    external.rename(middle)

    damaged = directory / "split-zip-damaged"
    damaged.mkdir()
    for part in volumes:
        shutil.copyfile(first if part == middle else part, damaged / part.name)
    broken = edit(cli, "list", damaged / last.name, expected=9,
                  empty_path=True, failure_key="open_failure")
    assert broken["kind"] == "broken_archive" and broken["format"] == "split ZIP"
    assert all(hashlib.sha256(part.read_bytes()).hexdigest() == expected["sha256"]
               for part, expected in zip(volumes, fixture["volumes"], strict=True))

    return {"fixture": fixture, "from_every_volume": True, "source_unchanged": True,
            "preview_and_extract_sha256": selected["sha256"], "missing_volume": missing["kind"],
            "invalid_sidecar": mismatch["kind"], "recovered_test": resumed["outcome"],
            "duplicate_volume": broken["kind"]}


def verify_zip64_interop(cli, directory):
    data = b"retained payload"
    name = b"original"
    crc = zlib.crc32(data)
    size = len(data)
    replacement = directory / "kept"
    payload = b"small replacement payload"
    replacement.write_bytes(payload)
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
        original = source.read_bytes()
        verify_wide_descriptor(source, name.decode("ascii"), data, descriptor, extra[4:])
        copy = directory / f"descriptor-{signed}-copy.zip"
        report = edit(cli, "rename", source, "--entry", "0", "--name", "renamed", "--output", copy)
        assert report["retained_crc32_verified"]
        verify_wide_descriptor(copy, "renamed", data, descriptor, extra[4:])
        report = edit(cli, "rename", copy, "--entry", "0", "--name", "kept", "--in-place")
        assert report["publication"] == "replace_source" and report["retained_crc32_verified"]
        verify_wide_descriptor(copy, "kept", data, descriptor, extra[4:])
        assert source.read_bytes() == original

        for field, offset in [("crc", 0), ("compressed-size", 4), ("size", 12)]:
            broken = directory / f"descriptor-{signed}-{field}.zip"
            damaged = bytearray(original)
            damaged[len(entry) + (4 if signed else 0) + offset] ^= 1
            broken.write_bytes(damaged)
            before = set(directory.iterdir())
            error = edit(cli, "rename", broken, "--entry", "0", "--name", "refused",
                         "--output", directory / "refused.zip", expected=4)
            assert error["kind"] == "invalid_archive" and "data descriptor" in error["detail"]
            assert broken.read_bytes() == damaged and set(directory.iterdir()) == before

        report = edit(cli, "update", copy, "--in-place", inputs=[replacement])["report"]
        assert report["files_replaced"] == 1 and report["retained_crc32_verified"]
        assert report["publication"] == "replace_source"
        verify_small_replacement(copy, replacement.name, payload)
        assert replacement.read_bytes() == payload and source.read_bytes() == original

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
    assert report["retained_crc32_verified"]
    with zipfile.ZipFile(copy) as archive, copy.open("rb") as raw:
        entry = archive.getinfo("renamed")
        assert entry.comment == comment
        assert archive.read("renamed") == data
        central_size = 46 + len("renamed") + len(entry.extra) + len(comment)
        verify_zip64_footer(raw, archive.start_dir, central_size, 1)
    assert source.read_bytes() == written[:end] + zip64_end + locator + written[end:]
    return {
        "signed_and_unsigned_wide_descriptors": {
            "save_as": "raw headers, descriptor, CRC and payload verified",
            "in_place": "raw headers, descriptor, CRC and payload verified",
            "corruption_refused": ["crc", "compressed-size", "size"],
        },
        "retained_locator_shaped_comment": "full ZIP64 footer and comment verified",
        "small_replacements": "exact local and central sizes with no unnecessary ZIP64 fields",
    }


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


def zip_extra_fields(data):
    while data:
        field_id, length = struct.unpack_from("<HH", data)
        end = 4 + length
        assert end <= len(data)
        yield field_id, data[4:end]
        data = data[end:]


def verify_zip64_footer(raw, directory_offset, directory_size, count):
    end_offset = directory_offset + directory_size
    raw.seek(end_offset)
    record = struct.unpack("<4sQ2H2I4Q", raw.read(56))
    assert record[:2] == (b"PK\x06\x06", 44)
    assert record[2] & 0xFF >= 45 and record[3] >= 45
    assert record[4:] == (0, 0, count, count, directory_size, directory_offset)
    assert struct.unpack("<4sIQI", raw.read(20)) == (b"PK\x06\x07", 0, end_offset, 1)
    classic_count = min(count, 0xFFFF)
    classic = (b"PK\x05\x06", 0, 0, classic_count, classic_count,
               min(directory_size, 0xFFFFFFFF), min(directory_offset, 0xFFFFFFFF), 0)
    assert struct.unpack("<4s4H2IH", raw.read(22)) == classic
    assert not raw.read(1)


def read_stored_layout(path, expected_names, payload):
    """Read both headers at real offsets and verify each entry with zipfile."""
    offsets, records = [], {}
    with zipfile.ZipFile(path) as archive, path.open("rb") as raw:
        entries = archive.infolist()
        assert [entry.filename for entry in entries] == expected_names
        central_offset = archive.start_dir
        for index, entry in enumerate(entries):
            raw.seek(central_offset)
            central = raw.read(46)
            assert central[:4] == b"PK\x01\x02"
            name_len, extra_len, comment_len = struct.unpack_from("<3H", central, 28)
            name = raw.read(name_len)
            assert name == entry.filename.encode("utf-8")
            fields = list(zip_extra_fields(raw.read(extra_len)))
            comment = raw.read(comment_len)
            central_offset = raw.tell()
            offset = entry.header_offset
            offsets.append(offset)
            stored_sizes = struct.unpack_from("<2I", central, 20)
            assert stored_sizes == (entry.compress_size, entry.file_size)
            assert entry.compress_type == zipfile.ZIP_STORED
            assert entry.compress_size == entry.file_size
            encoded_offset, = struct.unpack_from("<I", central, 42)
            wide_fields = [value for field_id, value in fields if field_id == 1]
            if offset >= 0xFFFFFFFF:
                assert encoded_offset == 0xFFFFFFFF
                assert wide_fields == [struct.pack("<Q", offset)]
                assert struct.unpack_from("<H", central, 6)[0] >= 45
            else:
                assert encoded_offset == offset
                assert not wide_fields

            raw.seek(offset)
            local = raw.read(30)
            assert local[:4] == b"PK\x03\x04"
            local_name_len, local_extra_len = struct.unpack_from("<2H", local, 26)
            assert raw.read(local_name_len) == name
            local_extra = raw.read(local_extra_len)
            data_end = raw.tell() + entry.compress_size
            next_offset = (
                entries[index + 1].header_offset if index + 1 < len(entries) else archive.start_dir
            )
            assert 0 <= next_offset - data_end <= 24
            raw.seek(data_end)
            descriptor = raw.read(next_offset - data_end)
            if entry.flag_bits & 8:
                assert descriptor == struct.pack(
                    "<4s3I", b"PK\x07\x08", entry.CRC, entry.compress_size, entry.file_size
                )
            else:
                assert not descriptor
            with archive.open(entry) as stream:
                expected_digest = payload[index]
                assert sha256_stream(stream) == expected_digest
            # The central offset and the fields that represent it can
            # change when a retained record moves across the boundary.
            records[entry.filename] = (
                local, name, local_extra, descriptor, central[4:6],
                central[8:28], central[34:42], comment,
                [field for field in fields if field[0] != 1],
            )
        verify_zip64_footer(raw, archive.start_dir, central_offset - archive.start_dir, len(entries))
    return offsets, records


def verify_large_offsets(cli, directory):
    # Keep no more than two full-size files at once, including a possible
    # nonsparse input on Windows.
    working_space = 9 << 30
    if shutil.disk_usage(directory).free < working_space:
        raise RuntimeError("--large-offset needs at least 9 GiB free for its fixtures")
    sources = directory / "offset-inputs"
    sources.mkdir()
    large, boundary, tail = (sources / name for name in
                             ("a-large.bin", "b-boundary.txt", "c-tail.txt"))
    large.write_bytes(b"A")
    boundary.write_bytes(b"Entry at the reserved offset\n")
    tail.write_bytes(b"Entry after the reserved offset\n")
    options = ("--compression", "stored")
    for path in (large, boundary, tail):
        os.utime(path, (1_700_000_000, 1_700_000_000))

    # Measure the header and streaming-descriptor overhead with identical
    # names and time fields. Keep the first member below the size sentinel.
    probe = directory / "offset-probe.zip"
    create(cli, probe, (large, boundary, tail), options=options)
    with zipfile.ZipFile(probe) as archive:
        overhead = archive.getinfo(boundary.name).header_offset - 1
    sentinel = 0xFFFFFFFF
    size = sentinel - overhead
    with large.open("r+b") as stream:
        stream.truncate(size)
        stream.seek(-1, os.SEEK_END)
        stream.write(b"Z")
    os.utime(large, (1_700_000_000, 1_700_000_000))
    inputs = (large, boundary, tail)
    total = sum(path.stat().st_size for path in inputs)
    limits = (
        "--max-entry-bytes", str(size),
        "--max-total-bytes", str(total),
        "--time-limit-seconds", "240",
    )
    full_budget = ("--max-read-bytes", str(12 << 30))
    source, copy = directory / "offset-source.zip", directory / "offset-copy.zip"
    payload = [sha256_file(path) for path in inputs]
    report = create(cli, source, inputs, options=(*options, *limits, *full_budget))["report"]
    assert report["format"] == "zip64" and report["files"] == 3
    names = [path.name for path in inputs]
    original = sha256_file(source)
    offsets, retained = read_stored_layout(source, names, payload)
    assert offsets[0] == 0 and offsets[1] == sentinel and offsets[2] > sentinel
    source_bytes = source.stat().st_size
    # The writer and independent reader have both finished with this
    # generated input. Free it before producing a second materialized ZIP.
    large.unlink()

    names[2] = "c-renamed.txt"
    report = edit(cli, "rename", source, "--entry", "2", "--name", names[2],
                  "--output", copy, *limits, *full_budget)
    assert report["publication"] == "new_file" and report["entries_renamed"] == 1
    assert report["retained_crc32_verified"] and sha256_file(source) == original
    copy_offsets, copied_records = read_stored_layout(copy, names, payload)
    assert copy_offsets == offsets
    for name in names[:2]:
        assert copied_records[name] == retained[name]
    # Save As proved the original unchanged. Only the copy is needed for
    # the in-place phase, which stages its own replacement.
    source.unlink()

    before = sha256_file(copy)
    children_before = set(directory.iterdir())
    names[0] = "a-larg.bin"
    rename = ("--entry", "0", "--name", names[0], "--in-place")
    # A 5 GiB archive-read allowance covers the original 4 GiB stored record
    # but cannot also read back the full staged output.
    failure = edit(cli, "rename", copy, *rename, *limits,
                   "--max-read-bytes", str(5 << 30), expected=4)
    assert failure["kind"] == "limit_exceeded"
    assert sha256_file(copy) == before and set(directory.iterdir()) == children_before

    report = edit(cli, "rename", copy, *rename, *limits, *full_budget)
    assert report["publication"] == "replace_source" and report["retained_crc32_verified"]
    in_place_offsets, in_place_records = read_stored_layout(copy, names, payload)
    assert in_place_offsets == [0, sentinel - 1, offsets[2] - 1]
    assert in_place_offsets[2] > sentinel
    for name in names[1:]:
        assert in_place_records[name] == copied_records[name]
    return {
        "source_archive_bytes": source_bytes,
        "created_local_offsets": offsets,
        "save_as_local_offsets": copy_offsets,
        "in_place_local_offsets": in_place_offsets,
        "retained_payload_and_raw_metadata": "verified",
        "source_sha256": original,
        "read_limit_failure": "original bytes preserved and staging removed",
    }


def verify_entry_count(cli, directory):
    inputs = directory / "many"
    inputs.mkdir()
    for index in range(ZIP64_ENTRY_COUNT - 2):
        (inputs / f"item-{index:05}.txt").touch(exist_ok=False)
    options = ("--compression", "stored", "--time-limit-seconds", "240")
    # The directory record makes this exactly the reserved classic count.
    at_limit = directory / "count-at-sentinel.zip"
    report = create(cli, at_limit, [inputs], options=options)["report"]
    assert report["format"] == "zip64" and report["files"] == ZIP64_ENTRY_COUNT - 2
    with zipfile.ZipFile(at_limit) as archive, at_limit.open("rb") as raw:
        assert len(archive.infolist()) == ZIP64_ENTRY_COUNT - 1
        raw.seek(-98, os.SEEK_END)
        verify_zip64_footer(raw, archive.start_dir, raw.tell() - archive.start_dir, ZIP64_ENTRY_COUNT - 1)
        assert archive.testzip() is None

    for index in range(ZIP64_ENTRY_COUNT - 2, ZIP64_ENTRY_COUNT):
        (inputs / f"item-{index:05}.txt").touch(exist_ok=False)
    destination = directory / "many.zip"
    failure = create(cli, destination, [inputs], options=(*options, "--size", "classic"), expected=4)
    assert failure["kind"] == "limit_exceeded"
    assert not destination.exists()
    report = create(cli, destination, [inputs], options=options)["report"]
    assert report["format"] == "zip64" and report["files"] == ZIP64_ENTRY_COUNT
    with zipfile.ZipFile(destination) as result, destination.open("rb") as raw:
        assert len(result.infolist()) == ZIP64_ENTRY_COUNT + 1
        raw.seek(-98, os.SEEK_END)
        verify_zip64_footer(raw, result.start_dir, raw.tell() - result.start_dir, ZIP64_ENTRY_COUNT + 1)
        assert result.getinfo("many/").is_dir()
        assert result.read("many/item-00000.txt") == b""
        assert result.read(f"many/item-{ZIP64_ENTRY_COUNT - 1:05}.txt") == b""
        assert result.testzip() is None
    return {"exact_sentinel_entries": ZIP64_ENTRY_COUNT - 1,
            "files": ZIP64_ENTRY_COUNT, "entries": ZIP64_ENTRY_COUNT + 1,
            "archive_bytes": destination.stat().st_size}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True, help="new evidence directory")
    parser.add_argument("--large-entry", action="store_true", help="run sparse inputs on both sides of the 4 GiB boundary")
    parser.add_argument("--large-offset", action="store_true",
                        help="write real stored records on both sides of the 4 GiB offset limit")
    parser.add_argument("--entry-count", action="store_true", help="run the 65,536-file input case")
    args = parser.parse_args()
    if not __debug__:
        parser.error("ZIP verification requires Python assertions. Remove -O and PYTHONOPTIMIZE.")
    if args.large_entry and os.name == "nt":
        parser.error("--large-entry requires a verified sparse-file fixture on this platform")
    cli = args.cli.resolve(strict=True)
    directory = args.directory.absolute()
    directory.mkdir()
    verify_small(cli, directory)
    evidence = {
        "independent_reader": {"name": "Python zipfile", "version": platform.python_version()},
        "classic": "verified",
        "raw_export": verify_raw_export(cli, directory),
        "separate": verify_separate(cli, directory),
        "portable_cleanup": verify_portable_cleanup(cli, directory),
        "zip64_rewrite_count": verify_zip64_rewrite_count(cli, directory),
        "zip64_interop": verify_zip64_interop(cli, directory),
        "split_zip": verify_split_zip(cli, directory),
    }
    if args.large_entry:
        evidence["classic_boundary_entry"] = verify_large_entry(
            cli, directory, CLASSIC_ENTRY_BYTES, "zip"
        )
        evidence["zip64_entry"] = verify_large_entry(
            cli, directory, LARGE_ENTRY_BYTES, "zip64"
        )
    if args.large_offset:
        evidence["zip64_offsets"] = verify_large_offsets(cli, directory)
    if args.entry_count:
        evidence["zip64_count"] = verify_entry_count(cli, directory)
    text = json.dumps(evidence, indent=2) + "\n"
    (directory / "evidence.json").write_text(text, encoding="utf-8")
    print(text, end="")


if __name__ == "__main__":
    main()
