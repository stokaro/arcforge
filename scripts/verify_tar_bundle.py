#!/usr/bin/env python3
"""Verify packaged TAR operations against CPython's independent tarfile reader."""

import argparse
import bz2
from compression import zstd
import gzip
import hashlib
import io
import json
import lzma
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import zlib


FORMATS = {
    "tar": (bytes, bytes),
    "tar.gz": (lambda data: gzip.compress(data, mtime=0), gzip.decompress),
    "tar.bz2": (bz2.compress, bz2.decompress),
    "tar.xz": (lzma.compress, lzma.decompress),
    "tar.zst": (
        lambda data: zstd.compress(data, options={zstd.CompressionParameter.checksum_flag: 1}),
        zstd.decompress,
    ),
    "tar.zz": (zlib.compress, zlib.decompress),
}
DIRECTORIES = ("Field Notes", "Field Notes/Empty")
FILES = {"Field Notes/Report.txt": b"ArcForge synthetic TAR payload.\n",
         "Field Notes/Sample.bin": bytes(range(256))}
TIMESTAMP = 1_768_473_000


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def write_reference(path, encode):
    payloads = io.BytesIO()
    with tarfile.open(fileobj=payloads, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name in DIRECTORIES:
            directory = tarfile.TarInfo(name)
            directory.type = tarfile.DIRTYPE
            directory.mode = 0o755
            directory.mtime = TIMESTAMP
            archive.addfile(directory)
        for name, payload in FILES.items():
            entry = tarfile.TarInfo(name)
            entry.mode = 0o644
            entry.size = len(payload)
            entry.mtime = TIMESTAMP
            archive.addfile(entry, io.BytesIO(payload))
    with path.open("xb") as reference:
        reference.write(encode(payloads.getvalue()))


def independent_read(path, decode, expected):
    unpacked = io.BytesIO(decode(path.read_bytes()))
    with tarfile.open(fileobj=unpacked, mode="r:") as archive:
        members = archive.getmembers()
        require(len(members) == len(DIRECTORIES) + len(expected), f"Wrong entry count: {path.name}")
        require({member.name for member in members if member.isdir()} == set(DIRECTORIES),
                f"Wrong directories: {path.name}")
        files = {member.name: archive.extractfile(member).read() for member in members if member.isfile()}
        require(files == expected, f"Unexpected independent TAR payloads: {path.name}")
    return {name: digest(payload) for name, payload in files.items()}


def verify_variant(cli, workspace, disk_source, variant, encode, decode):
    workspace.mkdir()
    reference = workspace / f"reference.{variant}"
    created = workspace / f"created.{variant}"
    renamed = workspace / f"renamed.{variant}"
    extracted = workspace / "extracted"
    write_reference(reference, encode)
    original = digest(reference.read_bytes())
    independent_read(reference, decode, FILES)

    def invoke(*args, expected_exit=0):
        process = subprocess.run([cli, *args], env={**os.environ, "PATH": ""},
                                 stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        require(process.returncode == expected_exit and not process.stderr,
                f"{args[0]} {variant}: exit {process.returncode}: {process.stdout!r} {process.stderr!r}")
        return json.loads(process.stdout)["data"]

    listing = invoke("list", reference, "--json")
    require(listing["capabilities"]["id"] == "tar-ustar", f"Wrong capability for {variant}")
    entries = listing["entries"]
    names = {entry["name"]["display"].rstrip("/"): entry for entry in entries}
    require(len(entries) == len(names) == len(DIRECTORIES) + len(FILES)
            and names.keys() == set(DIRECTORIES) | FILES.keys(), f"Wrong listing for {variant}")
    for name, payload in FILES.items():
        require(names[name]["size"] == len(payload), f"Wrong listed size: {name}")
    previewed = {}
    for name, payload in FILES.items():
        entry_id = names[name]["id"]
        preview = invoke("preview", reference, "--entry", str(entry_id), "--json")["preview"]
        expected_text = payload.decode("utf-8") if name.endswith(".txt") else None
        require(preview["entry_id"] == entry_id and bytes.fromhex(preview["data_hex"]) == payload
                and preview["text"] == expected_text and preview["crc32_verified"] is False,
                f"Wrong preview result for {variant}: {name}")
        previewed[name] = digest(payload)

    # Bare ustar has a header checksum only. Compressed streams can
    # additionally verify the contents through the wrapper's checksum.
    checks_payload = variant != "tar"
    tested = invoke("test", reference, "--json", expected_exit=0 if checks_payload else 11)["report"]
    expected_outcome = "verified" if checks_payload else "unverified"
    expected_result = "verified" if checks_payload else "unsupported"
    require(tested["outcome"] == expected_outcome and tested["whole_archive"] is True
            and tested["damaged"] == 0 and len(tested["entries"]) == len(entries)
            and all(entry["result"] == expected_result for entry in tested["entries"]),
            f"Wrong integrity test evidence for {variant}")
    # Cut a bare TAR inside its first file's data; cut compressed inputs
    # inside the wrapper so a complete decompression is impossible.
    truncated = workspace / f"truncated.{variant}"
    reference_bytes = reference.read_bytes()
    cut_at = (len(DIRECTORIES) + 1) * tarfile.BLOCKSIZE + 8
    if checks_payload:
        cut_at = len(reference_bytes) // 2
    truncated_bytes = reference_bytes[:cut_at]
    require(len(truncated_bytes) < len(reference_bytes), f"Invalid truncation for {variant}")
    truncated.write_bytes(truncated_bytes)
    damaged = invoke("test", truncated, "--json", expected_exit=10)["report"]
    require(damaged["outcome"] == "damaged" and damaged["whole_archive"] is True
            and damaged["bytes_verified"] == 0 and truncated.read_bytes() == truncated_bytes,
            f"Truncation did not fail cleanly for {variant}")

    report = invoke("extract", reference, "--output", extracted, "--json")["report"]
    require(report["status"] == "completed" and report["files_written"] == len(FILES),
            f"Reference extraction failed for {variant}")
    require({item.relative_to(extracted).as_posix() for item in extracted.rglob("*")}
            == set(DIRECTORIES) | FILES.keys(), f"Wrong extraction inventory for {variant}")
    for name, payload in FILES.items():
        require((extracted / name).read_bytes() == payload, f"Wrong extracted bytes: {name}")

    report = invoke("create", "--format", variant, "--tar-format", "ustar", "--output", created,
                    "--json", "--", disk_source)["report"]
    require(report["format"] == "tar-ustar" and report["files"] == len(FILES),
            f"Creation did not use ustar for {variant}")
    created_hashes = independent_read(created, decode, FILES)

    entry_id = names["Field Notes/Report.txt"]["id"]
    report = invoke("rename", reference, "--entry", str(entry_id), "--name", "Renamed.txt",
                    "--output", renamed, "--json")
    require(report["entries_renamed"] == 1, f"Rename did not publish a new {variant}")
    renamed_files = FILES.copy()
    renamed_files["Field Notes/Renamed.txt"] = renamed_files.pop("Field Notes/Report.txt")
    renamed_hashes = independent_read(renamed, decode, renamed_files)
    require(digest(reference.read_bytes()) == original, f"Modified the original {variant}")
    return {"reference_sha256": original, "preserved_source": True,
            "entries": sorted(names), "previewed": previewed, "test": tested["outcome"],
            "truncated_input": damaged["outcome"],
            "extracted": {name: digest(payload) for name, payload in FILES.items()},
            "created": created_hashes, "renamed": renamed_hashes}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    out = args.directory.resolve()
    out.mkdir()
    inputs = out / "input"
    for name in DIRECTORIES:
        (inputs / name).mkdir(parents=True)
    for name, data in FILES.items():
        (inputs / name).write_bytes(data)
    checks = {variant: verify_variant(cli, out / variant, inputs / DIRECTORIES[0], variant, encode, decode)
              for variant, (encode, decode) in FORMATS.items()}
    require(all((inputs / name).read_bytes() == data for name, data in FILES.items()),
            "Creating the archive changed its input files")
    report = {"independent_implementation": "CPython tarfile", "version": sys.version.split()[0],
              "zstandard_version": zstd.zstd_version, "zlib_version": zlib.ZLIB_RUNTIME_VERSION,
              "empty_cli_path": True, "preserved_create_inputs": True, "variants": checks}
    (out / "evidence.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("Verified packaged TAR reads and writes for " + ", ".join(FORMATS))


if __name__ == "__main__":
    main()
