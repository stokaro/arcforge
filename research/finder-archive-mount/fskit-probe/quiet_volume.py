"""Check what Spotlight and thumbnails read from a mounted archive.

    python3 -I quiet_volume.py OUT [CASE ...]

Makes an archive with pictures and text files and mounts it with different
control files at the root of the volume. For each case it records what was
read in the first 45 seconds after the mount and 45 seconds after Spotlight
was asked to index the volume, while Finder shows the folder as icons, and
when a program opens a file on purpose. "decoded" counts the
bytes that a solid archive has to decompress for those reads. Disk images
with the same files are the controls for Spotlight: one is indexed, one has
the control file, one is read-only. Run it only in a disposable VM.
"""

import hashlib
import io
import json
import os
import random
import struct
import subprocess
import sys
import tarfile
import time
import zipfile
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from finder_compare import counters, osa  # noqa: E402

WORD = "quokkaprobe"
NEVER, THUMBNAILS, CACHE = ".metadata_never_index", ".ql_disablethumbnails", ".ql_disablecache"
CASES = {
    "zip": ("zip", []),
    "zip-controls": ("zip", [NEVER, THUMBNAILS, CACHE]),
    "solid": ("tar.gz", ["solid"]),
    "solid-never-index": ("tar.gz", ["solid", NEVER]),
    "solid-no-thumbnails": ("tar.gz", ["solid", THUMBNAILS]),
    "solid-controls": ("tar.gz", ["solid", NEVER, THUMBNAILS, CACHE]),
}


def picture(seed, side=384):
    """A PNG that does not compress."""
    source = random.Random(seed)
    rows = b"".join(b"\0" + source.randbytes(side * 3) for _ in range(side))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))


def files():
    found = {f"files/picture-{n:02d}.png": picture(n) for n in range(30)}
    for n in range(10):
        found[f"files/text-{n:02d}.txt"] = f"The {WORD} number {n}.\n".encode() * 200
    return found


