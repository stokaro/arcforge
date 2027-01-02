#!/usr/bin/env python3
"""Seal the signed macOS packages before a workflow uploads them.

The repository is public, so everybody with a GitHub account can download the
artifacts of its workflow runs. The signed macOS packages are the paid full
edition (docs/decisions/macos-distribution.md). `seal` packs them into one
encrypted file, `open` restores them in a later job of the run.

The key comes from APPLE_CERTIFICATE_BASE64, the signing identity that every
job of a signed run has already, so there is no other secret to keep. Whoever
holds that identity can open the file:

    APPLE_CERTIFICATE_BASE64="$(base64 < identity.p12)" \\
        python3 scripts/sealed_artifact.py open --directory out FILE

The file is a magic line, what `openssl enc` wrote, and an HMAC-SHA256 of both.
"""

import argparse
import base64
import binascii
import hashlib
import hmac
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

SECRET = "APPLE_CERTIFICATE_BASE64"
MAGIC = b"arcforge-sealed-artifact-1\n"
TAG = hashlib.sha256().digest_size
BLOCK = 1 << 20
# A PKCS#12 identity has a private key and is never this short.
SHORTEST_IDENTITY = 512


def keys(environment):
    """The encryption passphrase and the HMAC key."""
    try:
        identity = base64.b64decode("".join(environment.get(SECRET, "").split()), validate=True)
    except binascii.Error as error:
        raise ValueError(f"{SECRET} is not Base64") from error
    if len(identity) < SHORTEST_IDENTITY:
        raise ValueError(f"{SECRET} holds no signing identity")

    def derive(purpose):
        return hmac.new(identity, b"arcforge sealed artifact 1: " + purpose, hashlib.sha256)

    return derive(b"encryption").hexdigest(), derive(b"authentication").digest()


def cipher(direction, passphrase, source, target):
    command = ["openssl", "enc", direction, "-aes-256-ctr", "-pbkdf2", "-iter", "10000", "-md", "sha256",
               "-salt", "-pass", "env:ARCFORGE_SEAL"]
    environment = {**os.environ, "ARCFORGE_SEAL": passphrase}
    environment.pop(SECRET, None)
    subprocess.run(command, stdin=source, stdout=target, env=environment, check=True)


def authenticate(file, length, key):
    digest = hmac.new(key, digestmod=hashlib.sha256)
    while length:
        block = file.read(min(BLOCK, length))
        if not block:
            raise ValueError("the sealed file is cut short")
        digest.update(block)
        length -= len(block)
    return digest.digest()


def seal(paths, output, environment=os.environ):
    passphrase, key = keys(environment)
    names = [path.name for path in paths]
    if not paths or len(set(names)) != len(names):
        raise ValueError("name at least one file, and each name once")
    for path in paths:
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"not a regular file: {path}")
    if output.exists():
        raise ValueError(f"already exists: {output}")
    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".seal-") as work:
        packed = Path(work, "packed")
        with tarfile.open(packed, "w", format=tarfile.PAX_FORMAT) as archive:
            for path in paths:
                archive.add(path, arcname=path.name, recursive=False)
        sealed = Path(work, "sealed")
        with open(sealed, "w+b") as file:
            file.write(MAGIC)
            file.flush()
            with open(packed, "rb") as source:
                cipher("-e", passphrase, source, file)
            length = file.seek(0, os.SEEK_END)
            file.seek(0)
            tag = authenticate(file, length, key)
            file.seek(0, os.SEEK_END)
            file.write(tag)
        os.replace(sealed, output)


def unseal(path, directory, environment=os.environ):
    passphrase, key = keys(environment)
    directory.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=directory, prefix=".open-") as work:
        packed = Path(work, "packed")
        with open(path, "rb") as file:
            length = file.seek(0, os.SEEK_END) - TAG
            file.seek(0)
            if length <= len(MAGIC) or file.read(len(MAGIC)) != MAGIC:
                raise ValueError(f"not a sealed artifact: {path}")
            file.seek(0)
            expected = authenticate(file, length, key)
            if not hmac.compare_digest(expected, file.read(TAG)):
                raise ValueError(f"another identity sealed {path}, or it was changed")
            body = Path(work, "body")
            with open(body, "wb") as target:
                file.seek(len(MAGIC))
                left = length - len(MAGIC)
                while left:
                    block = file.read(min(BLOCK, left))
                    target.write(block)
                    left -= len(block)
        with open(body, "rb") as source, open(packed, "wb") as target:
            cipher("-d", passphrase, source, target)
        body.unlink()
        names = []
        with tarfile.open(packed, "r:") as archive:
            members = archive.getmembers()
            for member in members:
                if not member.isfile() or Path(member.name).name != member.name or member.name in ("", ".", ".."):
                    raise ValueError(f"unexpected entry {member.name!r}")
                if (directory / member.name).exists():
                    raise ValueError(f"already exists: {directory / member.name}")
            for member in members:
                with archive.extractfile(member) as source, open(directory / member.name, "xb") as target:
                    shutil.copyfileobj(source, target, BLOCK)
                names.append(member.name)
    return names


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("seal", help="encrypt files into one")
    one.add_argument("--output", type=Path, required=True)
    one.add_argument("files", type=Path, nargs="+")
    two = commands.add_parser("open", help="restore the files of sealed artifacts")
    two.add_argument("--directory", type=Path, required=True)
    two.add_argument("files", type=Path, nargs="+")
    arguments = parser.parse_args()
    try:
        if arguments.command == "seal":
            seal(arguments.files, arguments.output)
            print(f"Sealed {len(arguments.files)} files as {arguments.output.name}")
        else:
            for file in arguments.files:
                for name in unseal(file, arguments.directory):
                    print(f"Opened {name}")
    except (OSError, ValueError, tarfile.TarError, subprocess.CalledProcessError) as error:
        sys.exit(f"sealed_artifact: {error}")


if __name__ == "__main__":
    main()
