"""Make scripts for the real compilers of Inno Setup and NSIS 2, and compare
the installers with their input. Never run the installers.

    python3 samples.py make WORK          inputs, scripts and WORK/cases.json
    (make-samples.ps1 runs the compilers in a Windows container)
    python3 samples.py check WORK --afc AFC [--only TEXT]
    python3 samples.py reduce WORK tests/fixtures      small ones without the
                                          programs and texts of the compilers

Everything that goes into an installer is invented here. The programs are
headers with a few instructions, and nothing in them can run.
"""
import argparse
import collections
import datetime
import hashlib
import json
import lzma
import os
from pathlib import Path
import random
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

# The compilers, with the name that their folder has in WORK/cc.
INNO = ["5.5.9", "5.6.1", "5.6.1-ansi", "6.1.2", "6.2.2", "6.3.3", "6.4.3", "6.5.4", "6.6.1",
        "6.7.4", "7.1.1"]
NSIS = ["2.46", "2.51"]
SECRET = "Field 42"
# The code pages that the container gets for a build without Unicode.
PAGES = {"1252": ("cp1252", "Été à Köln.txt", "Übersicht/Größe.txt"),
         "1251": ("cp1251", "Привет.txt", "Папка/Файл.txt"),
         "932": ("cp932", "表ソ能.txt", "概要/ソフト.txt")}


# Input files ----------------------------------------------------------------

def noise(length, seed=7):
    return random.Random(seed).randbytes(length)


def program(machine, length, seed=3):
    """A PE header and calls whose targets the filter of Inno Setup changes."""
    dice = random.Random(seed)
    head = b"MZ" + bytes(58) + struct.pack("<I", 64) + b"PE\0\0" + struct.pack("<H", machine)
    data = bytearray(head + bytes(238 - len(head)))
    while len(data) < length:
        near = dice.choice([dice.randrange(-1 << 15, 1 << 15), dice.randrange(-1 << 24, 1 << 24),
                            dice.randrange(-1 << 31, 1 << 31)])
        data += dice.choice([b"\x8b\xec", b"\x90", b"\x55\x8b\xec", b"\xe8", b""])
        data += dice.choice([b"\xe8", b"\xe9"]) + struct.pack("<i", near)
    return bytes(data[:length])


def versioned(numbers):
    """A PE file whose only section has a version resource."""
    fixed = struct.pack("<13I", 0xfeef04bd, 0x10000, numbers[0] << 16 | numbers[1],
                        numbers[2] << 16 | numbers[3], numbers[0] << 16 | numbers[1],
                        numbers[2] << 16 | numbers[3], 63, 0, 4, 1, 0, 0, 0)
    key = "VS_VERSION_INFO\0".encode("utf-16le")
    info = struct.pack("<3H", 6 + len(key) + 2 + len(fixed), len(fixed), 0) + key + b"\0\0" + fixed
    # Three folders with one entry each: the type, the name, the language.
    tree = b""
    for number, below in ((16, 0x80000018), (1, 0x80000030), (1033, 0x48)):
        tree += struct.pack("<IIHHHHII", 0, 0, 0, 0, 0, 1, number, below)
    tree += struct.pack("<4I", 0x1000 + 0x58, len(info), 0, 0)
    section = (tree + info).ljust(0x200, b"\0") + program(0x14c, 3000)[238:]
    section = section.ljust(0xc00, b"\x90")
    optional = struct.pack("<HBBIIIIIIIIIHHHHHHIIIIHHIIIIII", 0x10b, 9, 0, 0, len(section), 0, 0,
                           0x1000, 0x1000, 0x400000, 0x1000, 0x200, 5, 0, 0, 0, 5, 0, 0, 0x2000,
                           0x200, 0, 3, 0, 1 << 20, 1 << 12, 1 << 20, 1 << 12, 0, 16)
    folders = [(0, 0)] * 16
    folders[2] = (0x1000, len(tree) + len(info))
    optional += b"".join(struct.pack("<II", *folder) for folder in folders)
    head = b"MZ" + bytes(58) + struct.pack("<I", 64)
    head += b"PE\0\0" + struct.pack("<HHIIIHH", 0x14c, 1, 0, 0, 0, len(optional), 0x2102) + optional
    head += b".rsrc\0\0\0" + struct.pack("<IIIIIIHHI", len(section), 0x1000, len(section), 0x200,
                                        0, 0, 0, 0, 0x40000040)
    return head.ljust(0x200, b"\0") + section


FILES = {
    "Reader.exe": versioned((2, 5, 7, 1)),
    "Plain.exe": program(0x14c, 150_001),
    "Plain64.exe": program(0x8664, 70_000, 4),
    "PlainArm.exe": program(0xaa64, 9_000, 5),
    "helper.dll": program(0x14c, 5_000, 6),
    "empty.txt": b"",
    "Notes.txt": b"Field notes on paper.\n" * 40,
    "readme-en.txt": b"Read this first.\n" * 5,
    "readme-de.txt": "Bitte zuerst lesen. Grüße!\n".encode() * 5,
    "license.txt": b"You may read these notes.\r\n",
    "before.txt": b"This is a test.\r\n",
    "after.txt": b"That was a test.\r\n",
    "big.bin": noise(700_000),
    "long.txt": b"".join(b"Line %d of a long page.\n" % (n * n % 9973) for n in range(80_000)),
    "extra.txt": b"This file is not in the installer.\n",
    "small.txt": b"A small page.\n",
    "huge.bin": noise(14_000_000, 9),
    "docs/First.txt": b"Light and shade\n" * 90,
    "docs/{0F2A}.dat": noise(3_000, 8),
    "docs/100% & more; a=b.txt": b"Signs in a name.\n",
    "docs/Sub folder/Second's page.txt": b"The second page.\n" * 80,
    "docs/Sub folder/Deep/empty.txt": b"",
    "docs/Sub folder/{1}/{x.txt": b"Braces in a folder.\n",
    "names/Über – Maß.txt": b"One\n" * 9,
    "names/Привет/Файл.txt": b"Two\n" * 9,
    "names/概要/表ソ.txt": b"Three\n" * 9,
    "names/😀.txt": b"Four\n" * 9,
}
for _page, (_, _name, _path) in PAGES.items():
    FILES[f"names-{_page}/{_name}"] = f"A name in {_page}.\n".encode() * 6
    FILES[f"names-{_page}/{_path}"] = f"A folder in {_page}.\n".encode() * 6

FILES |= {"tool.dll": program(0x14c, 1_500, 11), "noise.bin": noise(700, 12)}

# UTC times. The others get one from their place in the list.
TIMES = {
    "Notes.txt": "2026-07-01T09:30:41.1234567",
    "readme-en.txt": "1999-12-31T23:59:59",
    "docs/First.txt": "2026-01-16T12:30:00",
    "big.bin": "2038-01-19T03:14:09",
    "small.txt": "1981-02-03T04:05:06",
}


def times():
    start = datetime.datetime(2025, 3, 1, 5, 6, 7)
    return {name: TIMES.get(name, (start + datetime.timedelta(hours=37 * n + 1)).isoformat())
            for n, name in enumerate(FILES)}


# A signature of the kind that ISSigTool makes ---------------------------------

P = 2**256 - 2**224 + 2**192 + 2**96 - 1
N = 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551
G = (0x6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296,
     0x4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5)
PRIVATE = int.from_bytes(hashlib.sha256(b"a key for tests only").digest()) % N


def add(a, b):
    if a is None or b is None:
        return a or b
    if a[0] == b[0]:
        if (a[1] + b[1]) % P == 0:
            return None
        slope = (3 * a[0] * a[0] - 3) * pow(2 * a[1], -1, P)
    else:
        slope = (b[1] - a[1]) * pow(b[0] - a[0], -1, P)
    x = (slope * slope - a[0] - b[0]) % P
    return x, (slope * (a[0] - x) - a[1]) % P


def multiply(number, point):
    result = None
    while number:
        if number & 1:
            result = add(result, point)
        point, number = add(point, point), number >> 1
    return result


PUBLIC = multiply(PRIVATE, G)


