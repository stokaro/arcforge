#!/usr/bin/env python3
"""Fill in what the conformance manifest expects, from readers that are not ArcForge.

The harness in crates/core/src/archive/conformance runs every provider over the
fixtures in tests/fixtures/conformance-manifest.json and compares ArcForge with
the entries recorded there. This script records them: each fixture's SHA-256,
and the path, kind, size and SHA-256 of every entry, as an independent reader
finds them. A negative case with a reference file of its own gets that file's
SHA-256.

  zip, zip64      CPython zipfile, or 7-Zip for a fixture whose expected_by names it
  tar-*           CPython tarfile (with lzma for .tar.xz)
  7z              7-Zip (7zz or 7z)
  rar             UnRAR 7 (ARCFORGE_UNRAR, or unrar on PATH)
  ole-cfb         7-Zip for the storage directory and streams
  pe, object-files  7-Zip and the original LLVM bitmap and section inputs
  bsp             the lumps that struct and lzma of Python read by the table
  quake-pak, vpk, freespace-vp, homeworld-big, relic-sga, zanzarah,
  egosoft-cat, egosoft-pck
                  synthetic inputs, independently read back by the programs
                  that GAME_READERS names
  pdf                stored attachments checked with Poppler pdfdetach
  ihex, uefi        7-Zip payloads and physical records from the data-only examples
  mbr, gpt, apm, raw-disk  fixed sector ranges reported by sfdisk and mmls
  el-torito        places that xorriso reported, with the lengths of the files
  disc-sessions    sectors from which xorriso reads each session
  fat, exfat, ntfs, ext2/3/4  generator data checked by 7-Zip or icat
  vdi, vhd, vhdx, vmdk, qcow, qcow2  qemu-img round trip to a common raw disk
  dmg       hdiutil and diskutil round trips to the partitioned FAT disk
  squashfs, cramfs  files verified by unsquashfs and fsck.cramfs
  hfsplus, hfsx, apfs  what macOS reported from the mounted volume, and the
                  AppleDouble files ditto wrote for its metadata; the same
                  for the HFS+ sample inside an HFS wrapper
  apfs-snapshots  the image of each snapshot that macOS mounted with its files
  xfs, btrfs, btrfs-subvolumes, lvm  what Linux read from the mounted volume, and
                  the list from which mkfs.xfs filled a volume of version 4
  hfs             forks and Finder info that hfsutils and machfs both read
  iso9660, udf      generator trees checked by bsdtar, libudfread and the macOS UDF driver
  cue, nrg, mds, isz  generator tracks, each read back by libmirage
  cd-sectors       the user bytes of the sectors, and CPython wave for the sound
  nsis             7-Zip payload files and Python lzma header bytes
  inno             innoextract (reference reader only)
  aar              CPython field lengths and file digests from the plain aa fixture
  msi             7-Zip, msiextract and cabextract for the merge module
  wim             what wimlib-imagex listed and extracted, recorded in
                  tests/fixtures/wim/listings.json
  streams         the payload table of the corpus the fixture comes from
  packages        small readers of AR, CPIO, XAR, DEB, RPM and PKG in this
                  script, held to the digests of the files that the format's own
                  tool extracted, in the corpus the fixture comes from
  zip-recovered   the entries of the fixture it is cut from
  eml, mht, mbox  CPython email and mailbox, with ArcForge's part names
                  applied to what they parse
  tbb             the same, at the places that TheBat::Read_TBB found and
                  tests/fixtures/thebat/manifest.txt records
  tnef            what Debian's tnef extracted, recorded with the fixture's
                  SHA-256 in tests/fixtures/mail/manifest.txt
  arj             the files that arj packed, and what arj and 7-Zip extracted,
                  recorded with the fixture's SHA-256 in
                  tests/fixtures/arj/manifest.txt
  arc             the files that arc or make_old_arc.py packed, and what arc
                  and nomarch extracted, recorded with the fixture's SHA-256 in
                  tests/fixtures/arc/manifest.txt
  ace             the files that ACE 2.0 and acefile unpacked from archives of
                  make_ace.py, recorded with the fixture's SHA-256 in
                  tests/fixtures/ace/manifest.txt
  chm             the files that chmcmd packed, and what 7-Zip extracted,
                  recorded with the fixture's SHA-256 in
                  tests/fixtures/chm/manifest.txt
  installshield-cab  what unshield extracted, recorded with the fixture's
                  SHA-256 in tests/fixtures/installshield/manifest.txt
  installshield-z  what unshieldv3 extracted, recorded with the fixture's
                  SHA-256 in tests/fixtures/installshield/manifest.txt
  installshield-setup  the files that the generator packed, recorded with the
                  fixture's SHA-256 in tests/fixtures/installshield/manifest.txt
  install4j, wise, createinstall  the files that the generator packed, recorded
                  with the fixture's SHA-256 in
                  tests/fixtures/installers/manifest.txt
  godot-pck       what GodotPckTool extracted, recorded with the fixture's
                  SHA-256 in tests/fixtures/game-engines/manifest.txt
  renpy           what Ren'Py read, recorded in the same file
  rpg-maker       what rpgmad-lib decoded, recorded in the same file
  mpq             what StormLib read, recorded in the same file
  unity           what UnityPy unpacked, recorded in the same file
  asar            what @electron/asar read, recorded with the fixture's SHA-256
                  in tests/fixtures/asar/manifest.txt
  pst, pst-ansi, ost, ost-2013
                  what pffexport of libpff extracted, recorded with the
                  fixture's SHA-256 in tests/fixtures/outlook/manifest.txt
  binhex, macbinary, applesingle, appledouble  what the tools of macOS
                  decoded, recorded with the fixture's SHA-256 in
                  tests/fixtures/mac-files/manifest.txt
  stuffit         the forks that unar decoded, recorded with the fixture's
                  SHA-256 in tests/fixtures/stuffit/manifest.txt

Everything else in the manifest is written by hand and kept as it is.

    python3 -I scripts/update_conformance_manifest.py           rewrite the manifest
    python3 -I scripts/update_conformance_manifest.py --check   fail if it is stale

Run it after changing a fixture or adding one; review the diff, since it is the
expectation every provider is held to. --check does not compare the readers'
versions: another version that finds the same entries confirms them. CI runs it
in the stream-interop job.
"""

import argparse
import base64
import email
import email.header
import email.policy
import mailbox
import urllib.parse
import bz2
import difflib
import gzip
import hashlib
import io
import json
import lzma
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import wave
import zipfile
import zlib
from xml.etree import ElementTree

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "tests" / "fixtures" / "conformance-manifest.json"
PACKAGES = {"ar", "cpio", "xar", "deb", "rpm", "pkg"}
STREAMS = {"gzip", "zlib", "bzip2", "xz", "lzma-alone", "zstd", "brotli", "lzip", "lz4",
           "lzop", "compress", "szdd", "deflate-raw", "lzma2-raw"}


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def hex_bytes(text):
    return bytes.fromhex("".join(text.split()))


def source_bytes(source):
    path, _, member = source.partition("#")
    file = ROOT / path
    if member == "disk" and path.endswith(".gz"):
        with gzip.open(file, "rb") as stream:
            data = stream.read((64 << 20) + 1)
        if len(data) > 64 << 20:
            raise ValueError(f"{file} exceeds the disk fixture limit")
        return data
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


def read_tar_member(data, folder=""):
    entries = read_tar(data)[1]
    for item in entries:
        item["path"] = folder + item["path"]
    return entries


def read_ar(data):
    """Each member and its name, GNU's and BSD's long names resolved."""
    assert data[:8] == b"!<arch>\n"
    at, names, members = 8, b"", []
    while at < len(data):
        header = data[at : at + 60]
        name, size = header[:16].rstrip(b" "), int(header[48:58])
        body = data[at + 60 : at + 60 + size]
        at += 60 + size + size % 2
        if name == b"//":
            names = body
            continue
        if name in (b"/", b"/SYM64/") or name.startswith(b"__.SYMDEF"):
            continue
        if name.startswith(b"#1/"):
            length = int(name[3:])
            name, body = body[:length].rstrip(b"\0"), body[length:]
            if name.startswith(b"__.SYMDEF"):
                continue
        elif name.startswith(b"/"):
            start = int(name[1:])
            name = names[start : names.index(b"\n", start)]
        members.append((name.removesuffix(b"/").decode(), body))
    return members


