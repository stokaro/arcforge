"""Make NTFS volumes with what Windows puts on them, and check their files with ntfscat and fsntfsinfo.

Needs mkntfs, ntfscat, libntfs-3g with its headers, wimlib-imagex, fsntfsinfo and a C compiler. No mount and no
administrator rights. The chunks of the files that Windows would have compressed (WOF) come from wimlib. The
serial number and the times of the system files differ from run to run."""

import argparse
import gzip
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile

TIME = 1768566600
HERE = Path(__file__).resolve().parent
WORDS = b"".join(b"%d green cards in the blue box. " % n for n in range(40000))
NOISE = b"".join(hashlib.sha256(b"noise %d" % n).digest() for n in range(4096))


def build_filler(folder):
    tool = folder / "ntfs_fill"
    subprocess.run(["gcc", "-O1", "-w", "-D_FILE_OFFSET_BITS=64", "-o", tool, HERE / "ntfs_fill.c", "-lntfs-3g"], check=True)
    return tool


def symlink(target, relative):
    text = target.encode("utf-16-le")
    names = text if relative else "\\??\\".encode("utf-16-le") + text
    body = struct.pack("<HHHHI", 0, len(names), len(names), len(text), int(relative)) + names + text
    return struct.pack("<IHH", 0xA000000C, len(body), 0) + body


def junction(target):
    text = target.encode("utf-16-le")
    names = "\\??\\".encode("utf-16-le") + text
    body = struct.pack("<HHHH", 0, len(names), len(names) + 2, len(text)) + names + b"\0\0" + text + b"\0\0"
    return struct.pack("<IHH", 0xA0000003, len(body), 0) + body


def reparse(tag, body):
    return struct.pack("<IHH", tag, len(body), 0) + body


class Wof:
    """The chunks of files, compressed by wimlib as a WIM file has them. NTFS has the same layout."""

    METHODS = {0: ("xpress", 4096), 1: ("lzx", 32768), 2: ("xpress", 8192), 3: ("xpress", 16384)}

    def __init__(self, folder):
        self.folder = folder

    def chunks(self, data, method):
        name, chunk = self.METHODS[method]
        source = self.folder / "wim-source"
        source.mkdir()
        (source / "data").write_bytes(data)
        wim = self.folder / "data.wim"
        subprocess.run(["wimlib-imagex", "capture", source, wim, f"--compress={name}", f"--chunk-size={chunk}", "--quiet"],
                       check=True, stdout=subprocess.DEVNULL)
        raw = wim.read_bytes()
        (source / "data").unlink()
        source.rmdir()
        wim.unlink()
        size, at = (struct.unpack_from("<Q", raw, 48 + i)[0] & 0xFFFFFFFFFFFFFF for i in (0, 8))
        for i in range(at, at + size, 50):
            stored = struct.unpack_from("<Q", raw, i)[0]
            offset, original = struct.unpack_from("<QQ", raw, i + 8)
            if raw[i + 30:i + 50] == hashlib.sha1(data).digest():
                assert stored >> 56 & 4, "the data did not get smaller"
                assert original == len(data)
                return raw[offset:offset + (stored & 0xFFFFFFFFFFFFFF)]
        raise AssertionError("no such data in the WIM file")


