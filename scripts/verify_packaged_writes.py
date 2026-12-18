#!/usr/bin/env python3
"""Read the archives the packaged CLI wrote with independent readers (#43).

`cargo xtask verify-package --conformance-evidence DIR` copies each TAR,
stream, RAR, CAB and WIM archive the unpacked CLI created into DIR and names them in
a request file. This script reads every one with a program that shares no
code with ArcForge's pure-Rust backends and reports each member's kind,
size and SHA-256. It does not judge the result: xtask compares the members
with what the CLI was asked to write.

Readers, in order of preference:
- TAR: CPython's tarfile, after the stream layer below.
- gzip, zlib, bzip2, xz: CPython's gzip, zlib, bz2 and lzma (the C zlib,
  libbzip2 and liblzma).
- lzip: CPython's liblzma as a raw LZMA1 decoder inside the lzip framing,
  checked against the member's CRC32 and sizes.
- Zstandard: CPython 3.14's compression.zstd, Node.js zlib, or the zstd
  program.
- Brotli: Node.js zlib, or the brotli program.
- CAB and WIM: 7-Zip, found as 7zz, 7z or the Windows installation.
- RAR: the official UnRAR named by ARCFORGE_UNRAR, or unrar on PATH when
  the variable is not set.

A reader that is not installed is reported as unavailable with the reason;
xtask refuses that unless the conformance manifest's reader_exceptions says
that the target has no reader for the format.
"""

import argparse
import bz2
import gzip
import hashlib
import io
import json
import lzma
import os
import platform
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import zlib

# The CLI writes a few kilobytes; anything far larger is refused.
LIMIT = 4 * 1024 * 1024
TIMEOUT = 60

# The formats 7-Zip reads here.
SEVEN_ZIP = ("cab", "wim")


class Unavailable(Exception):
    """No reader for this layer is installed here."""


def digest(data):
    return hashlib.sha256(data).hexdigest()


def first_line(command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            stdin=subprocess.DEVNULL, timeout=TIMEOUT)
    lines = result.stdout.decode(errors="replace").strip().splitlines()
    return lines[0] if lines else ""


def bounded(data):
    if len(data) > LIMIT:
        raise ValueError(f"decoded data exceeds {LIMIT} bytes")
    return data


def run_tool(command, data):
    result = subprocess.run(command, input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=TIMEOUT)
    if result.returncode != 0:
        raise ValueError(f"{command[0]} failed: {result.stderr.decode(errors='replace').strip()}")
    return bounded(result.stdout)


# lzip: "LZIP", version 1, the coded dictionary size, raw LZMA1 data, then
# CRC32, data size and member size, little endian. ArcForge writes one
# member. Adapted from scripts/verify_tar_bundle.py on the earlier #43
# branch (commit a5cbdc1f). Framing: https://datatracker.ietf.org/doc/draft-diaz-lzip/
LZIP_HEADER = b"LZIP\x01"
LZIP_TRAILER = struct.Struct("<IQQ")