KINDS = {0o040000: "directory", 0o100000: "file", 0o120000: "symlink"}


def read_cpio(data, folder="", sizes=None):
    """The members of a `newc` or `crc` archive. `sizes` are the paths, modes,
    sizes and links of an RPM's files, for an archive with only their numbers."""
    found, at = [], 0
    while True:
        magic = data[at : at + 6]
        if magic == b"07070X":
            number = int(data[at + 6 : at + 14], 16)
            path, mode, size, node = sizes[number]
            at += 16
        else:
            assert magic in (b"070701", b"070702"), magic
            fields = [int(data[at + 6 + 8 * n : at + 14 + 8 * n], 16) for n in range(13)]
            name_end = at + 110 + fields[11]
            path = data[at + 110 : name_end - 1].decode()
            if path == "TRAILER!!!":
                break
            mode, size, at = fields[1], fields[6], name_end + -name_end % 4
            node = (fields[0], fields[7], fields[8]) if fields[4] > 1 else None
        body = data[at : at + size]
        at += size + -size % 4
        found.append([path, KINDS.get(mode & 0o170000, "special"), body, node])
    # The last member of a set of hard links has the data.
    last = {node: body for _, _, body, node in found if node}
    entries = []
    for path, kind, body, node in found:
        path = path.removeprefix("./").removeprefix("/")
        if path not in ("", "."):
            entries.append(entry(folder + path, kind, last.get(node, body)))
    return entries


def read_xar(data):
    """Each file of the table of contents: path, kind and data."""
    header, packed = struct.unpack(">4xH2xQ", data[:16])
    table = ElementTree.fromstring(zlib.decompress(data[header : header + packed]))
    heap, found, stored = header + packed, [], {}

    def walk(parent, folder):
        for file in parent.findall("file"):
            name = file.findtext("name")
            if file.find("name").get("enctype") == "base64":
                name = base64.b64decode(name).decode()
            path = folder + name
            kind, body, content = file.findtext("type"), b"", file.find("data")
            if content is not None:
                start = heap + int(content.findtext("offset"))
                body = data[start : start + int(content.findtext("length"))]
                style = content.find("encoding").get("style")
                if style == "application/x-gzip":
                    body = zlib.decompress(body)
                elif style == "application/x-bzip2":
                    body = bz2.decompress(body)
                elif style != "application/octet-stream":
                    body = lzma.decompress(body)
            stored[file.get("id")] = body
            link = file.find("type").get("link")
            found.append([path, kind, body, link])
            walk(file, path + "/")

    walk(table.find("toc"), "")
    return [
        (path, "file", stored.get(link, body)) if kind == "hardlink" else (path, kind, body)
        for path, kind, body, link in found
    ]


OWN = "Package Data/"


def read_deb(data):
    members = read_ar(data)
    archive = lambda start: next(body for name, body in members if name.startswith(start))
    others = [
        entry(OWN + name, "file", body)
        for name, body in members
        if not name.startswith(("control.tar", "data.tar")) and name != "debian-binary"
    ]
    return read_tar_member(archive("data.tar")) + read_tar_member(archive("control.tar"), OWN) + others


def rpm_header(data, at):
    """An RPM header's end, its bytes and its tags."""
    assert data[at : at + 4] == b"\x8e\xad\xe8\x01"
    count, length = struct.unpack(">II", data[at + 8 : at + 16])
    store = at + 16 + 16 * count
    tags = {}
    for number in range(count):
        tag, kind, offset, items = struct.unpack_from(">IIII", data, at + 16 + 16 * number)
        start = store + offset
        if kind in (3, 4, 5):
            code = {3: "H", 4: "I", 5: "Q"}[kind]
            tags[tag] = list(struct.unpack_from(f">{items}{code}", data, start))
        elif kind in (6, 8, 9):
            values = []
            for _ in range(items):
                end = data.index(0, start)
                values.append(data[start:end])
                start = end + 1
            tags[tag] = values
    return store + length, data[at : store + length], tags


def read_rpm(data):
    end, signature, _ = rpm_header(data, 96)
    end, header, tags = rpm_header(data, end + -end % 8)
    payload = data[end:]
    plain = lambda stored: stored
    unpack = {"gzip": zlib_any, "bzip2": bz2.decompress, "xz": lzma.decompress, "lzma": lzma.decompress}
    payload = unpack.get(tags.get(1125, [b""])[0].decode(), plain)(payload)
    names = [
        (tags[1118][folder] + name).decode().lstrip("/")
        for folder, name in zip(tags[1116], tags[1117])
    ]
    # Of the files with one inode, the last has the data. 64 marks a ghost.
    nodes = [None if flags & 64 else inode for inode, flags in zip(tags[1096], tags[1037])]
    last = {node: number for number, node in enumerate(nodes)}
    numbered = [
        (name, mode, size if last[node] == number else 0, node if nodes.count(node) > 1 else None)
        for number, (name, mode, size, node) in enumerate(
            zip(names, tags[1030], tags.get(1028) or tags[5008], nodes)
        )
    ]
    listed = read_cpio(payload, sizes=numbered)
    own = [entry(OWN + "Signature Header", "file", signature), entry(OWN + "Header", "file", header)]
    for tag, name in [(1023, "pre"), (1024, "post"), (1025, "preun"), (1026, "postun")]:
        if tag in tags:
            own.append(entry(f"{OWN}Scripts/{name}", "file", tags[tag][0]))
    return listed + own


def zlib_any(data):
    return zlib.decompress(data, 47)


def read_pkg(data):
    """A component package whose archives are in gzip."""
    members = read_xar(data)
    body = {path: content for path, _, content in members}
    location = ElementTree.fromstring(body["PackageInfo"]).get("install-location").strip("/")
    entries = read_cpio_odc(zlib_any(body["Payload"]), location + "/")
    for path, kind, content in members:
        if path not in ("Payload", "Scripts"):
            entries.append(entry(OWN + path, kind, content))
    if "Scripts" in body:
        entries += read_cpio_odc(zlib_any(body["Scripts"]), OWN + "Scripts/")
    return entries


def read_cpio_odc(data, folder=""):
    entries, nodes, at = [], {}, 0
    while True:
        field = lambda start, length: int(data[at + start : at + start + length], 8)
        assert data[at : at + 6] == b"070707"
        name_end = at + 76 + field(59, 6)
        path = data[at + 76 : name_end - 1].decode()
        if path == "TRAILER!!!":
            return entries
        body = data[name_end : name_end + field(65, 11)]
        node = (field(6, 6), field(12, 6))
        kind = KINDS.get(field(18, 6) & 0o170000, "special")
        # A later link to a file has no data. pkgbuild gives an AppleDouble
        # file the node of the file it describes, and data of its own.
        if body:
            nodes[node] = body
        elif field(36, 6) > 1 and kind == "file":
            body = nodes.get(node, body)
        path = path.removeprefix("./")
        if path not in ("", "."):
            entries.append(entry(folder + path, kind, body))
        at = name_end + field(65, 11)


def read_package(fixture, data):
    """The order and the package's own data come from the small readers
    above, and each file's bytes must be what the format's own tool
    extracted when the corpus was made."""
    format_id, path = fixture["format"], fixture["source"].partition("#")[0]
    if format_id == "cpio":
        unpacked = zlib_any(data) if data[:2] == b"\x1f\x8b" else data
        entries = (read_cpio_odc if unpacked[:6] == b"070707" else read_cpio)(unpacked)
    elif format_id == "ar":
        entries = [entry(name, "file", body) for name, body in read_ar(data)]
    elif format_id == "xar":
        entries = [entry(*member) for member in read_xar(data)]
    else:
        entries = {"deb": read_deb, "rpm": read_rpm, "pkg": read_pkg}[format_id](data)
    known = tool_digests(path, fixture["source"].partition("#")[2])
    read = [item["sha256"] for item in entries if item["kind"] == "file"]
    missing = [digest for digest in known if digest not in read]
    if missing:
        raise SystemExit(f"{fixture['id']}: the tool's files are not read: {missing}")
    return {"name": "corpus table of the format's own tool", "version": path}, entries


