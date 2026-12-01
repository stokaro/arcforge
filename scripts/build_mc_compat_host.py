#!/usr/bin/env python3
"""Build the separate Midnight Commander extfs compatibility host."""

import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import stat
import subprocess
import sys
import tempfile


VERSION = "4.8.33"
RELEASE = f"mc-{VERSION}"
ARCHIVE = f"{RELEASE}.tar.xz"
ARCHIVE_SHA256 = "cae149d42f844e5185d8c81d7db3913a8fa214c65f852200a9d896b468af164c"
ARCHIVE_LIMIT = 3 * 1024 * 1024
UPSTREAM_COMMIT = "e7e21869da5a2651ebccce5274e47fb3e607eba6"
HOST_FILES = Path(__file__).resolve().parents[1] / "integrations/midnight-commander/host"
PATCH = HOST_FILES / f"extfs-{VERSION}.patch"
CONFIGURE = ("--with-screen=slang", "--disable-nls", "--disable-vfs-sftp")


def publish(staged, prefix):
    """Move the entire same-volume tree without replacing an existing name."""
    libc = ctypes.CDLL(None, use_errno=True)
    if sys.platform == "darwin":
        name, at_fdcwd, exclusive = "renameatx_np", -2, 4  # RENAME_EXCL
    else:
        name, at_fdcwd, exclusive = "renameat2", -100, 1  # RENAME_NOREPLACE
    rename = getattr(libc, name, None)
    if rename is None:
        raise OSError(f"{name} is unavailable on this build host")
    rename.argtypes = (
        ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint,
    )
    rename.restype = ctypes.c_int
    if rename(at_fdcwd, os.fsencode(staged), at_fdcwd, os.fsencode(prefix), exclusive) != 0:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), prefix)


def build(archive, prefix, jobs):
    if prefix.exists() or prefix.is_symlink():
        raise FileExistsError(f"choose a new installation prefix: {prefix}")

    with os.fdopen(os.open(archive, os.O_RDONLY | os.O_NONBLOCK), "rb") as source:
        if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
            raise ValueError(f"{archive} is not a regular release file")
        release = source.read(ARCHIVE_LIMIT + 1)
    if len(release) > ARCHIVE_LIMIT or hashlib.sha256(release).hexdigest() != ARCHIVE_SHA256:
        raise ValueError(f"{archive} does not match the pinned {ARCHIVE} digest")
    patch = PATCH.read_bytes()

    with tempfile.TemporaryDirectory(prefix="arcforge-mc-build-", dir="/tmp") as scratch, \
            tempfile.TemporaryDirectory(prefix=".arcforge-mc-install-", dir=prefix.parent) as stage:
        build_root = Path(scratch)
        pinned = build_root / ARCHIVE
        pinned.write_bytes(release)
        subprocess.run(["tar", "-xf", pinned], cwd=build_root, check=True)
        tree = build_root / RELEASE
        subprocess.run(
            ["patch", "--batch", "--fuzz=0", "-p1"], input=patch, cwd=tree, check=True,
        )
        subprocess.run(["./configure", f"--prefix={prefix}", *CONFIGURE], cwd=tree, check=True)
        subprocess.run(["make", "-j", str(jobs)], cwd=tree, check=True)
        subprocess.run(["make", "install", f"DESTDIR={stage}"], cwd=tree, check=True)

        installed = Path(stage) / prefix.relative_to("/")
        host = installed / "bin/mc"
        notice = installed / "share/arcforge-mc-compat"
        notice.mkdir(parents=True)
        (notice / "COPYING").write_bytes((tree / "COPYING").read_bytes())
        (notice / PATCH.name).write_bytes(patch)
        provenance = {
            "upstream_commit": UPSTREAM_COMMIT,
            "upstream_version": VERSION,
            "source": f"https://ftp.osuosl.org/pub/midnightcommander/{ARCHIVE}",
            "source_sha256": ARCHIVE_SHA256,
            "patch_sha256": hashlib.sha256(patch).hexdigest(),
            "host_sha256": hashlib.sha256(host.read_bytes()).hexdigest(),
            "system": platform.system(),
            "architecture": platform.machine(),
            "configure": CONFIGURE,
        }
        (notice / "build.json").write_text(json.dumps(provenance, indent=2) + "\n", encoding="utf-8")
        installed.chmod(0o700)
        publish(installed, prefix)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", required=True, type=Path, help=f"the upstream {ARCHIVE}")
    parser.add_argument("--prefix", required=True, type=Path, help="a new absolute install directory")
    parser.add_argument("--jobs", type=int, default=min(8, os.cpu_count() or 1))
    args = parser.parse_args()
    if platform.system() not in ("Darwin", "Linux"):
        parser.error("this host build supports macOS and Linux")
    if not args.prefix.is_absolute() or args.jobs < 1:
        parser.error("use an absolute prefix and a positive job count")
    try:
        prefix = args.prefix.parent.resolve(strict=True) / args.prefix.name
        build(args.archive, prefix, args.jobs)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Midnight Commander compatibility build failed: {error}", file=sys.stderr)
        return 1
    print(f"Built {prefix / 'bin/mc'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
