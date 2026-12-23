"""Generate HFS+, HFSX and APFS samples with macOS hdiutil and read them back mounted.

Run on macOS. The images have no partition map. Another image holds an
APFS container with two plain volumes and an encrypted one, and two
compressed DMGs hold a partitioned APFS or HFS+ disk. Each is created from one
source folder with a hard link, a symbolic link, a resource fork, Finder
info, extended attributes and an NFC name, then attached read-write to add
a fragmented file whose extents do not fit its catalog record and files
with HFS+ file compression, and finally
attached read-only so that macOS itself reports what every file holds and
ditto writes the AppleDouble file of each item's Mac metadata.
"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import zipfile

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
        names = run("xattr", "-s", path, capture_output=True, text=True).stdout.split()
        attributes = {}
        for attr in names:
            if attr == "com.apple.ResourceFork":
                continue
            value = run("xattr", "-spx", attr, path, capture_output=True, text=True).stdout
            attributes[attr] = "".join(value.split())
        if attributes:
            record["attributes"] = attributes
        found[name] = record
    return found


def sequestered(mount, work, kind):
    """The AppleDouble files that ditto writes for the volume's metadata,
    by the path of the item each describes."""
    archive = work / f"{kind}-metadata.zip"
    run("ditto", "-c", "-k", "--sequesterRsrc", ".", archive, cwd=mount)
    found = {}
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            parent, _, name = info.filename.rpartition("/")
            if not parent.startswith("__MACOSX") or not name.startswith("._"):
                continue
            path = "/".join(filter(None, [parent[len("__MACOSX/"):], name]))
            data = z.read(info)
            found[path] = {"size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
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
        metadata = sequestered(mount, work, kind)
    finally:
        run("hdiutil", "detach", "-quiet", mount)
    assert found["Scattered.bin"]["sha256"] == hashlib.sha256(scattered).hexdigest()
    assert found["Docs/Guide link.txt"]["links"] == 2
    data = image.read_bytes()
    (folder / f"{kind}.img.gz").write_bytes(gzip.compress(data, mtime=0))
    return {"image_sha256": hashlib.sha256(data).hexdigest(), "entries": found,
            "apple_double": metadata}


def dmgs(folder, work):
    """Compressed DMGs as hdiutil create writes them from a folder: a GUID
    partition map with one APFS or HFS+ partition."""
    src = work / "dmg-src"
    src.mkdir()
    (src / "Guide.txt").write_bytes(b"Blue notes.\n")
    os.utime(src / "Guide.txt", (STAMP, STAMP))
    found = {}
    for name, system, style in (("apfs", "APFS", "ULFO"), ("hfsplus", "HFS+", "UDZO")):
        image = folder / f"{name}.dmg"
        run("hdiutil", "create", "-quiet", "-fs", system, "-volname", "Kit", "-srcfolder", src,
            "-format", style, image)
        run("hdiutil", "verify", "-quiet", image)
        found[f"{name}.dmg"] = {"sha256": hashlib.sha256(image.read_bytes()).hexdigest(),
                                "format": style, "file_system": system}
    return found


def volumes(folder, work):
    """A container with two plain volumes and an encrypted one. APFS allows
    one volume for each 512 MiB of container, so the image is 1.5 GiB; it
    is stored as its first bytes, and the rest must be zeros."""
    src = work / "first-src"
    src.mkdir()
    (src / "One.txt").write_bytes(b"First volume.\n")
    os.utime(src / "One.txt", (STAMP, STAMP))
    image = work / "volumes.dmg"
    run("hdiutil", "create", "-quiet", "-fs", "APFS", "-volname", "First", "-layout", "NONE",
        "-format", "UDRW", "-size", "1536m", "-srcfolder", src, image)
    attached = plistlib.loads(run("hdiutil", "attach", "-plist", "-nobrowse", "-noautoopen",
                                  "-nomount", image, capture_output=True).stdout)
    entities = attached["system-entities"]
    container = next(e["dev-entry"] for e in entities
                     if e.get("content-hint") == "EF57347C-0000-11AA-AA11-00306543ECAC")
    disk = min((e["dev-entry"] for e in entities), key=len)
    try:
        # Only root may choose where diskutil mounts a volume.
        run("diskutil", "apfs", "addVolume", container, "APFS", "Second", "-nomount",
            stdout=subprocess.DEVNULL)
        listing = plistlib.loads(run("diskutil", "apfs", "list", "-plist", container,
                                     capture_output=True).stdout)
        device = next(v["DeviceIdentifier"] for v in listing["Containers"][0]["Volumes"]
                      if v["Name"] == "Second")
        run("diskutil", "mount", "-mountOptions", "nobrowse", device, stdout=subprocess.DEVNULL)
        info = plistlib.loads(run("diskutil", "info", "-plist", device,
                                  capture_output=True).stdout)
        second = Path(info["MountPoint"])
        (second / "One.txt").write_bytes(b"Second volume.\n")
        os.utime(second / "One.txt", (STAMP, STAMP))
        run("diskutil", "unmount", device, stdout=subprocess.DEVNULL)
        run("diskutil", "apfs", "addVolume", container, "APFS", "Secret", "-passphrase",
            "field-kit-test", "-nomount", stdout=subprocess.DEVNULL)
    finally:
        run("hdiutil", "detach", "-quiet", disk)
    data = image.read_bytes()
    end = len(data.rstrip(b"\0"))
    head = data[: (end + (1 << 20) - 1) // (1 << 20) * (1 << 20)]
    (folder / "apfs-volumes.img.gz").write_bytes(gzip.compress(head, mtime=0))
    return {"image_sha256": hashlib.sha256(data).hexdigest(), "length": len(data),
            "stored": len(head), "volumes": ["First", "Second", "Secret"]}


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
        report["images"]["apfs-volumes"] = volumes(folder, work)
        report["dmgs"] = dmgs(folder, work)
    (folder / "apple-filesystems.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