def tool_digests(path, member):
    """The digests of the files that a tool extracted from a corpus member."""
    lines = (ROOT / path).read_text(encoding="utf-8").splitlines()
    for line in lines:
        if line.startswith(f"# expect-as {member} "):
            member = line.rsplit(" ", 1)[1]
    rows = [line.split(" ") for line in lines if line.startswith(f"# expect {member} ")]
    return [row[6] for row in rows if row[3] == "file"]


def read_cab(fixture):
    """Use the path, size, and digest recorded by the independent CAB corpus."""
    path, _, member = fixture["source"].partition("#")
    rows = []
    prefix = f"# expect {member} "
    for line in (ROOT / path).read_text(encoding="utf-8").splitlines():
        if line.startswith(prefix):
            size, digest, name = line[len(prefix):].split(" ", 2)
            rows.append({"path": json.loads(name), "kind": "file",
                         "size": int(size), "sha256": digest})
    if not rows:
        raise SystemExit(f"{fixture['id']}: no reference files for {member}")
    return {"name": "cabextract", "version": "1.11"}, rows


def read_wim(fixture):
    """What wimlib-imagex listed and extracted, in the order ArcForge lists it:
    the folders of solid images first, then the files as their data is stored."""
    path = fixture["source"].partition("#")[0]
    recorded = json.loads((ROOT / path).parent.joinpath("listings.json").read_text(encoding="utf-8"))
    images = recorded["files"][pathlib.PurePath(path).name.removesuffix(".gz")]
    rows, files = [], []
    for number, image in enumerate(images, 1):
        folder = ""
        if len(images) > 1:
            folder = f"Image {number} - {image['name']}/"
            rows.append(entry(folder[:-1], "directory"))
        solid = any("solid_offset" in item for item in image["entries"])
        for item in image["entries"]:
            row = {**item, "path": folder + item["path"]}
            offset = row.pop("solid_offset", -1)
            if solid and row["kind"] != "directory":
                files.append((offset, row))
            else:
                rows.append(row)
    rows += [row for _, row in sorted(files, key=lambda file: file[0])]
    tool, version = recorded["tool"].split(" ")[:2]
    return {"name": tool, "version": version}, rows


def read_lhasa(fixture, data):
    """What lhasa extracts from an archive of its tests, and the Finder
    information of a MacLHA file in an AppleDouble file."""
    lines = (ROOT / "tests/fixtures/lhasa-lha/manifest.txt").read_text(encoding="utf-8").splitlines()
    assert f"file {fixture['name']} {sha256(data)}" in lines, fixture["id"]
    entries = []
    for line in lines:
        kind, _, rest = line.partition(" ")
        name, _, rest = rest.partition(" ")
        if name != fixture["name"]:
            continue
        if kind == "folder":
            entries.append(entry(rest, "directory"))
        elif kind == "entry":
            size, digest, path = rest.split(" ", 2)
            entries.append({"path": path, "kind": "file", "size": int(size), "sha256": digest})
    return {"name": "lhasa", "version": "0.6.0"}, entries


def read_lha(fixture, data):
    """The members libarchive's own LHA test asserts for its header fixtures.

    test_read_format_lha.c (v3.7.4) checks these paths and kinds, the
    symlink targets, and the two files' contents byte for byte; the
    contents below are its file1[] and file2[] arrays.
    """
    if fixture["source"].startswith("tests/fixtures/lhasa-lha/"):
        return read_lhasa(fixture, data)
    if not fixture["source"].startswith("tests/fixtures/libarchive-lha/test_read_format_lha_"):
        raise SystemExit(f"{fixture['id']}: no reference members for {fixture['source']}")
    file1 = b"                          file 1 contents\n" + b"hello\n" * 3
    file2 = b"                          file 2 contents\n" + b"hello\n" * 6
    return {"name": "libarchive test_read_format_lha.c assertions", "version": "v3.7.4"}, [
        entry("dir", "directory"),
        entry("dir2", "directory"),
        entry("dir2/symlink1", "symlink"),
        entry("dir2/symlink2", "symlink"),
        entry("file1", "file", file1),
        entry("file2", "file", file2),
    ]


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


