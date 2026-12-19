"""Generate the WIM fixtures with wimlib-imagex, and record what they hold.

Run it as root in a disposable Debian container that has wimtools, ntfs-3g,
fuse3, python3 and access to /dev/fuse: one fixture is captured from an NTFS
volume, so it has the metadata only NTFS keeps. wimlib-imagex is GPL and only
makes and checks test data here; ArcForge's reader and writer take no code
from it. DISM's fixtures come from dism.ps1.

Images record the time of the capture and a random GUID, so a second run
gives other bytes. Commit the WIM files and expected.json together.
"""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile

# 2026-01-16 12:30:00 UTC.
CLOCK = 1768566600


def payloads():
    words = "a small notebook keeps paper and ink for the long trip north ".split()
    long_text = " ".join(words[(i * 7 + i // 11) % len(words)] for i in range(30000))
    # x86 CALL instructions, which LZX and LZMS translate before they compress.
    calls = bytearray()
    for i in range(6000):
        calls += b"\xe8" + (i * 37 % 100000).to_bytes(4, "little") + bytes([0x90, i % 256])
    # Bytes that do not compress, so chunks are stored as they are.
    state, noise = 12345, bytearray()
    for _ in range(40000):
        state = (state * 1103515245 + 12345) % 2**31
        noise.append(state >> 23)
    return {
        "Notes/First.txt": b"Paper and ink\n" * 90,
        "Notes/Second.txt": b"Data from the second file.\n" * 80,
        "Notes/First copy.txt": b"Paper and ink\n" * 90,
        "Заметки/Привет.txt": "Привет из образа.\n".encode(),
        "Empty.txt": b"",
        "calls.bin": bytes(calls),
        "long.txt": long_text.encode(),
        "noise.bin": bytes(noise),
    }


def plant(root, files, folders=("Empty folder",)):
    root.mkdir(exist_ok=True)
    for name, body in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body)
        os.utime(path, (CLOCK, CLOCK))
    for name in folders:
        (root / name).mkdir(parents=True)
    for path in [root, *root.rglob("*")]:
        if path.is_dir():
            os.utime(path, (CLOCK + 60, CLOCK + 60))


def wim(*arguments):
    subprocess.run(["wimlib-imagex", *map(str, arguments)], check=True,
                   stdout=subprocess.DEVNULL)


def sid(*subauthorities):
    return struct.pack("<BB6s", 1, len(subauthorities), b"\0\0\0\0\0\5") + b"".join(
        struct.pack("<I", value) for value in subauthorities)


def descriptor():
    """Owner and group Administrators; full control for them, read for Users."""
    admins, users = sid(32, 544), sid(32, 545)
    aces = b"".join(
        struct.pack("<BBHI", 0, 0, 8 + len(who), mask) + who
        for who, mask in ((admins, 0x1F01FF), (users, 0x1200A9)))
    acl = struct.pack("<BBHHH", 2, 0, 8 + len(aces), 2, 0) + aces
    return (struct.pack("<BBHIIII", 1, 0, 0x8004, 20, 20 + len(admins), 0,
                        20 + 2 * len(admins)) + admins + admins + acl)


def link_data(tag, target, shown, relative):
    target, shown = target.encode("utf-16le"), shown.encode("utf-16le")
    names = target + b"\0\0" + shown + b"\0\0"
    fields = struct.pack("<HHHH", 0, len(target), len(target) + 2, len(shown))
    if tag == 0xA000000C:
        fields += struct.pack("<I", 1 if relative else 0)
    return struct.pack("<IHH", tag, len(fields) + len(names), 0) + fields + names


def ntfs(work, out):
    """One image from an NTFS volume: an alternate stream, a hard link, a short
    name, a security descriptor, attributes, symbolic links and junctions."""
    image, mount = work / "ntfs.img", work / "mount"
    with image.open("xb") as file:
        file.truncate(16 << 20)
    subprocess.run(["mkntfs", "-F", "-Q", "-q", image], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    mount.mkdir()
    subprocess.run(["ntfs-3g", "-o", "streams_interface=xattr", image, mount], check=True)
    try:
        files = {
            "Documents/Field notes.txt": b"Blue notes.\n",
            "Documents/Read only.txt": b"Keep this one.\n",
            "Documents/With stream.txt": b"The main stream.\n",
        }
        plant(mount, files, folders=())
        documents = mount / "Documents"
        os.link(documents / "Field notes.txt", documents / "Same notes.txt")
        os.setxattr(documents / "With stream.txt", "user.Zone.Identifier",
                    b"[ZoneTransfer]\r\nZoneId=3\r\n")
        os.setxattr(documents / "With stream.txt", "system.ntfs_dos_name", b"WITHST~1.TXT")
        os.setxattr(documents / "Read only.txt", "system.ntfs_attrib", struct.pack("<I", 0x23))
        os.setxattr(documents / "Read only.txt", "system.ntfs_acl", descriptor())
        (mount / "Link.txt").write_bytes(b"")
        os.setxattr(mount / "Link.txt", "system.ntfs_reparse_data", link_data(
            0xA000000C, "Documents\\Field notes.txt", "Documents\\Field notes.txt", True))
        (mount / "Outside.txt").write_bytes(b"")
        os.setxattr(mount / "Outside.txt", "system.ntfs_reparse_data", link_data(
            0xA000000C, "..\\..\\Outside.txt", "..\\..\\Outside.txt", True))
        (mount / "Junction").mkdir()
        os.setxattr(mount / "Junction", "system.ntfs_reparse_data", link_data(
            0xA0000003, "\\??\\C:\\Documents", "C:\\Documents", False))
    finally:
        subprocess.run(["umount", mount], check=True)
    wim("capture", image, out / "ntfs.wim", "Documents", "Metadata that NTFS keeps",
        "--compress=lzx", "--chunk-size=32768", "--norpfix", "--check", "--strict-acls")


def generate(work, out):
    files = payloads()
    notes = work / "notes"
    plant(notes, files)
    layouts = {
        "none.wim": ["--compress=none"],
        "xpress-4k.wim": ["--compress=xpress", "--chunk-size=4096"],
        "xpress-32k.wim": ["--compress=xpress", "--chunk-size=32768"],
        "xpress-64k.wim": ["--compress=xpress", "--chunk-size=65536"],
        "lzx-32k.wim": ["--compress=lzx", "--chunk-size=32768"],
        "lzx-64k.wim": ["--compress=lzx", "--chunk-size=65536"],
        "lzx-2m.wim": ["--compress=lzx", "--chunk-size=2097152"],
        "lzms-128k.wim": ["--compress=lzms", "--chunk-size=131072"],
        "solid-lzx.wim": ["--solid", "--solid-compress=lzx", "--solid-chunk-size=65536"],
        "solid-lzms.esd": ["--solid", "--solid-compress=lzms", "--solid-chunk-size=65536"],
        "solid-lzms-64m.esd": ["--solid", "--solid-compress=lzms",
                               "--solid-chunk-size=67108864"],
    }
    for name, options in layouts.items():
        wim("capture", notes, out / name, "Notes", "A small tree of notes",
            "--no-acls", "--norpfix", *options)

    drafts_files = {
        "Notes/First.txt": files["Notes/First.txt"],
        "Notes/Second.txt": b"Another second file.\n" * 70,
        "Draft.txt": b"Only in the second image.\n" * 60,
    }
    drafts = work / "drafts"
    plant(drafts, drafts_files, folders=())
    two = out / "two-images.wim"
    wim("capture", notes, two, "Notes", "A small tree of notes", "--compress=lzx",
        "--chunk-size=32768", "--no-acls", "--norpfix", "--check")
    wim("append", drafts, two, "Черновики", "Drafts of the notes", "--no-acls",
        "--norpfix", "--check")
    wim("split", two, out / "split.swm", "0.03", "--check")

    empty = work / "empty"
    plant(empty, {}, folders=())
    wim("capture", empty, out / "empty.wim", "Nothing", "--compress=xpress",
        "--chunk-size=32768", "--no-acls", "--norpfix")
    ntfs(work, out)

    def digests(tree):
        return {name: {"size": len(body), "sha256": hashlib.sha256(body).hexdigest()}
                for name, body in tree.items()}

    version = subprocess.check_output(["wimlib-imagex", "--version"], text=True).splitlines()[0]
    return {
        "tool": version,
        "modified": CLOCK,
        "notes": digests(files),
        "drafts": digests(drafts_files),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    target = parser.parse_args().out.absolute()
    target.mkdir()
    os.environ.update(TZ="UTC", LC_ALL="C.UTF-8")
    with tempfile.TemporaryDirectory() as folder:
        work, out = Path(folder), Path(folder) / "out"
        out.mkdir()
        expected = generate(work, out)
        expected["files"] = {}
        for path in sorted(out.iterdir()):
            body = path.read_bytes()
            if path.suffix != ".swm":
                wim("verify", path)
            with (target / (path.name + ".gz")).open("xb") as file:
                with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                    stream.write(body)
            expected["files"][path.name] = {
                "size": len(body), "sha256": hashlib.sha256(body).hexdigest()}
        wim("verify", out / "split.swm", f"--ref={out}/split*.swm")
    with (target / "expected.json").open("x", encoding="utf-8") as file:
        json.dump(expected, file, ensure_ascii=False, indent=2)
        file.write("\n")


if __name__ == "__main__":
    main()
