"""Generate inert, data-only archive reader fixtures using LLVM. Never load a sample."""

import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile


def run(*args, data=None):
    return subprocess.run(args, input=data, stdout=subprocess.PIPE, check=True).stdout


def images(out):
    def dib(height):
        return struct.pack("<IiiHHIIiiII", 40, 16, height, 1, 32, 0, 1024, 0, 0, 0, 0)

    pixels = bytes((0xE2, 0x79, 0x41, 0xFF)) * 256
    image = dib(32) + pixels + bytes(64)
    for name, kind, a, b in [("badge.ico", 1, 1, 32), ("dot.cur", 2, 3, 5)]:
        table = struct.pack("<HHHBBBBHHII", 0, kind, 1, 16, 16, 0, 0, a, b, len(image), 22)
        Path(name).write_bytes(table + image)
        shutil.copyfile(name, out / name)
    bitmap = dib(16) + pixels
    Path("card.bmp").write_bytes(struct.pack("<2sIHHI", b"BM", 14 + len(bitmap), 0, 0, 54) + bitmap)
    shutil.copyfile("card.bmp", out / "card.bmp")


def write_pe(source, out):
    images(out)
    for name, body in [("notes.txt", b"Notes\n"), ("other.txt", b"Other\n"),
                       ("french.txt", b"Carnet\n"), ("manifest.xml", b"<assembly/>\n")]:
        Path(name).write_bytes(body)
    run("llvm-rc", "/no-preprocess", "/FO", "sample.res", source)
    for machine, bits in [("x64", 64), ("x86", 32)]:
        dest = out / f"library{bits}.bin"
        run("lld-link", "/dll", "/noentry", "/nodefaultlib", "/timestamp:0",
            "/machine:" + machine, "/out:sample.dll", "sample.res")
        text = run("llvm-readobj", "--file-header", "--sections", "--coff-resources", "sample.dll")
        print(text.decode())
        shutil.copyfile("sample.dll", dest)
    # A minimal case for the common conformance corpus. 7-Zip recovers
    # the complete bitmap independently from the Win32 resource.
    Path("bitmap.rc").write_text('LANGUAGE 9, 1\n103 BITMAP "card.bmp"\n104 BITMAP "card.bmp"\n', encoding="ascii")
    run("llvm-rc", "/no-preprocess", "/FO", "bitmap.res", "bitmap.rc")
    run("lld-link", "/dll", "/noentry", "/nodefaultlib", "/timestamp:0",
        "/machine:x64", "/out:bitmap.dll", "bitmap.res")
    print(run("llvm-readobj", "--sections", "--coff-resources", "bitmap.dll").decode())
    shutil.copyfile("bitmap.dll", out / "bitmap.bin")

    # PE-shaped, resource-only samples. Keep the entry point zero.
    image = bytearray((out / "library64.bin").read_bytes())
    coff = 4 + struct.unpack_from("<I", image, 60)[0]
    optional = coff + 20
    section = optional + struct.unpack_from("<H", image, coff + 16)[0]
    assert struct.unpack_from("<H", image, coff + 2)[0] == 1
    assert struct.unpack_from("<I", image, optional + 16)[0] == 0
    flags = struct.unpack_from("<H", image, coff + 18)[0] & ~0x2000
    struct.pack_into("<H", image, coff + 18, flags)
    for name, subsystem in [("program", 2), ("native", 1)]:
        struct.pack_into("<H", image, optional + 68, subsystem)
        sample = out / (name + ".bin")
        sample.write_bytes(image)
        print(run("llvm-readobj", "--file-header", "--sections", sample).decode())

    # PI TE keeps the section header and its original offsets. Test the
    # adjustment with a resource-only section, no entry point or relocations.
    header = struct.pack("<2sHBBHIIQ16x", b"VZ", 0x8664, 1, 10, section, 0, 0, 0)
    (out / "te.bin").write_bytes(header + image[section:])


def write_objects(out):
    data = b'.data\n.ascii "ArcForge archive sample\\n"\n'
    for name, target in [("linux", "x86_64-linux-gnu"), ("linux32", "i386-linux-gnu"),
                         ("windows", "x86_64-pc-windows-msvc"), ("intel", "x86_64-apple-darwin"),
                         ("silicon", "arm64-apple-darwin")]:
        obj = Path(name + ".o")
        run("llvm-mc", "-triple=" + target, "-filetype=obj", "-o", obj, data=data)
        print(run("llvm-readobj", "--file-header", "--sections", "--section-data", obj).decode())
        if name != "intel":
            shutil.copyfile(obj, out / f"{name}.bin")
    for name, triple, assembly in [
        ("intel32", "i386-apple-darwin", data),
        ("long", "x86_64-pc-windows-msvc", data.replace(b".data", b'.section .notes_extra,"dr"')),
    ]:
        dest = out / (name + ".bin")
        run("llvm-mc", "-triple=" + triple, "-filetype=obj", "-o", dest, data=assembly)
        print(run("llvm-readobj", "--sections", "--section-data", dest).decode())
    run("llvm-lipo", "-create", "intel.o", "silicon.o", "-output", "both.o")
    run("llvm-lipo", "both.o", "-verify_arch", "x86_64", "arm64")
    shutil.copyfile("both.o", out / "universal.bin")


def main():
    source = Path(__file__).resolve().with_name("sample.rc")
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as work:
        previous = os.getcwd()
        try:
            os.chdir(work)
            write_pe(source, out)
            write_objects(out)
        finally:
            os.chdir(previous)


if __name__ == "__main__":
    main()
