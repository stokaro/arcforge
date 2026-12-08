#!/usr/bin/env python3
"""Write the archives the Explorer preview handler check selects.

Vacation Photos.zip is the shared native-preview fixture, and the TAR and
.tar.gz hold the same scene. 7z and RAR come from the committed fixtures.
The others give each state of the preview a file: an empty archive, a
damaged central directory, entries flagged as encrypted, a RAR whose
headers are encrypted, a file that is not an archive, a large outline, an
archive over the entry limit, and a TAR one byte over the 256 MiB that a
preview copies of a stream it reads only from a file.

With --changing it writes instead the two versions of the TAR the check
overwrites while the preview copies it.
"""

from io import BytesIO
from pathlib import Path
import gzip
import struct
import sys
import tarfile
from zipfile import ZIP_STORED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parent.parent
# A large outline well inside the preview's five-second budget, and one
# over the ZIP reader's central-directory limit of 100,000 entries.
MANY_ENTRIES = 50_000
TOO_MANY_ENTRIES = 100_010
# arcforge_core::archive::LENT_COPY_BYTES.
LENT_COPY_BYTES = 256 * 1024 * 1024
# The scene's time, 2024-01-02 03:04:06 UTC.
SCENE_TIME = 1704164646
# The TAR that changes while it is copied: large enough that the copy
# takes a moment, well inside the copy limit and the preview's time.
CHANGING_PARTS = 12
CHANGING_PART_BYTES = 10 * 1024 * 1024


def decode(name: str, member: str = "") -> bytes:
    """A hex fixture's bytes; in one of several files, where a line naming
    each precedes its bytes, those of `member`."""
    current, chunks = None, []
    for line in (ROOT / "tests/fixtures" / name).read_text().split():
        if all(character in "0123456789abcdefABCDEF" for character in line):
            if not member or current == member:
                chunks.append(line)
        elif chunks:
            break
        else:
            current = line
    if not chunks:
        sys.exit(f"{name}: no {member}")
    return bytes.fromhex("".join(chunks))