def signature(name, data):
    def text(value):
        return struct.pack("<I", len(value.encode())) + value.encode()
    digest = hashlib.sha256(data).digest()
    signed = hashlib.sha256(text(name) + text("") + struct.pack("<q", len(data)) + digest).digest()
    number = int.from_bytes(signed)
    once = int.from_bytes(hashlib.sha256(signed + b"once").digest()) % N
    r = multiply(once, G)[0] % N
    s = pow(once, -1, N) * (number + r * PRIVATE) % N
    key = hashlib.sha256(b"".join(part.to_bytes(32) for part in PUBLIC)).hexdigest()
    return (f'format issig-v2\r\nfile-name "{name}"\r\nfile-size {len(data)}\r\n'
            f'file-hash {digest.hex()}\r\nfile-tag ""\r\nkey-id {key}\r\n'
            f'sig-r {r:064x}\r\nsig-s {s:064x}\r\n').encode()


# Inno Setup -------------------------------------------------------------------

def number(version):
    return tuple(int(part) for part in version.split("-")[0].split("."))


class Script:
    """One .iss file and what its installer must have."""

    def __init__(self, version, name, secret=None, **setup):
        self.version, self.name = version, name
        self.setup = {"AppName": "Field Guide", "AppVersion": "2.5",
                      "DefaultDirName": "{sd}\\Field Guide", "OutputBaseFilename": "setup",
                      "OutputDir": f"..\\out\\inno-{version}\\{name}",
                      "SourceDir": "..\\..\\in", "OutputManifestFile": "manifest.txt", **setup}
        self.sections = collections.OrderedDict()
        self.entries, self.absent = [], 0
        self.password = secret

    def add(self, section, *lines):
        self.sections.setdefault(section, []).extend(lines)

    def files(self, source, folder, *flags, name=None, paths=None, facts=None, stored=True,
              time=None, **parameters):
        """`paths` are the names in the list with the input file of each."""
        line = f'Source: "{source}"; DestDir: "{folder}"'
        if name:
            line += f'; DestName: "{name}"'
        for key, value in parameters.items():
            value = f'"{value}"' if key not in ("Attribs", "Permissions", "ExternalSize") else value
            line += f"; {key}: {value}"
        if flags:
            line += "; Flags: " + " ".join(flags)
        self.add("Files", line)
        if not stored:
            self.absent += 1
            return
        for path, file in paths.items():
            self.entries.append({"path": path, "file": file, "facts": facts or {}, "time": time})

    def tree(self, folder, target, shown, *flags):
        found = {f"{shown}/{name.removeprefix(folder + '/')}": name for name in FILES
                 if name.startswith(folder + "/")}
        self.files(folder + "\\*", target, "recursesubdirs", "createallsubdirs", *flags,
                   paths=found)

    def text(self):
        lines = ["[Setup]", *(f"{key}={value}" for key, value in self.setup.items())]
        for section, body in self.sections.items():
            lines += ["", f"[{section}]", *body]
        return "\r\n".join(lines) + "\r\n"

    def case(self):
        # Paths start inside {app} when all of them are there.
        inside = all(entry["path"].startswith("{app}/") for entry in self.entries)
        entries = [{**entry, "path": entry["path"].removeprefix("{app}/") if inside
                    else entry["path"]} for entry in self.entries]
        return {"kind": "inno", "version": self.version, "name": self.name, "entries": entries,
                "absent": self.absent, "password": self.password,
                "utc": self.setup.get("TimeStampsInUTC", "yes" if number(self.version) >= (7,)
                                      else "no") == "yes",
                "rounding": int(self.setup.get("TimeStampRounding", 2)),
                "encryption": self.setup.get("Encryption"),
                "loader": self.setup.get("UseSetupLdr") != "no",
                "spans": self.setup.get("DiskSpanning") == "yes",
                "uninstaller": self.setup.get("Uninstallable") != "no"}


CODE = """function InitializeSetup: Boolean;
begin
  Result := True;
end;
function GetFolder(Param: String): String;
begin
  Result := Param;
end;
function Needs(Name: String): Boolean;
begin
  Result := Name <> '';
end;
function IsPro: Boolean;
begin
  Result := False;
end;
procedure Placed(Name: String);
begin
  Log(Name);
end;"""


def ordinary(version, name, ansi=None, **setup):
    """A script with every ordinary section."""
    new = number(version)
    script = Script(version, name, AppId="{{5C1B7A0E-0F2A-4D51-9C55-0123456789AB}",
                    AppPublisher="Field Press", LicenseFile="license.txt",
                    InfoBeforeFile="before.txt", InfoAfterFile="after.txt",
                    DefaultGroupName="Field Guide", TouchDate="2020-02-03", TouchTime="04:05:07",
                    **setup)
    script.add("Languages", 'Name: "en"; MessagesFile: "compiler:Default.isl"',
               'Name: "de"; MessagesFile: "compiler:Languages\\German.isl"; '
               'LicenseFile: "readme-de.txt"',
               'Name: "ru"; MessagesFile: "compiler:Languages\\Russian.isl"')
    script.add("Messages", "en.BeveledLabel=Field Press")
    script.add("CustomMessages", "en.Folder=Letters", "de.Folder=Briefe", "ru.Folder=Post",
               "Short=Notes")
    script.add("Types", 'Name: "all"; Description: "Everything"',
               'Name: "own"; Description: "Own choice"; Flags: iscustom')
    script.add("Components", 'Name: "main"; Description: "Reader"; Types: all own; Flags: fixed',
               'Name: "docs"; Description: "Pages"; Types: all',
               'Name: "docs\\more"; Description: "More pages"; Types: all; '
               'ExtraDiskSpaceRequired: 1000')
    script.add("Tasks", 'Name: "desk"; Description: "Icon"; GroupDescription: "Icons:"; '
               'Components: main', 'Name: "desk\\all"; Description: "All"; Flags: unchecked')
    script.add("Dirs", 'Name: "{app}\\Letters"; Permissions: users-modify; Tasks: desk',
               'Name: "{commonappdata}\\Field Guide"')

    script.files("Reader.exe", "{app}", Components="main", paths={"{app}/Reader.exe": "Reader.exe"},
                 facts={"Components": "main", "File version": "2.5.7.1"})
    script.files("Plain.exe", "{app}\\bin", "ignoreversion", Tasks="desk and not desk\\all",
                 Check="Needs('x') and not IsPro", MinVersion="6.1.7601",
                 BeforeInstall="Placed('a')", AfterInstall="Placed('b')",
                 paths={"{app}/bin/Plain.exe": "Plain.exe"},
                 facts={"Tasks": "desk and not desk\\all", "Check function":
                        "Needs('x') and not IsPro", "Windows versions": "6.1.7601 and later"})
    script.files("Plain64.exe", "{app}\\bin", "64bit", "ignoreversion", Check="IsWin64",
                 paths={"{app}/bin/Plain64.exe": "Plain64.exe"},
                 facts={"Check function": "IsWin64", "Installed as": "64-bit"})
    script.files("PlainArm.exe", "{app}\\bin", "32bit", OnlyBelowVersion="10.0.22000",
                 paths={"{app}/bin/PlainArm.exe": "PlainArm.exe"},
                 facts={"Windows versions": "Before 10.0.22000", "Installed as": "32-bit"})
    script.tree("docs", "{app}\\docs", "{app}/docs")
    for language in ("en", "de"):
        flags = ["isreadme"] if language == "en" else []
        script.files(f"readme-{language}.txt", "{app}", *flags, name="Readme.txt",
                     Languages=language, paths={"{app}/Readme.txt": f"readme-{language}.txt"},
                     facts={"Languages": language})
    script.files("big.bin", "{commonappdata}\\Field Guide", "uninsneveruninstall",
                 Components="docs\\more or main",
                 paths={"{commonappdata}/Field Guide/big.bin": "big.bin"},
                 facts={"Components": "docs\\more or main"})
    script.files("helper.dll", "{tmp}", "dontcopy", paths={"{tmp}/helper.dll": "helper.dll"},
                 facts={"Use": "For the setup itself; it is not installed"})
    script.files("Notes.txt", "{code:GetFolder|C:\\x}\\in",
                 paths={"{code:GetFolder|C:_x}/in/Notes.txt": "Notes.txt"},
                 facts={"Destination": "{code:GetFolder|C:\\x}\\in\\Notes.txt"})
    # The same data again, in other places.
    script.files("Notes.txt", "{reg:HKCU\\Software\\Field,Path|{app}}\\reg",
                 name="{{Notes}} of {cm:Short}.txt",
                 paths={"{reg:HKCU_Software_Field,Path|{app}}/reg/{Notes}} of {cm:Short}.txt":
                        "Notes.txt"})
    script.files("Notes.txt", "{app}\\..\\Shared",
                 paths={"{app}/__/Shared/Notes.txt": "Notes.txt"})
    script.files("Notes.txt", "C:\\Fixed", paths={"C_/Fixed/Notes.txt": "Notes.txt"})
    script.files("long.txt", "{app}\\{cm:Folder}", "touch", "solidbreak",
                 paths={"{app}/{cm:Folder}/long.txt": "long.txt"}, time="touch")
    script.files("small.txt", "{win}", "deleteafterinstall", Attribs="readonly hidden",
                 Permissions="users-modify", paths={"{win}/small.txt": "small.txt"})
    script.files("empty.txt", "{app}", paths={"{app}/empty.txt": "empty.txt"})
    script.files("{src}\\extra.txt", "{app}", "external", "skipifsourcedoesntexist", stored=False)
    if ansi:
        script.tree(f"names-{ansi}", "{app}\\names", "{app}/names")
    else:
        script.tree("names", "{app}\\names", "{app}/names")
    if new >= (6, 6, 1):
        script.files("license.txt", "{app}", "notimestamp",
                     paths={"{app}/license.txt": "license.txt"}, time="none")

    script.add("Icons", 'Name: "{group}\\Guide"; Filename: "{app}\\Reader.exe"; Tasks: desk',
               'Name: "{group}\\Remove"; Filename: "{uninstallexe}"')
    script.add("INI", 'Filename: "{app}\\a.ini"; Section: "One"; Key: "Two"; String: "3"')
    script.add("InstallDelete", 'Type: files; Name: "{app}\\old.txt"')
    script.add("UninstallDelete", 'Type: dirifempty; Name: "{app}"')
    script.add("Registry", 'Root: HKCU; Subkey: "Software\\Field"; ValueType: string; '
               'ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletekeyifempty',
               'Root: HKLM; Subkey: "Software\\Field"; ValueType: dword; ValueName: "N"; '
               'ValueData: "$10"; Languages: de; Permissions: users-full')
    script.add("Run", 'Filename: "{app}\\Reader.exe"; Parameters: "/x"; Description: "Start"; '
               'Flags: postinstall nowait skipifsilent; StatusMsg: "Now"')
    script.add("UninstallRun", 'Filename: "{app}\\Reader.exe"; Parameters: "/u"; '
               'RunOnceId: "one"')
    script.add("Code", *CODE.split("\n"))
    return script


