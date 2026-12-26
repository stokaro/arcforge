"""Build file-only NSIS archives. Never run the installers we measure."""
import argparse
import copy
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


# What an ordinary script does. `File` is in functions and sections, some
# folders are known only while the installer runs, one file has two places,
# and one block of data has no instruction.
SCRIPT = r"""Unicode {unicode}
Target {target}
SetCompress off
Name "Reading notes"
OutFile "script.exe"
InstallDir "$PROGRAMFILES\Reading notes"
Var Place
LangString Folder 1033 "Letters"
LangString Folder 1036 "Lettres"
ReserveFile "Reserved.txt"
Function .onInit
    InitPluginsDir
    File "/oname=$PLUGINSDIR\Start.txt" "First.txt"
    StrCmp $0 "" known
    ReadEnvStr $Place "PLACE"
    Return
known:
    File "/oname=$0" "Third.txt"
FunctionEnd
Function Extra
    File "Extra.txt"
FunctionEnd
Section "Notes"
    SetOutPath "$INSTDIR\Guides"
    File "First.txt"
    File "Second.txt"
    SetOutPath "$INSTDIR"
    File "Read me.txt"
    WriteRegStr HKCU "Software\Reading notes" "Folder" "$INSTDIR"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd
Section "Letters"
    File /r "Tree"
    File "Read me.txt"
    SetOutPath "$SMPROGRAMS\Reading notes"
    File "First.txt"
    SetOutPath "$Place"
    File "Third.txt"
    SetOutPath "$(Folder)"
    File "Third.txt"
    SetOutPath "$INSTDIR\..\Shared"
    File "Third.txt"
    SetOutPath "C:\Fixed"
    File "Third.txt"
    Call Extra
SectionEnd
Section "Uninstall"
    File "Third.txt"
    Delete "$INSTDIR\Uninstall.exe"
SectionEnd
"""
SCRIPT_FILES = {
    **FILES,
    "Third.txt": b"The third file has several places.\n" * 4,
    "Extra.txt": b"A function writes this file.\n",
    "Reserved.txt": b"No instruction writes this data.\n",
    "Tree/One.txt": b"The first file of a folder.\n",
    "Tree/Deep/Two.txt": b"The second file of a folder.\n",
}
ICONS = b"The icons of the uninstaller go here."

# Instructions other than `SetOutPath` that write $OUTDIR, and a function that
# nothing calls. makensis writes zeros in its place and keeps its data.
FOLDERS = r"""Unicode true
Target x86-unicode
SetCompress off
Name "Reading notes"
OutFile "script.exe"
Function Unused
    File "Reserved.txt"
FunctionEnd
Section "Notes"
    SetOutPath "$INSTDIR\Guides"
    File "First.txt"
    Push $OUTDIR
    SetOutPath "$TEMP\Helper"
    File "Second.txt"
    Pop $OUTDIR
    SetOutPath $OUTDIR
    File "Read me.txt"
    ReadRegStr $OUTDIR HKCU "Software\Reading notes" "Folder"
    File "Extra.txt"
SectionEnd
"""
# The languages of a script, in its order, and a name in the code page of one
# of them.
LANGUAGES = {
    "ansi-russian-english.bin": (1049, 1033, "Привет.txt", "cp1251"),
    "ansi-english-russian.bin": (1033, 1049, "Привет.txt", "cp1251"),
    "ansi-french-greek.bin": (1036, 1032, "Été.txt", "cp1252"),
    "ansi-greek-french.bin": (1032, 1036, "Γεια.txt", "cp1253"),
}
ANSI = r"""Unicode false
Target x86-ansi
SetCompress off
Name "Reading notes"
OutFile "script.exe"
LangString Greeting {} "One"
LangString Greeting {} "Two"
Section "$(Greeting)"
    SetOutPath "$INSTDIR"
    File "/oname={}" "First.txt"
SectionEnd
"""


