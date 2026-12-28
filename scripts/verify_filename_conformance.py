#!/usr/bin/env python3
"""Bounded independent ZIP filename acceptance; no GUI or third-party Python packages.

Every CLI invocation is a fresh process with stdin closed and a 20-second limit.
Generated archives stay in the requested new directory, never in the repository.
"""
import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys
import time
import zipfile


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def digest(data):
    return sha256(data).hexdigest()


def fixture(entries, *, unix=True):
    """Use Python's independent writer, then patch equal-length raw ZIP names."""
    output = BytesIO()
    replacements = []
    with zipfile.ZipFile(output, "w") as archive:
        archive.comment = b"Archive comment remains raw: \xff\x82"
        for ordinal, entry in enumerate(entries):
            name, codec, comment, content = entry
            if codec == "utf-8":
                stored_name = name
            else:
                raw = name.encode(codec, errors="strict")
                stored_name = f"{ordinal:04d}" + "x" * (len(raw) - 4)
                require(len(stored_name) == len(raw), "placeholder length")
                replacements.append((stored_name.encode(), raw))
            info = zipfile.ZipInfo(stored_name, (2024, 1, 2, 3, 4, 6))
            info.create_system = 3 if unix else 0
            info.external_attr = (0o100644 << 16) if unix else 0x20
            info.compress_type = zipfile.ZIP_DEFLATED if ordinal % 2 == 0 else zipfile.ZIP_STORED
            info.comment = comment
            archive.writestr(info, content)
    data = output.getvalue()
    for placeholder, raw in replacements:
        require(data.count(placeholder) == 2, "one local and one central name")
        data = data.replace(placeholder, raw)
    return data


def raw_records(data):
    """Independent on-disk parser for the controlled classic-ZIP fixtures."""
    footer = data.rfind(b"PK\x05\x06")
    count = struct.unpack_from("<H", data, footer + 10)[0]
    offset = struct.unpack_from("<I", data, footer + 16)[0]
    records = []
    for _ in range(count):
        require(data[offset:offset + 4] == b"PK\x01\x02", "central signature")
        size = struct.unpack_from("<I", data, offset + 20)[0]
        nlen, xlen, clen = struct.unpack_from("<HHH", data, offset + 28)
        local = struct.unpack_from("<I", data, offset + 42)[0]
        lnlen, lxlen = struct.unpack_from("<HH", data, local + 26)
        start = local + 30 + lnlen + lxlen
        central = data[offset:offset + 46 + nlen + xlen + clen]
        records.append({
            "local_record": data[local:start + size],
            "central_without_offset": central[:42] + b"\0" * 4 + central[46:],
            "local_name": data[local + 30:local + 30 + lnlen],
            "central_name": data[offset + 46:offset + 46 + nlen],
            "local_flags": struct.unpack_from("<H", data, local + 6)[0],
            "central_flags": struct.unpack_from("<H", data, offset + 8)[0],
            "local_extra": data[local + 30 + lnlen:start],
            "central_extra": data[offset + 46 + nlen:offset + 46 + nlen + xlen],
            "comment": data[offset + 46 + nlen + xlen:offset + 46 + nlen + xlen + clen],
            "compressed": data[start:start + size],
            "method": struct.unpack_from("<H", data, offset + 10)[0],
        })
        offset += len(central)
    return records, data[footer + 22:]


