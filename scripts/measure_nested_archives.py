#!/usr/bin/env python3
"""Measure opening an archive stored inside another with `arcforge-cli --inner` (#331).

The fixtures come from independent writers, never from ArcForge: CPython's
zipfile, tarfile and gzip, Info-ZIP `zip` for a ZipCrypto entry, and the
official `rar` for the RAR cases (skipped when no `rar` is given or on PATH;
CI downloads RAR 7.23, see .github/workflows/ci.yml). The payloads are
deterministic, so two runs build the same bytes apart from the file times
that RAR and Info-ZIP record.

For each measured case the script runs a release `arcforge-cli list --json
FILE --inner ID ...` and records:

- the median wall time of `--runs` runs after one warm-up run,
- the peak resident set, from `/usr/bin/time -l` (macOS) or `-v` (Linux),
- the peak temporary disk seen by polling the run's own TMPDIR, and whether
  anything was left there,
- the bytes the chain read: the smallest `--max-read-bytes` that lets the
  command succeed, found by bisection (skipped for the oversized child).

It then runs the edge cases of #331 (empty, duplicate, corrupt, encrypted
and oversized children, cancellation, the enclosing file changing during
the copy) and records each exit code and error kind.

With `--core` it also runs the ignored core test `measure_nested_chains`
over the same fixtures, which opens each chain through `open_nested`, as
the CLI does, and reports the traversal budget's exact counters (bytes
read, decoded, peak temporary disk and budgeted memory), plus a prototype
that opens a chain of stored ZIP entries through windows of the selected
file instead of private copies.

Usage, from the repository root:

    cargo build --locked --release -p arcforge-cli
    python3 scripts/measure_nested_archives.py \
        --cli target/release/arcforge-cli --rar /path/to/rar --core

`--work DIR` keeps the fixtures and `results.json` there (default: a new
temporary folder, removed afterwards unless `--keep`). The oversized child
writes `--bomb-mib` MiB (default 1024) to the temporary folder twice: once
while the fixture is built and once for the private copy.
"""

import argparse
import gzip
import io
import json
import os
import platform
import random
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import warnings
import zipfile
from pathlib import Path

MIB = 1 << 20
FIXED_TIME = (2026, 12, 5, 12, 0, 0)
PASSWORD = "nested-331"


# Payloads.


def noise(size: int, seed: int) -> bytes:
    """Bytes that do not compress."""
    return random.Random(seed).randbytes(size)


def text(size: int, seed: int) -> bytes:
    """Words from a vocabulary of 1,024, which compress to about a third."""
    rng = random.Random(seed)
    vocabulary = [
        "".join(rng.choice("abcdefghijklmnopqrstuvwxyz") for _ in range(rng.randint(3, 9)))
        for _ in range(1024)
    ]
    out = bytearray()
    while len(out) < size:
        words = rng.choices(vocabulary, k=65536)
        out += (" ".join(words) + "\n").encode()
    return bytes(out[:size])


# Writers.


def write_zip(path: Path, members, compression=zipfile.ZIP_DEFLATED) -> Path:
    """A ZIP of (name, bytes or Path[, method]) members, in order."""
    with zipfile.ZipFile(path, "w") as archive:
        for member in members:
            name, data = member[0], member[1]
            method = member[2] if len(member) > 2 else compression
            info = zipfile.ZipInfo(name, FIXED_TIME)
            info.compress_type = method
            info.external_attr = 0o644 << 16
            if isinstance(data, Path):
                with open(data, "rb") as source, archive.open(info, "w", force_zip64=False) as sink:
                    shutil.copyfileobj(source, sink, MIB)
            else:
                archive.writestr(info, data)
    return path


def write_tar_gz(path: Path, members) -> Path:
    """A PAX TAR in gzip at level 6, with fixed times in both headers."""
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.PAX_FORMAT) as archive:
        for name, data in members:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mtime = 1_764_936_000
            info.mode = 0o644
            archive.addfile(info, io.BytesIO(data))
    path.write_bytes(gzip.compress(buffer.getvalue(), compresslevel=6, mtime=0))
    return path