class Installer:
    """The header and the blocks of an installer that is not compressed."""

    def __init__(self, data):
        size, = struct.unpack_from("<I", data, 20)
        self.flags, = struct.unpack_from("<I", data)
        at, blocks = 28, []
        while at < len(data) - 4:
            length, = struct.unpack_from("<I", data, at)
            blocks.append((at, data[at + 4:at + 4 + length]))
            at += 4 + length
        if at != len(data) - 4 or len(blocks[0][1]) != size:
            raise ValueError("the installer is not stored")
        self.header = bytearray(blocks[0][1])
        base = 32 + size
        self.blocks = [[at - base, body] for at, body in blocks[1:]]
        wide = struct.unpack_from("<I", self.header, 20)[0] == 0
        self.tables = [struct.unpack_from("<QI" if wide else "<II", self.header,
                                          4 + index * (12 if wide else 8)) for index in range(8)]

    def instructions(self, number):
        code, count = self.tables[2]
        for at in range(code, code + count * 28, 28):
            if struct.unpack_from("<I", self.header, at)[0] == number:
                yield at

    def replace(self, offset, body):
        next(block for block in self.blocks if block[0] == offset)[1] = body

    def pack(self, stub, codec=None, solid=False):
        """Put the parts together, with the offsets that they have now."""
        moved, at = {}, 0
        for offset, body in self.blocks:
            moved[offset] = at
            at += 4 + len(body)
        header = bytearray(self.header)
        bodies = [body for _, body in self.blocks]
        if codec and not solid:
            bodies = [codec(body) for body in bodies]
            at, moved = 0, {}
            for (offset, _), body in zip(self.blocks, bodies):
                moved[offset] = at
                at += 4 + len(body)
        for number, operand in ((20, 3), (62, 2)):
            for place in self.instructions(number):
                field = place + 4 * operand
                offset, = struct.unpack_from("<I", header, field)
                struct.pack_into("<I", header, field, moved[offset])
        tag = 0x80000000 if codec and not solid else 0
        first = codec(bytes(header)) if tag else bytes(header)
        data = b"".join(struct.pack("<I", len(body) | tag) + body for body in [first, *bodies])
        if solid:
            data = codec(data)
        head = struct.pack("<I", self.flags) + MARK
        head += struct.pack("<II", len(header), 28 + len(data) + 4)
        result = stub + head + data
        return result + struct.pack("<I", zlib.crc32(result[512:]))


def deflate(data):
    packer = zlib.compressobj(9, zlib.DEFLATED, -15)
    return packer.compress(data) + packer.flush()


def own_uninstaller(installer, stub):
    """Replace the icons of NSIS by a text at the end of our program, and
    repair the CRC of the uninstaller for that."""
    at, = installer.instructions(62)
    offset, = struct.unpack_from("<I", installer.header, at + 8)
    index = [block[0] for block in installer.blocks].index(offset)
    place = len(stub) - len(ICONS)
    installer.blocks[index][1] = struct.pack("<II", len(ICONS), place) + ICONS + bytes(4)
    struct.pack_into("<I", installer.header, at + 12, len(ICONS) + 12)
    data = installer.blocks[index + 1][1][:-4]
    crc = zlib.crc32((stub[:place] + ICONS)[512:] + data)
    installer.blocks[index + 1][1] = data + struct.pack("<I", crc)


def compile_script(directory, text):
    (directory / "script.nsi").write_text(text, encoding="utf-8")
    subprocess.run(["makensis", "-NOCONFIG", "-V1", "script.nsi"], cwd=directory,
                   env={**os.environ, "SOURCE_DATE_EPOCH": "1700000000"}, check=True)
    data = (directory / "script.exe").read_bytes()
    return Installer(data[data.index(MARK) - 4:])


def contents(directory, source, target):
    """What 7-Zip extracts, as a sorted list of hashes."""
    destination = directory / target
    subprocess.run(["7z", "x", "-tnsis", "-aou", "-o" + str(destination), str(source)],
                   cwd=directory, check=True, stdout=subprocess.DEVNULL)
    return sorted(hashlib.sha256(f.read_bytes()).hexdigest()
                  for f in destination.rglob("*") if f.is_file())


