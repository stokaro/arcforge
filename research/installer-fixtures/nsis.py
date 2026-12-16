"""Build file-only NSIS archives. Never run the installers we measure."""
import argparse
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import zlib

FILES = {
    "Guides/First.txt": b"Paper and ink\n" * 90,
    "Guides/Second.txt": b"Data from the second file.\n" * 80,
    "Read me.txt": b"These are original test files.\n",
}
MARK = b"\xef\xbe\xad\xdeNullsoftInst"


def layouts():
    yield "stored", "SetCompressor zlib\nSetCompress off"
    for codec in ("zlib", "lzma", "bzip2"):
        for solid in (False, True):
            option = "/SOLID " if solid else ""
            name = ("solid-" if solid else "") + codec
            yield name, f"SetCompressor {option}{codec}\nSetCompress force"


def check(directory, source, target):
    destination = directory / target
    subprocess.run(["7z", "x", "-tnsis", "-o" + str(destination), str(source)],
                   cwd=directory, check=True, stdout=subprocess.DEVNULL)
    found = {f.relative_to(destination).as_posix(): f.read_bytes()
             for f in destination.rglob("*") if f.is_file()}
    if found != FILES:
        raise ValueError(f"{target}: 7-Zip disagrees with the source files")


def generate(directory, objects, dest):
    for path, body in FILES.items():
        local = directory / Path(path).name
        local.write_bytes(body)
        os.utime(local, (1700000000, 1700000000))
    for name, options in layouts():
        (directory / "example.nsi").write_text(f"""Unicode true
{options}
Name "Reading notes"
OutFile "{name}.exe"
CRCCheck force
SetDateSave off
Section "Notes"
    SetOutPath "$INSTDIR\\Guides"
    File "First.txt"
    File "Second.txt"
    SetOutPath "$INSTDIR"
    File "Read me.txt"
SectionEnd
""", encoding="utf-8")
        subprocess.run(["makensis", "-NOCONFIG", "-V2", "example.nsi"], cwd=directory,
                       env={**os.environ, "SOURCE_DATE_EPOCH": "1700000000"}, check=True)
        exe = directory / f"{name}.exe"
        check(directory, exe, name + "-original")
        data = exe.read_bytes()
        start = data.index(MARK) - 4
        size, = struct.unpack_from("<I", data, start + 24)
        crc, = struct.unpack_from("<I", data, len(data) - 4)
        if start % 512 or size != len(data) - start or crc != zlib.crc32(data[512:-4]):
            raise ValueError(f"{name}: unexpected installer layout")
        # Keep the archive, discard all the generated setup program code.
        for stub, suffix in (("program.bin", ""), ("library32.bin", "-32")):
            pe = (objects / stub).read_bytes()
            if len(pe) % 512:
                raise ValueError("the resource-only object is not sector aligned")
            wrapped = pe + data[start:-4]
            wrapped += struct.pack("<I", zlib.crc32(wrapped[512:]))
            output = dest / f"{name}{suffix}.bin"
            output.write_bytes(wrapped)
            check(directory, output, output.stem + "-inert")
            print(output.name, len(wrapped), hashlib.sha256(wrapped).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("objects", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        generate(Path(work), args.objects.resolve(), args.destination.resolve())
