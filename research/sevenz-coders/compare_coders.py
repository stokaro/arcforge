#!/usr/bin/env python3
"""Compare what ArcForge reads from random 7z archives with what was put in.

Makes files of text, code, noise and zeros, packs them with 7-Zip in a random way
(method, filters, one block or several, with a password or not) and extracts them
with afc. All files have to be there, equal, with exit code 0. Then one file is
deleted with afc, and 7-Zip has to find the result good. At last a byte of the
archive is changed. afc then has to end by itself, with an exit code of its own,
and without a file that is reported as good and is not.

    python3 -I research/sevenz-coders/compare_coders.py AFC PROGRAMS [COUNT] [SEED]

PROGRAMS is a folder with programs for x86. Parts of them go into the archives.
"""

import collections
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import zlib

BRANCHES = ["BCJ", "ARM", "ARMT", "ARM64", "PPC", "SPARC", "IA64", "RISCV"]
METHODS = ["LZMA", "LZMA2", "PPMd", "Deflate", "Deflate64", "BZip2", "Copy"]


def method(chance):
    name = chance.choice(METHODS)
    if name == "PPMd":
        return f"PPMd:o={chance.randint(2, 32)}:mem={chance.randint(16, 24)}"
    if name.startswith("LZMA"):
        return f"{name}:d={chance.randint(12, 22)}"
    return name


def coders(chance):
    """The options of 7-Zip for a random way to pack."""
    kind = chance.random()
    if kind < 0.15:
        return ["-mx=9", "-mf=BCJ2"]
    if kind < 0.45:
        methods = ["BCJ2" + chance.choice(["", ":d=16k", ":d=1m"])] + [method(chance) for _ in range(3)]
        return [f"-m{at}={name}" for at, name in enumerate(methods)] + [f"-mb0s{at}:{at + 1}" for at in range(3)]
    chain = []
    for _ in range(chance.choice([0, 0, 1, 1, 2, 3])):
        start = 4096 * chance.randint(1, 5000)
        chain.append(chance.choice(BRANCHES + [f"ARM64:{start}", f"RISCV:{start}", "Swap2", "Swap4",
                                               f"Delta:{chance.randint(1, 256)}"]))
    # 7-Zip takes a second method over the first one as well.
    chain += [method(chance) for _ in range(chance.choice([1, 1, 1, 2]))]
    return [f"-m{at}={name}" for at, name in enumerate(chain)]


def data(chance, programs):
    size = chance.choice([0, 1, 2, 3, 4, 5, 15, 16, 17, chance.randint(0, 5000), chance.randint(0, 300_000)])
    kind = chance.random()
    if kind < 0.55:
        with open(chance.choice(programs), "rb") as file:
            whole = file.read()
        at = chance.randint(0, max(0, len(whole) - size))
        return whole[at:at + size]
    if kind < 0.7:
        return chance.randbytes(size)
    if kind < 0.8:
        return bytes(size)
    words = [chance.randbytes(chance.randint(1, 8)).hex().encode() for _ in range(40)]
    return b" ".join(chance.choice(words) for _ in range(size // 6))[:size]


def run(command, folder):
    # The password for the archives that have one.
    return subprocess.run(command, cwd=folder, input=b"seven\n", stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=120, check=False)


def extracted(folder, names):
    found = {}
    for name in names:
        path = os.path.join(folder, name)
        if os.path.exists(path):
            with open(path, "rb") as file:
                found[name] = file.read()
    return found


def one(chance, afc, programs, count):
    folder = tempfile.mkdtemp(prefix="sevenz-")
    source = os.path.join(folder, "source")
    os.mkdir(source)
    files = {}
    for number in range(chance.randint(1, 6)):
        files[f"f{number}"] = data(chance, programs)
        with open(os.path.join(source, f"f{number}"), "wb") as file:
            file.write(files[f"f{number}"])
    options = coders(chance)
    if chance.random() < 0.4:
        options.append("-ms=off")
    password = []
    if chance.random() < 0.2:
        options.append("-pseven")
        password = ["--password-stdin"]
        if chance.random() < 0.4:
            options.append("-mhe=on")
    archive = os.path.join(folder, "a.7z")
    made = run(["7z", "a", *options, archive, *files], source)
    if made.returncode != 0:
        count["not made by 7-Zip"] += 1
        shutil.rmtree(folder)
        return None
    what = " ".join(options)
    out = os.path.join(folder, "out")
    done = run([afc, "extract", *password, "--output", out, "--", archive], folder)
    if done.returncode != 0 or extracted(out, files) != files:
        return f"{what}: exit {done.returncode}, {folder}\n{done.stderr.decode()}"
    count["read"] += 1

    if len(files) > 1 and not password:
        saved = os.path.join(folder, "saved.7z")
        done = run([afc, "delete", "--include", "f1", "--output", saved, "--", archive], folder)
        if done.returncode != 0:
            return f"{what}: delete, exit {done.returncode}, {folder}\n{done.stderr.decode()}"
        again = os.path.join(folder, "again")
        done = run(["7z", "x", f"-o{again}", saved], folder)
        left = {name: held for name, held in files.items() if name != "f1"}
        if done.returncode != 0 or extracted(again, files) != left:
            return f"{what}: 7-Zip does not read what is left, {folder}\n{done.stdout.decode()}"
        count["saved"] += 1

    with open(archive, "rb") as file:
        whole = bytearray(file.read())
    for number in range(3):
        changed = bytearray(whole)
        at = chance.randrange(32, len(changed))
        changed[at] ^= 1 << chance.randrange(8)
        start = 32 + int.from_bytes(changed[12:20], "little")
        if at >= start and chance.random() < 0.7:
            changed[28:32] = zlib.crc32(changed[start:]).to_bytes(4, "little")
            changed[8:12] = zlib.crc32(changed[12:32]).to_bytes(4, "little")
        broken = os.path.join(folder, f"broken{number}.7z")
        with open(broken, "wb") as file:
            file.write(changed)
        out = os.path.join(folder, f"broken{number}")
        try:
            done = run([afc, "extract", *password, "--json", "--output", out, "--", broken], folder)
        except subprocess.TimeoutExpired:
            return f"{what}: no end with byte {at} changed, {broken}"
        if done.returncode < 0 or done.returncode == 101 or b"panicked" in done.stderr:
            return f"{what}: exit {done.returncode} with byte {at} changed, {broken}\n{done.stderr.decode()}"
        if done.returncode == 0 and at < start and extracted(out, files) != files:
            return f"{what}: other data and exit 0 with byte {at} changed, {broken}"
        try:
            json.loads(done.stdout or done.stderr)
        except ValueError:
            return f"{what}: no report with byte {at} changed, {broken}\n{done.stderr.decode()}"
        count["damaged, exit " + str(done.returncode)] += 1
    shutil.rmtree(folder)
    return None


def main():
    afc, folder = map(os.path.abspath, sys.argv[1:3])
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 200
    seed = int(sys.argv[4]) if len(sys.argv) > 4 else 1112
    os.environ["LC_ALL"] = "C.UTF-8"
    programs = sorted(os.path.join(at, name) for at, _, names in os.walk(folder) for name in names)
    count = collections.Counter()
    bad = 0
    for number in range(rounds):
        problem = one(random.Random(seed + number), afc, programs, count)
        if problem:
            bad += 1
            print(f"{seed + number}: {problem}")
    for what, times in sorted(count.items()):
        print(f"{times:6} {what}")
    print(f"{bad:6} wrong")
    sys.exit(bad > 0)


if __name__ == "__main__":
    main()
