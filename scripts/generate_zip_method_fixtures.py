#!/usr/bin/env python3
"""Write the ZIP method and encryption corpus (#77) with programs that are not ArcForge.

    python3 -I scripts/generate_zip_method_fixtures.py OUTPUT.hex

The corpus is tests/fixtures/zip-method-corpus.hex: a set of small ZIP files,
each a name on a line of its own and then its bytes in hexadecimal. A '#' line
is a comment. Salts and ZipCrypto headers are random, so every run writes other
bytes: regenerate the file only to add a case, and then run
scripts/update_conformance_manifest.py.

Needs 7-Zip as 7z, libarchive's bsdtar 3.8 or later, Info-ZIP zip 3.0, CPython
3.14 or later and pyzipper. The committed file was written on Debian in a
container; its first lines name the versions.

The passwords are fixture values, not secrets: 'arcforge-77' everywhere, except
the members whose name says otherwise.
"""

import compression.zstd  # noqa: F401  (CPython 3.14 writes method 93 with it)
import importlib.metadata
import pathlib
import subprocess
import sys
import tempfile
import zipfile

import pyzipper

PASSWORD = "arcforge-77"
OTHER = "another-77"
NON_ASCII = "пароль-77"
STAMP = (2026, 12, 10, 9, 8, 6)


def payload(name):
    """Text that compresses, starts with its own name, and is different in every entry."""
    lines = [f"{name}: ArcForge ZIP method fixture"]
    lines += [f"{number * number % 97} of {number}: the quick brown fox {name}" for number in range(16)]
    return ("\n".join(lines) + "\n").encode()


def run(*command, cwd):
    done = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{command}: {done.stdout}{done.stderr}")


def write(folder, name, data=None):
    (folder / name).write_bytes(payload(name) if data is None else data)


def seven_zip(folder, encryption=None, methods=None, password=PASSWORD):
    """One archive with an entry for each method 7-Zip writes."""
    methods = methods or ["Copy", "Deflate", "Deflate64", "BZip2", "LZMA", "PPMd", "XZ"]
    for method in methods:
        name = f"{method.lower()}.txt"
        write(folder, name)
        switches = [f"-mem={encryption}", f"-p{password}"] if encryption else []
        run("7z", "a", "-tzip", f"-mm={method}", *switches, "out.zip", name, cwd=folder)
    return (folder / "out.zip").read_bytes()


def libarchive(folder, compression, encryption, password=PASSWORD):
    write(folder, f"{compression}.txt")
    options = f"zip:compression={compression}"
    if encryption:
        options += f",zip:encryption={encryption}"
    run(
        "bsdtar", "--passphrase", password, "-cf", "out.zip", "--format", "zip",
        "--options", options, f"{compression}.txt", cwd=folder,
    )
    return (folder / "out.zip").read_bytes()


def cpython(folder):
    with zipfile.ZipFile(folder / "out.zip", "w") as archive:
        for name, method in [
            ("bzip2.txt", zipfile.ZIP_BZIP2),
            ("lzma.txt", zipfile.ZIP_LZMA),
            ("zstd.txt", zipfile.ZIP_ZSTANDARD),
        ]:
            info = zipfile.ZipInfo(name, STAMP)
            info.compress_type = method
            archive.writestr(info, payload(name))
    return (folder / "out.zip").read_bytes()


def winzip_aes(folder, version):
    """AE-1 or AE-2 with each key length, Stored and Deflate, and an empty file."""
    with pyzipper.AESZipFile(folder / "out.zip", "w") as archive:
        archive.setpassword(PASSWORD.encode())
        for bits in (128, 192, 256):
            for label, method in [("stored", zipfile.ZIP_STORED), ("deflate", zipfile.ZIP_DEFLATED)]:
                archive.setencryption(pyzipper.WZ_AES, nbits=bits, force_wz_aes_version=version)
                name = f"{label}-{bits}.txt"
                info = pyzipper.zipfile_aes.AESZipInfo(name, STAMP)
                info.compress_type = method
                archive.writestr(info, payload(name))
        info = pyzipper.zipfile_aes.AESZipInfo("empty.txt", STAMP)
        archive.writestr(info, b"")
    return (folder / "out.zip").read_bytes()


