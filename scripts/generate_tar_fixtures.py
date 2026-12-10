#!/usr/bin/env python3
"""Generate the independent TAR reference corpus for packaged checks (#43).

The packaged CLI must read TARs that other programs wrote. This script makes
one small tree and archives it with GNU tar (GNU and USTAR layouts) and
bsdtar (PAX layout), and compresses one GNU TAR with XZ Utils. ArcForge's
own TAR writer is never used. The manifest goes to standard output:

    # tool <name>: <version line>
    # member <kind> <size> <sha256> <path>
    <fixture> <format> <hex>

<format> is the format record id the CLI must report for the fixture. Every
fixture holds exactly the members listed in the header. `cargo xtask
verify-package` reads the committed tests/fixtures/tar-reference-corpus.txt;
this script only regenerates it. Run it where GNU tar is `gtar` or `tar`,
bsdtar is `bsdtar` and XZ Utils is `xz` (macOS with Homebrew's gnu-tar and
xz, or Debian with tar, libarchive-tools and xz-utils).
"""

import hashlib
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = "ArcForge TAR"
LONG_DIRECTORY = "a-folder-name-that-makes-this-path-longer-than-one-hundred-bytes"
FIXED_TIME = 1_700_000_000

FILES = {
    "README.txt": b"ArcForge TAR reference fixture\nMade by GNU tar and bsdtar, never by ArcForge.\n",
    "Empty.txt": b"",
    "Привет.txt": "Привет из TAR.\n".encode(),
    f"deep/{LONG_DIRECTORY}/file-in-a-long-path.txt": b"A path longer than the 100-byte name field.\n",
}
DIRECTORIES = ["", "deep", f"deep/{LONG_DIRECTORY}"]


def first_line(command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True)
    return result.stdout.decode(errors="replace").strip().splitlines()[0]


def gnu_tar():
    for name in ("gtar", "tar"):
        path = shutil.which(name)
        if path and "GNU tar" in first_line([path, "--version"]):
            return path
    sys.exit("GNU tar is required as gtar or tar")


def build_tree(work):
    for directory in DIRECTORIES:
        os.makedirs(os.path.join(work, ROOT, directory), exist_ok=True)
    for name, data in FILES.items():
        with open(os.path.join(work, ROOT, name), "wb") as handle:
            handle.write(data)
    for top, directories, files in os.walk(os.path.join(work, ROOT)):
        for name in files:
            path = os.path.join(top, name)
            os.chmod(path, 0o644)
            os.utime(path, (FIXED_TIME, FIXED_TIME))
        os.chmod(top, 0o755)
    # Directory times last, after their contents were written.
    for top, _, _ in sorted(os.walk(os.path.join(work, ROOT)), reverse=True):
        os.utime(top, (FIXED_TIME, FIXED_TIME))


def main():
    gtar = gnu_tar()
    bsdtar = shutil.which("bsdtar") or sys.exit("bsdtar is required")
    xz = shutil.which("xz") or sys.exit("xz is required")
    work = tempfile.mkdtemp()
    build_tree(work)
    environment = dict(os.environ, COPYFILE_DISABLE="1", LC_ALL="C.UTF-8")
    gnu_options = [
        "--sort=name", f"--mtime=@{FIXED_TIME}", "--owner=0", "--group=0",
        "--numeric-owner", "--blocking-factor=1", "-C", work,
    ]
    fixtures = []
    for fixture, layout, record in (("gnu.tar", "gnu", "tar-gnu"), ("ustar.tar", "ustar", "tar-ustar")):
        output = os.path.join(work, fixture)
        subprocess.run([gtar, f"--format={layout}", *gnu_options, "-cf", output, ROOT],
                       check=True, env=environment)
        fixtures.append((fixture, record, output))
    pax = os.path.join(work, "pax.tar")
    # bsdtar's restricted PAX writes an extended header only where a field
    # needs one, here the long path and the non-ASCII name, and no access
    # or change times.
    subprocess.run(
        [bsdtar, "--format", "paxr", "--no-xattrs",
         "--no-acls", "--no-fflags", "--no-mac-metadata", "--uid", "0", "--gid", "0",
         "--uname", "", "--gname", "", "-b", "1", "-cf", pax, "-C", work, ROOT],
        check=True, env=environment,
    )
    fixtures.append(("pax.tar", "tar-pax", pax))
    compressed = os.path.join(work, "gnu.tar.xz")
    with open(compressed, "wb") as handle:
        subprocess.run([xz, "-6", "-T1", "-c", fixtures[0][2]], stdout=handle, check=True)
    fixtures.append(("gnu.tar.xz", "tar-gnu", compressed))

    print("# Independent TAR reference corpus for the packaged checks (#43).")
    print("# Regenerate with scripts/generate_tar_fixtures.py; see docs/release.md.")
    print(f"# tool gnu-tar: {first_line([gtar, '--version'])}")
    print(f"# tool bsdtar: {first_line([bsdtar, '--version'])}")
    print(f"# tool xz: {first_line([xz, '--version'])}")
    for directory in DIRECTORIES:
        print(f"# member directory 0 - {'/'.join(filter(None, [ROOT, directory]))}")
    for name, data in sorted(FILES.items()):
        print(f"# member file {len(data)} {hashlib.sha256(data).hexdigest()} {ROOT}/{name}")
    for fixture, record, path in fixtures:
        with open(path, "rb") as handle:
            print(f"{fixture} {record} {handle.read().hex()}")
    shutil.rmtree(work)


if __name__ == "__main__":
    main()
