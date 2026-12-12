#!/usr/bin/env python3
"""Fill in what the conformance manifest expects, from readers that are not ArcForge.

The harness in crates/core/src/archive/conformance runs every provider over the
fixtures in tests/fixtures/conformance-manifest.json and compares ArcForge with
the entries recorded there. This script records them: each fixture's SHA-256,
and the path, kind, size and SHA-256 of every entry, as an independent reader
finds them. A negative case with a reference file of its own gets that file's
SHA-256.

  zip, zip64      CPython zipfile
  tar-*           CPython tarfile (with lzma for .tar.xz)
  7z              7-Zip (7zz or 7z)
  rar             UnRAR 7 (ARCFORGE_UNRAR, or unrar on PATH)
  streams         the payload table of the corpus the fixture comes from
  zip-recovered   the entries of the fixture it is cut from

Everything else in the manifest is written by hand and kept as it is.

    python3 -I scripts/update_conformance_manifest.py           rewrite the manifest
    python3 -I scripts/update_conformance_manifest.py --check   fail if it is stale

Run it after changing a fixture or adding one; review the diff, since it is the
expectation every provider is held to. --check does not compare the readers'
versions: another version that finds the same entries confirms them. CI runs it
in the stream-interop job.
"""

import argparse
import difflib
import hashlib
import io
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "tests" / "fixtures" / "conformance-manifest.json"
STREAMS = {"gzip", "zlib", "bzip2", "xz", "lzma-alone", "zstd", "brotli", "lzip", "compress"}


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def hex_bytes(text):
    return bytes.fromhex("".join(text.split()))


def source_bytes(source):
    path, _, member = source.partition("#")
    file = ROOT / path
    if path.endswith(".hex"):
        text = file.read_text()
        if not member:
            return hex_bytes(text)
        lines = text.splitlines()
        start = [line.strip() for line in lines].index(member) + 1
        body = []
        for line in lines[start:]:
            if not re.fullmatch(r"[0-9A-Fa-f]*", line):
                break
            body.append(line)
        return hex_bytes("".join(body))
    if path.endswith(".txt"):
        for line in file.read_text().splitlines():
            if not line.startswith("#") and line.split(" ")[0] == member:
                return hex_bytes(line.rsplit(" ", 1)[1])
        raise SystemExit(f"{source}: no member {member}")
    return file.read_bytes()


def corpus_payloads(path):
    """The `# payload name size sha256` table of a stream corpus."""
    payloads = {}
    for line in (ROOT / path).read_text().splitlines():
        fields = line.split()
        if fields[:2] == ["#", "payload"]:
            payloads[fields[2]] = (int(fields[3]), fields[4])
    return payloads


def mutate(fixture_id, data, mutations):
    """The positive fixtures only cut their parent short."""
    for mutation in mutations:
        if "truncate" in mutation:
            keep = mutation["truncate"]
            data = data[:keep] if keep >= 0 else data[:keep]
        elif "cut_at" in mutation:
            needle = bytes.fromhex(mutation["cut_at"]["hex"])
            at = data.rfind(needle) if mutation["cut_at"].get("last") else data.find(needle)
            if at < 0:
                raise SystemExit(f"{fixture_id}: cut_at not found")
            data = data[:at]
        else:
            raise SystemExit(f"{fixture_id}: a positive fixture only truncates or cuts")
    return data


def entry(path, kind, data=None):
    item = {"path": path, "kind": kind}
    if kind == "file":
        item["size"] = len(data)
        item["sha256"] = sha256(data)
    return item


def python_tool():
    return {"name": "CPython", "version": sys.version.split()[0]}


def read_zip(data):
    entries = []
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for info in archive.infolist():
            if info.is_dir():
                entries.append(entry(info.filename.rstrip("/"), "directory"))
            else:
                entries.append(entry(info.filename, "file", archive.read(info)))
    return {"name": "CPython zipfile", "version": sys.version.split()[0]}, entries


def read_tar(data):
    entries = []
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:*") as archive:
        for member in archive.getmembers():
            path = member.name
            while path.startswith("./"):
                path = path[2:]
            path = path.rstrip("/")
            # ArcForge does not list the archive's own ./ folder.
            if path in ("", "."):
                continue
            if member.isdir():
                entries.append(entry(path, "directory"))
            elif member.issym():
                entries.append(entry(path, "symlink"))
            elif member.isfile() or member.islnk():
                entries.append(entry(path, "file", archive.extractfile(member).read()))
            else:
                entries.append(entry(path, "special"))
    return {"name": "CPython tarfile", "version": sys.version.split()[0]}, entries


