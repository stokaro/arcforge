#!/usr/bin/env python3
"""Write the archives of tests/fixtures/everyday-corpus.txt.

They are small files that everyday programs write and that ArcForge did not
read: from pipes, with names in UTF-8 without a mark, with links, with data in
front or behind (#1109 to #1115). Each line of the output is

    <name> <zlib data as hexadecimal digits>

Run it on Debian 13 with zip, 7zip, libarchive-tools, tar, python3,
libarchive-zip-perl and a JDK:

    python3 -I scripts/generate_everyday_fixtures.py > tests/fixtures/everyday-corpus.txt
"""

import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

TIME = 1_700_000_000


def version(command):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    lines = [line for line in result.stdout.decode(errors="replace").splitlines() if line.strip()]
    return next((line for line in lines if any(c.isdigit() for c in line)), "").strip()


class Work:
    def __init__(self):
        self.folder = tempfile.mkdtemp()
        self.out = os.path.join(self.folder, "out")
        self.tree = os.path.join(self.folder, "tree")
        os.mkdir(self.out)
        os.mkdir(self.tree)

    def write(self, path, data):
        path = os.path.join(self.tree, path)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as file:
            file.write(data)
        os.chmod(path, 0o644)

    def settle(self):
        """Give everything one time, folders after what is in them."""
        for folder, folders, files in os.walk(self.tree, topdown=False):
            for name in files + folders:
                path = os.path.join(folder, name)
                os.utime(path, (TIME, TIME), follow_symlinks=False)

    def run(self, name, command):
        """Run a shell command in the tree, with the output file as $A."""
        path = os.path.join(self.out, name)
        environment = dict(os.environ, A=path, LC_ALL="C.UTF-8", TZ="UTC", SOURCE_DATE_EPOCH=str(TIME))
        subprocess.run(["bash", "-euc", command], cwd=self.tree, env=environment,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True)
        with open(path, "rb") as file:
            self.emit(name, file.read())

    def emit(self, name, data):
        print(name, zlib.compress(data, 9).hex())


def pipes(work):
    """#1109: what is read from a pipe or a terminal has the type of a pipe."""
    work.run("zip-pipe.zip", "printf 'sql\\n' | zip -q $A -")
    work.run("7z-pipe-unnamed.zip", "printf 'sql\\n' | 7z a -si $A")
    work.run("7z-pipe-unnamed.7z", "printf 'sql\\n' | 7z a -si -t7z $A")
    work.run("7z-pipe.7z", "printf 'sql\\n' | 7z a -sidump.sql $A")
    os.mkfifo(os.path.join(work.tree, "real-pipe"))
    work.settle()
    work.run("bsdtar-real-pipe.7z", "bsdtar --format=7zip -cf $A a.txt real-pipe")
    os.unlink(os.path.join(work.tree, "real-pipe"))


def main():
    print("# Archives of everyday programs, for the tests of #1109 to #1115.")
    print("# Written by scripts/generate_everyday_fixtures.py.")
    for name, command in (
        ("zip", ["zip", "-v"]),
        ("7-Zip", ["7z"]),
        ("bsdtar", ["bsdtar", "--version"]),
        ("GNU tar", ["tar", "--version"]),
        ("Python", ["python3", "--version"]),
    ):
        print(f"# tool {name}: {version(command)}")
    work = Work()
    work.write("a.txt", b"hello\n")
    work.settle()
    pipes(work)
    shutil.rmtree(work.folder)


if __name__ == "__main__":
    main()
