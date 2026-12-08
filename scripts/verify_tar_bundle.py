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
import struct
from pathlib import Path
import subprocess
import sys
import tarfile
import zlib


DIRECTORIES = ("Field Notes", "Field Notes/Empty")
FILES = {"Field Notes/Report.txt": b"ArcForge synthetic TAR payload.\n",
         "Field Notes/Sample.bin": bytes(range(256))}
TIMESTAMP = 1_768_473_000
LONG_NAME = "Field Notes/" + "Résumé données " * 7 + "étude.txt"
EXTENDED_FILES = {**FILES, LONG_NAME: "Extended header résumé.\n".encode()}
HEADER_FORMATS = {"ustar": tarfile.USTAR_FORMAT, "pax": tarfile.PAX_FORMAT, "gnu": tarfile.GNU_FORMAT}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise AssertionError(message)


# The generated lzip inputs and the packaged writer's output are single
# version-1 members. CPython's liblzma provides the raw LZMA1 codec.
# The lzip framing is described in https://datatracker.ietf.org/doc/draft-diaz-lzip/13/
LZIP_HEADER = b"LZIP\x01"
LZIP_TRAILER = struct.Struct("<IQQ")
MAX_REFERENCE_TAR = 64 * 1024


def lzip_encode(data):
    dictionary_log = 12
    filters = [{"id": lzma.FILTER_LZMA1, "dict_size": 1 << dictionary_log}]
    payload = lzma.compress(data, format=lzma.FORMAT_RAW, filters=filters)
    member = LZIP_HEADER + bytes([dictionary_log]) + payload
    return member + LZIP_TRAILER.pack(zlib.crc32(data), len(data), len(member) + LZIP_TRAILER.size)


