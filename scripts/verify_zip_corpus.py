#!/usr/bin/env python3
"""Replay a small deterministic ZIP corruption corpus against the ArcForge CLI."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import random
import struct
import subprocess
from tempfile import TemporaryDirectory
import zipfile
import zlib

ROOT = Path(__file__).resolve().parents[1]
SEED = 43
MUTATIONS_PER_ENTRY = 8
COMMAND_TIMEOUT = 5
EXPECTED_ENTRY_COUNTS = {"zip": 2, "zip64": 1}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def invoke(cli, source, argv, expected_exit, *, stderr=False):
    before = digest(source.read_bytes())
    result = subprocess.run(
        [cli, argv[0], source, *argv[1:], "--json"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        env={**os.environ, "PATH": ""},
        timeout=COMMAND_TIMEOUT,
        check=False,
    )
    require(digest(source.read_bytes()) == before, f"{source.name}: source changed")
    payload, unexpected = (result.stderr, result.stdout) if stderr else (result.stdout, result.stderr)
    require(
        result.returncode == expected_exit and payload and not unexpected,
        f"{source.name}: {argv}, expected exit {expected_exit}, got {result.returncode}",
    )
    return json.loads(payload)["data"]


def incomplete_or_trailing(cli, source, expected):
    exit_code = 8 if expected == "incomplete" else 9
    result = invoke(cli, source, ["list"], exit_code, stderr=True)
    require(
        result["open_failure"]["kind"] == expected,
        f"{source.name}: expected {expected}, got {result['open_failure']['kind']}",
    )
    if expected == "damaged":
        require(result["open_failure"]["problem"] == "there is data after the end of the archive",
                f"{source.name}: damaged end must identify the trailing data")
    return {"exit_code": exit_code, "kind": expected, "sha256": digest(source.read_bytes())}


def independent_payload_rejects(data, index):
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            archive.read(archive.infolist()[index])
    except (zipfile.BadZipFile, EOFError, zlib.error):
        return True
    return False


def verify_payload_mutations(cli, directory, source, original, entries, rng):
    observations = []
    for index, info in enumerate(entries):
        name_bytes, extra_bytes = struct.unpack_from("<HH", original, info.header_offset + 26)
        start = info.header_offset + 30 + name_bytes + extra_bytes
        possible_bits = range(8 * info.compress_size)
        candidates = rng.sample(possible_bits, k=min(len(possible_bits), MUTATIONS_PER_ENTRY * 2))
        accepted_cases = 0
        for bit in candidates:
            offset = start + bit // 8
            mask = 1 << (bit % 8)
            changed = bytearray(original)
            changed[offset] ^= mask
            if not independent_payload_rejects(changed, index):
                continue
            path = directory / f"{source.stem}-entry-{index}-bit-{bit}.zip"
            path.write_bytes(changed)
            report = invoke(cli, path, ["test", "--entry", str(index)], 10)["report"]
            require(
                report["outcome"] == "damaged" and report["damaged"] == 1
                and report["verified"] == 0 and report["bytes_verified"] == 0
                and not report["whole_archive"] and len(report["entries"]) == 1
                and report["entries"][0]["entry_id"] == index
                and report["entries"][0]["name"] == info.filename
                and report["entries"][0]["result"] == "damaged",
                f"{path.name}: the checksum test must mark this entry as damaged",
            )
            observations.append({
                "entry_id": index, "path": info.filename, "byte_offset": offset,
                "bit_mask": mask, "sha256": digest(changed), "outcome": "damaged", "exit_code": 10,
            })
            accepted_cases += 1
            if accepted_cases == MUTATIONS_PER_ENTRY:
                break
        require(accepted_cases == MUTATIONS_PER_ENTRY, f"{source.name}: insufficient mutations for {info.filename}")
    return observations


def verify_variant(cli, directory, variant, fixture, rng):
    original = bytes.fromhex((ROOT / fixture["fixture"]).read_text(encoding="utf-8"))
    require(len(original) <= 1024, f"{variant}: fixture exceeds the corpus size budget")
    require(digest(original) == fixture["archive_sha256"], f"{variant}: fixture digest changed")
    source = directory / fixture["archive"]
    source.write_bytes(original)
    with zipfile.ZipFile(io.BytesIO(original)) as archive:
        entries = archive.infolist()
        require(archive.testzip() is None, f"{variant}: unmodified fixture checksum failed")
        require(len(entries) == EXPECTED_ENTRY_COUNTS[variant], f"{variant}: unexpected entry count")
        expected = [(entry["path"], entry["size"], entry["crc32"]) for entry in fixture["entries"]]
        require(
            [(entry.filename, entry.file_size, entry.CRC) for entry in entries] == expected,
            f"{variant}: reference inventory differs from manifest",
        )
        comment_bytes = len(archive.comment)
    report = invoke(cli, source, ["test"], 0)["report"]
    require(
        report["outcome"] == "verified" and report["verified"] == len(entries)
        and report["whole_archive"] and report["bytes_verified"] == sum(entry.file_size for entry in entries),
        f"{variant}: unmodified fixture must fully verify",
    )

    truncations = []
    for count in (1, comment_bytes + 4, comment_bytes + 22):
        path = directory / f"{variant}-last-{count}-bytes-removed.zip"
        path.write_bytes(original[:-count])
        truncations.append({"removed_bytes": count, **incomplete_or_trailing(cli, path, "incomplete")})

    empty = io.BytesIO()
    with zipfile.ZipFile(empty, mode="w"):
        pass
    comment = empty.getvalue() + b"tail"
    comment_length_offset = len(original) - comment_bytes - 2
    cut_comment = directory / f"{variant}-cut-comment-with-embedded-footer.zip"
    cut_comment.write_bytes(
        original[:comment_length_offset] + struct.pack("<H", len(comment)) + comment[:-1],
    )

    trailing = directory / f"{variant}-trailing-data.zip"
    trailing.write_bytes(original + b"extra bytes")
    return {
        "fixture": fixture["fixture"],
        "source_sha256": fixture["archive_sha256"],
        "verified_entries": report["verified"],
        "truncations": truncations,
        "cut_comment_with_embedded_footer": incomplete_or_trailing(cli, cut_comment, "incomplete"),
        "trailing": incomplete_or_trailing(cli, trailing, "damaged"),
        "payload_mutations": verify_payload_mutations(cli, directory, source, original, entries, rng),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--source", required=True, help="source revision used to build the executable")
    parser.add_argument("--output", type=Path, required=True, help="new report file")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    build_info = cli.with_name("BUILD-INFO.json")
    if build_info.is_file():
        build = json.loads(build_info.read_text(encoding="utf-8"))
        require(build["source_commit"] == args.source and not build["source_dirty"],
                "package must match the specified clean source")
    manifest = (ROOT / "release" / "zip-fixtures.json").read_bytes()
    fixtures = json.loads(manifest)["variants"]
    require(fixtures.keys() == EXPECTED_ENTRY_COUNTS.keys(), "corpus requires classic ZIP and ZIP64")
    cli_hash = digest(cli.read_bytes())
    rng = random.Random(SEED)
    with args.output.open("x", encoding="utf-8") as output, TemporaryDirectory() as scratch:
        variants = {
            variant: verify_variant(cli, Path(scratch), variant, fixture, rng)
            for variant, fixture in fixtures.items()
        }
        require(digest(cli.read_bytes()) == cli_hash, "executable changed during the corpus replay")
        json.dump({
            "seed": SEED, "mutations_per_entry": MUTATIONS_PER_ENTRY,
            "command_timeout_seconds": COMMAND_TIMEOUT, "source_commit": args.source,
            "source_provenance": "package-build-info" if build_info.is_file() else "supplied",
            "harness_sha256": digest(Path(__file__).read_bytes()),
            "manifest_sha256": digest(manifest),
            "executable_sha256": cli_hash, "platform": platform.system(),
            "architecture": platform.machine(), "python": platform.python_version(),
            "variants": variants,
        }, output, indent=2, ensure_ascii=False)
        output.write("\n")


if __name__ == "__main__":
    main()
