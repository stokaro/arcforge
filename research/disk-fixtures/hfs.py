"""Build HFS (Mac OS Standard) images and record what two readers see.

hfsutils writes the volumes without mounting them. For every file,
hfsutils (as MacBinary) and machfs independently read the data fork, the
resource fork and the Finder info; the two must agree, and the record
keeps what they read. The HFS+ sample is also wrapped in an HFS volume, as
Mac OS 8.1 to 9 stored HFS+ volumes, and 7-Zip must list and extract the
wrapped volume as it does the bare one.

Run on Debian 12 with hfsutils 3.2.6, faketime, 7-Zip and machfs 1.3:
    python3 hfs.py OUT --hfsplus tests/fixtures/disk/hfsplus.img.gz
"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from importlib import metadata

import machfs

CLOCK = ("faketime", "2026-01-16 12:30:00")
# 2026-01-16 12:30:00 as seconds since 1904 on the writer's clock.
DATE = 1768566600 + 2082844800


def run(*args, **kwargs):
    env = dict(os.environ, TZ="UTC", LC_ALL="C.UTF-8")
    return subprocess.run(args, check=True, env=env, **kwargs)


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def pack(path, out):
    with path.open("rb") as src, (out / (path.name + ".gz")).open("xb") as file:
        with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as dest:
            shutil.copyfileobj(src, dest)


def crc16(data):
    """CRC-16/XMODEM, as MacBinary II checks its header."""
    crc = 0
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021 if crc & 0x8000 else crc << 1) & 0xFFFF
    return crc


def macbinary(name, kind, creator, flags, data, rsrc):
    header = bytearray(128)
    header[1] = len(name)
    header[2:2 + len(name)] = name
    header[65:73] = kind + creator
    header[73] = flags >> 8
    struct.pack_into(">II", header, 83, len(data), len(rsrc))
    struct.pack_into(">II", header, 91, DATE, DATE)
    header[101] = flags & 0xFF
    header[122] = header[123] = 129
    struct.pack_into(">H", header, 124, crc16(header[:124]))
    padded = [part + bytes(-len(part) % 128) for part in (data, rsrc)]
    return bytes(header) + b"".join(padded)


def parse_macbinary(blob):
    assert blob[0] == 0 and blob[74] == 0, "not MacBinary"
    data_len, rsrc_len = struct.unpack_from(">II", blob, 83)
    data = blob[128:128 + data_len]
    start = 128 + data_len + (-data_len % 128)
    return {
        "type": blob[65:69],
        "creator": blob[69:73],
        "flags": blob[73] << 8 | blob[101],
        "location": blob[75:79],
        "folder": blob[79:81],
        "data": data,
        "rsrc": blob[start:start + rsrc_len],
    }


def copy_in(work, path, kind=b"TEXT", creator=b"ttxt", flags=0, data=b"", rsrc=b""):
    source = work / "in.bin"
    source.write_bytes(macbinary(path.rsplit(b":", 1)[-1], kind, creator, flags, data, rsrc))
    run(*CLOCK, "hcopy", "-m", source, path)


# The number of records in the extents overflow file of an HFS image.
OVERFLOW = """
import struct, sys
b = open(sys.argv[1], "rb").read()
block, = struct.unpack_from(">I", b, 1044)
tree = struct.unpack_from(">H", b, 1052)[0] * 512 + struct.unpack_from(">H", b, 1158)[0] * block
print(struct.unpack_from(">I", b, tree + 20)[0])
"""


def words(count):
    return b"".join(b"%05d\n" % n for n in range(count))


def field_kit(work):
    """Folders, forks, Finder info, Mac OS Roman names and a file whose
    data needs a record in the extents overflow file."""
    disk = work / "hfs.img"
    with disk.open("xb") as image:
        image.truncate(1440 * 1024)
    run(*CLOCK, "hformat", "-l", "Field Kit", disk)
    for folder in (":Docs", ":Docs:Deep", ":Docs:Empty"):
        run(*CLOCK, "hmkdir", folder)
    icon = bytes((n * 7 + 3) & 0xFF for n in range(700))
    # kHasCustomIcon: the icon is in the file's own resource fork.
    copy_in(work, b":Read Me", flags=0x0400, data=b"Blue notes.\n", rsrc=icon)
    copy_in(work, b":Caf\x8e Notes", data=b"Coffee at nine.\n")
    copy_in(work, b":\xb9 Day", data=b"3.14159\n")
    copy_in(work, b":Blank")
    copy_in(work, b":Docs:Palette.bin", b"BINA", b"hDmp", data=bytes(range(256)) * 5)
    copy_in(work, b":Docs:Deep:Note", data=b"Deep.\n")
    run(*CLOCK, "hattrib", "+l", ":Docs:Palette.bin")
    # hfsutils allocates from where it last stopped. With the rest of the
    # volume taken, the next file fills the gaps that every other spacer
    # leaves: more extents than the three a catalog record holds.
    for n in range(1, 17):
        copy_in(work, b":Spacer %d" % n, b"BINA", b"hDmp", data=bytes(2048))
    free = run("hvol", stdout=subprocess.PIPE, text=True).stdout
    free = int(free.split("Volume has ", 1)[1].split(" bytes free", 1)[0])
    copy_in(work, b":Filler", b"BINA", b"hDmp", data=bytes(free - 8 * 512))
    for n in range(2, 17, 2):
        run(*CLOCK, "hdel", ":Spacer %d" % n)
    copy_in(work, b":Big", data=words(3000))
    for n in range(1, 17, 2):
        run(*CLOCK, "hdel", ":Spacer %d" % n)
    run(*CLOCK, "hdel", ":Filler")
    extents = run("python3", "-c", OVERFLOW, disk, stdout=subprocess.PIPE, text=True).stdout
    assert int(extents) > 0, "Big needs the extents overflow file"
    run("humount")
    return disk


def names(work):
    """A slash, which macOS shows as a colon, and the Apple logo, which
    Mac OS Roman puts in Unicode's private use area."""
    disk = work / "hfs-names.img"
    with disk.open("xb") as image:
        image.truncate(800 * 1024)
    run(*CLOCK, "hformat", "-l", "Names", disk)
    copy_in(work, b":1/2 Scale", data=b"Half.\n")
    copy_in(work, b":\xf0 Menu", data=b"About This Mac\n")
    run("humount")
    return disk


