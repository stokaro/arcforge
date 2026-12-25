#!/usr/bin/env python3
"""The archives every native preview host is checked with (#99).

tests/fixtures/native-preview-corpus.json holds each archive's bytes, or
names the fixture that has them, and what a preview of it must say: the
state, the totals, and every row in archive order. The core test
`native_preview_corpus` holds the shared model to it for a path, as Quick
Look opens one, and for a lent stream, as Explorer does. The Quick Look
and Explorer checks write the archives with `write` below and compare what
each host shows with the same expectations.

    native_preview_corpus.py DIRECTORY   write the archives
    native_preview_corpus.py --update    rewrite the archives in the JSON

--update changes only the bytes. What a preview must say is written by
hand from what the archive holds, not copied from a host.
The archives come from Python's own writers and from bytes set here, never
from ArcForge. Python 3.9 or later; no third-party modules.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import struct
import sys
import tarfile
import warnings
from io import BytesIO
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile, ZipInfo

FIXTURES = Path(__file__).resolve().parent.parent / "tests/fixtures"
CORPUS = FIXTURES / "native-preview-corpus.json"
STAMP = (2024, 1, 2, 3, 4, 6)
# The same time in UTC, for TAR and gzip.
SECONDS = 1704164646


def entry(name: str, stamp=STAMP) -> ZipInfo:
    info = ZipInfo(name, stamp)
    info.create_system = 3
    info.compress_type = ZIP_STORED
    info.external_attr = (0o40755 << 16) | 0x10 if name.endswith("/") else 0o100644 << 16
    return info


def zipped(entries: list) -> bytes:
    output = BytesIO()
    with ZipFile(output, "w") as archive, warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Duplicate name:", UserWarning)
        for name, data in entries:
            archive.writestr(name if isinstance(name, ZipInfo) else entry(name), data)
    return output.getvalue()


def central(data: bytes) -> int:
    """The offset of the first central directory header, from the EOCD."""
    return struct.unpack_from("<I", data, data.rindex(b"PK\x05\x06") + 16)[0]


def headers(data: bytes) -> list:
    """The local and central header offsets of each entry."""
    found, offset = [], central(data)
    while data[offset:offset + 4] == b"PK\x01\x02":
        name, extra, comment = struct.unpack_from("<HHH", data, offset + 28)
        found.append((struct.unpack_from("<I", data, offset + 42)[0], offset))
        offset += 46 + name + extra + comment
    return found


def patched(data: bytes, index: int, local: int, central_at: int, value: bytes) -> bytes:
    """`value` at a field's offset in both headers of entry `index`."""
    output = bytearray(data)
    at = headers(data)[index]
    for start, field in ((at[0], local), (at[1], central_at)):
        output[start + field:start + field + len(value)] = value
    return bytes(output)


def renamed(names: list, flag: int) -> bytes:
    """A ZIP whose names are these bytes, with `flag` as the general
    purpose flags. Placeholders of the same length hold their place."""
    data = zipped([("%0*d" % (len(name), index), b"data\n") for index, name in enumerate(names)])
    for index, name in enumerate(names):
        data = patched(data, index, 30, 46, name)
        data = patched(data, index, 6, 8, struct.pack("<H", flag))
    return data


def unknown_times() -> bytes:
    data = zipped([("No Time.txt", b"none\n"), ("Timed.txt", b"timed\n")])
    # An MS-DOS date of zero: month 0, day 0.
    return patched(data, 0, 10, 12, bytes(4))


def members() -> bytes:
    """A readable member, one flagged as encrypted and one compressed with
    a method (99) no reader knows without more data."""
    data = zipped([("Plain.txt", b"plain\n"), ("Secret.txt", b"secret\n"), ("Odd.bin", b"odd\n")])
    data = patched(data, 1, 6, 8, struct.pack("<H", 1))
    return patched(data, 2, 8, 10, struct.pack("<H", 99))


def huge() -> bytes:
    """A member that declares 2^62 bytes in its ZIP64 field and holds 5."""
    declared = 1 << 62
    info = entry("Huge.bin")
    info.extra = struct.pack("<HHQ", 1, 8, declared)
    data = bytearray(zipped([(info, b"tiny\n"), ("Small.txt", b"small\n")]))
    struct.pack_into("<I", data, headers(bytes(data))[0][1] + 24, 0xFFFFFFFF)
    return bytes(data)


def lying_count() -> bytes:
    """An end record that promises 60,000 entries and has one."""
    data = bytearray(zipped([("Only.txt", b"only\n")]))
    struct.pack_into("<HH", data, data.rindex(b"PK\x05\x06") + 8, 60_000, 60_000)
    return bytes(data)


