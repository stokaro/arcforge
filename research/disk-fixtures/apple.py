"""Generate HFS+, HFSX and APFS samples with macOS hdiutil and read them back mounted.

Run on macOS. The images have no partition map. Each is created from one
source folder with a hard link, a symbolic link, a resource fork, Finder
info, extended attributes and an NFC name, then attached read-write to add
a fragmented file whose extents do not fit its catalog record and files
with HFS+ file compression, and finally
attached read-only so that macOS itself reports what every file holds.
"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

STAMP = 1768566600  # 2026-01-16 12:30:00 UTC
FINDER_INFO = bytes.fromhex("5445585474747874") + bytes(24)  # TEXT, ttxt
SYSTEMS = {"hfsplus": "HFS+", "hfsx": "Case-sensitive Journaled HFS+", "apfs": "APFS"}


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def source(root):
    (root / "Docs").mkdir(parents=True)
    (root / "Empty").mkdir()
    files = {
        "Docs/Guide.txt": b"Blue notes.\n",
        "Palette.bin": bytes(range(256)) * 49,
        "Notes.txt": b"Resource notes.\n",
        "Caf\u00e9.txt": b"Cafe\n",
    }
    for name, data in files.items():
        (root / name).write_bytes(data)
    (root / "Notes.txt/..namedfork/rsrc").write_bytes(b"rsrc-payload-0123456789")
    run("xattr", "-wx", "com.apple.FinderInfo", FINDER_INFO.hex(), root / "Notes.txt")
    run("xattr", "-w", "com.example.note", "hello", root / "Notes.txt")
    run("xattr", "-w", "com.example.tag", "blue", root / "Docs")
    os.symlink("Docs/Guide.txt", root / "Link to Guide")
    os.link(root / "Docs/Guide.txt", root / "Docs/Guide link.txt")
    for path in sorted(root.rglob("*"), reverse=True):
        os.utime(path, (STAMP, STAMP), follow_symlinks=False)


def fragment(mount):
    """Fill the volume with 4 KiB files, free every other one and write a
    file larger than any hole, so that its extents spill over."""
    filler = mount / "filler"
    filler.mkdir()
    count = 0
    try:
        while True:
            (filler / f"{count:04}").write_bytes(bytes(4096))
            count += 1
    except OSError:
        pass
    for i in range(0, count, 2):
        (filler / f"{i:04}").unlink()
    data = bytes((i * 7) & 0xFF for i in range(160 * 1024))
    (mount / "Scattered.bin").write_bytes(data)
    # The write that filled the volume may have left a partial file.
    for path in filler.iterdir():
        path.unlink()
    filler.rmdir()
    os.utime(mount / "Scattered.bin", (STAMP, STAMP))
    return data


def compress(mount, work):
    """Copy three files with HFS+ file compression, as ditto writes it: one
    whose data fits in its decmpfs attribute, one in resource fork chunks
    and one too small to compress."""
    folder = work / "compress-src"
    folder.mkdir(exist_ok=True)
    words = [b"field", b"notes", b"river", b"stone", b"map", b"north", b"camp", b"light"]
    state = 5
    text = []
    for _ in range(60000):
        state = (state * 1103515245 + 12345) & 0x7FFFFFFF
        text.append(words[state % len(words)])
    files = {"Large.txt": b" ".join(text), "Zeros.bin": bytes(300000), "Small.txt": b" ".join(text[:60])}
    for name, data in files.items():
        (folder / name).write_bytes(data)
        os.utime(folder / name, (STAMP, STAMP))
    run("ditto", "--hfsCompression", folder, mount / "Compressed")
    os.utime(mount / "Compressed", (STAMP, STAMP))
    for name in ("Large.txt", "Zeros.bin"):
        assert (mount / "Compressed" / name).stat().st_flags & 0x20, name


def walk(mount):
    found = {}
    for path in sorted(mount.rglob("*")):
        name = path.relative_to(mount).as_posix()
        if name.startswith((".", "filler")) or "/." in name:
            continue
        info = path.lstat()
        record = {"links": info.st_nlink}
        if info.st_flags & 0x20:
            record["compressed"] = True
        if path.is_symlink():
            record.update(kind="symlink", target=os.readlink(path))
        elif path.is_dir():
            record.update(kind="directory")
        else:
            data = path.read_bytes()
            record.update(kind="file", size=len(data), sha256=hashlib.sha256(data).hexdigest())
            try:
                rsrc = (path / "..namedfork/rsrc").read_bytes()
            except FileNotFoundError:  # APFS has no empty fork to open
                rsrc = b""
            if rsrc:
                record["resource_fork"] = hashlib.sha256(rsrc).hexdigest()
        names = run("xattr", path, capture_output=True, text=True).stdout.split()
        attributes = {}
        for attr in names:
            if attr == "com.apple.ResourceFork":
                continue
            value = run("xattr", "-px", attr, path, capture_output=True, text=True).stdout
            attributes[attr] = "".join(value.split())
        if attributes:
            record["attributes"] = attributes
        found[name] = record
    return found


def build(kind, folder, work):
    image = work / f"{kind}.dmg"
    run("hdiutil", "create", "-quiet", "-fs", SYSTEMS[kind], "-volname", "Field Kit",
        "-layout", "NONE", "-format", "UDRW", "-size", "4m", "-srcfolder", work / "src", image)
    mount = work / f"{kind}-mount"
    mount.mkdir()
    run("hdiutil", "attach", "-quiet", "-nobrowse", "-noautoopen", "-owners", "on",
        "-mountpoint", mount, image)
    try:
        scattered = fragment(mount)
        compress(mount, work)
    finally:
        run("hdiutil", "detach", "-quiet", mount)
    run("hdiutil", "attach", "-quiet", "-readonly", "-nobrowse", "-noautoopen",
        "-mountpoint", mount, image)
    try:
        found = walk(mount)
    finally:
        run("hdiutil", "detach", "-quiet", mount)
    assert found["Scattered.bin"]["sha256"] == hashlib.sha256(scattered).hexdigest()
    assert found["Docs/Guide link.txt"]["links"] == 2
    data = image.read_bytes()
    (folder / f"{kind}.img.gz").write_bytes(gzip.compress(data, mtime=0))
    return {"image_sha256": hashlib.sha256(data).hexdigest(), "entries": found}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    folder = parser.parse_args().out.absolute()
    folder.mkdir()
    os.environ.update(TZ="UTC", LC_ALL="C")
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary)
        source(work / "src")
        version = run("sw_vers", "-productVersion", capture_output=True, text=True).stdout
        report = {"macos": version.strip(), "images": {k: build(k, folder, work) for k in SYSTEMS}}
    (folder / "apple-filesystems.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