def apple_double(info, rsrc):
    """The AppleDouble file ditto writes for Finder info and a resource
    fork without extended attributes: an empty ATTR header follows the
    Finder info."""
    header = struct.pack(">II16sH", 0x00051607, 0x00020000, b"Mac OS X        ", 2)
    header += struct.pack(">III", 9, 50, 70) + struct.pack(">III", 2, 120, len(rsrc))
    attr = b"ATTR" + struct.pack(">IIII", 0, 120, 120, 0) + bytes(12) + struct.pack(">HH", 0, 0)
    return header + info + bytes(2) + attr + rsrc


def mac_name(raw):
    return raw.decode("mac_roman").replace("/", ":")


def read_hfsutils(disk):
    """Each item below the root as hfsutils lists and copies it out."""
    mounted = run("hmount", disk, stdout=subprocess.PIPE).stdout
    volume = mounted.split(b'Volume name is "', 1)[1].split(b'"\n', 1)[0]
    found = {}

    def walk(folder, path):
        listing = run("hls", "-1a", folder, stdout=subprocess.PIPE).stdout
        for raw in listing.split(b"\n")[:-1]:
            item = folder + raw if folder.endswith(b":") else folder + b":" + raw
            shown = path + [mac_name(raw)]
            kind = run("hls", "-1d", "-F", item, stdout=subprocess.PIPE).stdout
            if kind.rstrip(b"\n").endswith(b":"):
                found["/".join(shown)] = {"kind": "directory", "name": raw}
                walk(item, shown)
            else:
                blob = run("hcopy", "-m", item, "-", stdout=subprocess.PIPE).stdout
                found["/".join(shown)] = {"kind": "file", "name": raw, **parse_macbinary(blob)}

    walk(b":", [])
    run("humount")
    return volume, found


def read_machfs(disk):
    volume = machfs.Volume()
    volume.read(disk.read_bytes())
    found = {}

    def walk(folder, path):
        for name, item in folder.items():
            shown = path + [name.replace("/", ":")]
            if isinstance(item, machfs.Folder):
                found["/".join(shown)] = {"kind": "directory", "flags": item.flags}
                walk(item, shown)
            else:
                found["/".join(shown)] = {
                    "kind": "file", "type": item.type, "creator": item.creator,
                    "flags": item.flags, "locked": item.locked,
                    "data": bytes(item.data), "rsrc": bytes(item.rsrc),
                    "modified": item.mddate,
                }

    walk(volume, [])
    return found