def damaged() -> bytes:
    data = bytearray(zipped([("Lost.txt", b"lost\n")]))
    offset = central(bytes(data))
    data[offset:offset + 4] = b"XXXX"
    return bytes(data)


def tar() -> bytes:
    output = BytesIO()
    with tarfile.open(fileobj=output, mode="w", format=tarfile.PAX_FORMAT) as archive:
        for name, data, kind in [
            ("Docs/", None, tarfile.DIRTYPE),
            ("Docs/Plan.txt", b"Day 1: beach\n", tarfile.REGTYPE),
            ("Docs/Привет.txt", b"hello\n", tarfile.REGTYPE),
            ("Docs/Latest", "Plan.txt", tarfile.SYMTYPE),
            (".notes", b"hidden\n", tarfile.REGTYPE),
            ("Photos/Beach/Sand.txt", b"sand\n", tarfile.REGTYPE),
        ]:
            info = tarfile.TarInfo(name.rstrip("/"))
            info.mtime, info.type = SECONDS, kind
            info.mode = 0o755 if kind == tarfile.DIRTYPE else 0o644
            if kind == tarfile.SYMTYPE:
                info.linkname = data
                archive.addfile(info)
            elif data is None:
                archive.addfile(info)
            else:
                info.size = len(data)
                archive.addfile(info, BytesIO(data))
    # Two zero blocks end the archive; tarfile pads it to 20.
    data = output.getvalue().rstrip(b"\0")
    return data + bytes(-len(data) % 512 + 1024)


def android_package() -> bytes:
    """The names of an app without its contents. Nothing installs it."""
    return zipped([
        ("AndroidManifest.xml", b"manifest\n"), ("classes.dex", b"code\n"),
        ("res/icon.png", b"icon\n"),
    ])


def gzipped(data: bytes) -> bytes:
    """A gzip stream that names no file and no time, stored, so that every
    version of zlib writes the same bytes."""
    output = BytesIO()
    with gzip.GzipFile(filename="", mode="wb", compresslevel=0, fileobj=output, mtime=0) as file:
        file.write(data)
    stream = bytearray(output.getvalue())
    stream[9] = 255  # The writing system, which Python versions set differently.
    return bytes(stream)


def archives() -> dict:
    """The archives made here, by file name."""
    nested = [("A/B/C/D/E/Deep.txt", b"deep\n"), ("A/B/Empty/", b""), ("A/Notes.txt", b"notes\n")]
    duplicates = [
        ("Same.txt", b"one\n"), ("Same.txt", b"three\n"), ("Folder/", b""), ("Folder/", b""),
        ("Folder/Inside.txt", b"inside\n"), ("Folder", b"a file\n"),
    ]
    unicode_names = [
        ("café.txt", b"composed\n"), ("café.txt", b"decomposed\n"), ("Привет.txt", b"hello\n"),
        ("日本語.txt", b"hello\n"), ("🏖.txt", b"beach\n"),
    ]
    # libarchive v3.7.4, as pinned in tests/fixtures/libarchive-lha/README.md.
    # Change one byte of the final stored payload, leaving the CRC untouched.
    lha = (FIXTURES / "libarchive-lha/test_read_format_lha_filename_cp932.lzh").read_bytes()
    damaged_lha = bytearray(lha)
    damaged_lha[-2] ^= 1
    return {
        "Japanese Names.lzh": lha,
        "Damaged Member.lha": bytes(damaged_lha),
        # Written by ARJ, StuffIt 7 and macOS; the manifest in each folder says so.
        "Old Backup.arj": (FIXTURES / "arj/method1.arj").read_bytes(),
        "Sources.sit": (FIXTURES / "stuffit/stuffit5-windows.sit").read_bytes(),
        "Resume.hqx": (FIXTURES / "mac-files/binhex.hqx").read_bytes(),
        # Written by gcab and wimlib; see docs/cab.md and docs/wim.md.
        "Drivers.cab": cabinet("gcab-mszip.cab"),
        "Backup.wim": gzip.decompress((FIXTURES / "wim/ntfs.wim.gz").read_bytes()),
        # ZIP files under other names, whose types ArcForge registers (#1053).
        "Weather.apk": android_package(),
        "Weather.xapk": zipped([
            ("manifest.json", b"{}\n"), ("com.example.weather.apk", android_package()),
        ]),
        "Nested.zip": zipped(nested),
        "Empty.zip": zipped([]),
        "Unknown Times.zip": unknown_times(),
        "Unicode Names.zip": zipped(unicode_names),
        "Legacy Names.zip": renamed(["Отчёт.txt".encode("cp866"), b"Plain.txt"], 0),
        "Invalid Names.zip": renamed(
            [b"\xff\xfe.txt", b"../Escape.txt", b"/Root.txt", b"a//b.txt", b"Tab\tBell\x07.txt",
             "Bidi‮txt.exe".encode(), b"Fine.txt"], 0x800),
        "Duplicates.zip": zipped(duplicates),
        "Encrypted and Unsupported.zip": members(),
        "Huge Declaration.zip": huge(),
        "Lying Count.zip": lying_count(),
        "Damaged Directory.zip": damaged(),
        "Cut Short.zip": zipped(nested)[:-30],
        "Not an Archive.7z": b"This is a text file with a 7z extension.\r\n",
        "Links and Hidden.tar": tar(),
        "Compressed.tar.gz": gzipped(tar()),
        "Stream.txt.gz": gzipped(b"Trip photos and notes.\n" * 20),
    }