def small(version, name, **setup):
    """Three files in the application folder. The fixtures come from these."""
    script = Script(version, name, Uninstallable="no", **setup)
    script.files("docs\\First.txt", "{app}\\Guides", paths={"{app}/Guides/First.txt":
                                                              "docs/First.txt"})
    script.files("helper.dll", "{app}", Check="Is64BitInstallMode", MinVersion="6.1.7601",
                 paths={"{app}/helper.dll": "helper.dll"},
                 facts={"Check function": "Is64BitInstallMode",
                        "Windows versions": "6.1.7601 and later"})
    script.files("small.txt", "{app}", name="Read me.txt", paths={"{app}/Read me.txt": "small.txt"})
    return script


def tiny(version, name, page=None, **setup):
    """The fixtures: small files, and each section without code."""
    script = Script(version, name, AppId="Field-Guide", AppPublisher="Field Press",
                    DefaultGroupName="Field Guide", **setup)
    language = {None: "German", "1251": "Russian", "932": "Japanese"}[page]
    script.add("Languages", 'Name: "en"; MessagesFile: "compiler:Default.isl"',
               f'Name: "own"; MessagesFile: "compiler:Languages\\{language}.isl"')
    script.add("Types", 'Name: "all"; Description: "Everything"')
    script.add("Components", 'Name: "main"; Description: "Reader"; Types: all')
    script.add("Tasks", 'Name: "desk"; Description: "Icon"')
    script.add("Dirs", 'Name: "{app}\\Letters"; Permissions: users-modify')
    script.files("tool.dll", "{app}\\bin", "ignoreversion", Components="main",
                 Check="Is64BitInstallMode", OnlyBelowVersion="10.0.22000",
                 paths={"{app}/bin/tool.dll": "tool.dll"},
                 facts={"Components": "main", "Check function": "Is64BitInstallMode",
                        "Windows versions": "Before 10.0.22000"})
    script.files("docs\\First.txt", "{app}\\docs", Tasks="desk",
                 paths={"{app}/docs/First.txt": "docs/First.txt"}, facts={"Tasks": "desk"})
    script.files("docs\\Sub folder\\{1}\\*", "{app}",
                 paths={"{app}/{x.txt": "docs/Sub folder/{1}/{x.txt"})
    for own in ("en", "own"):
        file = "readme-en.txt" if own == "en" else "readme-de.txt"
        script.files(file, "{app}", name="Readme.txt", Languages=own,
                     paths={"{app}/Readme.txt": file}, facts={"Languages": own})
    script.files("small.txt", "{tmp}", "dontcopy", paths={"{tmp}/small.txt": "small.txt"})
    if page:
        script.tree(f"names-{page}", "{app}\\names", "{app}/names")
    elif number(version) >= (6, 6, 1):
        script.files("names\\Привет\\Файл.txt", "{app}", "notimestamp", time="none",
                     paths={"{app}/Файл.txt": "names/Привет/Файл.txt"})
    else:
        script.files("names\\Привет\\Файл.txt", "{app}",
                     paths={"{app}/Файл.txt": "names/Привет/Файл.txt"})
    script.files("{src}\\extra.txt", "{app}", "external", stored=False)
    script.add("Icons", 'Name: "{group}\\Guide"; Filename: "{app}\\bin\\tool.dll"')
    script.add("INI", 'Filename: "{app}\\a.ini"; Section: "One"; Key: "Two"; String: "3"')
    script.add("InstallDelete", 'Type: files; Name: "{app}\\old.txt"')
    script.add("Registry", 'Root: HKCU; Subkey: "Software\\Field"; ValueType: string; '
               'ValueName: "Path"; ValueData: "{app}"')
    script.add("Run", 'Filename: "{app}\\bin\\tool.dll"; Flags: postinstall')
    script.add("UninstallRun", 'Filename: "{app}\\bin\\tool.dll"; RunOnceId: "one"')
    script.page = page
    return script


# The fixture of each compiler, with another codec or cipher in each.
SECRET_FILES = {"Password": SECRET, "Encryption": "yes", "secret": SECRET}
QUICK = {"EncryptionKeyDerivation": "pbkdf2/500"}
TINY = {
    "5.5.9": {"Compression": "lzma", **SECRET_FILES},
    "5.6.1": {"Compression": "zip"},
    "6.1.2": {"Compression": "lzma2", "SolidCompression": "yes", "TimeStampsInUTC": "yes"},
    "6.2.2": {"Compression": "bzip", **SECRET_FILES},
    "6.3.3": {"Compression": "lzma2", "SolidCompression": "yes", **SECRET_FILES},
    "6.4.3": {"Compression": "zip", **SECRET_FILES, **QUICK},
    "6.5.4": {"Compression": "lzma2", **SECRET_FILES, **QUICK, "Encryption": "full"},
    "6.6.1": {"Compression": "bzip", "SolidCompression": "yes"},
    "6.7.4": {"Compression": "lzma", "SolidCompression": "yes", **SECRET_FILES, **QUICK},
    "7.1.1": {"Compression": "lzma2", "SolidCompression": "yes", **SECRET_FILES, **QUICK,
              "Encryption": "full", "SetupArchitecture": "x64"},
}


def spanned(version, name, per_disk, **setup):
    # The first data file shares its disk with the setup program.
    script = Script(version, name, DiskSpanning="yes", DiskSliceSize=5_000_000,
                    SlicesPerDisk=per_disk, **setup)
    for file in ("Notes.txt", "huge.bin", "Plain.exe", "long.txt", "small.txt"):
        script.files(file, "{app}", paths={"{app}/" + file: file})
    return script


