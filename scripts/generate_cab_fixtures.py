#!/usr/bin/env python3
"""Generate the cabinet reference corpus (#86) and the Quantum corpus (#828).

Every cabinet is written by a cabinet tool and read back by others; ArcForge
is never used. Windows writes the most of them, gcab and lcab the rest:

    python3 -I generate_cab_fixtures.py inputs IN
    # Windows: generate_cab_fixtures.ps1 IN OUT, in a throwaway container
    python3 -I generate_cab_fixtures.py debian IN OUT > debian.part
    python3 -I generate_cab_fixtures.py join debian.part > tests/fixtures/cab-corpus.txt

No current tool writes Quantum, so the test encoder of arcforge-quantum
writes those cabinets, with the files it encoded listed in OUT/expected.txt.
The same three readers must give exactly those files:

    cargo run -p arcforge-quantum --example quantum_cabinets -- OUT
    # Windows: generate_cab_fixtures.ps1 -ExpandOnly OUT OUT
    python3 -I generate_cab_fixtures.py quantum OUT > tests/fixtures/cab-quantum-corpus.txt

The debian stage runs in a Debian container with gcab, lcab, cabextract and
7-Zip; docs/cab.md says where lcab comes from. It writes the gcab and lcab
cabinets into OUT, extracts every cabinet there with cabextract and with
7-Zip, and compares both with what expand.exe extracted on Windows
(OUT/expand.txt). A cabinet the three do not agree on fails the run. Lines
of a part:

    # tool <name>: <version line>
    # expect <fixture> <size> <sha256> <json path>
    # refused <fixture> <tool>: <what the tool said>
    <fixture> <hex>

`expect` lines are the files cabextract lists, in the cabinet's order, with
the SHA-256 of the data `cabextract -p` gives each. 7-Zip must give the same
data, and the files cabextract, 7-Zip and expand.exe write must agree where
a path has one file; expand.exe does not read sets. A set is one fixture per
cabinet; its expect lines name the first one.
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile

README = "".join(
    f"Line {number:03} of a text that compresses well in every codec.\r\n" for number in range(100)
).encode()
RANDOM = b"".join(hashlib.sha256(b"arcforge cabinet %d" % index).digest() for index in range(375))
INPUTS = {
    "hello.txt": b"Hello from a cabinet.\r\n",
    "docs/readme.txt": README,
    "empty.txt": b"",
    "data/zeros.bin": bytes(40_000),
    "data/random.bin": RANDOM,
    "other/same.txt": b"The second file named same.txt.\r\n",
    "unicode/Привет – naïve.txt": "Привет из кабинета.\r\n".encode(),
}

tools = []
rows = []
expected = []
refused = []


def run(command, cwd=None):
    result = subprocess.run(
        command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, cwd=cwd, check=False
    )
    return result.returncode, result.stdout.decode(errors="replace")


def tool(name, command):
    _, output = run(command)
    lines = [line for line in output.strip().splitlines() if line.strip()]
    tools.append(f"# tool {name}: {lines[0] if lines else 'unknown'}")


def inputs(root):
    for path, data in INPUTS.items():
        full = os.path.join(root, *path.split("/"))
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as handle:
            handle.write(data)


def tree(root):
    """Every file below root: its path, size and SHA-256."""
    found = {}
    for top, _, files in os.walk(root):
        for name in files:
            full = os.path.join(top, name)
            with open(full, "rb") as handle:
                data = handle.read()
            path = os.path.relpath(full, root).replace(os.sep, "/")
            found[path] = (len(data), hashlib.sha256(data).hexdigest())
    return found


def first_cabinets(out):
    """The cabinets to extract: every one but the later cabinets of a set."""
    names = sorted(name for name in os.listdir(out) if name.endswith((".cab", ".tx_")))
    return [name for name in names if not any(f"-set{n}.cab" in name for n in range(2, 10))]


def expand_report(out):
    """What expand.exe extracted, by cabinet."""
    found = {}
    with open(os.path.join(out, "expand.txt"), encoding="utf-8-sig") as handle:
        for line in handle:
            if line.strip():
                cabinet, sha, size, name = line.rstrip("\r\n").split(" ", 3)
                found.setdefault(cabinet, {})[name] = (int(size), sha)
    return found


def cabextract_entries(cabinet):
    """The files cabextract lists, in the cabinet's order, with their data:
    what `cabextract -p` writes is every file's data, one after another."""
    code, output = run(["cabextract", "-l", cabinet])
    if code:
        return None, output
    entries = []
    rows = False
    for line in output.splitlines():
        if line.startswith("-----------+"):
            rows = True
        elif rows and not line.strip():
            break
        elif rows:
            size, _, name = line.split(" | ", 2)
            entries.append((int(size), name))
    data = subprocess.run(["cabextract", "-p", cabinet], stdout=subprocess.PIPE, check=True).stdout
    if len(data) != sum(size for size, _ in entries):
        sys.exit(f"cabextract -p wrote {len(data)} bytes for {cabinet}, not what it lists")
    found = []
    at = 0
    for size, name in entries:
        found.append((size, hashlib.sha256(data[at : at + size]).hexdigest(), name))
        at += size
    return found, data


def reader_tools(out):
    tool("cabextract", ["cabextract", "--version"])
    tool("7-Zip", ["sh", "-c", "7z | head -2 | tail -1"])
    with open(os.path.join(out, "tools.txt"), encoding="utf-8-sig") as handle:
        for line in handle:
            if line.startswith(("os ", "makecab.exe", "expand.exe", "sign ")):
                tools.append(f"# tool windows {line.strip()}")