class Volume:
    def __init__(self, folder, name, megabytes, *options):
        self.folder, self.image = folder, folder / name
        self.lines, self.items, self.sources = [], {}, 0
        with self.image.open("xb") as file:
            file.truncate(megabytes << 20)
        subprocess.run(["mkntfs", "-F", "-Q", "-q", "-S", "63", "-H", "255", "-p", "0", *options, self.image], check=True, stdout=subprocess.DEVNULL)

    def source(self, data):
        self.sources += 1
        path = self.folder / f"source-{self.sources}"
        path.write_bytes(data)
        return path

    def run(self, *fields):
        self.lines.append("\t".join(map(str, fields)))

    def note(self, path, kind="file", data=None, **more):
        item = self.items.setdefault(path, {"kind": kind})
        if data is not None:
            item.update(size=len(data), sha256=hashlib.sha256(data).hexdigest(), md5=hashlib.md5(data).hexdigest())
        item.update(more)

    def file(self, path, data, command="file", **more):
        self.run(command, path, self.source(data))
        self.note(path, data=data, **more)

    def folder_at(self, path):
        self.run("dir", path)
        self.note(path, "directory")

    def link(self, path, old):
        self.run("link", path, old)
        self.items[path] = dict(self.items[old], link=old)

    def stream(self, path, name, data):
        self.run("stream", path, name, self.source(data))
        self.items[path].setdefault("streams", []).append([name, len(data)])

    def point(self, path, data, **more):
        self.run("reparse", path, self.source(data))
        self.items.setdefault(path, {}).update(more)

    def system(self, wof, path, data, method):
        """What compact /exe leaves: a hole of the size of the file, and its chunks in a stream."""
        self.run("hole", path, len(data))
        self.note(path, data=data, wof=method)
        self.run("stream", path, "WofCompressedData", self.source(wof.chunks(data, method)))
        self.point(path, reparse(0x80000017, struct.pack("<IIII", 1, 2, 1, method)))

    def fill(self, tool):
        for path in self.items:
            self.run("time", path, TIME)
        subprocess.run([tool, self.image], input="".join(line + "\n" for line in self.lines).encode(), check=True)

    def check(self):
        """Compare every file with ntfscat and with fsntfsinfo, which also reads what Windows compressed."""
        body = self.folder / "body"
        subprocess.run(["fsntfsinfo", "-H", "-d", "-B", body, self.image], check=True, stdout=subprocess.DEVNULL)
        sums = {}
        for line in body.read_text("utf-8", "replace").splitlines():
            digest, name = line.split("|")[:2]
            if name.startswith("\\\\"):
                sums[name] = digest
        body.unlink()
        for path, item in self.items.items():
            digest = item.pop("md5", None)
            if digest is None or item.get("unread"):
                continue
            if "wof" not in item:
                data = subprocess.check_output(["ntfscat", self.image, "/" + path])
                assert hashlib.sha256(data).hexdigest() == item["sha256"], f"ntfscat: {path}"
            name = "\\\\" + path.replace("\\", "/").replace("/", "\\\\")
            # fsntfsinfo 20240501 does not find the files behind clusters of over 64 KiB.
            assert sums.get(name) == digest or "128k" in self.image.name, f"fsntfsinfo: {path}"

    def save(self, to, small):
        image = bytearray(self.image.read_bytes())
        if small:
            # The table of capital letters is most of a packed volume, and a reader does not need it.
            at = image.index(struct.pack("<96H", *range(96)))
            image[at:at + 131072] = bytes(131072)
        with (to / (self.image.name + ".gz")).open("xb") as file:
            with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                stream.write(image)