def lzip_decode(member):
    header = len(LZIP_HEADER) + 1
    if not member.startswith(LZIP_HEADER) or len(member) <= header + LZIP_TRAILER.size:
        raise ValueError("not a version 1 lzip member")
    code = member[len(LZIP_HEADER)]
    base = 1 << (code & 31)
    dictionary = base - (base // 16) * (code >> 5)
    if not 4096 <= dictionary <= 1 << 29:
        raise ValueError("invalid lzip dictionary size")
    crc, size, member_size = LZIP_TRAILER.unpack(member[-LZIP_TRAILER.size:])
    if member_size != len(member) or size > LIMIT:
        raise ValueError("the lzip trailer does not match the member")
    codec = lzma.LZMADecompressor(format=lzma.FORMAT_RAW,
                                  filters=[{"id": lzma.FILTER_LZMA1, "dict_size": dictionary}])
    data = codec.decompress(member[header:-LZIP_TRAILER.size], max_length=LIMIT + 1)
    if len(data) != size or zlib.crc32(data) != crc:
        raise ValueError("the lzip data does not match its trailer")
    return data


NODE_CODEC = """
const fs = require("node:fs");
const zlib = require("node:zlib");
const method = process.argv[1];
if (typeof zlib[method] !== "function") { process.exit(3); }
process.stdout.write(zlib[method](fs.readFileSync(0), { maxOutputLength: Number(process.argv[2]) }));
"""


def node_decode(method, data):
    node = shutil.which("node")
    if not node:
        return None
    result = subprocess.run([node, "-e", NODE_CODEC, method, str(LIMIT + 1)], input=data,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=TIMEOUT)
    if result.returncode == 3:
        return None
    if result.returncode != 0:
        raise ValueError(f"Node.js zlib.{method} failed: {result.stderr.decode(errors='replace').strip()}")
    return f"Node.js zlib {first_line([node, '--version'])}", bounded(result.stdout)


def python_name():
    return f"CPython {platform.python_version()}"


def decode_stream(kind, data):
    """Return (reader description, decoded bytes)."""
    if kind == "gzip":
        return f"{python_name()} gzip (zlib {zlib.ZLIB_RUNTIME_VERSION})", bounded(gzip.decompress(data))
    if kind == "zlib":
        return f"{python_name()} zlib {zlib.ZLIB_RUNTIME_VERSION}", bounded(zlib.decompress(data))
    if kind == "bzip2":
        return f"{python_name()} bz2", bounded(bz2.decompress(data))
    if kind == "xz":
        return f"{python_name()} lzma", bounded(lzma.decompress(data, format=lzma.FORMAT_XZ))
    if kind == "lzip":
        return f"{python_name()} lzma (raw LZMA1 in lzip framing)", lzip_decode(data)
    if kind == "zstd":
        try:
            from compression import zstd  # Python 3.14 and later
        except ImportError:
            zstd = None
        if zstd is not None:
            return f"{python_name()} compression.zstd {zstd.zstd_version}", bounded(zstd.decompress(data))
        decoded = node_decode("zstdDecompressSync", data)
        if decoded:
            return decoded
        tool = shutil.which("zstd")
        if tool:
            return first_line([tool, "-V"]), run_tool([tool, "-d", "-c", "-q"], data)
        raise Unavailable("no Zstandard reader: CPython before 3.14, no Node.js with zstd and no zstd program")
    if kind == "brotli":
        decoded = node_decode("brotliDecompressSync", data)
        if decoded:
            return decoded
        tool = shutil.which("brotli")
        if tool:
            return first_line([tool, "--version"]), run_tool([tool, "-d", "-c"], data)
        raise Unavailable("no Brotli reader: no Node.js and no brotli program")
    raise ValueError(f"unknown stream {kind}")


def tar_members(data):
    members = []
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:", encoding="utf-8") as archive:
        for info in archive:
            name = info.name.rstrip("/")
            if info.isdir():
                members.append({"path": name, "kind": "directory"})
            elif info.isfile():
                payload = archive.extractfile(info).read()
                members.append({"path": name, "kind": "file", "size": len(payload),
                                "sha256": digest(payload)})
            else:
                members.append({"path": name, "kind": "other"})
    return members


def unrar_program():
    named = os.environ.get("ARCFORGE_UNRAR")
    if named:
        # A wrong path is a mistake: another program on PATH must not hide it.
        if not os.path.isfile(named):
            raise ValueError("ARCFORGE_UNRAR names no file")
        return named
    for name in ("unrar", "UnRAR"):
        found = shutil.which(name)
        if found:
            return found
    return None


def rar_members(path):
    unrar = unrar_program()
    if not unrar:
        raise Unavailable("no UnRAR: ARCFORGE_UNRAR is not set and unrar is not on PATH")
    banner = next((line.strip() for line in subprocess.run(
        [unrar], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
        timeout=TIMEOUT).stdout.decode(errors="replace").splitlines() if line.strip()), "UnRAR")
    with tempfile.TemporaryDirectory() as output:
        result = subprocess.run([unrar, "x", "-idq", "-y", "-p-", path, output + os.sep],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                stdin=subprocess.DEVNULL, timeout=TIMEOUT)
        if result.returncode != 0:
            raise ValueError(f"UnRAR exited {result.returncode}: "
                             f"{(result.stdout + result.stderr).decode(errors='replace').strip()}")
        return banner, extracted_members(output)


def extracted_members(output):
    members = []
    for top, directories, files in os.walk(output):
        for name in directories + files:
            full = os.path.join(top, name)
            relative = os.path.relpath(full, output).replace(os.sep, "/")
            if os.path.islink(full):
                members.append({"path": relative, "kind": "other"})
            elif os.path.isdir(full):
                members.append({"path": relative, "kind": "directory"})
            else:
                with open(full, "rb") as handle:
                    payload = bounded(handle.read(LIMIT + 1))
                members.append({"path": relative, "kind": "file", "size": len(payload),
                                "sha256": digest(payload)})
    return members


def seven_zip_members(path):
    seven_zip = shutil.which("7zz") or shutil.which("7z")
    if not seven_zip and os.name == "nt":
        candidate = os.path.join(os.environ.get("ProgramFiles", ""), "7-Zip", "7z.exe")
        if os.path.isfile(candidate):
            seven_zip = candidate
    if not seven_zip:
        raise Unavailable("7-Zip is unavailable")
    version = next((line for line in subprocess.check_output(
        [seven_zip, "i"], stdin=subprocess.DEVNULL, timeout=TIMEOUT
    ).decode(errors="replace").splitlines() if line.startswith("7-Zip")), "7-Zip")
    with tempfile.TemporaryDirectory() as output:
        subprocess.run([seven_zip, "x", "-y", "-o" + output, path],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       stdin=subprocess.DEVNULL, timeout=TIMEOUT, check=True)
        return version, extracted_members(output)


def read(directory, request):
    path = os.path.join(directory, request["file"])
    container, compression = request["container"], request.get("compression")
    if container == "rar":
        return rar_members(path)
    if container in SEVEN_ZIP:
        return seven_zip_members(path)
    with open(path, "rb") as handle:
        data = handle.read(LIMIT + 1)
    bounded(data)
    if compression:
        reader, data = decode_stream(compression, data)
    else:
        reader = None
    if container == "stream":
        return reader, [{"path": request["member"], "kind": "file", "size": len(data),
                         "sha256": digest(data)}]
    if container == "tar":
        tar_reader = f"{python_name()} tarfile"
        return (f"{tar_reader} after {reader}" if reader else tar_reader), tar_members(data)
    raise ValueError(f"unknown container {container}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--directory", required=True)
    parser.add_argument("--request", required=True)
    parser.add_argument("--report", required=True)
    arguments = parser.parse_args()
    with open(arguments.request, encoding="utf-8") as handle:
        requests = json.load(handle)["archives"]
    results = []
    for request in requests:
        result = {"file": request["file"]}
        try:
            reader, members = read(arguments.directory, request)
            version = platform.python_version()
            if request["container"] in SEVEN_ZIP:
                number = re.match(r"7-Zip(?: \([^)]+\))? (\d+(?:\.\d+)+)\b", reader)
                if number is None:
                    raise ValueError(f"unrecognized 7-Zip version banner: {reader!r}")
                version = number.group(1)
            result.update(outcome="read", reader=reader, version=version, members=members)
        except Unavailable as error:
            result.update(outcome="unavailable", reason=str(error))
        except Exception as error:  # the reader's own words are the evidence
            result.update(outcome="failed", reason=f"{type(error).__name__}: {error}")
        results.append(result)
    with open(arguments.report, "x", encoding="utf-8") as handle:
        json.dump({"python": sys.version.split()[0], "platform": platform.platform(),
                   "archives": results}, handle, indent=2, ensure_ascii=False)


if __name__ == "__main__":
    main()
