#!/usr/bin/env python3
"""Verify packaged TAR operations against CPython's independent tarfile reader."""

import argparse
import bz2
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


FORMATS = {"tar": "", "tar.gz": "gz", "tar.bz2": "bz2", "tar.xz": "xz"}
ENCODERS = {"": bytes, "gz": lambda data: gzip.compress(data, mtime=0),
            "bz2": bz2.compress, "xz": lzma.compress}
DIRECTORIES = ("Field Notes", "Field Notes/Empty")
FILES = {"Field Notes/Report.txt": b"ArcForge synthetic TAR payload.\n",
         "Field Notes/Sample.bin": bytes(range(256))}
TIMESTAMP = 1_768_473_000


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def write_reference(path, codec):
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
        reference.write(ENCODERS[codec](payloads.getvalue()))


def independent_read(path, codec, expected):
    with tarfile.open(path, f"r:{codec}" if codec else "r:") as archive:
        members = archive.getmembers()
        require(len(members) == len(DIRECTORIES) + len(expected), f"Wrong entry count: {path.name}")
        require({member.name for member in members if member.isdir()} == set(DIRECTORIES),
                f"Wrong directories: {path.name}")
        files = {member.name: archive.extractfile(member).read() for member in members if member.isfile()}
        require(files == expected, f"Unexpected independent TAR payloads: {path.name}")
    return {name: digest(payload) for name, payload in files.items()}


def verify_variant(cli, workspace, disk_source, variant, codec):
    workspace.mkdir()
    reference = workspace / f"reference.{variant}"
    created = workspace / f"created.{variant}"
    renamed = workspace / f"renamed.{variant}"
    extracted = workspace / "extracted"
    write_reference(reference, codec)
    original = digest(reference.read_bytes())
    independent_read(reference, codec, FILES)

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
    # Bare ustar has a header checksum only. Compressed streams can
    # additionally verify the contents through the wrapper's checksum.
    tested = invoke("test", reference, "--json", expected_exit=0 if codec else 11)["report"]
    expected_outcome = "verified" if codec else "unverified"
    expected_result = "verified" if codec else "unsupported"
    require(tested["outcome"] == expected_outcome and tested["whole_archive"] is True
            and tested["damaged"] == 0 and len(tested["entries"]) == len(entries)
            and all(entry["result"] == expected_result for entry in tested["entries"]),
            f"Wrong integrity test evidence for {variant}")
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
    created_hashes = independent_read(created, codec, FILES)

    entry_id = names["Field Notes/Report.txt"]["id"]
    report = invoke("rename", reference, "--entry", str(entry_id), "--name", "Renamed.txt",
                    "--output", renamed, "--json")
    require(report["entries_renamed"] == 1, f"Rename did not publish a new {variant}")
    renamed_files = FILES.copy()
    renamed_files["Field Notes/Renamed.txt"] = renamed_files.pop("Field Notes/Report.txt")
    renamed_hashes = independent_read(renamed, codec, renamed_files)
    require(digest(reference.read_bytes()) == original, f"Modified the original {variant}")
    return {"reference_sha256": original, "preserved_source": True,
            "entries": sorted(names), "test": tested["outcome"],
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
    checks = {variant: verify_variant(cli, out / variant, inputs / DIRECTORIES[0], variant, codec)
              for variant, codec in FORMATS.items()}
    require(all((inputs / name).read_bytes() == data for name, data in FILES.items()),
            "Creating the archive changed its input files")
    report = {"independent_implementation": "CPython tarfile", "version": sys.version.split()[0],
              "empty_cli_path": True, "preserved_create_inputs": True, "variants": checks}
    (out / "evidence.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("Verified packaged TAR reads and writes for " + ", ".join(FORMATS))


if __name__ == "__main__":
    main()