def program(names, variable=None):
    if variable and os.environ.get(variable):
        return os.environ[variable]
    for name in names:
        found = shutil.which(name)
        if found:
            return found
    raise SystemExit(f"install {' or '.join(names)} to read this fixture")


def tree_bytes(root):
    found = {}
    for folder, _, files in os.walk(root):
        for name in files:
            full = pathlib.Path(folder) / name
            found[full.relative_to(root).as_posix()] = full.read_bytes()
    return found


def read_7z(data, scratch, password):
    seven = program(["7zz", "7z"])
    archive = scratch / "fixture.7z"
    archive.write_bytes(data)
    banner = subprocess.run([seven], capture_output=True, text=True).stdout
    version = re.search(r"7-Zip[^:]*?(\d+\.\d+)", banner).group(1)
    # 7-Zip asks for a password it needs, and reads the answer from standard
    # input, so the password stays out of the arguments.
    answer = f"{password}\n" if password else ""
    listing = subprocess.run(
        [seven, "l", "-slt", "-ba", str(archive)],
        input=answer,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    out = scratch / "7z"
    subprocess.run(
        [seven, "x", "-y", "-bd", "-bso0", f"-o{out}", str(archive)],
        input=answer,
        text=True,
        check=True,
    )
    files = tree_bytes(out)
    entries = []
    for block in listing.strip().split("\n\n"):
        fields = dict(line.split(" = ", 1) for line in block.splitlines() if " = " in line)
        path = fields["Path"].replace(os.sep, "/")
        if fields.get("Attributes", "").startswith("D") or fields.get("Folder") == "+":
            entries.append(entry(path, "directory"))
        else:
            entries.append(entry(path, "file", files[path]))
    return {"name": "7-Zip", "version": version}, entries


def read_rar(data, scratch, password):
    unrar = program(["unrar"], "ARCFORGE_UNRAR")
    archive = scratch / "fixture.rar"
    archive.write_bytes(data)
    key = f"-p{password}" if password else "-p-"
    banner = subprocess.run([unrar], capture_output=True, text=True).stdout
    version = re.search(r"UNRAR (\d+\.\d+)", banner).group(1)
    listing = subprocess.run(
        [unrar, "lt", key, str(archive)], capture_output=True, text=True, check=True
    ).stdout
    out = scratch / "rar"
    out.mkdir()
    # RAR 7.23's fixture declares a 4224 MiB dictionary for a few kilobytes;
    # UnRAR 7 refuses that without a larger limit, and then uses little memory.
    subprocess.run(
        [unrar, "x", "-idq", "-y", "-md5g", key, str(archive), f"{out}{os.sep}"], check=True
    )
    files = tree_bytes(out)
    entries = []
    for block in re.split(r"\n\s*\n", listing):
        fields = {}
        for line in block.splitlines():
            name, colon, value = line.strip().partition(": ")
            if colon:
                fields[name] = value
        if "Name" not in fields or "Type" not in fields:
            continue
        path = fields["Name"]
        if fields["Type"] == "Directory":
            entries.append(entry(path, "directory"))
        elif fields["Type"] == "File":
            entries.append(entry(path, "file", files[path]))
        else:
            entries.append(entry(path, "symlink"))
    return {"name": "UnRAR", "version": version}, entries


def stream_name(fixture, data):
    """The name a stream's file has: gzip's stored name, else the file name without its suffix."""
    if fixture["format"] == "gzip" and data[3] & 0x08:
        at = 10 + (2 + int.from_bytes(data[10:12], "little") if data[3] & 0x04 else 0)
        return data[at : data.index(0, at)].decode("latin-1")
    return fixture["name"].rsplit(".", 1)[0]


def read_stream(fixture, data):
    path = fixture["source"].partition("#")[0]
    member = fixture["source"].partition("#")[2]
    payload = None
    for line in (ROOT / path).read_text().splitlines():
        fields = line.split(" ")
        if not line.startswith("#") and fields[0] == member:
            payload = fields[1]
    size, digest = corpus_payloads(path)[payload]
    item = {"path": stream_name(fixture, data), "kind": "file", "size": size, "sha256": digest}
    return {"name": "corpus payload table", "version": path}, [item]


def expectations(fixture, manifest, scratch):
    if fixture.get("from"):
        parent = next(item for item in manifest["fixtures"] if item["id"] == fixture["from"])
        data = mutate(fixture["id"], fixture_bytes(parent, manifest), fixture.get("mutation", []))
        return data, parent["expected_by"], [dict(item) for item in parent["entries"]]
    data = mutate(fixture["id"], source_bytes(fixture["source"]), fixture.get("mutation", []))
    format_id = fixture["format"]
    if format_id in ("zip", "zip64"):
        reader, entries = read_zip(data)
    elif format_id.startswith("tar-"):
        reader, entries = read_tar(data)
    elif format_id == "7z":
        reader, entries = read_7z(data, scratch, fixture.get("password"))
    elif format_id == "rar":
        reader, entries = read_rar(data, scratch, fixture.get("password"))
    elif format_id in STREAMS:
        reader, entries = read_stream(fixture, data)
    else:
        raise SystemExit(f"{fixture['id']}: no independent reader for {format_id}")
    for number, item in enumerate(entries):
        item["id"] = number
    return data, reader, entries


def fixture_bytes(fixture, manifest):
    if fixture.get("from"):
        parent = next(item for item in manifest["fixtures"] if item["id"] == fixture["from"])
        return mutate(fixture["id"], fixture_bytes(parent, manifest), fixture.get("mutation", []))
    return mutate(fixture["id"], source_bytes(fixture["source"]), fixture.get("mutation", []))


ENTRY_ORDER = ["id", "path", "kind", "size", "sha256"]


def apple_double_members(entries):
    """Each ._name file and the item it describes, by the AppleDouble naming rule."""
    members = []
    for item in entries:
        folder, _, name = item["path"].rpartition("/")
        if item["kind"] == "file" and name.startswith("._"):
            described = name[2:]
            path = described if not folder else f"{folder}/{described}"
            members.append({"member": item["path"], "describes": "" if described == "." else path})
    return members


def compact(value, indent=0):
    """JSON with short objects and lists on one line, for reviewable diffs."""
    flat = json.dumps(value, ensure_ascii=False)
    if len(flat) + indent <= 180 or not isinstance(value, (dict, list)):
        return flat
    pad = " " * (indent + 2)
    if isinstance(value, dict):
        items = [f"{pad}{json.dumps(key, ensure_ascii=False)}: {compact(item, indent + 2)}" for key, item in value.items()]
        return "{\n" + ",\n".join(items) + "\n" + " " * indent + "}"
    items = [pad + compact(item, indent + 2) for item in value]
    return "[\n" + ",\n".join(items) + "\n" + " " * indent + "]"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--check", action="store_true", help="fail when the manifest is stale")
    arguments = parser.parse_args()
    text = MANIFEST.read_text(encoding="utf-8")
    manifest = json.loads(text)
    with tempfile.TemporaryDirectory(prefix="arcforge-manifest-") as temporary:
        for number, fixture in enumerate(manifest["fixtures"]):
            scratch = pathlib.Path(temporary) / str(number)
            scratch.mkdir()
            data, reader, entries = expectations(fixture, manifest, scratch)
            fixture["input_sha256"] = sha256(data)
            known = fixture["expected_by"]
            if not (arguments.check and known["name"] == reader["name"]):
                fixture["expected_by"] = reader
            fixture["entries"] = [{key: item[key] for key in ENTRY_ORDER if key in item} for item in entries]
            if fixture.get("transformed", {}).get("kind") == "apple_double_metadata":
                fixture["transformed"]["members"] = apple_double_members(fixture["entries"])
    for case in manifest["negative"]:
        if case.get("source"):
            case["source_sha256"] = sha256(source_bytes(case["source"]))
    updated = compact(manifest) + "\n"
    if arguments.check:
        if updated != text:
            sys.stdout.writelines(
                difflib.unified_diff(
                    text.splitlines(True), updated.splitlines(True), "committed", "as read now", n=1
                )
            )
            sys.exit(f"{MANIFEST.relative_to(ROOT)} is stale: run {pathlib.Path(__file__).name}")
        print(f"{len(manifest['fixtures'])} fixtures read as {MANIFEST.relative_to(ROOT)} says")
        return
    MANIFEST.write_text(updated, encoding="utf-8")


if __name__ == "__main__":
    main()