def info_zip(folder, *switches):
    (folder / "Docs").mkdir()
    write(folder, "deflate.txt")
    write(folder, "stored.bin", b"not compressible: \x00\xff\x10")
    write(folder, "Docs/empty.txt", b"")
    run("zip", "-q", "-X", "-r", "-P", PASSWORD, *switches, "out.zip",
        "deflate.txt", "stored.bin", "Docs", cwd=folder)
    return (folder / "out.zip").read_bytes()


def mixed(folder):
    """One plain file, two under the corpus's password and one under another."""
    for name, switches in [
        ("plain.txt", []),
        ("first.txt", ["-mem=AES256", f"-p{PASSWORD}"]),
        ("second.txt", ["-mem=AES256", f"-p{OTHER}"]),
        ("third.txt", ["-mem=ZipCrypto", f"-p{PASSWORD}"]),
    ]:
        write(folder, name)
        run("7z", "a", "-tzip", "-mm=Deflate", *switches, "out.zip", name, cwd=folder)
    return (folder / "out.zip").read_bytes()


def members():
    yield "7zip-plain.zip", lambda folder: seven_zip(folder)
    yield "7zip-zipcrypto.zip", lambda folder: seven_zip(folder, "ZipCrypto")
    yield "7zip-aes256.zip", lambda folder: seven_zip(folder, "AES256")
    yield "7zip-aes192.zip", lambda folder: seven_zip(folder, "AES192", ["Copy", "Deflate"])
    yield "7zip-aes128.zip", lambda folder: seven_zip(folder, "AES128", ["Copy", "Deflate"])
    # 7-Zip refuses to write a ZIP under a password that is not ASCII.
    yield "libarchive-aes256-utf8-password.zip", lambda folder: libarchive(
        folder, "deflate", "aes256", NON_ASCII
    )
    yield "cpython-plain.zip", cpython
    yield "libarchive-zstd.zip", lambda folder: libarchive(folder, "zstd", None)
    yield "libarchive-zstd-zipcrypt.zip", lambda folder: libarchive(folder, "zstd", "zipcrypt")
    yield "libarchive-zstd-aes256.zip", lambda folder: libarchive(folder, "zstd", "aes256")
    yield "libarchive-xz-aes128.zip", lambda folder: libarchive(folder, "xz", "aes128")
    yield "pyzipper-ae1.zip", lambda folder: winzip_aes(folder, 1)
    yield "pyzipper-ae2.zip", lambda folder: winzip_aes(folder, 2)
    yield "infozip-zipcrypto.zip", info_zip
    yield "7zip-mixed-passwords.zip", mixed


def versions():
    first = lambda *command: subprocess.run(command, capture_output=True, text=True).stdout
    seven = next(line for line in first("7z").splitlines() if line.strip())
    info = next(line for line in first("zip", "-v").splitlines() if "This is Zip" in line)
    yield seven.split(" : ")[0].strip()
    yield first("bsdtar", "--version").split(" zlib")[0].strip()
    yield info.split(",")[0].replace("This is", "Info-ZIP").strip()
    yield f"CPython {sys.version.split()[0]} zipfile"
    yield f"pyzipper {importlib.metadata.version('pyzipper')}"


def main():
    output = pathlib.Path(sys.argv[1])
    lines = ["# ZIP methods and encryption (#77), from scripts/generate_zip_method_fixtures.py"]
    lines += [f"# {version}" for version in versions()]
    for name, make in members():
        with tempfile.TemporaryDirectory() as folder:
            data = make(pathlib.Path(folder))
        lines.append(name)
        text = data.hex()
        lines += [text[start : start + 80] for start in range(0, len(text), 80)]
    output.write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