def inno(version):
    new = number(version)
    ansi = "1252" if version.endswith("-ansi") else None
    for codec in ("none", "zip", "bzip", "lzma", "lzma2"):
        for solid in ("no", "yes"):
            yield ordinary(version, f"{codec}-{'solid' if solid == 'yes' else 'each'}", ansi,
                           Compression=codec, SolidCompression=solid)
    yield ordinary(version, "levels", ansi, Compression="lzma2/ultra64", SolidCompression="yes",
                   TimeStampsInUTC="yes", TimeStampRounding=0, InternalCompressLevel="none")
    yield ordinary(version, "blocks", ansi, Compression="lzma2/fast", SolidCompression="yes",
                   LZMANumBlockThreads=4, LZMABlockSize=1024, LZMADictionarySize=256,
                   TimeStampsInUTC="no")
    yield ordinary(version, "fast", ansi, Compression="lzma/fast", LZMAUseSeparateProcess="yes",
                   MergeDuplicateFiles="no")
    yield small(version, "small-zip", Compression="zip")
    yield small(version, "small-lzma2", Compression="lzma2", SolidCompression="yes",
                TimeStampsInUTC="yes")
    yield small(version, "no-loader", Compression="zip", UseSetupLdr="no")

    script = small(version, "asks", Compression="zip", Password=SECRET)
    yield script
    for name, make, options in (
            ("secret-small", small, {"Compression": "zip"}),
            ("secret-solid", lambda *a, **k: ordinary(*a, ansi, **k),
             {"Compression": "lzma2", "SolidCompression": "yes"}),
            ("secret-each", lambda *a, **k: ordinary(*a, ansi, **k), {"Compression": "bzip"}),
            ("secret-spans", lambda *a, **k: spanned(*a, 1, **k), {"Compression": "zip"})):
        script = make(version, name, Password=SECRET, Encryption="yes", **options)
        script.password = SECRET
        yield script
    script = Script(version, "secret-some", Password=SECRET, Encryption="yes", Compression="lzma",
                    SolidCompression="yes")
    for file, flags in (("Notes.txt", []), ("small.txt", ["noencryption"]),
                        ("docs/First.txt", ["nocompression"]),
                        ("readme-en.txt", ["noencryption", "nocompression"]), ("Plain.exe", [])):
        script.files(file.replace("/", "\\"), "{app}", *flags,
                     paths={"{app}/" + file.split("/")[-1]: file})
        script.entries[-1]["open"] = "noencryption" in flags
    script.password = SECRET
    yield script

    yield spanned(version, "spans", 1, Compression="none")
    yield spanned(version, "spans-solid", 3, Compression="lzma2", SolidCompression="yes")
    if new >= (6, 5):
        for name, make, options in (
                ("full-small", small, {"Compression": "zip"}),
                ("full-solid", ordinary, {"Compression": "lzma2", "SolidCompression": "yes"}),
                ("full-spans", lambda *a, **k: spanned(*a, 2, **k), {"Compression": "lzma"})):
            script = make(version, name, Password=SECRET, Encryption="full", **options)
            script.password = SECRET
            yield script
        yield outside(version)
    if new >= (6, 7):
        yield small(version, "loader-64", Compression="lzma2", UseSetupLdr="x64")
        yield ordinary(version, "styles", Compression="lzma2", WizardStyle="modern dynamic",
                       WizardSizePercent="120", SetupLogging="yes")
    if new >= (7,):
        yield small(version, "setup-64", Compression="lzma2", SetupArchitecture="x64")
        yield ordinary(version, "full-64", Compression="lzma2/ultra64", SolidCompression="yes",
                       SetupArchitecture="x64", Encryption="full", Password=SECRET, secret=SECRET)
    if version in TINY:
        yield tiny(version, "tiny", **TINY[version])
    if ansi:
        yield tiny(version, "tiny-1251", "1251", Compression="zip")
        yield tiny(version, "tiny-932", "932", Compression="none")
        for page, (_, name, path) in PAGES.items():
            script = small(version, f"page-{page}", Compression="zip")
            script.sections.clear()
            script.entries.clear()
            language = {"1252": "German", "1251": "Russian", "932": "Japanese"}[page]
            script.add("Languages", 'Name: "en"; MessagesFile: "compiler:Default.isl"',
                       f'Name: "own"; MessagesFile: "compiler:Languages\\{language}.isl"')
            script.tree(f"names-{page}", "{app}\\names", "{app}/names")
            script.page = page
            yield script


def outside(version):
    """What 6.5 can take from other places, with signatures."""
    script = Script(version, "outside", Compression="lzma2", ArchiveExtraction="full")
    script.add("ISSigKeys", f'Name: "field"; PublicX: "{PUBLIC[0]:064x}"; '
               f'PublicY: "{PUBLIC[1]:064x}"')
    script.files("Reader.exe", "{app}", "issigverify", ISSigAllowedKeys="field",
                 paths={"{app}/Reader.exe": "Reader.exe"}, facts={"File version": "2.5.7.1"})
    digest = hashlib.sha256(FILES["Notes.txt"]).hexdigest()
    script.files("Notes.txt", "{app}", Hash=digest, paths={"{app}/Notes.txt": "Notes.txt"})
    script.files("https://example.org/a.exe", "{app}", "external", "download", "ignoreversion",
                 name="a.exe", ExternalSize=100, Hash="0" * 64, stored=False)
    script.files("{tmp}\\pages.7z", "{app}", "external", "extractarchive", "recursesubdirs",
                 "createallsubdirs", "ignoreversion", ExtractArchivePassword="x", stored=False)
    script.files("https://example.org/b.7z", "{app}", "external", "download", "extractarchive",
                 "ignoreversion", "issigverify", name="b.7z", ExternalSize=100, stored=False)
    script.files("{src}\\more\\*", "{app}\\more", "external", "issigverify", "recursesubdirs",
                 Excludes="*.issig", stored=False)
    script.files("small.txt", "{app}", paths={"{app}/small.txt": "small.txt"})
    return script


# NSIS 2 -------------------------------------------------------------------------

NOTES = r"""{options}
Name "Reading notes"
OutFile "..\..\out\nsis-{version}\{name}.exe"
InstallDir "$PROGRAMFILES\Reading notes"
Page components
Page directory
Page instfiles
UninstPage instfiles
Var Place
!addplugindir "..\..\cc\nsis-{version}\Plugins"
{languages}
ReserveFile "..\..\in\small.txt"
Function .onInit
    InitPluginsDir
    File "/oname=$PLUGINSDIR\Start.txt" "..\..\in\Notes.txt"
    StrCmp $0 "" known
    ReadEnvStr $Place "PLACE"
    Return
known:
    File "/oname=$0" "..\..\in\readme-en.txt"
FunctionEnd
Function Extra
    File "..\..\in\extra.txt"
FunctionEnd
Section "Notes" First
    SetOutPath "$INSTDIR\Guides"
    File "..\..\in\Notes.txt"
    File "..\..\in\Plain.exe"
    File "..\..\in\long.txt"
    File "..\..\in\empty.txt"
    File "/oname={own}" "..\..\in\after.txt"
    SetOutPath "$INSTDIR"
    File "..\..\in\Reader.exe"
    WriteRegStr HKCU "Software\Reading notes" "Folder" "$INSTDIR"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd
Section /o "un.Letters"
    Delete "$INSTDIR\Reader.exe"
SectionEnd
SectionGroup "Group"
Section "Letters" Second
    File /r "..\..\in\docs"
    File "..\..\in\big.bin"
    SetOutPath "$SMPROGRAMS\Reading notes"
    File "..\..\in\Notes.txt"
    SetOutPath "$Place"
    File "..\..\in\readme-de.txt"
    SetOutPath "$(Folder)"
    File "..\..\in\readme-de.txt"
    SetOutPath "$INSTDIR\..\Shared"
    File "..\..\in\readme-de.txt"
    SetOutPath "C:\Fixed"
    File "..\..\in\readme-de.txt"
    SetOutPath "$COMMONFILES\Field"
    File "..\..\in\license.txt"
    SetOutPath "$$dollar"
    File "..\..\in\before.txt"
    Call Extra
SectionEnd
SectionGroupEnd
Section "Uninstall"
    File "..\..\in\readme-en.txt"
    Delete "$INSTDIR\Uninstall.exe"
SectionEnd
"""
# The fixtures of NSIS 2. The data of one file does not compress.
TINY_NOTES = r"""{options}
Name "Reading notes"
OutFile "..\..\out\nsis-{version}\{name}.exe"
LangString Folder 1049 "One"
LangString Folder 1033 "Two"
Section "$(Folder)"
    SetOutPath "$INSTDIR\Guides"
    File "..\..\in\docs\First.txt"
    File "..\..\in\noise.bin"
    SetOutPath "$PLUGINSDIR"
    File "/oname=Привет.txt" "..\..\in\small.txt"
SectionEnd
"""
TINY_NSIS = {
    "tiny-zlib": "SetCompressor zlib\nSetCompress force",
    "tiny-bzip2": "SetCompressor bzip2\nSetCompress force",
    "tiny-lzma": "SetCompressor /SOLID lzma",
}
# The languages of the script in their order. Without a table each script has
# English.
ORDERS = {
    "": ([1033], "Page.txt", "cp1252"),
    "-russian-english": ([1049, 1033], "Привет.txt", "cp1251"),
    "-english-russian": ([1033, 1049], "Привет.txt", "cp1251"),
    "-russian": ([1049], "Привет.txt", "cp1251"),
    "-french-greek": ([1036, 1032], "Été.txt", "cp1252"),
    "-greek-french": ([1032, 1036], "Γεια.txt", "cp1253"),
    "-greek-english-french": ([1032, 1033, 1036], "Γεια.txt", "cp1253"),
    "-japanese-english": ([1041, 1033], "概要.txt", "cp932"),
    "-polish-english": ([1045, 1033], "Zażółć.txt", "cp1250"),
}