def lzip_decode(member):
    header_size = len(LZIP_HEADER) + 1
    require(member.startswith(LZIP_HEADER) and len(member) > header_size + LZIP_TRAILER.size,
            "Expected one version-1 lzip member")
    dictionary_code = member[len(LZIP_HEADER)]
    dictionary_log = dictionary_code & 31
    require(12 <= dictionary_log <= 23, "lzip dictionary is outside the fixture's supported range")
    base_size = 1 << dictionary_log
    dictionary_size = base_size - (base_size // 16) * (dictionary_code >> 5)
    require(dictionary_size >= 4096, "Invalid lzip dictionary size")
    crc, data_size, member_size = LZIP_TRAILER.unpack(member[-LZIP_TRAILER.size:])
    require(member_size == len(member) and data_size <= MAX_REFERENCE_TAR, "Invalid lzip trailer sizes")
    filters = [{"id": lzma.FILTER_LZMA1, "dict_size": dictionary_size}]
    codec = lzma.LZMADecompressor(format=lzma.FORMAT_RAW, filters=filters)
    data = codec.decompress(member[header_size:-LZIP_TRAILER.size], max_length=MAX_REFERENCE_TAR + 1)
    require(codec.eof and not codec.unused_data and len(data) == data_size
            and zlib.crc32(data) == crc, "lzip trailer or payload does not match")
    return data


def brotli_codec(method, data):
    # The runner's Node.js provides an independent Brotli codec without
    # adding a dependency to the shipped ArcForge application.
    script = """
        const fs = require("node:fs");
        const zlib = require("node:zlib");
        const input = fs.readFileSync(0);
        const output = zlib[process.argv[1]](input, { maxOutputLength: Number(process.argv[2]) });
        process.stdout.write(output);
    """
    process = subprocess.run(["node", "-e", script, method, str(MAX_REFERENCE_TAR)],
                             input=data, capture_output=True, timeout=30)
    require(process.returncode == 0 and not process.stderr, f"Reference Brotli: {process.stderr!r}")
    return process.stdout


FORMATS = {
    "tar": (bytes, bytes),
    "tar.gz": (lambda data: gzip.compress(data, mtime=0), gzip.decompress),
    "tar.bz2": (bz2.compress, bz2.decompress),
    "tar.xz": (lzma.compress, lzma.decompress),
    "tar.zst": (
        lambda data: zstd.compress(data, options={zstd.CompressionParameter.checksum_flag: 1}),
        zstd.decompress,
    ),
    "tar.lz": (lzip_encode, lzip_decode),
    "tar.br": (lambda data: brotli_codec("brotliCompressSync", data),
               lambda data: brotli_codec("brotliDecompressSync", data)),
    "tar.zz": (zlib.compress, zlib.decompress),
}

def write_reference(path, encode, layout, files):
    payloads = io.BytesIO()
    with tarfile.open(fileobj=payloads, mode="w", format=HEADER_FORMATS[layout], encoding="utf-8") as archive:
        for name in DIRECTORIES:
            directory = tarfile.TarInfo(name)
            directory.type = tarfile.DIRTYPE
            directory.mode = 0o755
            directory.mtime = TIMESTAMP
            archive.addfile(directory)
        for name, payload in files.items():
            entry = tarfile.TarInfo(name)
            entry.mode = 0o644
            entry.size = len(payload)
            entry.mtime = TIMESTAMP
            archive.addfile(entry, io.BytesIO(payload))
    raw = payloads.getvalue()
    with path.open("xb") as reference:
        reference.write(encode(raw))
    return {"bytes": len(raw), "sha256": digest(raw)}


def independent_read(path, decode, expected, *, reference_tar=None):
    raw = decode(path.read_bytes())
    if reference_tar is not None:
        require({"bytes": len(raw), "sha256": digest(raw)} == reference_tar,
                f"Reference wrapper changed the TAR bytes: {path.name}")
    unpacked = io.BytesIO(raw)
    with tarfile.open(fileobj=unpacked, mode="r:", encoding="utf-8") as archive:
        members = archive.getmembers()
        require(len(members) == len(DIRECTORIES) + len(expected), f"Wrong entry count: {path.name}")
        require({member.name for member in members if member.isdir()} == set(DIRECTORIES),
                f"Wrong directories: {path.name}")
        files = {member.name: archive.extractfile(member).read() for member in members if member.isfile()}
        require(files == expected, f"Unexpected independent TAR payloads: {path.name}")
    return {name: digest(payload) for name, payload in files.items()}


def verify_variant(cli, workspace, disk_source, variant, encode, decode, *, layout="ustar", files=FILES,
                   rename_target="Field Notes/Report.txt"):
    workspace.mkdir()
    reference = workspace / f"reference.{variant}"
    created = workspace / f"created.{variant}"
    renamed = workspace / f"renamed.{variant}"
    extracted = workspace / "extracted"
    reference_tar = write_reference(reference, encode, layout, files)
    original = digest(reference.read_bytes())
    independent_read(reference, decode, files, reference_tar=reference_tar)

    def invoke(*args, expected_exit=0, error_response=False):
        process = subprocess.run([cli, *args], env={**os.environ, "PATH": ""},
                                 stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        response, unexpected = (process.stderr, process.stdout) if error_response else (
            process.stdout, process.stderr)
        require(process.returncode == expected_exit and not unexpected,
                f"{args[0]} {variant}: exit {process.returncode}: {process.stdout!r} {process.stderr!r}")
        return json.loads(response)["data"]

    listing = invoke("list", reference, "--json")
    capability = f"tar-{layout}"
    require(listing["capabilities"]["id"] == capability, f"Wrong TAR capability for {workspace.name}")
    entries = listing["entries"]
    names = {entry["name"]["display"].rstrip("/"): entry for entry in entries}
    require(len(entries) == len(names) == len(DIRECTORIES) + len(files)
            and names.keys() == set(DIRECTORIES) | files.keys(), f"Wrong listing for {variant}")
    for name, payload in files.items():
        require(names[name]["size"] == len(payload), f"Wrong listed size: {name}")
    previewed = {}
    for name, payload in files.items():
        entry_id = names[name]["id"]
        preview = invoke("preview", reference, "--entry", str(entry_id), "--json")["preview"]
        expected_text = payload.decode("utf-8") if name.endswith(".txt") else None
        require(preview["entry_id"] == entry_id and bytes.fromhex(preview["data_hex"]) == payload
                and preview["text"] == expected_text and preview["crc32_verified"] is False,
                f"Wrong preview result for {variant}: {name}")
        previewed[name] = digest(payload)

    # Bare ustar checks headers and Brotli carries no payload checksum.
    checks_payload = variant not in ("tar", "tar.br")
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
    if variant != "tar":
        cut_at = len(reference_bytes) // 2
    truncated_bytes = reference_bytes[:cut_at]
    require(len(truncated_bytes) < len(reference_bytes), f"Invalid truncation for {variant}")
    truncated.write_bytes(truncated_bytes)
    damaged = invoke("test", truncated, "--json", expected_exit=10)["report"]
    require(damaged["outcome"] == "damaged" and damaged["whole_archive"] is True
            and damaged["bytes_verified"] == 0 and truncated.read_bytes() == truncated_bytes,
            f"Truncation did not fail cleanly for {variant}")

    report = invoke("extract", reference, "--output", extracted, "--json")["report"]
    require(report["status"] == "completed" and report["files_written"] == len(files),
            f"Reference extraction failed for {variant}")
    require({item.relative_to(extracted).as_posix() for item in extracted.rglob("*")}
            == set(DIRECTORIES) | files.keys(), f"Wrong extraction inventory for {variant}")
    for name, payload in files.items():
        require((extracted / name).read_bytes() == payload, f"Wrong extracted bytes: {name}")

    report = invoke("create", "--format", variant, "--tar-format", layout, "--output", created,
                    "--json", "--", disk_source)["report"]
    require(report["format"] == capability and report["files"] == len(files),
            f"Creation did not use {layout} for {variant}")
    created_hashes = independent_read(created, decode, files)

    entry_id = names[rename_target]["id"]
    rename_args = ("rename", reference, "--entry", str(entry_id), "--name", "Renamed.txt",
                   "--output", renamed, "--json")
    if variant == "tar.br":
        error = invoke(*rename_args, expected_exit=4, error_response=True)["error"]
        require(error["kind"] == "unsupported" and "Brotli stream" in error["detail"] and not renamed.exists(),
                "Brotli rename should refuse to create an edited archive")
        renamed_hashes = None
        rename_outcome = "unsupported"
    else:
        report = invoke(*rename_args)
        require(report["entries_renamed"] == 1, f"Rename did not publish a new {variant}")
        renamed_files = files.copy()
        renamed_files["Field Notes/Renamed.txt"] = renamed_files.pop(rename_target)
        renamed_hashes = independent_read(renamed, decode, renamed_files)
        rename_outcome = "verified"
    require(digest(reference.read_bytes()) == original, f"Modified the original {variant}")
    return {"reference_sha256": original, "uncompressed_reference": reference_tar,
            "preserved_source": True, "capability": capability,
            "entries": sorted(names), "previewed": previewed, "test": tested["outcome"],
            "truncated_input": damaged["outcome"],
            "extracted": {name: digest(payload) for name, payload in files.items()},
            "created": created_hashes, "rename": rename_outcome, "renamed": renamed_hashes}


def disk_fixture(directory, files):
    for name in DIRECTORIES:
        (directory / name).mkdir(parents=True)
    for name, data in files.items():
        (directory / name).write_bytes(data)
    return directory / DIRECTORIES[0]


def check_disk_fixture(directory, files):
    require(all((directory / name).read_bytes() == data for name, data in files.items()),
            "Creating the archive changed its input files")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    out = args.directory.resolve()
    out.mkdir()
    source = disk_fixture(out / "input", FILES)
    extended_source = disk_fixture(out / "extended-input", EXTENDED_FILES)
    checks = {variant: verify_variant(cli, out / variant, source, variant, encode, decode)
              for variant, (encode, decode) in FORMATS.items()}
    headers = {
        layout: verify_variant(cli, out / layout, extended_source, "tar", bytes, bytes,
                               layout=layout, files=EXTENDED_FILES, rename_target=LONG_NAME)
        for layout in ("pax", "gnu")
    }
    check_disk_fixture(source.parent, FILES)
    check_disk_fixture(extended_source.parent, EXTENDED_FILES)
    node_version, brotli_version = subprocess.check_output(
        ["node", "-p", "[process.versions.node, process.versions.brotli].join(' ')"],
        text=True, timeout=30,
    ).split()
    report = {"independent_implementation": "CPython tarfile", "version": sys.version.split()[0],
              "node_version": node_version, "brotli_version": brotli_version,
              "zstandard_version": zstd.zstd_version, "zlib_version": zlib.ZLIB_RUNTIME_VERSION,
              "empty_cli_path": True, "preserved_create_inputs": True, "variants": checks,
              "extended_headers": headers}
    (out / "evidence.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("Verified packaged TAR reads and writes for " + ", ".join(FORMATS))


if __name__ == "__main__":
    main()