def features(folder, tool):
    wof = Wof(folder)
    v = Volume(folder, "ntfs-features.img", 24, "-L", "Fotos ä", "-s", "512", "-c", "4096")
    v.folder_at("Documents")
    v.file("Documents/Field notes.txt", b"Blue notes.\n")
    v.stream("Documents/Field notes.txt", "Zone.Identifier", b"[ZoneTransfer]\r\nZoneId=3\r\n")
    v.stream("Documents/Field notes.txt", "Большой", NOISE[:9000])
    v.stream("Documents", "Colors", b"blue")
    v.run("short", "Documents/Field notes.txt", "FIELDN~1.TXT")
    v.items["Documents/Field notes.txt"]["short"] = "FIELDN~1.TXT"
    v.run("short", "Documents", "DOCUME~1")
    v.items["Documents"]["short"] = "DOCUME~1"
    v.file("Palette.bin", bytes(range(256)) * 400)
    v.link("Documents/Second name.bin", "Palette.bin")
    v.link("Documents/Third name.bin", "Palette.bin")
    # Two names that differ in case only, and names that Windows programs cannot make.
    v.file("Documents/Readme", b"upper\n")
    v.file("Documents/README", b"lower\n")
    v.file("Documents/a:b\\c", b"colon and backslash\n")
    # Compressed by NTFS: units that got smaller, that did not, holes and short ends.
    v.folder_at("Packed")
    v.file("Packed/Words.txt", WORDS[:300001], "packed")
    v.file("Packed/Noise.bin", NOISE[:70000], "packed")
    v.file("Packed/Mixed.bin", WORDS[:65536] + bytes(131072) + NOISE[:9000] + WORDS[:90000], "packed")
    v.file("Packed/Unit.bin", WORDS[:65536], "packed")
    v.file("Packed/Zeros.bin", bytes(200000), "packed")
    v.file("Packed/Tiny.txt", b"tiny\n", "packed")
    # Compressed by Windows (compact /exe).
    v.folder_at("System")
    for method, name in ((0, "XPRESS4K"), (1, "LZX"), (2, "XPRESS8K"), (3, "XPRESS16K")):
        v.system(wof, f"System/{name}.txt", WORDS[:200000], method)
        v.system(wof, f"System/{name} mixed.bin", WORDS[:32768] + NOISE[:32768] + WORDS[:50000], method)
    v.system(wof, "System/One chunk.txt", WORDS[:3000], 0)
    v.system(wof, "System/Whole chunks.txt", WORDS[:16384], 0)
    v.system(wof, "System/Tiny.txt", b"tiny " * 30, 1)
    v.run("hole", "System/In a WIM.dll", 5000)
    v.note("System/In a WIM.dll", size=5000, unread="WIMBoot")
    v.point("System/In a WIM.dll", reparse(0x80000017, struct.pack("<IIQ", 1, 1, 7) + bytes(24)))
    # Sparse, and in many fragments, which needs an attribute list.
    v.run("hole", "Sparse.bin", 3000000)
    v.run("poke", "Sparse.bin", 1000000, v.source(b"middle"))
    v.note("Sparse.bin", data=bytes(1000000) + b"middle" + bytes(1999994))
    v.run("hole", "Fragments.bin", 400 * 8192)
    parts = bytearray(400 * 8192)
    for n in range(400):
        text = b"part %d\n" % n
        v.run("poke", "Fragments.bin", n * 8192, v.source(text))
        parts[n * 8192:n * 8192 + len(text)] = text
    v.note("Fragments.bin", data=bytes(parts))
    v.stream("Fragments.bin", "Note", b"a stream of a file with a list\n")
    # Links and other reparse points.
    v.folder_at("Links")
    for name, data, target, folder_link in (
        ("Relative", symlink("..\\Documents\\Field notes.txt", True), "../Documents/Field notes.txt", False),
        ("Absolute", symlink("C:\\Users\\Public", False), "C:/Users/Public", True),
        ("Junction", junction("C:\\Users"), "C:/Users", True),
        ("Linux", reparse(0xA000001D, struct.pack("<I", 2) + "../Documents/Field notes.txt".encode()), "../Documents/Field notes.txt", False),
    ):
        path = "Links/" + name
        if folder_link:
            v.folder_at(path)
        else:
            v.run("file", path, v.source(b""))
        v.point(path, data)
        v.items[path] = {"kind": "symlink", "target": target}
    v.run("file", "Links/Interix", v.source(b"IntxLNK\x01" + "../Palette.bin".encode("utf-16-le")))
    v.run("attributes", "Links/Interix", "4")
    v.note("Links/Interix", "symlink", target="../Palette.bin")
    far = "folder/" * 90 + "target"
    v.run("file", "Links/Interix far", v.source(b"IntxLNK\x01" + far.encode("utf-16-le")))
    v.run("attributes", "Links/Interix far", "4")
    v.note("Links/Interix far", "symlink", target=far)
    v.run("file", "Links/null", v.source(b"IntxCHR\0" + struct.pack("<QQ", 1, 3)))
    v.run("attributes", "Links/null", "4")
    v.note("Links/null", "special")
    v.run("file", "Links/Socket", v.source(b""))
    v.run("attributes", "Links/Socket", "40000")
    v.note("Links/Socket", "special")
    v.point("Links/Socket", reparse(0x80000023, b""))
    v.file("Links/Unknown", b"data of a filter\n", unread="0x80001234")
    v.point("Links/Unknown", reparse(0x80001234, b"\1\2\3\4"))
    v.run("hole", "Links/Deduplicated.bin", 100000)
    v.note("Links/Deduplicated.bin", size=100000, unread="deduplicated")
    v.point("Links/Deduplicated.bin", reparse(0x80000013, bytes(32)))
    v.folder_at("Cloud")
    v.point("Cloud", reparse(0x9000601A, bytes(16)))
    v.file("Cloud/Here.txt", b"downloaded\n")
    v.point("Cloud/Here.txt", reparse(0x9000701A, bytes(16)))
    v.run("hole", "Cloud/Online.txt", 5000)
    v.note("Cloud/Online.txt", size=5000, unread="cloud")
    v.point("Cloud/Online.txt", reparse(0x9000701A, bytes(16)))
    # An index with several levels.
    v.folder_at("Many")
    for n in range(700):
        v.file(f"Many/A file with a rather long name, number {n:04d}.txt", b"%d\n" % n)
    v.fill(tool)
    return v


def layouts(folder, tool):
    """The same few files with other sizes of sectors and clusters."""
    for name, megabytes, options in (("ntfs-sector-4096.img", 16, ("-s", "4096")), ("ntfs-cluster-128k.img", 48, ("-c", "131072"))):
        v = Volume(folder, name, megabytes, *options)
        v.folder_at("Cards")
        for n in range(60):
            v.file(f"Cards/Card with a long name {n:02d}.txt", b"card %d\n" % n)
        v.file("Palette.bin", bytes(range(256)) * 1500)
        v.link("Cards/Palette.bin", "Palette.bin")
        v.fill(tool)
        yield v


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    out = parser.parse_args().out.absolute()
    out.mkdir()
    record = {}
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        tool = build_filler(work)
        for number, make in enumerate((lambda f: [features(f, tool)], lambda f: layouts(f, tool))):
            for volume in make(work):
                volume.check()
                volume.save(out, small=number > 0)
                record[volume.image.name] = {k: v for k, v in volume.items.items() if not k.startswith("Many/")}
                print(volume.image.name, len(volume.items), "items")
    # One line for each item. The files in Many are made by rule, and not listed.
    parts = [json.dumps(name) + ": {\n" + ",\n".join(f"  {json.dumps(k, ensure_ascii=False)}: {json.dumps(v, ensure_ascii=False)}" for k, v in items.items()) + "\n }"
             for name, items in record.items()]
    (out / "ntfs-features.json").write_text("{\n " + ",\n ".join(parts) + "\n}\n")