def scene_tar() -> bytes:
    """The native-preview scene as a TAR, without the ZIP's duplicate."""
    output = BytesIO()
    with tarfile.open(fileobj=output, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, data in [
            ("Trip Photos/", None),
            ("Trip Photos/Beach/", None),
            ("Trip Photos/Beach/readme.txt", b"beach\n"),
            ("Trip Photos/café.txt", b"notes\n"),
            (".private/", None),
            (".private/notes.txt", b"private\n"),
            ("empty/", None),
            ("Readme.txt", b"top\n"),
        ]:
            info = tarfile.TarInfo(name.rstrip("/"))
            info.mtime = SCENE_TIME
            info.uname = info.gname = "arcforge"
            if data is None:
                info.type, info.mode = tarfile.DIRTYPE, 0o755
                archive.addfile(info)
            else:
                info.size, info.mode = len(data), 0o644
                archive.addfile(info, BytesIO(data))
    return output.getvalue()


def write_large_tar(path: Path) -> int:
    """A TAR of one zero-filled member, one byte over the copy limit in
    all. The tail is extended rather than written."""
    total = LENT_COPY_BYTES + 1
    # A header, the member, and the end blocks rounded to 512 bytes; the
    # member is what is left, so the file is exactly `total` bytes after a
    # final short block that TAR readers ignore.
    member = total - 512 - 1024 - 1
    member -= member % 512
    info = tarfile.TarInfo("Disk Image.img")
    info.size, info.mode, info.mtime = member, 0o644, SCENE_TIME
    with path.open("wb") as file:
        file.write(info.tobuf(format=tarfile.USTAR_FORMAT))
        file.truncate(total)
    return total


def write_changing_tar(path: Path, version: int) -> int:
    """A TAR of zero-filled members named for `version`. Every version
    has the same layout and length, so one overwrites another in place and
    only the member names change."""
    with path.open("wb") as file:
        for part in range(1, CHANGING_PARTS + 1):
            info = tarfile.TarInfo(f"Version {version} - part {part:02}.bin")
            info.size, info.mode, info.mtime = CHANGING_PART_BYTES, 0o644, SCENE_TIME
            file.write(info.tobuf(format=tarfile.USTAR_FORMAT))
            file.seek(CHANGING_PART_BYTES, 1)
        file.write(bytes(1024))
    return path.stat().st_size


def central_directory(data: bytes) -> int:
    """The offset of the first central directory header, from the EOCD."""
    end = data.rindex(b"PK\x05\x06")
    return struct.unpack_from("<I", data, end + 16)[0]


def entry(name: str) -> ZipInfo:
    info = ZipInfo(name, (2024, 1, 2, 3, 4, 6))
    info.create_system = 3
    info.compress_type = ZIP_STORED
    info.external_attr = (0o40755 << 16) | 0x10 if name.endswith("/") else 0o100644 << 16
    return info


def encrypted() -> bytes:
    """Two entries, the first flagged as ZipCrypto-encrypted in both its
    local and central headers. A metadata preview reads only the flags."""
    output = BytesIO()
    with ZipFile(output, "w") as archive:
        archive.writestr(entry("Contract.pdf"), b"%PDF-1.7 placeholder\n")
        archive.writestr(entry("Notes.txt"), b"plain\n")
    data = bytearray(output.getvalue())
    local = data.index(b"PK\x03\x04")
    struct.pack_into("<H", data, local + 6, struct.unpack_from("<H", data, local + 6)[0] | 1)
    central = central_directory(bytes(data))
    struct.pack_into("<H", data, central + 8, struct.unpack_from("<H", data, central + 8)[0] | 1)
    return bytes(data)


def many(count: int) -> bytes:
    output = BytesIO()
    with ZipFile(output, "w", allowZip64=True) as archive:
        for index in range(count):
            archive.writestr(entry(f"Folder {index % 10:02}/file {index:06}.txt"), b"")
    return output.getvalue()


def main() -> None:
    if len(sys.argv) == 4 and sys.argv[1] == "--changing":
        for version, name in enumerate(sys.argv[2:], start=1):
            path = Path(name)
            print(f"{path.name}: {write_changing_tar(path, version)} bytes")
        return
    if len(sys.argv) != 2:
        sys.exit(
            "usage: generate_preview_handler_fixtures.py OUTPUT_DIRECTORY\n"
            "       generate_preview_handler_fixtures.py --changing VERSION_1 VERSION_2"
        )
    output = Path(sys.argv[1])
    output.mkdir(parents=True, exist_ok=False)
    vacation = decode("native-preview.hex")
    damaged = bytearray(vacation)
    offset = central_directory(vacation)
    damaged[offset:offset + 4] = b"XXXX"
    empty = BytesIO()
    with ZipFile(empty, "w"):
        pass
    tar = scene_tar()
    files = {
        "Vacation Photos.zip": vacation,
        "Vacation Photos.tar": tar,
        "Vacation Photos.tar.gz": gzip.compress(tar, mtime=SCENE_TIME),
        "Solid.7z": decode("7zip-26.06-solid.hex"),
        "Field Notes.rar": decode("rar-field-notes.hex"),
        "Locked Headers.rar": decode("rar-header-encrypted-quick-open.hex", "bare.rar"),
        "Empty.zip": empty.getvalue(),
        "Damaged.zip": bytes(damaged),
        "Encrypted.zip": encrypted(),
        "Not an Archive.7z": b"This is a text file with a 7z extension.\r\n",
        "Many Entries.zip": many(MANY_ENTRIES),
        "Too Many Entries.zip": many(TOO_MANY_ENTRIES),
    }
    for name, data in files.items():
        (output / name).write_bytes(data)
        print(f"{name}: {len(data)} bytes")
    large = output / "Over the Copy Limit.tar"
    print(f"{large.name}: {write_large_tar(large)} bytes")


if __name__ == "__main__":
    main()