def nsis(version):
    """The scripts of one version: name, bytes, and the entries that must be
    in the list."""
    codecs = [("stored", "SetCompressor zlib\nSetCompress off")]
    for codec in ("zlib", "bzip2", "lzma"):
        codecs.append((codec, f"SetCompressor {codec}"))
        codecs.append((codec + "-solid", f"SetCompressor /SOLID {codec}"))
        codecs.append((codec + "-force", f"SetCompressor {codec}\nSetCompress force"))
    for order, (languages, own, page) in ORDERS.items():
        for name, options in codecs:
            for crc in ("on", "off", "force"):
                if order and (crc != "on" or name not in ("zlib", "lzma-solid", "bzip2-solid")):
                    continue
                full = f"{name}-{crc}{order}"
                strings = "\n".join(f'LangString Folder {language} "Letters {language}"'
                                    for language in languages)
                dates = "SetDateSave off\n" if crc == "force" else ""
                text = NOTES.format(options=f"{dates}CRCCheck {crc}\n{options}", version=version,
                                    name=full, languages=strings, own=own)
                yield {"kind": "nsis", "version": version, "name": full, "own": own,
                       "languages": languages, "crc": crc, "dates": crc != "force",
                       "entries": notes_entries(own)}, text.encode(page)


    for name, options in TINY_NSIS.items():
        text = TINY_NOTES.format(options=options, version=version, name=name)
        paths = {"Guides/First.txt": "docs/First.txt", "Guides/noise.bin": "noise.bin",
                 "$PLUGINSDIR/Привет.txt": "small.txt"}
        yield {"kind": "nsis", "version": version, "name": name, "languages": [1049, 1033],
               "crc": "on", "dates": True,
               "entries": [{"path": path, "file": file} for path, file in paths.items()]
               }, text.encode("cp1251")


def notes_entries(own):
    """Paths as ArcForge writes them, with their input files."""
    found = [("$PLUGINSDIR/Start.txt", "Notes.txt"), ("$0", "readme-en.txt"),
             ("Guides/Notes.txt", "Notes.txt"), ("Guides/Plain.exe", "Plain.exe"),
             ("Guides/long.txt", "long.txt"), ("Guides/empty.txt", "empty.txt"),
             ("Guides/" + own, "after.txt"), ("Reader.exe", "Reader.exe"),
             ("big.bin", "big.bin"), ("$SMPROGRAMS/Reading notes/Notes.txt", "Notes.txt")]
    found += [(name, name) for name in FILES if name.startswith("docs/")]
    return [{"path": path, "file": file} for path, file in found]


# Fixtures -----------------------------------------------------------------------

LOADER = b"rDlPtS\xcd\xe6\xd7{\x0b*"
TEXTS = Path(__file__).resolve().parents[2] / "tests/fixtures/inno/records.txt"
# The records in their order, by the name of their count in the header.
SECTIONS = [("Language", "LanguageEntry"), ("CustomMessage", "CustomMessageEntry"),
            ("Permission", "PermissionEntry"), ("Type", "TypeEntry"),
            ("Component", "ComponentEntry"), ("Task", "TaskEntry"), ("Dir", "DirEntry"),
            ("ISSigKey", "ISSigKeyEntry"), ("File", "FileEntry"), ("FileLocation", None),
            ("Icon", "IconEntry"), ("Ini", "IniEntry"), ("Registry", "RegistryEntry"),
            ("InstallDelete", "DeleteEntry"), ("UninstallDelete", "DeleteEntry"),
            ("Run", "RunEntry"), ("UninstallRun", "RunEntry")]


def descriptions(title):
    """The records of a layout: lists of (name, width), and "s" for a string
    of the script, "a" for other bytes with a length."""
    lines = TEXTS.read_text(encoding="utf-8").splitlines()
    heads = [line[1:-1] for line in lines if line.startswith("[")]
    head = next(head for head in heads if head.split(" < ")[0] == title)
    found = descriptions(head.split(" < ")[1]) if " < " in head else {}
    for line in lines[lines.index(f"[{head}]") + 1:]:
        if line.startswith("["):
            break
        record, *words = line.split(" ")
        fields = []
        for word in words:
            if record.endswith("Bits"):
                continue
            name, colon, width = word.partition(":")
            if colon:
                fields.append((name, width if width in "sa" else int(width)))
            elif word.startswith("+"):
                fields.append(("", int(word)))
            else:
                fields += [("", word[-1])] * int(word[:-1])
        found[record] = fields
    return found


def chacha(key, words, count):
    """`count` bytes of ChaCha20 from this state, or its core without the sum."""
    def quarter(x, a, b, c, d):
        for first, second, third, turn in ((a, b, d, 16), (c, d, b, 12), (a, b, d, 8),
                                           (c, d, b, 7)):
            x[first] = x[first] + x[second] & 0xffffffff
            value = x[third] ^ x[first]
            x[third] = (value << turn | value >> 32 - turn) & 0xffffffff

    out = b""
    state = [*struct.unpack("<4I", b"expand 32-byte k"), *struct.unpack("<8I", key), *words]
    while len(out) < max(count, 1):
        x = list(state)
        for _ in range(10):
            for part in ((0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15),
                         (0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14)):
                quarter(x, *part)
        if count == 0:
            return struct.pack("<8I", *x[:4], *x[12:])
        out += struct.pack("<16I", *(a + b & 0xffffffff for a, b in zip(x, state)))
        state[12] += 1
    return out[:count]


class Cipher:
    """The encryption of the tables, from 6.5 on."""

    def __init__(self, record, password):
        salt, rounds = record[1:17], struct.unpack_from("<I", record, 17)[0]
        self.nonce = record[21:45]
        self.key = hashlib.pbkdf2_hmac("sha256", password.encode("utf-16le"), salt, rounds)

    def apply(self, data, context):
        first, = struct.unpack_from("<i", self.nonce, 8)
        nonce = self.nonce[:8] + struct.pack("<i", first ^ context) + self.nonce[12:]
        key = chacha(self.key, struct.unpack("<4I", nonce[:16]), 0)
        stream = chacha(key, (0, 0, *struct.unpack("<2I", nonce[16:])), len(data))
        return bytes(a ^ b for a, b in zip(data, stream))


def sealed(data):
    return struct.pack("<I", zlib.crc32(data)) + data