def scripts(directory, objects, dest):
    for path, body in SCRIPT_FILES.items():
        # The files of the first examples have no folder here.
        local = directory / (path if path.startswith("Tree/") else Path(path).name)
        local.parent.mkdir(parents=True, exist_ok=True)
        local.write_bytes(body)
        os.utime(local, (1700000000, 1700000000))
    stub = (objects / "program.bin").read_bytes()
    small = (objects / "library32.bin").read_bytes()
    unicode = compile_script(directory, SCRIPT.format(unicode="true", target="x86-unicode"))
    own_uninstaller(unicode, small)
    wide = compile_script(directory, SCRIPT.format(unicode="true", target="amd64-unicode"))
    own_uninstaller(wide, stub)
    ansi = compile_script(directory, SCRIPT.format(unicode="false", target="x86-ansi"))
    own_uninstaller(ansi, small)
    # makensis for Linux writes only names in Windows-1252. The first
    # language becomes Russian, as in an installer from Windows.
    name = "Письмо.txt".encode("cp1251")
    if ansi.header.count(b"Read me.txt\0") != 1:
        raise ValueError("the name is not once in the ANSI header")
    ansi.header = ansi.header.replace(b"Read me.txt\0", name.ljust(11, b"!") + b"\0")
    struct.pack_into("<H", ansi.header, ansi.tables[4][0], 1049)
    # No compiler of NSIS 2 made this file. It has only the string codes.
    old = copy.deepcopy(ansi)
    start, end = old.tables[3][0], old.tables[4][0]
    old.header[start:end] = old_codes(old.header[start:end])
    # One of these letters is a code, so another code is in front of it.
    old.header = old.header.replace(name.ljust(11, b"!") + b"\0",
                                    name.replace(b"\xfc", b"\xfc\xfc") + b"\0")
    results = {
        "script.bin": unicode.pack(small, deflate, True),
        "script-blocks.bin": unicode.pack(small, deflate),
        "script-64.bin": wide.pack(stub, deflate, True),
        "script-ansi.bin": ansi.pack(small, deflate),
        "script-codes-2.bin": old.pack(small, deflate, True),
    }
    found = set()
    for name, data in results.items():
        output = dest / name
        output.write_bytes(data)
        print(name, len(data), hashlib.sha256(data).hexdigest())
        found.add(tuple(contents(directory, output, output.stem)))
    # The programs of the uninstallers differ, so count what is left.
    wanted = {hashlib.sha256(body).hexdigest() for path, body in SCRIPT_FILES.items()
              if path != "Reserved.txt"}
    for hashes in found:
        if not wanted <= set(hashes) or len(hashes) != 14:
            raise ValueError(f"7-Zip disagrees with the source files: {len(hashes)}")
    small_scripts(directory, small, dest)


def small_scripts(directory, stub, dest):
    results = {"folders.bin": (compile_script(directory, FOLDERS),
                               ["First.txt", "Second.txt", "Read me.txt", "Extra.txt"])}
    for output, (first, second, name, page) in LANGUAGES.items():
        # makensis for Linux converts to Windows-1252 only.
        raw = name.encode(page)
        plain = b"N" * (len(raw) - 4) + b".txt"
        ansi = compile_script(directory, ANSI.format(first, second, plain.decode()))
        if ansi.header.count(plain + b"\0") != 1:
            raise ValueError("the name is not once in the ANSI header")
        ansi.header = ansi.header.replace(plain, raw)
        results[output] = ansi, ["First.txt"]
    known = {Path(path).name: body for path, body in SCRIPT_FILES.items()}
    for name, (installer, files) in results.items():
        data = installer.pack(stub, deflate, True)
        output = dest / name
        output.write_bytes(data)
        print(name, len(data), hashlib.sha256(data).hexdigest())
        if contents(directory, output, output.stem) != sorted(
                hashlib.sha256(known[file]).hexdigest() for file in files):
            raise ValueError(f"{name}: 7-Zip disagrees with the source files")


def old_codes(table):
    """Turn the string codes of NSIS 3 into those of NSIS 2."""
    result, at = bytearray(), 0
    while at < len(table):
        if table[at] in (1, 2, 3):
            result += bytes([256 - table[at]]) + table[at + 1:at + 3]
            at += 3
        elif table[at] == 4:
            raise ValueError("the table has an escaped character")
        else:
            result.append(table[at])
            at += 1
    return result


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
        scripts(Path(work), args.objects.resolve(), args.destination.resolve())
