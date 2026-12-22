"""Cross-host verification of an x64 archive from the Windows Arm64 package.

Use disposable Windows runners from the same workflow. The x64 job receives
one executable and the digest from the Arm64 create step. All reference data
is generated independently on each runner.
"""

from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys
import zipfile


FILE = "Field Guide.exe"
ROOT = "Workshop"
NATIVE = "arcforge-sfx.exe"
X64 = "arcforge-sfx-x64.exe"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return sha256(data).hexdigest()


def fixture(root):
    folder = root / ROOT
    (folder / "Empty").mkdir(parents=True)
    (folder / "Maps").mkdir()
    (folder / "Maps" / "Praha.txt").write_text("Město a řeka.\n", encoding="utf-8")
    (folder / "表.txt").write_bytes("A name outside the ANSI code page.\n".encode())
    (folder / "Empty.bin").touch()
    (folder / "Grid.bin").write_bytes(bytes(range(256)) * 8192)


def tree(root):
    require(root.is_dir(), f"Missing output directory {root.name}")
    return {p.relative_to(root).as_posix(): None if p.is_dir() else digest(p.read_bytes())
            for p in sorted(root.rglob("*"))}


def pe(data):
    offset, = struct.unpack_from("<I", data, 60)
    require(data[:2] == b"MZ" and data[offset:offset+4] == b"PE\0\0", "Missing PE header")
    machine, = struct.unpack_from("<H", data, offset + 4)
    subsystem, = struct.unpack_from("<H", data, offset + 24 + 68)
    return machine, subsystem


def create():
    bundle, = Path("dist").glob("arcforge-[0-9]*-aarch64-pc-windows-msvc.zip")
    with zipfile.ZipFile(bundle) as package:
        for name in (NATIVE, X64, "afc.exe", "arcforge.exe"):
            path, = [p for p in package.namelist() if p.endswith("/" + name)]
            data = package.read(path)
            require(pe(data) == (0x8664 if name == X64 else 0xAA64, 2 if name == "arcforge.exe" else 3),
                    f"Wrong machine or subsystem for {name}")
            (Path("tools") / name).write_bytes(data)
    fixture(Path("input"))
    original = tree(Path("input"))
    cli = Path("tools/afc.exe").resolve()

    def produce(name, selector, stub, arch):
        command = [cli, "create", "--format", "7z", selector, "--solid", "--json", "--", name,
                   f"input/{ROOT}"]
        result = json.loads(subprocess.check_output(command))
        report = result["data"]["report"]["self_extracting"]
        program = (Path("tools") / stub).read_bytes()
        archive = Path(name).read_bytes()
        require(report["program"] == stub and report["architecture"] == arch, report)
        require(report["program_sha256"] == digest(program), report)
        require(report["archive_offset"] == report["program_bytes"] == len(program), report)
        require(archive.startswith(program + b"7z\xbc\xaf\x27\x1c"), "Wrong prefix or offset")
        return archive

    produce("Arm.exe", "--self-extracting", NATIVE, "aarch64")
    archive = produce(FILE, "--self-extracting=x64", X64, "x86_64")
    require(tree(Path("input")) == original, "Source tree changed")
    print(f"Native GUI and CLI, both programs, prefix and offset checked. Bytes {len(archive)}")
    if os.getenv("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print("digest=" + digest(archive), file=output)
    verify(digest(archive))


def verify(expected):
    path = Path(FILE).resolve()
    data = path.read_bytes()
    require(digest(data) == expected, "The generated archive changed in transit")
    require(pe(data) == (0x8664, 3), "Expected an x64 console program")
    require(not Path("out").exists() and not Path("independent").exists(), "Use a fresh directory")
    fixture(Path("reference"))
    program = Path(os.environ["ProgramFiles"]) / "7-Zip" / "7z.exe"
    subprocess.run([program, "t", path], check=True, timeout=60)
    subprocess.run([program, "x", "-oindependent", "-y", path], check=True, timeout=60)
    subprocess.run([path, "-y", "-o", "out"], check=True, timeout=60)
    expected_tree = tree(Path("reference"))
    require(tree(Path("independent")) == expected_tree == tree(Path("out") / path.stem),
            "The extracted tree does not match the reference")
    require(digest(path.read_bytes()) == expected, "The program changed its own bytes")
    print(f"{platform.version()} {platform.machine()} {expected} {len(expected_tree)} paths verified")


if __name__ == "__main__":
    if sys.argv[1:] == ["create"]:
        Path("tools").mkdir()
        create()
    elif len(sys.argv) == 3 and sys.argv[1] == "verify":
        verify(sys.argv[2])
    else:
        raise SystemExit("use create or verify <expected digest>")