def read_independently(path, entries):
    with zipfile.ZipFile(path) as archive:
        infos = archive.infolist()
        require([item.filename for item in infos] == [entry[0] for entry in entries], "independent full names")
        require(archive.testzip() is None, "independent whole-archive CRC")
        require(archive.comment == b"Archive comment remains raw: \xff\x82", "raw EOCD comment")
        for info, (name, codec, comment, content) in zip(infos, entries):
            require(info.flag_bits & 0x800, f"EFS on {name}")
            require(archive.read(info) == content, f"independent payload {name}")
            require(info.comment == comment.decode(codec, errors="strict").encode(), f"independent comment {name}")
        destination = path.with_suffix(".python-output")
        archive.extractall(destination)
        for name, _, _, content in entries:
            require((destination / name).read_bytes() == content, f"independent output path {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=False)
    started = time.monotonic()
    report = {
        "schema_version": 1,
        "platform": platform.platform(),
        "independent_tool": {"name": "CPython zipfile", "version": sys.version, "zlib": zipfile.zlib.ZLIB_RUNTIME_VERSION},
        "options": {"zipfile_read": "ZipFile(path); infolist/read/testzip/extractall; default UTF-8/EFS policy",
                    "legacy_fixture_writer": "ZipFile.writestr Stored/Deflate, equal-length raw-header substitution",
                    "cli_timeout_seconds": 20, "stdin": "DEVNULL"},
        "source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
        "working_tree": subprocess.check_output(["git", "status", "--porcelain"], text=True).splitlines(),
        "scenarios": [], "commands": [],
        "limitations": [
            "Python zipfile is not used as the oracle for invalid/conflicting Unicode extras or encrypted masking.",
            "Replacement payload and standalone comment editing remain future integrated workflows; core serialization primitives cover their metadata contract.",
            "Native picker/keyboard/remember/reset evidence is produced by the separately bounded native capture suite.",
        ],
    }

    def run(command, archive, *options, expected=0, locale="C"):
        env = os.environ.copy()
        env.update({"LC_ALL": locale, "LANG": locale})
        argv = [str(cli), *command.split(), str(archive), *map(str, options), "--json"]
        result = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True, timeout=20, env=env)
        report["commands"].append({"argv": argv, "LC_ALL": locale, "exit_code": result.returncode})
        require(result.returncode == expected, f"{command}: expected {expected}, got {result.returncode}\n{result.stdout!r}\n{result.stderr!r}")
        return json.loads(result.stdout or result.stderr)["data"]

    unicode_entry = ("unicode/文-🙂-cafe\u0301.txt", "utf-8", "комментарий".encode(), b"Unicode payload\n")
    for codec, name, comment in [
        ("cp866", "russian/Привет.txt", "Комментарий"),
        ("windows-1251", "windows/Здравствуйте.txt", "Комментарий"),
        ("cp850", "western/Søren-©.txt", "Résumé"),
    ]:
        python_codec = "cp1251" if codec == "windows-1251" else codec
        entries = [(name, python_codec, comment.encode(python_codec), (codec + " payload\n").encode()), unicode_entry]
        source = directory / f"{codec}.zip"
        original = fixture(entries)
        source.write_bytes(original)
        listing = run("list", source)
        require(listing["entries"][0]["name"]["state"] == "provisional", "legacy starts unresolved")
        require(listing["entries"][1]["name"]["provenance"] == "declared_utf8", "declared Unicode")
        revision = listing["metadata_revision"]
        # Unix ZIP names can be written as bytes on byte-oriented filesystems.
        # A DOS ZIP uses the displayed interpretation even on those systems.
        dos = directory / f"{codec}-dos.zip"
        dos_bytes = fixture(entries, unix=False)
        dos.write_bytes(dos_bytes)
        raw = name.encode(python_codec)
        for archive in (source, dos):
            output = directory / f"{archive.stem}-ordinary"
            extracted = run("extract", archive, "--output", output)["report"]
            require(extracted["completed_entries"] == [0, 1] and extracted["files_written"] == 2
                    and extracted["crc32_verified"], f"both files verified in {archive.name}")
            if archive == source and os.name == "posix" and sys.platform != "darwin":
                placed = os.fsdecode(raw)
                require(not extracted.get("guessed_names"), "raw Unix filename needs no guess")
            else:
                placed = raw.decode("cp437")
                require(listing["entries"][0]["name"]["display"] == placed, "independent CP437 display")
                guesses = extracted["guessed_names"]
                require(len(guesses) == 1 and guesses[0]["entry_id"] == 0
                        and guesses[0]["encoding"] == "cp437" and guesses[0]["path"] == placed,
                        f"only the legacy filename was guessed in {archive.name}")
            require((output / placed).read_bytes() == entries[0][3], "ordinary legacy payload")
            require((output / unicode_entry[0]).read_bytes() == unicode_entry[3], "ordinary Unicode payload")
        require(dos.read_bytes() == dos_bytes, "DOS source byte preservation")
        rejected = directory / f"{codec}-rejected"
        failure = run("extract", source, "--names", "stop", "--output", rejected, expected=4)
        require(failure["filename_resolution"]["affected_entry_ids"] == [0], "structured unresolved IDs")
        require(not rejected.exists(), "preflight failure before placement")
        tested = run("test", source)
        require(tested["report"]["whole_archive"], "whole archive Test scope")
        require([item["entry_id"] for item in tested["report"]["entries"]] == [0, 1], "whole archive Test addresses unresolved IDs")
        require(tested["report"]["outcome"] == "verified", "whole archive Test outcome")
        require(all(item["result"] == "verified" for item in tested["report"]["entries"]), "whole archive CRC verification")

        profile = directory / f"{codec}.json"
        run("names export-profile", source, "--filename-encoding", codec, "--output", profile)
        for locale in ["C", "en_US.UTF-8", "ru_RU.UTF-8"]:
            restored = run("list", source, "--filename-profile", profile, locale=locale)
            require([entry["name"]["display"] for entry in restored["entries"]] == [name, unicode_entry[0]], "locale-independent profile")
            require([entry["id"] for entry in restored["entries"]] == [0, 1], "stable ordinals")
        preview = run("names preview", source, "--filename-encoding", codec)
        require(preview["can_place"], "name preview paths")
        require(preview["rows"][0]["proposed_path"] == name, "preview full legacy path")
        before_conversion = run("names convert", source, "--filename-profile", profile,
                                "--comment-encoding", codec, "--dry-run", "--metadata-revision", revision)
        require(before_conversion["rows"][0]["comment_after"] == comment, "explicit comment preview")
        require(before_conversion["rows"][0]["representation_changed"], "same-visible-name representation change")
        converted = directory / f"{codec}-utf8.zip"
        saved = run("names convert", source, "--filename-profile", profile, "--comment-encoding", codec,
                    "--metadata-revision", revision, "--output", converted)
        require(saved["report"]["entries_converted"] == 1, "only legacy representation changes")
        read_independently(converted, entries)
        old_records, old_comment = raw_records(original)
        new_records, new_comment = raw_records(converted.read_bytes())
        for old, new in zip(old_records, new_records):
            require(old["compressed"] == new["compressed"], "compressed payload byte preservation")
            require(old["method"] == new["method"], "compression method preservation")
            require(new["local_name"] == new["central_name"], "matching local/central UTF-8 bytes")
            require(new["local_flags"] & 0x800 and new["central_flags"] & 0x800, "both EFS flags")
        require(old_records[1] == new_records[1], "already-UTF-8 record raw preservation")
        require(old_comment == new_comment, "raw archive comment preservation")
        require(source.read_bytes() == original, "source byte preservation")
        report["scenarios"].append({"codec": codec, "source_sha256": digest(original),
                                   "converted_sha256": digest(converted.read_bytes()),
                                   "entries": 2, "result": "passed"})

    # Select exactly one of two indistinguishable legacy names by ordinal. An
    # unrelated duplicate survives byte-for-byte; it cannot be looked up by name.
    duplicate = directory / "duplicate.zip"
    original = fixture([
        ("Søren.txt", "cp850", b"", b"first"),
        ("Søren.txt", "cp850", b"", b"second"),
    ])
    duplicate.write_bytes(original)
    revision = run("list", duplicate)["metadata_revision"]
    selected = directory / "selected.zip"
    run("names convert", duplicate, "--entry", 0, "--entry-encoding", "0=cp850",
        "--metadata-revision", revision, "--output", selected)
    before, _ = raw_records(original)
    after, _ = raw_records(selected.read_bytes())
    require(before[1] == after[1], "unselected unresolved duplicate raw preserved")
    require(after[0]["local_name"] == "Søren.txt".encode(), "selected ordinal converted")
    with zipfile.ZipFile(selected) as archive:
        require([archive.read(info) for info in archive.infolist()] == [b"first", b"second"], "independent duplicate ordinal payloads")
    require(duplicate.read_bytes() == original, "duplicate source preserved")
    report["scenarios"].append({"scenario": "selected duplicate ordinal", "result": "passed"})
    report["elapsed_seconds"] = round(time.monotonic() - started, 3)
    report["result"] = "passed"
    (directory / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps({"result": report["result"], "scenarios": len(report["scenarios"]),
                      "commands": len(report["commands"]), "report": str(directory / "report.json")}, indent=2))


if __name__ == "__main__":
    main()