def write_rar(rar: str, path: Path, files, *extra) -> Path:
    """An archive written by the official rar, members in the order given."""
    subprocess.run(
        [rar, "a", "-idq", "-ep", "-ma5", "-m3", *extra, str(path), *[str(f) for f in files]],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    return path


def stage(folder: Path, name: str, data: bytes) -> Path:
    path = folder / name
    path.write_bytes(data)
    return path


# Fixtures.


def build_fixtures(folder: Path, rar, scale: float, bomb_mib: int):
    """Write every fixture into `folder`; return (measured cases, edge files)."""
    folder.mkdir(parents=True, exist_ok=True)
    inputs = folder / "inputs"
    inputs.mkdir(exist_ok=True)
    size = lambda mib: max(1, int(mib * scale * MIB))  # noqa: E731
    text_bytes = text(size(8), 1)
    noise_bytes = noise(size(8), 2)
    filler = noise(size(32), 3)
    notes = b"notes beside an inner archive\n" * 64
    leaf_members = [("docs/text.txt", text_bytes), ("data/noise.bin", noise_bytes)]

    leaf_zip = write_zip(inputs / "leaf.zip", leaf_members)
    leaf_tgz = write_tar_gz(inputs / "leaf.tar.gz", leaf_members)
    filler_path = stage(inputs, "filler.bin", filler)
    leaf_rar = None
    if rar:
        staged = inputs / "leaf-files"
        staged.mkdir(exist_ok=True)
        files = [stage(staged, "text.txt", text_bytes), stage(staged, "noise.bin", noise_bytes)]
        leaf_rar = write_rar(rar, inputs / "leaf.rar", files)

    stored, deflated = zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED
    cases = []

    def case(name, path, chain, note=""):
        cases.append({"name": name, "file": str(path), "chain": chain, "note": note})

    case(
        "ZIP in ZIP, stored",
        write_zip(folder / "zip-stored.zip", [("filler.bin", filler, stored), ("leaf.zip", leaf_zip, stored)]),
        ["leaf.zip"],
    )
    case(
        "ZIP in ZIP, deflated",
        write_zip(folder / "zip-deflated.zip", [("filler.bin", filler), ("leaf.zip", leaf_zip)]),
        ["leaf.zip"],
    )
    case(
        "TAR.gz in ZIP",
        write_zip(folder / "targz.zip", [("filler.bin", filler), ("leaf.tar.gz", leaf_tgz)]),
        ["leaf.tar.gz"],
    )
    if rar:
        case(
            "RAR in ZIP",
            write_zip(folder / "rar.zip", [("filler.bin", filler), ("leaf.rar", leaf_rar)]),
            ["leaf.rar"],
        )
        case("ZIP in RAR", write_rar(rar, folder / "zip.rar", [filler_path, leaf_zip]), ["leaf.zip"])
        case(
            "ZIP in solid RAR",
            write_rar(rar, folder / "zip-solid.rar", [filler_path, leaf_zip], "-s"),
            ["leaf.zip"],
            "the 32 MiB member before it is decoded and discarded",
        )
    for method, label in ((stored, "stored"), (deflated, "deflated")):
        mid = write_zip(inputs / f"mid-{label}.zip", [("notes.txt", notes), ("leaf.zip", leaf_zip)], method)
        case(
            f"ZIP in ZIP in ZIP, {label}",
            write_zip(folder / f"two-{label}.zip", [("filler.bin", filler), ("mid.zip", mid)], method),
            ["mid.zip", "leaf.zip"],
        )
        mid2 = write_zip(inputs / f"mid2-{label}.zip", [("notes.txt", notes), ("mid.zip", mid)], method)
        case(
            f"ZIP in ZIP in ZIP in ZIP, {label}",
            write_zip(folder / f"three-{label}.zip", [("filler.bin", filler), ("mid2.zip", mid2)], method),
            ["mid2.zip", "mid.zip", "leaf.zip"],
        )
    if rar:
        mixed_mid = write_zip(inputs / "mixed-mid.zip", [("notes.txt", notes), ("leaf.tar.gz", leaf_tgz)])
        case(
            "TAR.gz in ZIP in RAR",
            write_rar(rar, folder / "mixed.rar", [filler_path, mixed_mid]),
            ["mixed-mid.zip", "leaf.tar.gz"],
        )

    # An oversized child: a stored entry of zeros in a ZIP, deflated about
    # a thousand times in the enclosing ZIP.
    big = inputs / "big.zip"
    with zipfile.ZipFile(big, "w") as archive:
        info = zipfile.ZipInfo("zeros.bin", FIXED_TIME)
        info.compress_type = stored
        with archive.open(info, "w", force_zip64=bomb_mib >= 4096) as sink:
            chunk = bytes(MIB)
            for _ in range(bomb_mib):
                sink.write(chunk)
    bomb = write_zip(folder / "bomb.zip", [("big.zip", big)], zipfile.ZIP_DEFLATED)
    big.unlink()
    case(
        "Oversized child",
        bomb,
        ["big.zip"],
        f"{bomb_mib} MiB of zeros in a stored ZIP entry, deflated in the enclosing ZIP",
    )

    edges = build_edge_fixtures(folder / "edge", leaf_zip, notes, rar)
    return cases, edges, bomb


def build_edge_fixtures(folder: Path, leaf_zip: Path, notes: bytes, rar):
    folder.mkdir(exist_ok=True)
    leaf = leaf_zip.read_bytes()
    small = write_zip(folder / "small.zip", [("deep.txt", b"deep data\n")])
    other = write_zip(folder / "other.zip", [("other.txt", b"other data\n")])
    png = b"\x89PNG\r\n\x1a\n" + bytes(1016)
    empty_zip = b"PK\x05\x06" + bytes(18)
    sig_only = b"PK\x03\x04" + noise(4096, 9)
    files = {}

    files["children"] = write_zip(
        folder / "children.zip",
        [
            ("empty.zip", b""),
            ("nothing.zip", empty_zip),
            ("fake.zip", notes),
            ("sig-only.zip", sig_only),
            ("truncated.zip", leaf[: len(leaf) // 2]),
            ("zip-named.txt", small.read_bytes()),
            ("cover.png", png + small.read_bytes()),
            ("folder/", b""),
        ],
    )
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        files["duplicates"] = write_zip(
            folder / "duplicates.zip",
            [("inner.zip", small.read_bytes()), ("inner.zip", other.read_bytes())],
        )

    # A stored inner ZIP whose bytes no longer match the enclosing entry's
    # CRC-32: one byte of the leaf's file data is changed.
    damaged = bytearray(write_zip(folder / "crc.zip", [("leaf.zip", leaf)], zipfile.ZIP_STORED).read_bytes())
    at = damaged.find(b"leaf.zip") + len(b"leaf.zip") + 4096
    damaged[at] ^= 0xFF
    files["crc"] = folder / "crc.zip"
    files["crc"].write_bytes(bytes(damaged))

    # Encryption: the enclosing entry (ZipCrypto, Info-ZIP), the child's
    # own entries (ZipCrypto), and a child whose headers are encrypted (RAR).
    enc = folder / "enc-src"
    enc.mkdir(exist_ok=True)
    shutil.copy(small, enc / "small.zip")
    stage(enc, "secret.txt", b"secret data\n")
    zip_tool = shutil.which("zip")
    if zip_tool:
        subprocess.run(
            [zip_tool, "-q", "-X", "-j", "-0", "-P", PASSWORD, str(folder / "enc-entry.zip"), str(enc / "small.zip")],
            check=True,
        )
        files["enc_entry"] = folder / "enc-entry.zip"
        subprocess.run(
            [zip_tool, "-q", "-X", "-j", "-P", PASSWORD, str(enc / "secret.zip"), str(enc / "secret.txt")],
            check=True,
        )
        files["enc_child"] = write_zip(folder / "enc-child.zip", [("secret.zip", (enc / "secret.zip").read_bytes())])
    if rar:
        write_rar(rar, enc / "secret.rar", [enc / "secret.txt"], f"-hp{PASSWORD}")
        files["enc_headers"] = write_zip(folder / "enc-headers.zip", [("secret.rar", (enc / "secret.rar").read_bytes())])
        files["enc_rar_entry"] = write_rar(rar, folder / "enc-entry.rar", [enc / "small.zip"], f"-p{PASSWORD}")
    files["other"] = other
    return files


# Running the CLI.


class TempWatch:
    """Poll a folder's total file size every millisecond and keep the peak."""

    def __init__(self, folder: Path):
        self.folder = folder
        self.peak = 0
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)

    def _size(self) -> int:
        total = 0
        for root, _, names in os.walk(self.folder):
            for name in names:
                try:
                    total += os.lstat(os.path.join(root, name)).st_size
                except OSError:
                    pass
        return total

    def _run(self):
        while not self._stop.is_set():
            self.peak = max(self.peak, self._size())
            time.sleep(0.001)

    def __enter__(self):
        self._thread.start()
        return self

    def __exit__(self, *_):
        self._stop.set()
        self._thread.join()


def leftovers(folder: Path) -> list:
    return [str(Path(root, name)) for root, _, names in os.walk(folder) for name in names]


class Runner:
    def __init__(self, cli: Path, work: Path):
        self.cli = cli
        self.tmp_root = work / "tmp"
        self.tmp_root.mkdir(parents=True, exist_ok=True)
        time_tool = Path("/usr/bin/time")
        self.time_flag = None
        if time_tool.exists():
            self.time_flag = "-l" if sys.platform == "darwin" else "-v"

    def env(self, tmp: Path) -> dict:
        env = dict(os.environ)
        env.update(TMPDIR=str(tmp), TMP=str(tmp), TEMP=str(tmp))
        return env

    def fresh_tmp(self) -> Path:
        return Path(tempfile.mkdtemp(dir=self.tmp_root))

    def run(self, command, file, args=(), stdin=None, timed=False):
        """Run one command; return (exit code, stdout, stderr, seconds, peak RSS, peak temp, leftovers)."""
        tmp = self.fresh_tmp()
        argv = [str(self.cli), command, *args, "--", str(file)]
        if timed and self.time_flag:
            argv = ["/usr/bin/time", self.time_flag, *argv]
        with TempWatch(tmp) as watch:
            started = time.perf_counter()
            done = subprocess.run(argv, input=stdin, capture_output=True, env=self.env(tmp))
            seconds = time.perf_counter() - started
        left = leftovers(tmp)
        shutil.rmtree(tmp, ignore_errors=True)
        stderr = done.stderr.decode(errors="replace")
        rss = peak_resident(stderr) if timed and self.time_flag else None
        return done.returncode, done.stdout.decode(errors="replace"), stderr, seconds, rss, watch.peak, left

    def listing(self, file, inner=()) -> dict:
        code, out, err, *_ = self.run("list", file, ["--json", *inner_args(inner)])
        if code != 0:
            raise RuntimeError(f"list {file} {inner}: {code} {err}")
        return json.loads(out)


def peak_resident(stderr: str):
    """The peak resident set in bytes from the report of /usr/bin/time."""
    match = re.search(r"^\s*(\d+)\s+maximum resident set size", stderr, re.M)
    if match:
        return int(match.group(1))
    match = re.search(r"Maximum resident set size \(kbytes\): (\d+)", stderr)
    if match:
        return int(match.group(1)) * 1024
    return None


def inner_args(ids) -> list:
    args = []
    for value in ids:
        args += ["--inner", str(value)]
    return args


def entry_id(listing: dict, name: str):
    for entry in listing["data"]["entries"]:
        if entry["name"]["display"] == name:
            return entry["id"]
    raise KeyError(name)


def resolve_chain(runner: Runner, file, chain) -> list:
    ids = []
    for name in chain:
        ids.append(entry_id(runner.listing(file, ids), name))
    return ids


def error_of(stderr: str):
    """The JSON error kind and detail the CLI wrote, or the first line."""
    try:
        value = json.loads(stderr.strip().splitlines()[-1])
        error = value["data"]["error"]
        detail = error.get("detail") or error.get("message") or ""
        if isinstance(detail, dict) and "interpretations" in detail:
            detail = "choose: " + ", ".join(item["id"] for item in detail["interpretations"])
        elif not isinstance(detail, str):
            detail = json.dumps(detail, separators=(",", ":"))
        return error.get("kind"), detail
    except (ValueError, KeyError, IndexError, TypeError, AttributeError):
        lines = stderr.strip().splitlines()
        return None, lines[0] if lines else ""


def smallest_read_limit(runner: Runner, file, ids) -> int:
    """The smallest --max-read-bytes with which the chain lists."""

    def opens(limit: int) -> bool:
        code, *_ = runner.run("list", file, ["--json", "--max-read-bytes", str(limit), *inner_args(ids)])
        return code == 0

    high = MIB
    while not opens(high):
        high *= 2
        if high > 1 << 42:
            raise RuntimeError("no read limit opens the chain")
    low = high // 2 + 1 if high > MIB else 1
    while low < high:
        middle = (low + high) // 2
        if opens(middle):
            high = middle
        else:
            low = middle + 1
    return high


def measure_case(runner: Runner, case: dict, runs: int, bisect: bool) -> dict:
    file = Path(case["file"])
    ids = resolve_chain(runner, file, case["chain"])
    args = ["--json", *inner_args(ids)]
    runner.run("list", file, args)  # warm-up
    samples = []
    for _ in range(runs):
        code, out, err, seconds, rss, peak, left = runner.run("list", file, args, timed=True)
        if code != 0:
            raise RuntimeError(f"{case['name']}: exit {code}: {err}")
        samples.append((seconds, rss, peak, left))
    entries = len(json.loads(out)["data"]["entries"])
    result = {
        "name": case["name"],
        "file_bytes": file.stat().st_size,
        "ids": ids,
        "entries": entries,
        "seconds_median": statistics.median(s[0] for s in samples),
        "seconds_min": min(s[0] for s in samples),
        "seconds_max": max(s[0] for s in samples),
        "peak_rss_bytes": max((s[1] for s in samples if s[1] is not None), default=None),
        "observed_peak_temp_bytes": max(s[2] for s in samples),
        "leftovers": sorted({path for s in samples for path in s[3]}),
    }
    if bisect:
        result["read_bytes"] = smallest_read_limit(runner, file, ids)
    return result


# Edge cases.


def edge_cases(runner: Runner, files: dict, bomb: Path, bomb_ids) -> list:
    results = []

    def record(label, command, file, args=(), stdin=None, note=""):
        code, out, err, seconds, _, peak, left = runner.run(command, file, args, stdin=stdin)
        kind, detail = error_of(err) if code != 0 else (None, "")
        summary = ""
        if code == 0 and out.strip().startswith("{"):
            data = json.loads(out)["data"]
            if "entries" in data:
                summary = f"{len(data['entries'])} entries"
        results.append(
            {
                "case": label,
                "command": " ".join([command, *args]),
                "exit": code,
                "kind": kind,
                "detail": detail[:240],
                "summary": summary,
                "seconds": round(seconds, 3),
                "leftovers": left,
                "note": note,
            }
        )

    children = files["children"]
    listing = runner.listing(children)
    for name in ("empty.zip", "nothing.zip", "fake.zip", "sig-only.zip", "truncated.zip", "zip-named.txt", "cover.png", "folder/"):
        try:
            id_ = entry_id(listing, name)
        except KeyError:
            id_ = entry_id(listing, name.rstrip("/"))
        record(f"child {name}", "list", children, ["--json", "--inner", str(id_)])
    cover = entry_id(listing, "cover.png")
    record("child cover.png, chosen", "list", children, ["--json", "--inner", f"{cover}=zip"])

    duplicates = files["duplicates"]
    listing = runner.listing(duplicates)
    for entry in listing["data"]["entries"]:
        id_ = entry["id"]
        code, out, err, *_ = runner.run("info", duplicates, ["--json", "--inner", str(id_)])
        location = json.loads(out)["data"]["location"]["layers"][-1]["entry"] if code == 0 else None
        nested = runner.listing(duplicates, [id_]) if code == 0 else None
        results.append(
            {
                "case": f"duplicate inner.zip, id {id_}",
                "command": f"info --json --inner {id_}",
                "exit": code,
                "kind": None,
                "detail": "",
                "summary": (
                    f"entry_id {location['entry_id']}, lists "
                    + ", ".join(e["name"]["display"] for e in nested["data"]["entries"])
                )
                if location
                else err[:200],
                "seconds": None,
                "leftovers": [],
                "note": "",
            }
        )

    record("enclosing entry fails its CRC-32", "list", files["crc"], ["--json", "--inner", "0"])
    if "enc_entry" in files:
        record("encrypted enclosing entry, no password", "list", files["enc_entry"], ["--json", "--inner", "0"])
        record(
            "encrypted enclosing entry, password",
            "list",
            files["enc_entry"],
            ["--json", "--password-stdin", "--inner", "0"],
            stdin=f"{PASSWORD}\n".encode(),
        )
        record(
            "encrypted enclosing entry, wrong password",
            "list",
            files["enc_entry"],
            ["--json", "--password-stdin", "--inner", "0"],
            stdin=b"wrong\n",
        )
        record("child with encrypted entries, list", "list", files["enc_child"], ["--json", "--inner", "0"])
        record(
            "child with encrypted entries, extract",
            "extract",
            files["enc_child"],
            ["--json", "--inner", "0", "--output", str(runner.fresh_tmp() / "out")],
        )
    if "enc_rar_entry" in files:
        rar_entry = files["enc_rar_entry"]
        record("encrypted enclosing RAR entry, no password", "list", rar_entry, ["--json", "--inner", "0"])
        record(
            "encrypted enclosing RAR entry, password",
            "list",
            rar_entry,
            ["--json", "--password-stdin", "--inner", "0"],
            stdin=f"{PASSWORD}\n".encode(),
        )
        record(
            "encrypted enclosing RAR entry, wrong password",
            "list",
            rar_entry,
            ["--json", "--password-stdin", "--inner", "0"],
            stdin=b"wrong\n",
        )
    if "enc_headers" in files:
        record("child with encrypted headers, no password", "list", files["enc_headers"], ["--json", "--inner", "0"])
        record(
            "child with encrypted headers, password",
            "list",
            files["enc_headers"],
            ["--json", "--password-stdin", "--inner", "0"],
            stdin=f"{PASSWORD}\n".encode(),
        )

    bomb_args = ["--json", *inner_args(bomb_ids)]
    record(
        "oversized child, --max-spool-bytes 64 MiB",
        "list",
        bomb,
        ["--max-spool-bytes", str(64 * MIB), *bomb_args],
    )
    results.append(interrupt(runner, bomb, bomb_args, "SIGINT during the copy", signal.SIGINT, None))
    results.append(interrupt(runner, bomb, bomb_args, "SIGTERM during the copy", signal.SIGTERM, None))
    other = files["other"]

    def replace(path: Path):
        staged = path.with_suffix(".new")
        shutil.copy(other, staged)
        os.replace(staged, path)

    def append(path: Path):
        with open(path, "ab") as handle:
            handle.write(b"\0")

    for label, change in (("replaced", replace), ("appended to", append)):
        copy = bomb.with_name(f"bomb-{label.split()[0]}.zip")
        shutil.copy(bomb, copy)
        results.append(interrupt(runner, copy, bomb_args, f"enclosing file {label} during the copy", None, change))
        copy.unlink(missing_ok=True)
    return results


def interrupt(runner: Runner, file: Path, args, label, signum, change) -> dict:
    """Start listing, wait until the private copy has bytes, then send a
    signal or change the enclosing file, and see how the command ends."""
    tmp = runner.fresh_tmp()
    argv = [str(runner.cli), "list", *args, "--", str(file)]
    child = subprocess.Popen(argv, env=runner.env(tmp), stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    deadline = time.monotonic() + 120
    copying = False
    while time.monotonic() < deadline and child.poll() is None:
        if any(os.path.getsize(p) > 32 * MIB for p in leftovers(tmp) if os.path.exists(p)):
            copying = True
            break
        time.sleep(0.002)
    acted = time.perf_counter()
    if copying:
        if signum is not None:
            child.send_signal(signum)
        else:
            change(file)
    out, err = child.communicate()
    latency = time.perf_counter() - acted
    left = leftovers(tmp)
    shutil.rmtree(tmp, ignore_errors=True)
    kind, detail = error_of(err.decode(errors="replace"))
    code = child.returncode
    return {
        "case": label,
        "command": "list " + " ".join(args),
        "exit": code if code >= 0 else f"signal {-code}",
        "kind": kind,
        "detail": detail[:240] if copying else "the copy never started",
        "summary": "",
        "seconds": round(latency, 3),
        "leftovers": left,
        "note": "seconds: from the signal or change to the end of the command",
    }


# The core counters.


def run_core(manifest: Path, cargo: str) -> dict:
    env = dict(os.environ)
    env["ARCFORGE_NESTED_MANIFEST"] = str(manifest)
    command = [
        cargo,
        "test",
        "--locked",
        "--release",
        "-p",
        "arcforge-core",
        "--lib",
        "measure_nested_chains",
        "--",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ]
    done = subprocess.run(command, env=env, capture_output=True, text=True)
    if done.returncode != 0:
        raise RuntimeError(f"core measurement failed:\n{done.stdout}\n{done.stderr}")
    found = {}
    for line in done.stdout.splitlines():
        at = line.find("measure-json: ")
        if at >= 0:
            value = json.loads(line[at + len("measure-json: ") :])
            found[value["name"]] = value
    return found


# Output.


def mib(value) -> str:
    if value is None:
        return "–"
    return f"{value / MIB:,.1f} MiB"


def nbytes(value) -> str:
    return "–" if value is None else f"{value:,}"


def table(cases: list, cli: dict, core: dict) -> str:
    rows = [
        "| Case | File | Levels | CLI time | CLI peak RSS | CLI read | Read | Decoded | Peak temporary disk | Direct read | Direct time |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for case in cases:
        name = case["name"]
        measured = cli.get(name, {})
        counted = core.get(name, {})
        nested = counted.get("nested") or {}
        direct = counted.get("direct") or {}
        rows.append(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |".format(
                name,
                mib(measured.get("file_bytes")),
                len(case["chain"]),
                f"{measured['seconds_median']:.3f} s" if measured else "–",
                mib(measured.get("peak_rss_bytes")),
                nbytes(measured.get("read_bytes")),
                nbytes(nested.get("read_bytes")),
                nbytes(nested.get("decoded_bytes")),
                nbytes(nested.get("peak_temp_bytes")),
                nbytes(direct.get("read_bytes")),
                f"{direct['seconds_median']:.3f} s" if direct else "–",
            )
        )
    return "\n".join(rows)


def edge_table(edges: list) -> str:
    rows = ["| Case | Exit | Kind | Detail or result | Left in TMPDIR |", "| --- | --- | --- | --- | --- |"]
    for edge in edges:
        detail = edge["summary"] or edge["detail"]
        if edge.get("seconds") is not None and edge["note"]:
            detail = f"{detail} ({edge['seconds']} s)"
        rows.append(
            "| {} | {} | {} | {} | {} |".format(
                edge["case"],
                edge["exit"],
                edge["kind"] or "–",
                detail.replace("|", "\\|").replace("\n", " "),
                len(edge["leftovers"]),
            )
        )
    return "\n".join(rows)


def tool_versions(cli: Path, rar) -> dict:
    def first(argv):
        try:
            done = subprocess.run(argv, capture_output=True, text=True)
            lines = (done.stdout + done.stderr).strip().splitlines()
            return next((line.strip() for line in lines if line.strip()), "")
        except OSError:
            return None

    return {
        "platform": platform.platform(),
        "machine": platform.machine(),
        "python": sys.version.split()[0],
        "arcforge-cli": first([str(cli), "--version"]),
        "zip": first(["zip", "-v"]) if shutil.which("zip") else None,
        "rar": first([rar]) if rar else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cli", required=True, help="a release arcforge-cli")
    parser.add_argument("--rar", help="the official rar (default: rar on PATH; RAR cases are skipped without it)")
    parser.add_argument("--work", help="where to keep fixtures and results.json")
    parser.add_argument("--keep", action="store_true", help="keep the temporary work folder")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--scale", type=float, default=1.0, help="scale the payload sizes")
    parser.add_argument("--bomb-mib", type=int, default=1024)
    parser.add_argument("--core", action="store_true", help="also run the core test for exact counters")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--no-bisect", action="store_true", help="skip finding the bytes read")
    args = parser.parse_args()

    cli = Path(args.cli).resolve()
    rar = args.rar or shutil.which("rar")
    work = Path(args.work).resolve() if args.work else Path(tempfile.mkdtemp(prefix="arcforge-nested-331-"))
    work.mkdir(parents=True, exist_ok=True)
    try:
        cases, edges, bomb = build_fixtures(work / "fixtures", rar, args.scale, args.bomb_mib)
        manifest = work / "manifest.json"
        manifest.write_text(json.dumps({"runs": args.runs, "cases": cases}, indent=2))
        runner = Runner(cli, work)
        measured = {}
        for case in cases:
            bisect = not args.no_bisect and case["name"] != "Oversized child"
            measured[case["name"]] = measure_case(runner, case, args.runs, bisect)
            print(f"measured {case['name']}", file=sys.stderr)
        bomb_ids = measured["Oversized child"]["ids"]
        edge_results = edge_cases(runner, edges, bomb, bomb_ids)
        core = run_core(manifest, args.cargo) if args.core else {}
        results = {
            "tools": tool_versions(cli, rar),
            "cases": cases,
            "cli": measured,
            "core": core,
            "edges": edge_results,
        }
        (work / "results.json").write_text(json.dumps(results, indent=2))
        print("```json")
        print(json.dumps(results["tools"], indent=2))
        print("```\n")
        print(table(cases, measured, core))
        print()
        print(edge_table(edge_results))
        print(f"\nresults: {work / 'results.json'}", file=sys.stderr)
    finally:
        if not args.work and not args.keep:
            shutil.rmtree(work, ignore_errors=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