def read_7z(data, scratch, suffix, password):
    seven = program(["7zz", "7z"], "ARCFORGE_7ZIP")
    archive = scratch / f"fixture.{suffix}"
    force = ["-t" + suffix] if suffix in ("nsis", "uefif", "ihex") else []
    archive.write_bytes(data)
    banner = subprocess.run([seven], capture_output=True, text=True).stdout
    version = re.search(r"7-Zip[^:]*?(\d+\.\d+)", banner).group(1)
    # 7-Zip asks for a password it needs, and reads the answer from standard
    # input, so the password stays out of the arguments.
    answer = f"{password}\n" if password else ""
    listing = subprocess.run(
        [seven, "l", *force, "-slt", "-ba", str(archive)],
        input=answer,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    out = scratch / "7z"
    subprocess.run(
        [seven, "x", *force, "-y", "-bd", "-bso0", f"-o{out}", str(archive)],
        input=answer,
        text=True,
        check=True,
    )
    files = tree_bytes(out)
    entries = []
    for block in listing.strip().split("\n\n"):
        fields = dict(line.split(" = ", 1) for line in block.splitlines() if " = " in line)
        path = fields["Path"].replace(os.sep, "/")
        # A compound storage has a blank size and no Folder flag in 7-Zip.
        if (fields.get("Attributes", "").startswith("D") or fields.get("Folder") == "+"
                or (suffix == "cfb" and (out / path).is_dir())):
            entries.append(entry(path, "directory"))
        else:
            entries.append(entry(path, "file", files[path]))
    return {"name": "7-Zip", "version": version}, entries


def read_object(fixture, data, scratch):
    """Only LLVM's two pinned conformance objects use these view names."""
    if fixture["format"] == "object-files":
        reader, rows = read_7z(data, scratch, "elf", None)
        assert [row["path"] for row in rows] == ["NULL", ".strtab", ".text", ".data", ".symtab"]
        for i, row in enumerate(rows[1:], 1):
            row["path"] = f'Sections/{i} {row["path"]}'
        return reader, rows[1:]

    reader, rows = read_7z(data, scratch, "dll", None)
    # This file has one physical section. Verify the raw section against
    # the COFF layout, the two DIBs against 7-Zip and both exports against
    # the image from which llvm-rc built the library.
    pe, = struct.unpack_from("<I", data, 60)
    if data[pe:pe + 4] != b"PE\0\0" or struct.unpack_from("<H", data, pe + 6)[0] != 1:
        raise SystemExit("Expected the single-section resource library")
    section = pe + 24 + struct.unpack_from("<H", data, pe + 20)[0]
    assert data[section:section + 8] == b".rsrc\0\0\0"
    size, offset = struct.unpack_from("<II", data, section + 16)
    assert offset + size == len(data)
    raw = [entry("Sections/1 .rsrc", "file", data[offset:])]
    exports = []
    original = (ROOT / "tests/fixtures/object-views/card.bmp").read_bytes()
    for row, number in zip(rows, [103, 104], strict=True):
        image = (scratch / "7z" / row["path"]).read_bytes()
        assert image == original and row["path"].endswith(f"BITMAP/{number}.bmp")
        assert data[offset:].count(image[14:]) == 2
        raw.append(entry(f"Resources/BITMAP/{number}/1033.bin", "file", image[14:]))
        exports.append(entry(f"Converted/BITMAP/{number}/1033.bmp", "file", image))
    return reader, raw + exports


def read_dmg(fixture):
    """The generator compares DiskImages' export with these original sectors."""
    with gzip.open(ROOT / "tests/fixtures/disk/journal.img.gz", "rb") as source:
        disk = source.read(8 << 20)
    assert len(disk) == (2048 + 2880 + 8) * 512
    tool = "diskutil" if fixture["id"] in ("dmg/ulfo", "dmg/ulmo") else "hdiutil"
    return {"name": tool, "version": "macOS 27.2.1"}, [
        entry("Logical disk.img", "file", disk[:-8 * 512])
    ]


def read_boot_images(data):
    """The places are what xorriso reported. The BIOS image is the file of
    6,000 bytes that the generator put there."""
    record = json.loads((ROOT / "tests/fixtures/disk/tables/tables.json").read_text())
    rows = []
    for image in record["isohybrid.iso"]["boot"]:
        size = 6000 if image["platform"] == "BIOS" else image["loaded"]
        rows.append(entry(f"Boot image {image['number']} - {image['platform']}.img", "file",
                          data[image["at"]:image["at"] + size]))
    return {"name": "xorriso", "version": "1.5.6"}, rows


def read_sessions(data):
    """xorriso reads a session from each of these sectors with -load sbsector.
    The disc after a session goes up to the start of the next one."""
    starts = [0, 192, 384]
    return {"name": "xorriso", "version": "1.5.6"}, [
        entry(f"Session {number}.iso", "file", data[:end * 2048])
        for number, end in enumerate(starts[1:], 1)]


def read_virtual_disk(fixture):
    """Rebuild the guest independently of the block allocation tables."""
    with gzip.open(ROOT / "tests/fixtures/disk/journal.img.gz", "rb") as source:
        disk = source.read(8 << 20)
    assert len(disk) == (2048 + 2880 + 8) * 512
    disk = disk.ljust((8 << 20) - 512, b"\0") + bytes(range(256)) * 2
    version = "10.0.13" if "/linked/" in fixture["source"] else "11.0.3"
    return {"name": "qemu-img", "version": version}, [entry("Logical disk.img", "file", disk)]


def read_filesystem(fixture):
    """The generators check payloads with independent readers before compression."""
    files = []
    def add(path, data=None):
        files.append(entry(path, "directory" if data is None else "file", data))

    note = b"Blue notes.\n"
    palette = bytes(range(256))
    family = fixture["format"]
    if "/disk/squashfs/" in fixture["source"]:
        sys.path.insert(0, str(ROOT / "research/disk-fixtures"))
        import squashfs

        tree = squashfs.content()
        for path in ("Code.bin", "Guide.txt"):
            add(path, tree[path])
        add("Notes")
        for path in ("Blue.txt", "Empty", "Lines.txt"):
            add(f"Notes/{path}", tree[f"Notes/{path}"])
        files.append(entry("Notes/Link", "symlink"))
        for path, content in (("Noise.bin", "Noise.bin"), ("Same.txt", "Blue.txt"),
                              ("Sparse.bin", "Sparse.bin")):
            add(f"Notes/{path}", tree[f"Notes/{content}"])
        return {"name": "unsquashfs", "version": "4.6.1"}, files
    if family in ("squashfs", "cramfs"):
        add("Guide.txt", b"Read the field notes.\n")
        add("Notes")
        add("Notes/Blue.txt", note)
        add("Notes/Empty", b"")
        add("Notes/Samples.bin", b"Lake" * 1024 + bytes(4096)
            + hashlib.shake_256(b"sample").digest(4096) + b"Last page.\n")
        if family == "cramfs":
            return {"name": "fsck.cramfs", "version": "2.42.2"}, files
        return {"name": "unsquashfs", "version": "4.7.5"}, files
    if family == "fat":
        add("Documents")
        add("Empty")
        add("BLANK.BIN", b"")
        add("Documents/Field notes.txt", note)
        add("Documents/Palette.bin", palette * 5)
        return {"name": "7-Zip", "version": "26.02"}, files
    if family == "exfat":
        add("Notes.txt", note)
        add("Blocks.bin", b"A" * 4096 + b"B" * 528)
        add("Cards")
        add("Cards/Card.txt", b"A blue card.\n")
    elif family == "ntfs":
        add("Field notes.txt", note)
        add("Palette.bin", palette * 49)
    else:
        assert family in ("ext2", "ext3", "ext4")
        add("lost+found")
        add("Cards")
        add("Palette.bin", palette * 97)
        add("Sparse", b"header" + bytes(18426) + b"tail")
        add("Unused")
        add("Cards/Field notes.txt", note)
    return {"name": "icat", "version": "4.14.0"}, files


def read_apple(fixture, data):
    """The generator mounts each volume read-only on macOS and records what it
    holds: files, folders and links as macOS reads them, and the AppleDouble
    file ditto writes for each item's Mac metadata, beside the item. Folders
    come in breadth-first order and names in code point order, which is the
    catalog order of these samples."""
    report = json.loads((ROOT / "tests/fixtures/disk/apple-filesystems.json").read_text())
    image = report["images"][fixture["format"]]
    if fixture["id"] == "hfsplus/hfs-wrapper":
        # The HFS+ sample, byte for byte, inside an HFS wrapper.
        wrapper = json.loads((ROOT / "tests/fixtures/disk/hfs-standard.json").read_text())["wrapper"]
        assert wrapper["sha256"] == sha256(data), fixture["id"]
        assert wrapper["inner_sha256"] == image["image_sha256"], fixture["id"]
    else:
        assert image["image_sha256"] == sha256(data), fixture["id"]
    found, metadata = image["entries"], image["apple_double"]
    folders = {"": []}
    for path in sorted(found):
        parent = path.rpartition("/")[0]
        folders.setdefault(parent, []).append(path)
        if found[path]["kind"] == "directory":
            folders.setdefault(path, [])
    entries, queue = [], [""]
    while queue:
        folder = queue.pop(0)
        for path in folders[folder]:
            item = found[path]
            row = {"path": path, "kind": item["kind"]}
            if item["kind"] == "file":
                row.update(size=item["size"], sha256=item["sha256"])
            entries.append(row)
            parent, _, name = path.rpartition("/")
            double = f"{parent}/._{name}" if parent else f"._{name}"
            if double in metadata:
                entries.append({"path": double, "kind": "file", **metadata[double]})
            if item["kind"] == "directory":
                queue.append(path)
    return {"name": "macOS", "version": report["macos"]}, entries


def read_apfs_snapshots(data):
    """The generator marks the volume to go back to each snapshot in a copy
    of the image, and records the copy once macOS mounts it with the files
    of that snapshot."""
    report = json.loads((ROOT / "tests/fixtures/disk/apfs-snapshots.json").read_text())
    image = report["images"]["apfs-snapshots"]
    assert image["image_sha256"] == sha256(data)
    entries = [{"path": f"{name}.img", "kind": "file", "size": image["length"], "sha256": found["image_sha256"]}
               for name, found in image["snapshots"].items()]
    return {"name": "macOS", "version": report["macos"]}, entries


def read_linux_volume(fixture, data):
    """The generator records what Linux showed of the mounted volume, or what
    it put into the XFS volume of version 4, in the order of the folders."""
    report = json.loads((ROOT / "tests/fixtures/disk/linux-volumes.json").read_text())
    volume = pathlib.PurePath(fixture["name"]).stem
    assert gzip.decompress((ROOT / f"tests/fixtures/disk/{volume}.img.gz").read_bytes()) == data
    kinds = {0o040000: "directory", 0o100000: "file", 0o120000: "symlink"}
    entries = []
    for path, item in report["volumes"][volume].items():
        row = {"path": path, "kind": kinds.get(item["mode"] & 0o170000, "special")}
        if row["kind"] == "file":
            row.update(size=item["size"], sha256=item["sha256"])
        entries.append(row)
    if fixture["format"] == "btrfs":
        # The subvolume that Linux mounts.
        prefix = "main/"
        entries = [{**row, "path": row["path"].removeprefix(prefix)} for row in entries
                   if row["path"].startswith(prefix)]
    if fixture["id"] == "xfs/version-4":
        return {"name": "research/disk-fixtures/linux_volumes.py", "version": "1"}, entries
    return {"name": "Linux", "version": report["kernel"]}, entries


def read_lvm(data):
    """What Linux read from each logical volume."""
    record = json.loads((ROOT / "tests/fixtures/disk/lvm.json").read_text())["single"]
    assert gzip.decompress((ROOT / "tests/fixtures/disk/lvm-single.img.gz").read_bytes()) == data
    kernel = json.loads((ROOT / "tests/fixtures/disk/linux-volumes.json").read_text())["kernel"]
    entries = [{"path": f"{name}.img", "kind": "file", **item} for name, item in record.items()]
    return {"name": "Linux", "version": kernel}, entries


def read_hfs(fixture, data):
    """hfsutils and machfs each read every item of the HFS sample, and the
    generator keeps what both report. Folders come in breadth-first order
    and items in catalog order, as hls lists them. The AppleDouble member
    for a file's Finder info and resource fork follows it: the generator
    (research/disk-fixtures/hfs.py) builds it from what the readers report,
    in the layout ditto writes, with the extended Finder info left zero, as
    HFS keeps none. No tool on Debian writes it."""
    report = json.loads((ROOT / "tests/fixtures/disk/hfs-standard.json").read_text())
    image = report["images"]["hfs.img"]
    assert image["sha256"] == sha256(data), fixture["id"]
    folders = {"": []}
    for item in image["entries"]:
        folders.setdefault(item["path"].rpartition("/")[0], []).append(item)
        if item["kind"] == "directory":
            folders.setdefault(item["path"], [])
    entries, queue = [], [""]
    while queue:
        for item in folders[queue.pop(0)]:
            path = item["path"]
            row = {"path": path, "kind": item["kind"]}
            if item["kind"] == "file":
                row.update(size=item["size"], sha256=item["sha256"])
            entries.append(row)
            if "apple_double_sha256" in item:
                parent, _, name = path.rpartition("/")
                entries.append({
                    "path": f"{parent}/._{name}" if parent else f"._{name}", "kind": "file",
                    "size": item["apple_double_size"], "sha256": item["apple_double_sha256"],
                })
            if item["kind"] == "directory":
                queue.append(path)
    tools = report["tools"]
    name = "hfsutils and machfs; AppleDouble members built by the generator"
    return {"name": name, "version": f"{tools['hfsutils']}, {tools['machfs']}"}, entries


def read_optical(fixture):
    """research/optical-fixtures/optical.py checked each tree before compression.

    ArcForge lists one folder after another in the order the image records
    them: ISO 9660 sorts by its own identifiers, and macOS writes UDF in the
    order it read the source folder. isoinfo, libudfread and the macOS UDF
    driver list the same order.
    """
    samples = b"Lake" * 1024 + hashlib.shake_256(b"sample").digest(5000)
    files = {
        "README.txt": b"ArcForge optical input\n",
        "Docs/Guide.txt": b"A file one folder down.\n",
        "Blank.txt": b"",
        "Привет.txt": "Не только ASCII.\n".encode(),
        "Data/Samples.bin": samples,
        "A/B/C/D/E/F/G/H/I/deep.txt": b"Nine levels down.\n",
        "A rather long file name for Joliet and UDF.txt": b"Long.\n",
    }
    long_name = "A rather long file name for Joliet and UDF.txt"
    if fixture["format"] == "iso9660":
        root = ["A", long_name, "Blank.txt", "Data", "Docs", "Empty", "Link", "README.txt", "Привет.txt"]
    else:
        root = ["Blank.txt", "Empty", long_name, "Привет.txt", "Docs", "A", "Link", "README.txt", "Data"]
    children = {"": root, "Data": ["Samples.bin"], "Docs": ["Guide.txt"], "Empty": []}
    deep = "ABCDEFGHI"
    for n in range(1, 9):
        children["/".join(deep[:n])] = [deep[n]]
    children["/".join(deep)] = ["deep.txt"]
    entries, queue = [], [""]
    while queue:
        folder = queue.pop(0)
        for name in children[folder]:
            path = f"{folder}/{name}" if folder else name
            if path == "Link":
                entries.append(entry(path, "symlink"))
            elif path in children:
                entries.append(entry(path, "directory"))
                queue.append(path)
            else:
                entries.append(entry(path, "file", files[path]))
    readers = {
        "iso9660": {"name": "bsdtar", "version": "3.7.4"},
        "udf/hdiutil-1.50": {"name": "libudfread", "version": "1.1.2"},
        "udf/newfs-2.50": {"name": "macOS UDF driver", "version": "macOS 27.2"},
    }
    return readers.get(fixture["id"]) or readers[fixture["format"]], entries


def read_game(fixture):
    """The known inputs to make_fixtures.py, in directory order, also read
    back with the program that GAME_READERS names. WAD2 stores only a stem and
    a lump type. A VP has a row for each folder, below one that it names
    `data`. A packed file of Egosoft is one of them."""
    root = ROOT / "research" / "game-archives" / "fixtures" / "inputs"
    if fixture["format"] == "egosoft-pck":
        name, version = GAME_READERS[fixture["format"]]
        text = (root / "text" / "readme.txt").read_bytes()
        return {"name": name, "version": version}, [entry("masked.txt", "file", text)]
    wad = fixture["id"] == "quake-pak/wad2"
    top = "data/" if fixture["format"] == "freespace-vp" else ""
    files = [entry(top.rstrip("/"), "directory")] if top else []
    paths = ("text/readme.txt", "art/pixels.tga", "sound/tone.wav", "data/big.bin")
    for path in paths:
        source = root / path
        name = f"{source.stem}.40.lmp" if wad else top + path
        if fixture["format"] in GAME_FOLDERS:
            files.append(entry(name.rsplit("/", 1)[0], "directory"))
        files.append(entry(name, "file", source.read_bytes()))
    reader = GAME_READERS.get(fixture["id"]) or GAME_READERS[fixture["format"]]
    return {"name": reader[0], "version": reader[1]}, files


def read_map(fixture):
    """The lumps that have data, read by the table of a GoldSrc or a Source
    map. The names follow docs/game-archives.md."""
    data = source_bytes(fixture["source"])
    source = data.startswith(b"VBSP")
    names = {0: "00-entities.txt", 40: "40-pakfile.zip"}
    files = []
    for number in range(64 if source else 15):
        if source:
            at, size, _, real = struct.unpack_from("<4I", data, 8 + 16 * number)
        else:
            at, size, real = *struct.unpack_from("<2I", data, 4 + 8 * number), 0
        lump = data[at:at + size]
        if real:
            mark, _, packed, properties, window = struct.unpack_from("<4sIIBI", lump)
            assert mark == b"LZMA" and properties == 0x5D
            settings = {"id": lzma.FILTER_LZMA1, "dict_size": window, "lc": 3, "lp": 0, "pb": 2}
            decoder = lzma.LZMADecompressor(lzma.FORMAT_RAW, filters=[settings])
            lump = decoder.decompress(lump[17:17 + packed], real)
            assert len(lump) == real
        if lump:
            files.append(entry(names[number], "file", lump))
    return {"name": "CPython", "version": sys.version.split()[0]}, files


# The programs that read the generated game archives as the inputs, in
# research/game-archives/independent.py.
GAME_READERS = {
    "quake-pak": ("vgio", "1.3.0"),
    "vpk": ("vpk (Python)", "1.4.0"),
    "freespace-vp": ("vp (daftmugi)", "8712319"),
    "homeworld-big": ("python-naabal", "1ff7b7f"),
    "relic-sga": ("relic-tool-sga-v2", "2.1.0"),
    "zanzarah": ("zanzapack", "c1862c4"),
    "egosoft-cat": ("x3kc", "1fdadcc"),
    "egosoft-cat/x4": ("x4cat", "62148b0"),
    "egosoft-pck": ("x3kc", "1fdadcc"),
}
# Those that list folders as well.
GAME_FOLDERS = {"freespace-vp", "relic-sga"}


def read_sectors(data):
    """The user bytes of the Mode 1 sectors, and the rest as a WAV file."""
    sectors = [data[at:at + 2352] for at in range(0, len(data), 2352)]
    is_data = [sector.startswith(b"\0" + b"\xff" * 10 + b"\0") for sector in sectors]
    count = is_data.index(False)
    iso = b"".join(sector[16:16 + 2048] for sector in sectors[:count])
    sound = io.BytesIO()
    with wave.open(sound, "wb") as track:
        track.setnchannels(2)
        track.setsampwidth(2)
        track.setframerate(44100)
        track.writeframes(b"".join(sectors[count:]))
    return {"name": "CPython", "version": "3"}, [
        entry("Track 01.iso", "file", iso),
        entry("Track 02.wav", "file", sound.getvalue()),
    ]


def read_disc(fixture):
    """research/optical-fixtures/wrappers.py wrapped the optical images in
    tracks, and libmirage read each track back as the image it holds
    before the files were compressed. ArcForge names track N `Track NN.iso`
    and an ISZ image's one track `Image.iso`."""
    disk = ROOT / "tests" / "fixtures" / "disk"
    image = lambda name: source_bytes(f"{(disk / name).relative_to(ROOT)}#disk")
    tracks = {
        "cue/mode2-2336": [("Track 01.iso", "optical-plain.iso.gz")],
        "nrg/track-at-once": [("Track 01.iso", "optical-plain.iso.gz")],
        "mds/two-sessions": [("Track 01.iso", "optical-plain.iso.gz"), ("Track 02.iso", "optical-session2.iso.gz")],
        "isz/zlib": [("Image.iso", "optical-hdiutil-joliet.iso.gz")],
    }[fixture["id"]]
    entries = [entry(name, "file", image(source)) for name, source in tracks]
    return {"name": "libmirage", "version": "3.2.10"}, entries


def read_partitions(fixture, data):
    """Use the generator's fixed geometry, independently of any table fields."""
    family = fixture["format"]
    if family == "raw-disk":
        return {"name": "whole input", "version": "1"}, [entry("Disk image.bin", "file", data)]
    reader, version, ranges = {
        "mbr": ("sfdisk", "2.42.2", [("1", 1, 8), ("5", 17, 16), ("6", 90, 40)]),
        "gpt": ("sfdisk", "2.42.2", [("1 - North", 40, 8), ("2 - Files", 50, 8)]),
        "apm": ("mmls", "4.14.0", [("2 - Archive", 64, 36), ("3 - Data", 100, 60)]),
    }[family]
    rows = []
    for label, start, count in ranges:
        contents = data[start * 512:(start + count) * 512]
        assert len(contents) == count * 512
        rows.append(entry(f"Partition {label}.img", "file", contents))
    return {"name": reader, "version": version}, rows


def read_firmware(fixture, data, scratch):
    """Compare the two small generated samples to an independent extraction.
    Never flatten the sparse Intel HEX example into a 4 GiB output.
    """
    suffix = "ihex" if fixture["format"] == "ihex" else "uefif"
    if suffix == "ihex":
        lines = data.splitlines(keepends=True)
        assert len(lines) == 3 and lines[-1].strip() == b":00000001FF"
        decoded = b"".join(bytes.fromhex(line.rstrip()[9:-2].decode("ascii")) for line in lines[:-1])
        assert decoded == b"A line of blue text.\n"
        rows = [entry(f"Records/{i:06}.hex", "file", line) for i, line in enumerate(lines, 1)]
        rows.append(entry("Data/0x00000000.bin", "file", decoded))
        payloads = [decoded]
    else:
        assert data[40:44] == b"_FVH" and len(data) == 4096
        header_size, = struct.unpack_from("<H", data, 48)
        assert header_size == 72
        end = 72 + int.from_bytes(data[92:95], "little")
        assert data[end:] == b"\xff" * (4096 - end)
        first = data[105:121]
        second = lzma.decompress(data[148:end], format=lzma.FORMAT_ALONE)
        payloads = [first[4:], second[4:]]
        assert payloads == [b"One record.\n", b"Archive section\n" * 20]
        rows = [entry("Volume header.bin", "file", data[:72]),
                entry("Files/001/File.ffs", "file", data[72:end])]
        for i, (raw, child) in enumerate(((data[96:121], first),
                                          (data[124:end], second)), 1):
            root = f"Files/001/Sections/{i:03}"
            rows.append(entry(root + "/Section.bin", "file", raw))
            rows.append(entry(root + "/Decoded/001/Section.bin", "file", child))
            rows.append(entry(root + "/Decoded/001/Data.bin", "file", child[4:]))
    reader, extracted = read_7z(data, scratch, suffix, None)
    actual = [(scratch / "7z" / row["path"]).read_bytes()
              for row in extracted if row["kind"] == "file"]
    assert sorted(actual) == sorted(payloads)
    return reader, rows


MAIL_EXTENSIONS = {
    "text/plain": "txt", "text/html": "html", "text/css": "css", "image/png": "png",
    "application/pdf": "pdf", "application/octet-stream": "bin",
}


def mail_name(raw):
    """A part's name as one safe component, as ArcForge makes it."""
    base = re.split(r"[/\\]", raw)[-1]
    clean = "".join("_" if ord(c) < 32 or 0x7F <= ord(c) <= 0x9F or c in '<>:"|?*' else c
                    for c in base)
    clean = clean.strip().rstrip(". ")
    assert len(clean.encode()) <= 200, raw
    return clean if clean.strip(".") else None


class MailNames:
    """Paths numbered `name (2).ext` when they repeat, ignoring case."""

    def __init__(self):
        self.used = set()

    def unique(self, folder, name):
        stem, dot, ext = name.rpartition(".")
        if not stem:
            stem, dot, ext = name, "", ""
        copy = 1
        while True:
            candidate = name if copy == 1 else f"{stem} ({copy}){dot}{ext}"
            path = f"{folder}/{candidate}" if folder else candidate
            if path.lower() not in self.used:
                self.used.add(path.lower())
                return path
            copy += 1


def mail_parts(message, folder, names, mht, entries, prefix="", body=True):
    """Each leaf part of `message` as an entry, numbered as IMAP numbers
    them. The fixtures have no attached messages."""
    def child(i):
        return f"{prefix}.{i}" if prefix else str(i)

    assert message.get_content_maintype() != "message", "no attached messages here"
    if message.is_multipart():
        for i, part in enumerate(message.get_payload(), 1):
            mail_parts(part, folder, names, mht, entries, child(i), False)
        return
    number = child(1) if body else prefix
    kind = message.get_content_type()
    stored = message.get_filename()
    name = mail_name(stored) if stored else None
    location = message.get("Content-Location")
    if not name and mht and location:
        path = re.split(r"[?#]", location)[0]
        if not path.endswith("/"):
            if "://" in path:
                rest = path.split("://", 1)[1]
                path = rest.split("/", 1)[1] if "/" in rest else ""
            segment = path.rsplit("/", 1)[-1]
            name = mail_name(urllib.parse.unquote_to_bytes(segment).decode("utf-8"))
    if not name:
        extension = MAIL_EXTENSIONS[kind]
        if message.get_content_disposition() != "attachment" and kind in ("text/plain", "text/html"):
            name = f"{'Page' if mht else 'Message'}.{extension}"
        else:
            name = f"Part {number}.{extension}"
    entries.append(entry(names.unique(folder, name), "file", message.get_payload(decode=True) or b""))


def mail_of_list(stem, raw, names, entries):
    """A message of a list: the message itself, and a folder with its parts."""
    message = email.message_from_bytes(raw, policy=email.policy.compat32)
    if message["Subject"]:
        subject = str(email.header.make_header(email.header.decode_header(message["Subject"])))
        subject = mail_name(subject.replace("/", "_").replace("\\", "_"))
        if subject:
            cut = subject.encode()[:80].decode("utf-8", "ignore").rstrip(". ")
            stem += f" {cut}"
    names.used.add(stem.lower())
    entries.append(entry(names.unique("", f"{stem}.eml"), "file", raw))
    if raw:
        mail_parts(message, stem, names, False, entries)


def read_mail(fixture, data, scratch):
    format_id = fixture["format"]
    tool = {"name": "CPython email", "version": sys.version.split()[0]}
    names, entries = MailNames(), []
    if format_id in ("eml", "mht"):
        message = email.message_from_bytes(data, policy=email.policy.compat32)
        mail_parts(message, "", names, format_id == "mht", entries)
        return tool, entries
    if format_id == "mbox":
        path = scratch / fixture["name"]
        path.write_bytes(data)
        box = mailbox.mbox(path, create=False)
        keys = box.keys()
        width = max(4, len(str(len(keys))))
        for number, key in enumerate(keys, 1):
            mail_of_list(f"{number:0{width}d}", box.get_bytes(key), names, entries)
        box.close()
        return {"name": "CPython mailbox and email", "version": sys.version.split()[0]}, entries
    if format_id == "tbb":
        # Where TheBat::Read_TBB found each message, as the manifest records.
        lines = (ROOT / "tests/fixtures/thebat/manifest.txt").read_text(encoding="utf-8").splitlines()
        assert f"file {fixture['name']} {sha256(data)}" in lines, fixture["id"]
        spans = [line.split()[2:4] for line in lines if line.startswith(f"message {fixture['name']} ")]
        width = max(4, len(str(len(spans))))
        for number, (at, size) in enumerate(spans, 1):
            mail_of_list(f"{number:0{width}d}", data[int(at) :][: int(size)], names, entries)
        return {"name": "TheBat::Read_TBB and CPython email", "version": f"0.02, {tool['version']}"}, entries
    # tnef: what the reference program extracted when the fixture was made.
    lines = (ROOT / "tests/fixtures/mail/manifest.txt").read_text(encoding="utf-8").splitlines()
    recorded = [line.split() for line in lines if line.startswith("# file ")]
    assert ["#", "file", fixture["name"], sha256(data)] in recorded, fixture["id"]
    version = next(line.split()[-1] for line in lines if line.startswith("# tool tnef:"))
    # The attachments in stream order, as tnef -t lists them.
    listing = next(line for line in lines if line.startswith("# tnef -t: "))
    order = [item.split("\t")[0].strip() for item in listing[len("# tnef -t: "):].split(" | ")]
    for line in lines:
        fields = line.split(" ")
        if fields[0] == fixture["name"] and fields[1] == "tnef":
            name = bytes.fromhex(fields[4]).decode()
            # tnef saves the plain text body as message.txt.
            path = "Message.txt" if name == "message.txt" else name
            entries.append({"path": path, "kind": "file", "size": int(fields[2]), "sha256": fields[3]})
    # ArcForge lists the body before the attachments.
    entries.sort(key=lambda item: -1 if item["path"] == "Message.txt" else order.index(item["path"]))
    return {"name": "tnef", "version": version}, entries


def read_recorded(fixture, data, folder, reader):
    """What `reader` found in the fixture, as the manifest of its folder records."""
    name = fixture["source"].removeprefix(f"tests/fixtures/{folder}/")
    lines = (ROOT / "tests/fixtures" / folder / "manifest.txt").read_text(encoding="utf-8").splitlines()
    assert f"file {name} {sha256(data)}" in lines, fixture["id"]
    entries = []
    for line in lines:
        fields = line.split(" ", 4)
        if fields[0] in ("folder", "link") and fields[1] == name:
            kind = "directory" if fields[0] == "folder" else "symlink"
            entries.append({"path": line.split(" ", 2)[2], "kind": kind})
        if fields[:2] == ["entry", name]:
            entries.append({"path": fields[4], "kind": "file", "size": int(fields[2]), "sha256": fields[3]})
    return reader, entries


def read_mac_file(fixture, data):
    """What binhex, macbinary, applesingle and ditto of macOS decoded when
    scripts/generate_mac_file_fixtures.py made the fixture."""
    lines = (ROOT / "tests/fixtures/mac-files/manifest.txt").read_text(encoding="utf-8").splitlines()
    assert f"file {fixture['name']} {sha256(data)}" in lines, fixture["id"]
    entries = []
    for line in lines:
        fields = line.split(" ", 4)
        if fields[:2] == ["entry", fixture["name"]]:
            entries.append({"path": fields[4], "kind": "file", "size": int(fields[2]), "sha256": fields[3]})
    return {"name": "the tools of macOS", "version": lines[0].split()[-1]}, entries


def read_stuffit(fixture, data):
    """The forks that unar decoded, and each resource fork with the Finder
    information in an AppleDouble file."""
    lines = (ROOT / "tests/fixtures/stuffit/manifest.txt").read_text(encoding="utf-8").splitlines()
    assert f"file {fixture['name']} {sha256(data)}" in lines, fixture["id"]
    entries = []
    for line in lines:
        kind, _, rest = line.partition(" ")
        name, _, rest = rest.partition(" ")
        if name != fixture["name"]:
            continue
        if kind == "folder":
            entries.append(entry(rest, "directory"))
        elif kind == "entry":
            size, digest, path = rest.split(" ", 2)
            entries.append({"path": path, "kind": "file", "size": int(size), "sha256": digest})
    return {"name": "unar", "version": "1.10.8"}, entries


def read_aar(data):
    """Walk only the uncompressed aa fixture, checking SHA-256 against its actual data."""
    rows, at = [], 0
    while at < len(data):
        assert data[at:at + 4] == b"AA01"
        end = at + int.from_bytes(data[at + 4:at + 6], "little")
        assert at + 6 < end <= len(data)
        at += 6
        fields = {}
        while at < end:
            key = data[at:at + 3].decode("ascii")
            tag = chr(data[at + 3])
            at += 4
            if tag == "P":
                width = int.from_bytes(data[at:at + 2], "little")
                at += 2
            else:
                width = {"1": 1, "2": 2, "A": 2, "F": 4, "G": 20, "H": 32, "I": 48, "J": 64}[tag]
            assert at + width <= end and key not in fields
            fields[key] = data[at:at + width]
            at += width
        name = fields["PAT"].decode()
        kind = {b"D": "directory", b"L": "symlink", b"F": "file"}[fields["TYP"]]
        body = None
        if kind == "file":
            size = int.from_bytes(fields["DAT"], "little")
            body = data[at:at + size]
            assert len(body) == size and sha256(body) == fields["SH2"].hex()
            at += size
        if name:
            rows.append(entry(name, kind, body))
    return python_tool(), rows


def read_inno(data, scratch, password):
    """Read the files under {app} without running the setup program."""
    reader = program(["innoextract"])
    version = subprocess.check_output([reader, "--version"], text=True).splitlines()[0]
    setup = scratch / "Notes.exe"
    setup.write_bytes(data)
    out = scratch / "payloads"
    options = []
    if password:
        key = scratch / "password"
        key.write_text(password, encoding="utf-8")
        options = ["--password-file", key]
    subprocess.run([reader, *options, "--silent", "-d", out, setup], check=True)
    files = tree_bytes(out)
    listed = subprocess.check_output([reader, "--list", setup], text=True)
    paths = re.findall(r'^ - "app/(.+?)"', listed, re.MULTILINE)
    if files.keys() != {"app/" + path for path in paths}:
        raise SystemExit("Unexpected Inno Setup payload")
    rows = [entry(path, "file", files["app/" + path]) for path in paths]
    return {"name": "innoextract", "version": version.removeprefix("innoextract ")}, rows


def read_nsis(data, scratch):
    """The solid-lzma file-only installer. Keep header bytes as a fourth entry."""
    reader, rows = read_7z(data, scratch, "nsis", None)
    if [r["path"] for r in rows] != ["Guides/First.txt", "Guides/Second.txt", "Read me.txt"]:
        raise SystemExit("Unexpected NSIS payload")
    start = data.index(b"\xef\xbe\xad\xdeNullsoftInst") - 4
    size, length = struct.unpack_from("<II", data, start + 20)
    if start + length != len(data) or zlib.crc32(data[512:-4]) != int.from_bytes(data[-4:], "little"):
        raise SystemExit("Wrong NSIS length or CRC32")
    block = data[start + 28:-4]
    decoded = lzma.decompress(block[:5] + b"\xff" * 8 + block[5:], lzma.FORMAT_ALONE)
    if int.from_bytes(decoded[:4], "little") != size or len(decoded) < size + 4:
        raise SystemExit("Inconsistent solid header size")
    return reader, [entry("Installer data/Header.bin", "file", decoded[4:4 + size])] + rows


def read_storage(data, scratch):
    """The two versions of the storage fixture have the same directory tree."""
    reader, records = read_7z(data, scratch, "cfb", None)
    # 7-Zip visits siblings in sorted order. The public entry IDs visit each
    # storage before its children, then its left and right siblings.
    order = [
        "First", "First/Empty", "First/plain", "First/雪.txt", "First/sectors.bin",
        "empty", "mini", "Second", "Second/plain", "normal", "[5]opaque",
    ]
    paths = {record["path"]: record for record in records}
    if len(records) != len(order) or paths.keys() != set(order):
        raise SystemExit("7-Zip found a different set of storage objects")
    return reader, [paths[path] for path in order]


def read_module(data, scratch):
    """Read the inert merge module's raw streams and two target paths independently."""
    seven, records = read_7z(data, scratch, "msm", None)
    for record in records:
        record["path"] = "Raw storage/" + record["path"]
    records.extend([entry("Raw storage", "directory"), entry("Files", "directory")])

    msi = program(["msiextract"])
    cab = program(["cabextract"])
    names = subprocess.check_output([msi, "-l", scratch / "fixture.msm"], text=True).splitlines()
    out = scratch / "payloads"
    subprocess.run([cab, "-q", "-d", out, scratch / "7z/MergeModule.CABinet"], check=True)
    files = tree_bytes(out)
    # The independent fixture writer uses these two File keys. msiextract
    # lists the long names, and cabextract names each file by its key.
    keys = {"Read me.txt": "ReadMe", "Guide.txt": "Guide"}
    if len(names) != len(keys) or files.keys() != set(keys.values()):
        raise SystemExit("Unexpected merge module file count or cabinet keys")
    folders = set()
    for name in names:
        path = pathlib.PurePosixPath("Files", name)
        for folder in reversed(path.parents):
            if folder.as_posix() not in (".", "Files") and folder not in folders:
                folders.add(folder)
                records.append(entry(folder.as_posix(), "directory"))
        records.append(entry(path.as_posix(), "file", files.pop(keys[path.name])))
    version = subprocess.check_output([msi, "--version"], text=True).strip()
    cab_version = subprocess.check_output([cab, "-v"], text=True).splitlines()[0].split()[-1]
    return {"name": "7-Zip, msiextract and cabextract",
            "version": f"{seven['version']}, {version} and {cab_version}"}, records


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
    if fixture["format"] == "szdd":
        # mscompress keeps no letter and adds the underscore to the whole name.
        return fixture["name"].removesuffix("_") + data[9:10].decode().strip("\0")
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
    if format_id in ("pe", "object-files"):
        reader, entries = read_object(fixture, data, scratch)
    elif format_id == "pdf":
        # The two original stored_files() payloads after pdfdetach -saveall.
        # Its third embedded file is not reachable through the catalog.
        if fixture["id"] == "pdf/stored-files":
            reader = {"name": "Poppler pdfdetach", "version": "25.03.0"}
            entries = [
                entry("part.bin", "file", b"\x00\xff\x10\x0a\x01"),
                entry("readme.txt", "file", b"Keep\nendstream\nendobj\nthese lines.\n"),
            ]
        elif fixture["id"] == "pdf/no-images-aes-256":
            # What scripts/generate_pdf_fixtures.py put into the document.
            reader = {"name": "CPython", "version": "3"}
            entries = []
            table = ROOT / "tests" / "fixtures" / "pdf" / "files.txt"
            for line in table.read_text(encoding="utf-8").splitlines():
                digest, size, path = line.split(" ", 2)
                if not path.startswith("Images/"):
                    entries.append(
                        {"path": path, "kind": "file", "size": int(size), "sha256": digest}
                    )
        else:
            raise SystemExit(f"{fixture['id']}: missing independent PDF attachment data")
    elif format_id == "bsp":
        reader, entries = read_map(fixture)
    elif format_id in GAME_READERS:
        reader, entries = read_game(fixture)
    elif format_id == "dmg":
        reader, entries = read_dmg(fixture)
    elif format_id in ("vdi", "vhd", "vhdx", "vmdk", "qcow", "qcow2"):
        reader, entries = read_virtual_disk(fixture)
    elif format_id in ("fat", "exfat", "ntfs", "ext2", "ext3", "ext4", "cramfs", "squashfs"):
        reader, entries = read_filesystem(fixture)
    elif format_id in ("iso9660", "udf"):
        reader, entries = read_optical(fixture)
    elif format_id in ("cue", "nrg", "mds", "isz"):
        reader, entries = read_disc(fixture)
    elif format_id == "cd-sectors":
        reader, entries = read_sectors(data)
    elif format_id in ("mbr", "gpt", "apm", "raw-disk"):
        reader, entries = read_partitions(fixture, data)
    elif format_id == "el-torito":
        reader, entries = read_boot_images(data)
    elif format_id == "disc-sessions":
        reader, entries = read_sessions(data)
    elif format_id in ("hfsplus", "hfsx", "apfs"):
        reader, entries = read_apple(fixture, data)
    elif format_id == "apfs-snapshots":
        reader, entries = read_apfs_snapshots(data)
    elif format_id in ("xfs", "btrfs", "btrfs-subvolumes"):
        reader, entries = read_linux_volume(fixture, data)
    elif format_id == "lvm":
        reader, entries = read_lvm(data)
    elif format_id == "hfs":
        reader, entries = read_hfs(fixture, data)
    elif format_id in ("ihex", "uefi"):
        reader, entries = read_firmware(fixture, data, scratch)
    elif format_id in ("eml", "mht", "mbox", "tnef", "tbb"):
        reader, entries = read_mail(fixture, data, scratch)
    elif format_id in ("binhex", "macbinary", "applesingle", "appledouble"):
        reader, entries = read_mac_file(fixture, data)
    elif format_id == "stuffit":
        reader, entries = read_stuffit(fixture, data)
    elif format_id == "arj":
        # 7-Zip takes no password for ARJ and does not join volumes.
        reader, entries = read_recorded(
            fixture, data, "arj", {"name": "arj", "version": "3.10.22"}
            if fixture["name"].startswith(("garbled.", "parts.", "locked."))
            else {"name": "arj and 7-Zip", "version": "3.10.22 and 25.01"})
    elif format_id == "arc":
        # arc stops at a file that it squeezed itself.
        reader, entries = read_recorded(
            fixture, data, "arc", {"name": "nomarch", "version": "1.4"}
            if fixture["name"] == "crunched.arc" else {"name": "arc", "version": "5.21q"})
    elif format_id == "ace":
        reader, entries = read_recorded(fixture, data, "ace", {"name": "ACE", "version": "2.0"})
    elif format_id == "chm":
        reader, entries = read_recorded(
            fixture, data, "chm", {"name": "7-Zip", "version": "26.06"})
    elif format_id == "installshield-cab":
        reader, entries = read_recorded(
            fixture, data, "installshield", {"name": "unshield", "version": "1.5.1"})
    elif format_id == "installshield-z":
        reader, entries = read_recorded(
            fixture, data, "installshield", {"name": "unshieldv3", "version": "0.2.2"})
    elif format_id == "installshield-setup":
        reader, entries = read_recorded(
            fixture, data, "installshield", {"name": "CPython", "version": "3"})
    elif format_id in ("install4j", "wise", "createinstall"):
        reader, entries = read_recorded(
            fixture, data, "installers", {"name": "CPython", "version": "3"})
    elif format_id == "renpy":
        reader, entries = read_recorded(
            fixture, data, "game-engines", {"name": "Ren'Py", "version": "8.3.4"})
    elif format_id == "rpg-maker":
        reader, entries = read_recorded(
            fixture, data, "game-engines", {"name": "rpgmad-lib", "version": "8.1.0"})
    elif format_id == "mpq":
        reader, entries = read_recorded(
            fixture, data, "game-engines", {"name": "StormLib", "version": "d60b7e6"})
    elif format_id == "unity":
        reader, entries = read_recorded(
            fixture, data, "game-engines", {"name": "UnityPy", "version": "1.25.4"})
    elif format_id in ("pst", "pst-ansi", "ost", "ost-2013"):
        reader, entries = read_recorded(
            fixture, data, "outlook", {"name": "libpff", "version": "20180714"})
    elif format_id == "godot-pck":
        reader, entries = read_recorded(
            fixture, data, "game-engines", {"name": "GodotPckTool", "version": "2.3"})
    elif format_id == "asar":
        reader, entries = read_recorded(
            fixture, data, "asar", {"name": "@electron/asar", "version": "4.3.4"})
    elif format_id == "aar":
        reader, entries = read_aar(data)
    elif format_id == "inno":
        reader, entries = read_inno(data, scratch, fixture.get("password"))
    elif format_id == "nsis":
        reader, entries = read_nsis(data, scratch)
    elif format_id == "ole-cfb":
        reader, entries = read_storage(data, scratch)
    elif format_id == "msi":
        reader, entries = read_module(data, scratch)
    elif format_id == "7z" or fixture["expected_by"]["name"] == "7-Zip":
        suffix = "7z" if format_id == "7z" else "zip"
        reader, entries = read_7z(data, scratch, suffix, fixture.get("password"))
    elif format_id in ("zip", "zip64"):
        reader, entries = read_zip(data)
    elif format_id.startswith("tar-"):
        reader, entries = read_tar(data)
    elif format_id == "rar":
        reader, entries = read_rar(data, scratch, fixture.get("password"))
    elif format_id in PACKAGES:
        reader, entries = read_package(fixture, data)
    elif format_id == "cab":
        reader, entries = read_cab(fixture)
    elif format_id == "wim":
        reader, entries = read_wim(fixture)
    elif format_id == "lha":
        reader, entries = read_lha(fixture, data)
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
            for sidecar in fixture.get("sidecars", []):
                sidecar["sha256"] = sha256(source_bytes(sidecar["source"]))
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
