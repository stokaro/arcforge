#!/usr/bin/env python3
"""Check an identified delivered ArcForge CLI with independent archive readers."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import unicodedata
import zipfile


FILES = {
    "Guide.txt": b"Original ArcForge conversion fixture.\n",
    "Folder/Čtení.txt": "Dva soubory v archivu.\n".encode(),
    "Folder/Binary.dat": b"\x00\xfd\x80\x00\n",
    "Folder/Blank.txt": b"",
}
FOLDERS = {"Folder/", "Empty/"}
MODES = {
    "Guide.txt": 0o600,
    "Folder/Čtení.txt": 0o640,
    "Folder/Binary.dat": 0o644,
    "Folder/Blank.txt": 0o640,
    "Folder/": 0o711,
    "Empty/": 0o750,
}
MODIFIED = 1_767_268_800
PACKAGE_MEMBER_LIMIT = 128 * 1024 * 1024
EXTRACTED_FILE_LIMIT = 4096


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def package_members(package, target, expected_source, directory):
    archive_sha256 = digest(package)
    checksum = package.with_name(package.name + ".sha256").read_text(
        encoding="ascii"
    ).split()
    require(checksum == [archive_sha256, package.name], "Package checksum disagrees")
    suffix = "tar.gz" if target.endswith("-linux-gnu") else "zip"
    require(package.name.endswith("." + suffix), "Package has the wrong extension")
    prefix = package.name.removesuffix("." + suffix)
    require(prefix.endswith("-" + target), "Package name has the wrong target")
    cli_name = "arcforge-cli.exe" if target.endswith("-windows-msvc") else "arcforge-cli"
    wanted = {f"{prefix}/BUILD-INFO.json": 65536, f"{prefix}/{cli_name}": PACKAGE_MEMBER_LIMIT}
    found = set()

    def copy(member_name, size, regular, payload):
        if member_name in wanted:
            require(member_name not in found, f"Duplicate package member {member_name}")
            require(regular and 0 < size <= wanted[member_name], "Unexpected package member type or size")
            found.add(member_name)
            with payload(member_name) as source, (directory / member_name.split("/", 1)[1]).open("xb") as output:
                shutil.copyfileobj(source, output, length=1024 * 1024)

    if suffix == "zip":
        with zipfile.ZipFile(package) as archive:
            for info in archive.infolist():
                mode = info.external_attr >> 16
                copy(info.filename, info.file_size, not info.is_dir() and not stat.S_ISLNK(mode), archive.open)
    else:
        with tarfile.open(package, "r:gz") as archive:
            for info in archive:
                copy(info.name, info.size, info.isfile(), archive.extractfile)
    require(found == set(wanted), "Package is missing its CLI or build evidence")
    build = json.loads((directory / "BUILD-INFO.json").read_bytes())
    require(
        build["target"] == target
        and build["source_commit"] == expected_source
        and build["source_dirty"] is False,
        "Package does not carry the requested clean source and target",
    )
    cli = directory / cli_name
    cli.chmod(0o700)
    return cli, archive_sha256


def create_fixture(source):
    with zipfile.ZipFile(source, "x") as archive:
        archive.comment = b"Comment must be explicitly omitted."
        for name in sorted(FOLDERS | FILES.keys()):
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = ((stat.S_IFDIR | MODES[name]) << 16 | 0x10) if name in FOLDERS else (stat.S_IFREG | MODES[name]) << 16
            entry.extra = struct.pack("<HHBI", 0x5455, 5, 1, MODIFIED)
            archive.writestr(entry, FILES.get(name, b""), compress_type=zipfile.ZIP_DEFLATED)


def run_conversion(cli, source, target, format_name, *flags, fails_as=None):
    command = [cli, "convert", "--json", "--to", format_name, "--output", target, *flags, "--", source]
    environment = os.environ.copy()
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP"):
        environment.pop(key, None)
    environment["ARCFORGE_PORTABLE_HOME"] = str(source.parent / "settings")
    environment["PATH"] = ""
    result = subprocess.run(command, env=environment, capture_output=True, timeout=30, check=False)
    if fails_as:
        require(result.returncode == 4 and not result.stdout, "Expected operation exit 4 with JSON on stderr")
        failure = json.loads(result.stderr)
        require(
            failure["kind"] == "error" and failure["schema_version"] == 1
            and failure["data"]["exit_code"] == 4 and failure["data"]["error"]["kind"] == fails_as,
            f"Expected {fails_as}: {failure}",
        )
        return failure
    require(result.returncode == 0 and not result.stderr, result.stderr.decode(errors="replace") or "Conversion failed")
    return json.loads(result.stdout)


def compare_tree(paths, payloads, reader):
    require(len(paths) == len(set(paths)), f"{reader} returned duplicate entry names")
    require(set(paths) == FOLDERS | FILES.keys(), f"{reader} returned a different archive hierarchy")
    require(payloads == FILES, f"{reader} returned different member bytes")


def verify_zip(path):
    with zipfile.ZipFile(path, "r") as archive:
        require(not archive.comment, "The converted ZIP unexpectedly retained the source comment")
        entries = archive.infolist()
        require(all(not stat.S_ISLNK(entry.external_attr >> 16) for entry in entries), "ZIP contains a symbolic link")
        compare_tree(archive.namelist(), {entry.filename: archive.read(entry) for entry in entries if not entry.is_dir()}, "Python zipfile")
        require(all((entry.external_attr >> 16) & 0o777 == MODES[entry.filename] for entry in entries), "ZIP did not preserve ordinary permissions")


def verify_tar(path):
    with tarfile.open(path, "r:") as archive:
        entries = archive.getmembers()
        require(all(entry.isfile() or entry.isdir() for entry in entries), "TAR has an unexpected entry type")
        paths = [entry.name + "/" if entry.isdir() else entry.name for entry in entries]
        compare_tree(paths, {entry.name: archive.extractfile(entry).read(EXTRACTED_FILE_LIMIT) for entry in entries if entry.isfile()}, "Python tarfile")
        require(all(entry.mtime == MODIFIED and entry.mode & 0o777 == MODES[name] for entry, name in zip(entries, paths)), "TAR did not preserve UTC modification time and ordinary permissions")


def verify_7z(path, seven_zip):
    destination = path.parent / "seven-zip-tree"
    process = subprocess.run(
        [seven_zip, "x", "-y", path, f"-o{destination}"],
        capture_output=True, timeout=30, check=False,
    )
    require(process.returncode == 0, (process.stdout + process.stderr).decode(errors="replace"))
    paths, payloads = [], {}
    for entry in destination.rglob("*"):
        name = unicodedata.normalize("NFC", entry.relative_to(destination).as_posix())
        require(not entry.is_symlink(), "7-Zip returned a symbolic link")
        if entry.is_dir():
            paths.append(name + "/")
        else:
            require(entry.is_file() and entry.stat().st_size <= EXTRACTED_FILE_LIMIT, "7-Zip returned an unexpected file")
            paths.append(name)
            payloads[name] = entry.read_bytes()
    compare_tree(paths, payloads, "7-Zip")


def verify(package, target, expected_source, seven_zip, evidence_directory):
    reader = subprocess.run([seven_zip, "i"], capture_output=True, timeout=30, check=True)
    version = next((line for line in reader.stdout.decode(errors="replace").splitlines() if line.startswith("7-Zip")), "")
    require(bool(version), "The independent 7-Zip version could not be established")
    with tempfile.TemporaryDirectory(prefix="arcforge-conversion-", dir=evidence_directory) as folder:
        directory = Path(folder)
        cli, archive_hash = package_members(package, target, expected_source, directory)
        source = directory / "-Conversion fixture.zip"
        create_fixture(source)
        original = digest(source)

        destination = directory / "converted.tar"
        review = run_conversion(cli, source, destination, "tar", "--dry-run")
        require(review["kind"] == "conversion_review", "CLI did not return a conversion review")
        plan = review["data"]
        require(plan["source"]["format"] == "zip" and plan["destination"]["format"] == "tar-pax", "Review names the wrong providers' formats")
        require(plan["blocked_by"] == ["comments"] and not destination.exists(), "Review did not require consent before writing")
        entries = plan["entries"]
        expected_entries = {(name.removesuffix("/"), "directory", 0) for name in FOLDERS}
        expected_entries.update((name, "file", len(payload)) for name, payload in FILES.items())
        actual_entries = {(entry["path"], entry["kind"], entry["size"]) for entry in entries}
        require(actual_entries == expected_entries and len(actual_entries) == len(entries), "Review did not identify every member")
        require(len({entry["entry_id"] for entry in entries}) == len(entries), "Review lost an exact entry ID")

        for fmt, destination_format in (("zip", "zip"), ("tar", "tar-pax"), ("7z", "7z")):
            destination = directory / f"converted.{fmt}"
            run_conversion(cli, source, destination, fmt, fails_as="unsupported")
            require(not destination.exists(), "CLI created an output without comment-loss consent")
            report = run_conversion(cli, source, destination, fmt, "--allow-comment-loss")
            require(report["kind"] == "conversion" and report["data"]["destination"]["format"] == destination_format, "Conversion reported the wrong format")
            counts = report["data"]["written"]
            require(counts["files"] == len(FILES) and counts["folders"] == len(FOLDERS), "Conversion reported the wrong member counts")
            output = digest(destination)
            run_conversion(cli, source, destination, fmt, "--allow-comment-loss", fails_as="destination_exists")
            require(digest(destination) == output, "Conversion changed an occupied destination")
            require(digest(source) == original, "Conversion changed its source")
            if fmt == "zip":
                verify_zip(destination)
            elif fmt == "tar":
                verify_tar(destination)
            else:
                verify_7z(destination, seven_zip)

        return {
            "source_commit": expected_source,
            "package_sha256": archive_hash,
            "cli_sha256": digest(cli),
            "target": target,
            "host": {"os": platform.system(), "release": platform.release(), "machine": platform.machine()},
            "cli_path_empty": True,
            "source_preserved": True,
            "existing_output_preserved": True,
            "explicit_comment_loss": True,
            "independent_readers": {"zip": "Python zipfile", "tar": "Python tarfile", "7z": version},
        }


def verify_artifact(artifact, target, expected_source, seven_zip, evidence_directory):
    artifact_sha256 = os.environ["PACKAGE_ARTIFACT_DIGEST"]
    require(f"sha256:{digest(artifact)}" == artifact_sha256, "The downloaded CI artifact digest disagrees")
    suffix = "tar.gz" if target.endswith("-linux-gnu") else "zip"
    with tempfile.TemporaryDirectory(prefix="arcforge-delivery-", dir=evidence_directory) as folder:
        directory = Path(folder)
        with zipfile.ZipFile(artifact) as wrapper:
            candidates = [
                entry.filename for entry in wrapper.infolist()
                if re.fullmatch(rf"arcforge-[A-Za-z0-9.-]+-{re.escape(target)}[.]{re.escape(suffix)}", entry.filename)
            ]
            require(len(candidates) == 1, "The CI artifact must carry exactly one package for the target")
            package = candidates[0]
            for name, limit in ((package, 512 * 1024 * 1024), (package + ".sha256", 1024)):
                copies = [entry for entry in wrapper.infolist() if entry.filename == name]
                require(len(copies) == 1, "The package or its recorded checksum is missing or duplicated")
                member = copies[0]
                require(
                    0 < member.file_size <= limit and not member.is_dir() and not stat.S_ISLNK(member.external_attr >> 16),
                    "Unexpected type or size of the delivered package member",
                )
                with wrapper.open(member) as source, (directory / name).open("xb") as output:
                    shutil.copyfileobj(source, output, length=1024 * 1024)
        evidence = verify(directory / package, target, expected_source, seven_zip, evidence_directory)
    evidence["original_artifact"] = {
        "run_id": int(os.environ["PACKAGE_RUN"]),
        "run_attempt": int(os.environ["PACKAGE_ATTEMPT"]),
        "id": int(os.environ["PACKAGE_ARTIFACT_ID"]),
        "sha256": artifact_sha256.removeprefix("sha256:"),
    }
    return evidence


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--package", type=Path)
    source.add_argument("--artifact", type=Path)
    parser.add_argument("--target", required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--seven-zip", required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    require(not args.report.exists(), "Evidence must use a fresh path")
    if args.artifact:
        evidence = verify_artifact(args.artifact, args.target, args.source, args.seven_zip, args.report.parent)
    else:
        evidence = verify(args.package, args.target, args.source, args.seven_zip, args.report.parent)
    with args.report.open("x", encoding="utf-8") as report:
        json.dump(evidence, report, indent=2)
        report.write("\n")


if __name__ == "__main__":
    main()