def cabinet(name: str) -> bytes:
    """A cabinet of the reference corpus, where each has a line of its own."""
    for line in (FIXTURES / "cab-corpus.txt").read_text(encoding="utf-8").splitlines():
        fields = line.split()
        if len(fields) == 2 and fields[0] == name:
            return bytes.fromhex(fields[1])
    raise SystemExit(f"cab-corpus.txt: no {name}")


def decode(name: str, member: str = "") -> bytes:
    """A hex fixture's bytes; in one of several files, where a line naming
    each precedes its bytes, those of `member`."""
    current, chunks = None, []
    for line in (FIXTURES / name).read_text().split():
        if all(character in "0123456789abcdefABCDEF" for character in line):
            if not member or current == member:
                chunks.append(line)
        elif chunks:
            break
        else:
            current = line
    if not chunks:
        raise SystemExit(f"{name}: no {member}")
    return bytes.fromhex("".join(chunks))


def cases() -> list:
    return json.loads(CORPUS.read_text(encoding="utf-8"))["cases"]


def content(case: dict) -> bytes:
    if "fixture" in case:
        return decode(case["fixture"], case.get("member", ""))
    return bytes.fromhex("".join(case["bytes"]))


def write(directory: Path) -> list:
    """Write every archive into `directory` and return the cases."""
    directory.mkdir(parents=True, exist_ok=True)
    found = cases()
    for case in found:
        (directory / case["file"]).write_bytes(content(case))
    return found


def digests(directory: Path) -> dict:
    """Every file below `directory` with its SHA-256: what a preview must
    leave as it was. Finder keeps its own view settings in `.DS_Store`."""
    return {
        str(path.relative_to(directory)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(directory.rglob("*"))
        if path.is_file() and path.name != ".DS_Store"
    }


def text_of(document: dict) -> str:
    """The JSON with one line for each row and each line of bytes."""
    def short(value) -> str:
        return json.dumps(value, ensure_ascii=False)

    cases = []
    for case in document["cases"]:
        fields = []
        for name, value in case.items():
            if name == "bytes":
                lines = ",\n".join(f"    {short(line)}" for line in value)
                fields.append(f'   "bytes": [\n{lines}\n   ]')
            elif name == "preview" and "rows" in value:
                head = short({key: item for key, item in value.items() if key != "rows"})[:-1]
                lines = ",\n".join(f"    {short(line)}" for line in value["rows"])
                fields.append(f'   "preview": {head}, "rows": [\n{lines}\n   ]}}')
            else:
                fields.append(f"   {short(name)}: {short(value)}")
        cases.append("  {\n" + ",\n".join(fields) + "\n  }")
    return (f'{{\n "schema": {document["schema"]},\n "cases": [\n' + ",\n".join(cases)
            + "\n ]\n}\n")


def update() -> None:
    made = archives()
    document = json.loads(CORPUS.read_text(encoding="utf-8"))
    known = {case["file"]: case for case in document["cases"]}
    for name, data in made.items():
        case = known.get(name)
        if case is None:
            case = {"file": name}
            document["cases"].append(case)
        text = data.hex()
        case["bytes"] = [text[start:start + 96] for start in range(0, len(text), 96)]
    for name, case in known.items():
        if name not in made and "fixture" not in case:
            raise SystemExit(f"{CORPUS.name}: nothing writes {name}")
    CORPUS.write_text(text_of(document), encoding="utf-8")


def main() -> None:
    if sys.argv[1:] == ["--update"]:
        update()
        return
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        raise SystemExit(__doc__)
    directory = Path(sys.argv[1])
    for case in write(directory):
        print(f"{case['file']}: {(directory / case['file']).stat().st_size} bytes")


if __name__ == "__main__":
    main()