def compare(out, work, windows, wanted_by=None):
    """Read every cabinet in out with cabextract and 7-Zip, compare both and
    what expand.exe wrote, and with wanted_by[cabinet] when given: the size,
    SHA-256 and path of each file, in order."""
    for name in sorted(os.listdir(out)):
        if name.endswith((".cab", ".tx_")):
            with open(os.path.join(out, name), "rb") as handle:
                rows.append(f"{name} {handle.read().hex()}")
    for cabinet in first_cabinets(out):
        path = os.path.join(out, cabinet)
        found, data = cabextract_entries(path)
        if found is None:
            if wanted_by is not None:
                sys.exit(f"cabextract refused {cabinet}: {data}")
            refused.append(f"# refused {cabinet} cabextract: {data.strip().splitlines()[-1]}")
            continue
        if wanted_by is not None and found != wanted_by.get(cabinet):
            sys.exit(f"cabextract and the encoder disagree on {cabinet}: {found} {wanted_by.get(cabinet)}")
        by_7zip = subprocess.run(["7z", "x", "-so", path], stdout=subprocess.PIPE, check=False)
        if by_7zip.returncode or by_7zip.stdout != data:
            sys.exit(f"7-Zip and cabextract disagree on the data of {cabinet}")
        # The trees the tools write: paths with one file only, since tools
        # differ on which file of one name they keep.
        names = [name for _, _, name in found]
        unique = {name for name in names if names.count(name) == 1}
        trees = {}
        for reader, command in (
            ("cabextract", ["cabextract", "-q", "-d", "{}", path]),
            ("7-Zip", ["7z", "x", "-y", "-o{}", path]),
        ):
            target = os.path.join(work, reader, cabinet)
            os.makedirs(target)
            code, output = run([part.replace("{}", target) for part in command])
            if code:
                sys.exit(f"{reader} refused {cabinet}: {output}")
            trees[reader] = {name: facts for name, facts in tree(target).items() if name in unique}
        if cabinet in windows and "-set" not in cabinet:
            # expand.exe names the file of a one-file cabinet after the
            # cabinet. It does not read a set, though it writes the files
            # complete in the first cabinet before it stops.
            written = windows[cabinet]
            if len(found) == 1 and list(written) == [cabinet]:
                written = {found[0][2]: written[cabinet]}
            trees["expand.exe"] = {name: facts for name, facts in written.items() if name in unique}
        elif wanted_by is not None and "-set" not in cabinet:
            sys.exit(f"expand.exe did not extract {cabinet}")
        wanted = {name: (size, sha) for size, sha, name in found if name in unique}
        for reader, written in trees.items():
            if written != wanted:
                sys.exit(f"{reader} and cabextract disagree on {cabinet}: {written} {wanted}")
        for size, sha, name in found:
            expected.append(f"# expect {cabinet} {size} {sha} {json.dumps(name, ensure_ascii=False)}")


def debian(source, out):
    tool("gcab", ["gcab", "--version"])
    tool("lcab", ["dpkg-query", "-W", "-f", "lcab ${Version}", "lcab"])
    reader_tools(out)
    work = tempfile.mkdtemp()
    # gcab and lcab store the names they are given, so they run in the
    # input folder.
    names = ["hello.txt", "docs/readme.txt", "empty.txt", "unicode/Привет – naïve.txt"]
    for command in (
        ["gcab", "-c", "-z", os.path.join(out, "gcab-mszip.cab"), *names, "data/zeros.bin"],
        ["gcab", "-c", os.path.join(out, "gcab-none.cab"), *names],
        ["lcab", "-q", "docs/readme.txt", "data/random.bin", "hello.txt", os.path.join(out, "lcab.cab")],
    ):
        code, output = run(command, cwd=source)
        if code:
            sys.exit(f"{command[0]}: {output}")
    compare(out, work, expand_report(out))
    shutil.rmtree(work)
    for line in tools + refused + expected + rows:
        print(line)


def quantum(out):
    """The Quantum corpus: the encoder's cabinets in out, which cabextract,
    7-Zip and expand.exe must each read as exactly the files it encoded."""
    reader_tools(out)
    wanted_by = {}
    with open(os.path.join(out, "expected.txt"), encoding="utf-8") as handle:
        for line in handle:
            cabinet, size, sha, name = line.rstrip("\n").split(" ", 3)
            wanted_by.setdefault(cabinet, []).append((int(size), sha, json.loads(name)))
    work = tempfile.mkdtemp()
    compare(out, work, expand_report(out), wanted_by)
    shutil.rmtree(work)
    print("# Quantum cabinet corpus (#828).")
    print("# Written by the test encoder of arcforge-quantum and read by the tools below;")
    print("# regenerate with scripts/generate_cab_fixtures.py; see docs/cab.md.")
    for line in tools + expected + rows:
        print(line)


def join(parts):
    print("# Cabinet reference corpus (#86).")
    print("# Regenerate with scripts/generate_cab_fixtures.py; see docs/cab.md.")
    for part in parts:
        with open(part, encoding="utf-8") as handle:
            sys.stdout.write(handle.read())


def main():
    stage = sys.argv[1] if len(sys.argv) > 1 else ""
    if stage == "inputs" and len(sys.argv) == 3:
        inputs(sys.argv[2])
    elif stage == "debian" and len(sys.argv) == 4:
        debian(sys.argv[2], sys.argv[3])
    elif stage == "join":
        join(sys.argv[2:])
    elif stage == "quantum" and len(sys.argv) == 3:
        quantum(sys.argv[2])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