def make(out, content):
    with zipfile.ZipFile(f"{out}/files.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data in content.items():
            archive.writestr(name, data)
    with tarfile.open(f"{out}/files.tar.gz", "w:gz", compresslevel=1) as archive:
        for name, data in content.items():
            row = tarfile.TarInfo(name)
            row.size = len(data)
            archive.addfile(row, io.BytesIO(data))


def run(*command, **options):
    done = subprocess.run(command, capture_output=True, text=True, **options)
    return (done.stdout + done.stderr).strip()


def reading(mountpoint, before=None):
    stats = counters(mountpoint)
    now = {"reads": stats["counters"]["reads"], "bytes": stats["counters"]["bytesRead"],
           "listings": stats["counters"]["enumerations"], "decoded": stats.get("gzip_decoded_for_reads", 0),
           "controls": stats["counters"].get("controlLookups", {})}
    if before is None:
        return now
    return {name: value - before[name] if isinstance(value, int) else value for name, value in now.items()}


def spotlight(mountpoint):
    return {"state": run("mdutil", "-s", mountpoint).split("\n")[-1].strip(),
            "found": len(subprocess.run(["mdfind", "-onlyin", mountpoint, WORD], capture_output=True, text=True)
                         .stdout.split())}


def index(mountpoint, seconds=45):
    """What Spotlight does by itself, then what it does when it is asked to
    index the volume."""
    result = {}
    for step in ("by_itself", "asked"):
        if step == "asked":
            result["answer"] = run("sudo", "-n", "mdutil", "-i", "on", mountpoint).split("\n")[-1].strip()
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            time.sleep(5)
            result[step] = spotlight(mountpoint)
            if result[step]["found"]:
                break
    return result


def show_icons(mountpoint, out, name):
    osa(f'''
        set f to (POSIX file "{mountpoint}/files") as alias
        tell application "Finder"
            activate
            set w to make new Finder window to f
            set current view of w to icon view
            set bounds of w to {{160, 90, 1500, 900}}
            set shows icon preview of icon view options of w to true
        end tell''')
    time.sleep(35)
    subprocess.run(["screencapture", "-x", f"{out}/{name}-icons.png"])
    osa('tell application "Finder" to close every window')


def archive_case(name, out, content):
    kind, options = CASES[name]
    archive = f"{out}/{name}.{kind}"
    subprocess.run(["cp", f"{out}/files.{kind}", archive], check=True)
    subprocess.run(["xattr", "-w", "org.arcforge.probe.options", ",".join(options) or "plain", archive], check=True)
    mountpoint = f"/Volumes/{name}"
    subprocess.run(["sudo", "-n", "install", "-d", "-o", str(os.getuid()), mountpoint], check=True)
    subprocess.run(["/sbin/mount", "-F", "-t", "arcforgefs", "-o", "rdonly,nosuid,nodev", archive, mountpoint],
                   check=True)
    result = {"options": options, "archive": os.path.getsize(archive)}
    try:
        start = reading(mountpoint)
        result["spotlight"] = index(mountpoint)
        result["after_mount"] = reading(mountpoint, start)
        start = reading(mountpoint)
        show_icons(mountpoint, out, name)
        result["icons"] = reading(mountpoint, start)
        start = reading(mountpoint)
        last = "files/text-09.txt"
        with open(f"{mountpoint}/{last}", "rb") as stream:
            same = hashlib.sha256(stream.read()).digest() == hashlib.sha256(content[last]).digest()
        result["open"] = reading(mountpoint, start) | {"same": same}
        start = reading(mountpoint)
        previews = f"{out}/{name}-preview"
        os.makedirs(previews, exist_ok=True)
        run("qlmanage", "-t", "-s", "256", "-o", previews, f"{mountpoint}/files/picture-29.png")
        result["quick_look"] = reading(mountpoint, start) | {"made": len(os.listdir(previews))}
        start = reading(mountpoint)
        result["import"] = {"text": WORD in run("mdimport", "-t", "-d3", f"{mountpoint}/files/text-00.txt")}
        result["import"] |= reading(mountpoint, start)
    finally:
        for _ in range(20):
            if subprocess.run(["/sbin/umount", mountpoint], capture_output=True).returncode == 0:
                break
            time.sleep(2)
        else:
            subprocess.run(["diskutil", "unmount", "force", mountpoint], capture_output=True)
        subprocess.run(["sudo", "-n", "rmdir", mountpoint], capture_output=True)
    return result


def image_case(name, out, content, marker=False, readonly=False):
    """The same files on an ordinary APFS disk image."""
    folder = f"{out}/{name}-source"
    for path, data in content.items():
        os.makedirs(os.path.dirname(f"{folder}/{path}"), exist_ok=True)
        with open(f"{folder}/{path}", "wb") as stream:
            stream.write(data)
    if marker:
        with open(f"{folder}/{NEVER}", "wb"):
            pass
    image = f"{out}/{name}.dmg"
    run("hdiutil", "create", "-ov", "-fs", "APFS", "-volname", name, "-srcfolder", folder,
        "-format", "UDZO" if readonly else "UDRW", image)
    run("hdiutil", "attach", image)
    mountpoint = f"/Volumes/{name}"
    result = {"mounted": os.path.isdir(f"{mountpoint}/files"), "spotlight": index(mountpoint)}
    run("hdiutil", "detach", "-force", mountpoint)
    return result


def main():
    out = os.path.abspath(sys.argv[1])
    os.makedirs(out, exist_ok=True)
    content = files()
    make(out, content)
    # The test images switch Spotlight off for every volume.
    run("sudo", "-n", "mdutil", "-a", "-i", "on")
    time.sleep(5)
    results = {"macos": run("sw_vers", "-productVersion"), "content": sum(map(len, content.values()))}
    wanted = sys.argv[2:] or ["image", "image-never-index", "image-read-only", *CASES]
    for name in wanted:
        if name in CASES:
            results[name] = archive_case(name, out, content)
        else:
            results[name] = image_case(name, out, content, "never" in name, "read-only" in name)
        print(name, json.dumps(results[name]), flush=True)
        with open(f"{out}/quiet.json", "w") as stream:
            json.dump(results, stream, indent=1)


if __name__ == "__main__":
    main()