class Reduced:
    """An installer with our program in front, and without the messages,
    images and libraries of Inno Setup. The records of the script and the
    chunks stay as they are."""

    def __init__(self, program, password):
        at = program.index(LOADER) + 12
        self.wide_loader = struct.unpack_from("<I", program, at)[0] == 2
        numbers = struct.unpack_from("<I5Q" if self.wide_loader else "<7I", program, at)
        tables, data = numbers[-2:]
        title = program[tables:tables + 64].rstrip(b"\0").decode()
        layout, _, rest = title.removeprefix("Inno Setup Setup Data (").partition(")")
        self.version = number(layout)
        ansi = self.version < (6,) and not rest
        self.records = descriptions(layout + (" ANSI" if ansi else ""))
        self.head, at, self.cipher = program[tables:tables + 64], tables + 64, None
        if self.version >= (6, 5):
            record = program[at + 4:at + 53]
            if sealed(record) != program[at:at + 53]:
                raise ValueError("the encryption record has another checksum")
            self.head += program[at:at + 53]
            at += 53
            if record[0] == 2:
                self.cipher = Cipher(record, password)
        settings, at = self.unpack(program, at, -2)
        self.locations, _ = self.unpack(program, at, -3)
        self.settings = self.reduce(settings)
        self.data = program[data:tables]

    def unpack(self, data, at, context):
        size = "Q" if self.version >= (6, 7) else "I"
        crc, length, packed = struct.unpack_from(f"<I{size}?", data, at)
        head = struct.calcsize(f"<I{size}?")
        if crc != zlib.crc32(data[at + 4:at + head]):
            raise ValueError("the head of a table has another checksum")
        at, end, body = at + head, at + head + length, b""
        while at < end:
            packet = data[at + 4:min(at + 4100, end)]
            if sealed(packet) != data[at:at + 4 + len(packet)]:
                raise ValueError("a packet has another checksum")
            body, at = body + packet, at + 4 + len(packet)
        if self.cipher:
            body = self.cipher.apply(body, context)
        if packed:
            body = lzma.decompress(body[:5] + b"\xff" * 8 + body[5:], lzma.FORMAT_ALONE)
        return body, end

    def pack(self, body, context):
        stream = lzma.compress(body, format=lzma.FORMAT_ALONE, filters=[
            {"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16}])
        body = stream[:5] + stream[13:]
        if self.cipher:
            body = self.cipher.apply(body, context)
        packets = b"".join(sealed(body[at:at + 4096]) for at in range(0, len(body), 4096))
        size = "Q" if self.version >= (6, 7) else "I"
        return sealed(struct.pack(f"<{size}?", len(packets), True)) + packets

    def reduce(self, data):
        at = 0

        def take(fields, texts=True):
            nonlocal at
            out, values = b"", {}
            for name, width in fields:
                size = width
                if width in ("s", "a"):
                    size = 4 + struct.unpack_from("<I", data, at)[0]
                part = data[at:at + size]
                if len(part) != size:
                    raise ValueError("a record goes over the end")
                at += size
                if width == "a" and not texts:
                    part = bytes(4)
                values[name] = len(out), part
                out += part
            return bytearray(out), values

        head, values = take(self.records["Header"])
        method = values["CompressMethod"][1][0]
        counts, body = {}, b""
        for name, record in SECTIONS:
            count = values.get(f"Num{name}Entries")
            counts[name] = struct.unpack("<I", count[1])[0] if count else 0
            for _ in range(counts[name] if record else 0):
                # The messages of a language are bytes with a length.
                part, _ = take(self.records[record], texts=name != "Language")
                if name != "CustomMessage":
                    body += part
        struct.pack_into("<I", head, values["NumCustomMessageEntries"][0], 0)
        lists = 6 if self.version >= (6, 7) else 4 if self.version >= (6, 6) else 2
        libraries = (method in (1, 2)) + (len(values.get("SevenZipLibraryName", (0, b""))[1]) > 4)
        options = int.from_bytes(values["Options"][1], "little")
        used = 36 if self.version >= (6,) else 37
        libraries += self.version < (6, 4) and options >> used & 1
        rest = at
        for images in ([2] if self.version == (5, 5, 7) else [0]) + [0]:
            # 5.5.7 has one image each up to 5.5.9, and then lists.
            at, blobs = rest, images
            try:
                for _ in range(0 if images else lists):
                    count, = struct.unpack_from("<i", data, at)
                    at += 4
                    for _ in range(max(count, 0)):
                        take([("", "a")])
                for _ in range(blobs + libraries):
                    take([("", "a")])
            except (ValueError, struct.error):
                continue
            if at == len(data):
                return bytes(head) + body + bytes(4 * ((0 if images else lists) + blobs + libraries))
        raise ValueError("the settings do not end with the last image or library")

    def make(self, program):
        """Behind `program`, whose resource has room for the loader record."""
        tables = self.head + self.pack(self.settings, -2) + self.pack(self.locations, -3)
        setup, total = len(program) + len(self.data), len(program) + len(self.data) + len(tables)
        program = bytearray(program)
        if self.wide_loader:
            loader = LOADER + struct.pack("<I5Q", 2, total, total, 0, setup, len(program))
            loader += bytes(4)
            # The sizes of the resource, its folder and the section.
            program[0x24c], program[0x104], program[0x178] = 64, 0xa0, 0xa0
        else:
            loader = LOADER + struct.pack("<7I", 1, total, total, 0, 0, setup, len(program))
        loader += struct.pack("<I", zlib.crc32(loader))
        place = program.index(LOADER)
        program[place:place + len(loader)] = loader
        return bytes(program) + self.data + tables


def reduce(work, fixtures):
    """Write the fixtures from the tiny installers."""
    program = (fixtures / "inno/zip.bin").read_bytes()[:1024]
    for version in INNO:
        for folder in sorted((work / f"out/inno-{version}").glob("tiny*")):
            page = folder.name.removeprefix("tiny")
            data = Reduced((folder / "setup.exe").read_bytes(), SECRET).make(program)
            write(fixtures / f"inno/real-{version.removesuffix('-ansi')}{page}.bin", data)
    program = (fixtures / "object-views/library32.bin").read_bytes()
    mark = b"\xef\xbe\xad\xdeNullsoftInst"
    for version in NSIS:
        for name in TINY_NSIS:
            data = (work / f"out/nsis-{version}/{name}.exe").read_bytes()
            start = data.index(mark) - 4
            if len(program) % 512 or zlib.crc32(data[512:-4]) != struct.unpack("<I", data[-4:])[0]:
                raise ValueError("another CRC32")
            data = program + data[start:-4]
            data += struct.pack("<I", zlib.crc32(data[512:]))
            write(fixtures / f"nsis/real-{version}-{name.removeprefix('tiny-')}.bin", data)


def write(path, data):
    path.write_bytes(data)
    print(path.name, len(data), sha(data))


# Commands -----------------------------------------------------------------------

def make(work):
    for name, data in FILES.items():
        path = work / "in" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    for name in ("Reader.exe", "Notes.txt"):
        (work / "in" / (name + ".issig")).write_bytes(signature(name, FILES[name]))
    (work / "times.txt").write_text("".join(f"{when}\t{name}\n" for name, when in times().items()),
                                    encoding="utf-8-sig")
    cases, scripts = [], 0
    for version in INNO:
        folder = work / "scripts" / f"inno-{version}"
        folder.mkdir(parents=True, exist_ok=True)
        for script in inno(version):
            case = script.case()
            page = getattr(script, "page", None)
            case["page"] = page
            encoding = PAGES[page or "1252"][0] if version.endswith("-ansi") else "utf-8-sig"
            name = f"{script.name}.iss" + (f".{page}" if page not in (None, "1252") else "")
            (folder / name).write_bytes(script.text().encode(encoding))
            cases.append(case)
            scripts += 1
    for version in NSIS:
        folder = work / "scripts" / f"nsis-{version}"
        folder.mkdir(parents=True, exist_ok=True)
        for case, text in nsis(version):
            (folder / (case["name"] + ".nsi")).write_bytes(text.replace(b"\n", b"\r\n"))
            cases.append(case)
            scripts += 1
    (work / "cases.json").write_text(json.dumps(cases, ensure_ascii=False, indent=1),
                                     encoding="utf-8")
    print(scripts, "scripts")



# Comparison ---------------------------------------------------------------------

class Problem(Exception):
    pass


class Reader:
    """ArcForge's command line."""

    def __init__(self, program):
        self.program = program

    def run(self, command, path, password=None, *more):
        words = [self.program, command, "--json", str(path), *more]
        if password:
            words.append("--password-stdin")
        done = subprocess.run(words, input=(password or "").encode() + b"\n", capture_output=True,
                              env={**os.environ, "LC_ALL": "C.UTF-8"})
        text = done.stdout or done.stderr.splitlines()[-1]
        return done.returncode, json.loads(text)["data"]


def facts(data):
    return {fact["label"]: fact["value"] for fact in data["format_details"]}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def hashes(reader, program, password, listed):
    """The SHA-256 of each entry. Files with one path have to be named by ID."""
    paths = collections.Counter(entry["name"]["display"] for entry in listed["entries"])
    twice = [str(entry["id"]) for entry in listed["entries"]
             if paths[entry["name"]["display"]] > 1]
    sums = {}
    for more in ([], *(["--entry", number] for number in twice)):
        code, data = reader.run("hash", program, password, *more)
        report = data.get("report")
        # NSIS has no checksum of a file, which ends with 11.
        if report is None or code not in (0, 11) or report["not_tested"]:
            raise Problem(f"hash ends with {code}: {json.dumps(data)[:400]}")
        sums.update((entry["entry_id"], entry["sha256"]) for entry in report["entries"])
    if len(sums) != len(listed["entries"]):
        raise Problem(f"{len(sums)} of {len(listed['entries'])} files are read")
    return sums


def expected_time(case, entry, bias):
    """Seconds, and whether they are in UTC."""
    if entry.get("time") == "none":
        return None, None
    ticks = int((datetime.datetime.fromisoformat(times()[entry["file"]][:19])
                 - datetime.datetime(1970, 1, 1)).total_seconds())
    if not case["utc"]:
        ticks += bias
    if entry.get("time") == "touch":
        ticks = int((datetime.datetime(2020, 2, 3, 4, 5, 7)
                     - datetime.datetime(1970, 1, 1)).total_seconds())
    # Windows counts from 1601, which is a whole number of days before.
    if case["rounding"]:
        ticks -= ticks % case["rounding"]
    return ticks, case["utc"]


def manifest(path):
    rows = path.read_text(encoding="utf-8-sig", errors="replace").splitlines()
    names = rows[0].split("\t")
    return [dict(zip(names, row.split("\t"))) for row in rows[1:]]


def data_offset(program):
    """Where the chunks start in a setup program."""
    at = program.index(b"rDlPtS\xcd\xe6\xd7{\x0b*") + 12
    revision, = struct.unpack_from("<I", program, at)
    if revision == 1:
        return struct.unpack_from("<7I", program, at)[6]
    return struct.unpack_from("<I5Q", program, at)[5]


def check_inno(reader, folder, case, bias, counts):
    program = folder / "setup.exe"
    password = case["password"]
    if not case["loader"]:
        code, data = reader.run("info", program)
        if data.get("format") == "inno":
            raise Problem("a setup without a loader is recognized")
        counts["without a loader"] += 1
        return
    everything = case["encryption"] == "full"
    code, listed = reader.run("list", program, password)
    if code:
        raise Problem(f"list ends with {code}: {json.dumps(listed)[:300]}")
    ids = [str(entry["id"]) for entry in listed["entries"]]
    _, info = reader.run("info", program, password, *[w for i in ids for w in ("--entry", i)])
    sums = hashes(reader, program, password, listed)
    details = {int(i): facts(one) for i, one in zip(ids, info["entry_properties"])}

    found = [(entry["name"]["display"], sums[entry["id"]]) for entry in listed["entries"]]
    wanted = [(entry["path"], sha(FILES[entry["file"]])) for entry in case["entries"]]
    if sorted(found) != sorted(wanted):
        raise Problem(f"missing {sorted(set(wanted) - set(found))[:4]}, "
                      f"more {sorted(set(found) - set(wanted))[:4]}")
    counts["files equal"] += len(found)
    for entry in case["entries"]:
        place = found.index((entry["path"], sha(FILES[entry["file"]])))
        have, own = listed["entries"][place], details[listed["entries"][place]["id"]]
        for label, value in entry["facts"].items():
            if own.get(label) != value:
                raise Problem(f"{entry['path']}: {label} is {own.get(label)}, not {value}")
            counts["conditions equal"] += 1
        seconds, utc = expected_time(case, entry, bias)
        time = have["modified_time"]
        shown = (time["utc_seconds"], True) if time["utc_seconds"] is not None else (
            time["dos_seconds"], None if time["dos_seconds"] is None else False)
        if shown != (seconds, utc):
            raise Problem(f"{entry['path']}: the time is {shown}, not {(seconds, utc)}")
        counts["times equal"] += 1
        encrypted = bool(password) and not entry.get("open")
        if have["encrypted"] != encrypted:
            raise Problem(f"{entry['path']}: encrypted is {have['encrypted']}")
    general = facts(info["properties"])
    absent = case["absent"] + case["uninstaller"]
    text = general.get("Not in the installer", "0")
    if int(text.split()[0].replace(",", "")) != absent:
        raise Problem(f"not in the installer: {text}, not {absent}")
    if listed.get("warnings") or info.get("warnings"):
        raise Problem(f"warnings: {listed.get('warnings')} {info.get('warnings')}")

    # What the compiler says about each file.
    rows = manifest(folder / "manifest.txt")
    kind = "SHA256Sum" if "SHA256Sum" in rows[0] else "SHA1Sum"
    label = kind.replace("Sum", "").replace("SHA", "SHA-")
    recorded = {}
    for own in details.values():
        recorded[int(own["File location"])] = (own["Recorded check"], own.get("File version", ""))
    for row in rows:
        want = (f"{label}: {row[kind]}", row["Version"])
        if recorded.get(int(row["Index"]) + 1) != want:
            raise Problem(f"location {row['Index']}: {recorded.get(int(row['Index']) + 1)}, "
                          f"not {want}")
        counts["manifest rows equal"] += 1

    if password:
        code, data = reader.run("list", program, "Field 43")
        if code != 14 or data["error"]["kind"] != "wrong_password":
            raise Problem(f"a wrong password ends with {code}")
        code, data = reader.run("list", program)
        if code != (15 if everything else 0):
            raise Problem(f"no password ends with {code}")
        if not everything:
            _, data = reader.run("hash", program)
            free = sum(1 for entry in case["entries"] if entry.get("open"))
            if sum(1 for entry in data["report"]["entries"] if entry.get("sha256")) != free:
                raise Problem(f"without a password: {json.dumps(data)[:300]}")
        counts["passwords"] += 1
    slices = sorted(folder.glob("setup-*.bin"))
    if case["spans"] != bool(slices):
        raise Problem(f"{len(slices)} data files")
    with tempfile.TemporaryDirectory(dir=folder.parent) as work:
        damage(reader, folder, Path(work), case, rows, details, slices, counts)


def damage(reader, folder, work, case, rows, details, slices, counts):
    password = case["password"]
    for file in ["setup.exe", *(path.name for path in slices)]:
        shutil.copyfile(folder / file, work / file)
    if slices:
        name = slices[len(slices) // 2].name
        os.unlink(work / name)
        code, data = reader.run("list", work / "setup.exe", password)
        if code != 17 or data["error"]["detail"]["reference"] != name:
            raise Problem(f"without {name} the list ends with {code}")
        shutil.copyfile(folder / name, work / name)
        counts["missing data files"] += 1
    # Change one byte in the middle of the largest chunk.
    row = max(rows, key=lambda row: int(row["ChunkCompressedSize"]))
    size = int(row["ChunkCompressedSize"])
    if slices:
        name = slices[len(slices) // 2].name
        data = bytearray((folder / name).read_bytes())
        at = len(data) // 2
    else:
        name = "setup.exe"
        data = bytearray((folder / name).read_bytes())
        at = data_offset(data) + int(row["StartOffset"]) + 4 + size // 2
        if password and "SHA1Sum" in row:
            at += 8
    data[at] ^= 0x10
    (work / name).write_bytes(data)
    code, data = reader.run("hash", work / "setup.exe", password)
    if code != 10 and not (code == 11 and data["report"]["damaged"]):
        raise Problem(f"one changed byte ends with {code}: {json.dumps(data)[:300]}")
    chunk = {int(other["Index"]) + 1 for other in rows
             if other["StartOffset"] == row["StartOffset"] and
             other["FirstSlice"] == row["FirstSlice"]}
    for entry in data["report"]["entries"]:
        if entry["result"] == "damaged" and int(
                details[entry["entry_id"]]["File location"]) not in chunk:
            raise Problem(f"the changed byte damages {entry['name']} of another chunk")
    counts["changed bytes found"] += 1


def seven_zip(program, work):
    """The files of 7-Zip with their hashes. None when it cannot open it."""
    if subprocess.run(["7z", "x", "-tnsis", "-aou", "-y", f"-o{work}", str(program)],
                      capture_output=True).returncode:
        return None
    return [(path.relative_to(work).as_posix(), sha(path.read_bytes()))
            for path in sorted(work.rglob("*")) if path.is_file()]


def check_nsis(reader, program, case, bias, counts):
    code, listed = reader.run("list", program)
    if code:
        raise Problem(f"list ends with {code}: {json.dumps(listed)[:300]}")
    sums = hashes(reader, program, None, listed)
    found = [(entry["name"]["display"], sums[entry["id"]]) for entry in listed["entries"]]
    _, info = reader.run("info", program)
    general = facts(info["properties"])
    ours = collections.Counter(value for path, value in found
                               if not path.startswith("Installer data/")
                               and "ninst" not in path)
    with tempfile.TemporaryDirectory(dir=program.parent) as work:
        other = seven_zip(program, Path(work))
    if other is None:
        print(f"{program.name}: 7-Zip refuses it", flush=True)
        counts["7-Zip refuses"] += 1
        other = []
    theirs = collections.Counter(value for path, value in other
                                 if not path.startswith("[NSIS]") and "ninst" not in path)
    if theirs - ours:
        lost = [path for path, value in other if value in theirs - ours]
        raise Problem(f"7-Zip has more: {lost[:5]}")
    more = [path for path, value in found if value in ours - theirs]
    counts["7-Zip files equal"] += sum(theirs.values())
    if more and other:
        counts["files that 7-Zip leaves out"] += len(more)
    for entry in listed["entries"]:
        name = entry["name"]["display"]
        if "ninst" not in name.rsplit("/", 1)[-1] or not name.endswith(".exe"):
            continue
        code, inner = reader.run("info", program, None, "--inner", str(entry["id"]))
        own = facts(inner["properties"]) if code == 0 else {}
        checked = "None" if case and case["crc"] == "off" else "Correct"
        if own.get("Program") != "An uninstaller" or not own["Installer CRC32"].startswith(
                checked):
            raise Problem(f"{name} ends with {code}: {own or inner}")
        counts["uninstallers"] += 1
    if case is None:
        return general
    if not general["Format"].startswith("NSIS 2"):
        raise Problem(f"the format is {general['Format']}")
    wanted = {(entry["path"], sha(FILES[entry["file"]])) for entry in case["entries"]}
    if wanted - set(found):
        raise Problem(f"missing {sorted(wanted - set(found))[:4]}")
    counts["files equal"] += len(wanted)
    languages = ", ".join(str(number) for number in case["languages"])
    if general["Languages"] != languages:
        raise Problem(f"the languages are {general['Languages']}, not {languages}")
    crc = general["Installer CRC32"]
    if (crc == "Correct") != (case["crc"] != "off"):
        raise Problem(f"CRC32 {case['crc']}: {crc}")
    files = {entry["path"]: entry["file"] for entry in case["entries"]}
    for entry in listed["entries"]:
        file = files.get(entry["name"]["display"])
        if file is None:
            continue
        time = entry["modified_time"]["utc_seconds"]
        # makensis takes away what a FAT disk could not keep.
        want = expected_time({"utc": True, "rounding": 2}, {"file": file}, 0)[0]
        if time != (want if case["dates"] else None):
            raise Problem(f"{file}: the time is {time}, not {want}")
        counts["times equal"] += 1
    data = bytearray(program.read_bytes())
    data[len(data) * 3 // 4] ^= 0x10
    with tempfile.TemporaryDirectory(dir=program.parent) as work:
        (Path(work) / "changed.exe").write_bytes(data)
        code, _ = reader.run("hash", Path(work) / "changed.exe")
    if code in (0, 11) and case["crc"] != "off":
        raise Problem(f"one changed byte ends with {code}")
    counts["changed bytes found" if code not in (0, 11) else "changed bytes without a CRC32"] += 1
    return general


def check_example(reader, program, compiler, counts):
    """An example that comes with Inno Setup: each file is one of the input."""
    code, listed = reader.run("list", program)
    if code:
        raise Problem(f"list ends with {code}: {json.dumps(listed)[:300]}")
    sums = hashes(reader, program, None, listed)
    known = {sha(path.read_bytes()) for path in compiler.rglob("*") if path.is_file()}
    strange = [entry["name"]["display"] for entry in listed["entries"]
               if sums[entry["id"]] not in known]
    if strange or listed.get("warnings"):
        raise Problem(f"not in the input: {strange[:5]}, warnings {listed.get('warnings')}")
    counts["files equal"] += len(sums)
    # innoextract 1.9 knows the layouts up to 6.1.0.
    if number(compiler.name.removeprefix("inno-")) >= (6, 3):
        return
    with tempfile.TemporaryDirectory(dir=program.parent) as work:
        subprocess.run(["innoextract", "--silent", "--extract", "--collisions", "rename-all",
                        "--output-dir", work, str(program)], check=True, capture_output=True)
        other = {sha(path.read_bytes()) for path in Path(work).rglob("*") if path.is_file()}
    if other != set(sums.values()):
        raise Problem(f"innoextract has {len(other)} contents, not {len(set(sums.values()))}")
    counts["innoextract files equal"] += len(other)


def check(work, reader, only, bias):
    import concurrent.futures
    cases = json.loads((work / "cases.json").read_text(encoding="utf-8"))
    jobs = []
    for case in cases:
        name = f"{case['kind']}-{case['version']}/{case['name']}"
        path = work / "out" / (name + ("" if case["kind"] == "inno" else ".exe"))
        if only in name:
            jobs.append((name, path, case))

    for path in sorted((work / "out").glob("*/example-*")):
        name = f"{path.parent.name}/{path.stem if path.is_file() else path.name}"
        if only in name and (path.is_file() or (path / "setup.exe").exists()):
            jobs.append((name, path, None))

    def one(job):
        name, path, case = job
        counts = collections.Counter()
        if not path.exists():
            return name, "not compiled", counts
        try:
            if case is None and path.is_dir():
                check_example(reader, path / "setup.exe", work / "cc" / path.parent.name, counts)
            elif case and case["kind"] == "inno":
                check_inno(reader, path, case, bias, counts)
            else:
                check_nsis(reader, path, case, bias, counts)
        except Problem as problem:
            return name, str(problem), counts
        return name, None, counts

    totals = collections.defaultdict(collections.Counter)
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for name, problem, counts in pool.map(one, jobs):
            group = totals[name.split("/")[0]]
            group.update(counts)
            group["examples" if "/example-" in name else "installers"] += 1
            group["good" if problem is None else "bad"] += 1
            if problem:
                print(f"{name}: {problem}", flush=True)
    for name, counts in totals.items():
        print(name, dict(counts))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("make").add_argument("work", type=Path)
    compare = commands.add_parser("check")
    compare.add_argument("work", type=Path)
    compare.add_argument("--afc", required=True)
    compare.add_argument("--only", default="")
    compare.add_argument("--bias", type=int, default=3600,
                         help="seconds from UTC to the time of the container")
    small_ones = commands.add_parser("reduce")
    small_ones.add_argument("work", type=Path)
    small_ones.add_argument("fixtures", type=Path)
    given = parser.parse_args()
    if given.command == "make":
        make(given.work)
    elif given.command == "reduce":
        reduce(given.work, given.fixtures)
    else:
        check(given.work.resolve(), Reader(given.afc), given.only, given.bias)