def record(disk):
    volume, ours = read_hfsutils(disk)
    theirs = read_machfs(disk)
    assert ours.keys() == theirs.keys(), (ours.keys(), theirs.keys())
    entries = []
    for path, item in ours.items():
        other = theirs[path]
        assert item["kind"] == other["kind"], path
        entry = {"path": path, "kind": item["kind"], "name": item["name"].hex()}
        if item["kind"] == "file":
            for key in ("type", "creator", "flags", "data", "rsrc"):
                assert item[key] == other[key], (path, key, item[key], other[key])
            assert other["modified"] == DATE, (path, other["modified"])
            # FInfo from both readers; hfsutils writes no extended info.
            info = item["type"] + item["creator"] + struct.pack(">H", item["flags"])
            info += item["location"] + item["folder"] + bytes(16)
            double = apple_double(info, item["rsrc"])
            entry.update({
                "apple_double_size": len(double), "apple_double_sha256": sha256(double),
                "size": len(item["data"]), "sha256": sha256(item["data"]),
                "resource_size": len(item["rsrc"]), "resource_sha256": sha256(item["rsrc"]),
                "finder_info": info.hex(), "locked": other["locked"],
            })
        entries.append(entry)
    print(disk.name, volume, len(entries), "items agree")
    return {"sha256": sha256(disk.read_bytes()), "volume": volume.hex(), "entries": entries}


def wrap(work, plus):
    """The HFS+ sample inside an HFS volume, as Mac OS 8.1 to 9 wrote one:
    the master directory block names the embedded volume and its blocks,
    and the bitmap marks them in use."""
    inner = gzip.decompress(plus.read_bytes())
    disk = work / "hfs-wrapper.img"
    with disk.open("xb") as image:
        image.truncate(len(inner) + 256 * 1024)
    run(*CLOCK, "hformat", "-l", "Wrapper", disk)
    run("humount")
    image = bytearray(disk.read_bytes())
    mdb = 1024
    blocks, size = struct.unpack_from(">HI", image, mdb + 18)
    first = struct.unpack_from(">H", image, mdb + 28)[0] * 512
    bitmap = struct.unpack_from(">H", image, mdb + 14)[0] * 512
    count = len(inner) // size
    assert count * size == len(inner)
    used = [image[bitmap + n // 8] & (0x80 >> (n % 8)) for n in range(blocks)]
    start = max(n for n in range(blocks) if used[n]) + 1
    assert start + count <= blocks
    for n in range(start, start + count):
        image[bitmap + n // 8] |= 0x80 >> (n % 8)
    free = struct.unpack_from(">H", image, mdb + 34)[0]
    struct.pack_into(">H", image, mdb + 34, free - count)
    struct.pack_into(">2sHH", image, mdb + 124, b"H+", start, count)
    at = first + start * size
    image[at:at + len(inner)] = inner
    # The copy of the master directory block, in the next-to-last sector.
    image[len(image) - 1024:len(image) - 1024 + 162] = image[mdb:mdb + 162]
    disk.write_bytes(image)
    bare = work / "bare.img"
    bare.write_bytes(inner)
    listings = []
    for path in (bare, disk):
        out = work / ("x-" + path.stem)
        run("7zz", "x", "-y", f"-o{out}", path, stdout=subprocess.DEVNULL)
        listings.append({
            str(p.relative_to(out)): sha256(p.read_bytes()) if p.is_file() else None
            for p in sorted(out.rglob("*"))
        })
    assert listings[0] == listings[1] and listings[0], "7-Zip reads the wrapper differently"
    print("wrapper", len(listings[0]), "items agree with the bare HFS+ volume")
    return {"sha256": sha256(bytes(image)), "inner_sha256": sha256(inner),
            "embedded": {"start": start, "blocks": count, "block_size": size},
            "seven_zip": listings[1]}


def version(package):
    return run("dpkg-query", "-W", "-f=${Version}", package, stdout=subprocess.PIPE,
               text=True).stdout


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out", type=Path, help="a new directory")
    parser.add_argument("--hfsplus", type=Path, required=True,
                        help="the HFS+ sample, tests/fixtures/disk/hfsplus.img.gz")
    options = parser.parse_args()
    folder = options.out.absolute()
    folder.mkdir()
    os.environ["HOME"] = tempfile.mkdtemp()  # hfsutils keeps its state here.
    with tempfile.TemporaryDirectory() as workdir:
        work = Path(workdir)
        report = {
            "tools": {"hfsutils": version("hfsutils"), "7zip": version("7zip"),
                      "machfs": metadata.version("machfs")},
            "images": {},
        }
        for build in (field_kit, names):
            disk = build(work)
            report["images"][disk.name] = record(disk)
            pack(disk, folder)
        report["wrapper"] = wrap(work, options.hfsplus.absolute())
        pack(work / "hfs-wrapper.img", folder)
        text = json.dumps(report, indent=1, sort_keys=True) + "\n"
        (folder / "hfs-standard.json").write_text(text)
