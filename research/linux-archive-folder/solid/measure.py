"""Compare verified synthetic 7z reads and the exact LZMA2 payload on Linux.

Run with Python 3.11+ from the build tree. See README.md for the two binaries.
All files are synthetic. The fixed offset, order, and dictionary here apply
only to the archive created by this experiment.
"""

import argparse
import json
import lzma
import os
from pathlib import Path
import platform
import resource
import runpy
import statistics
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
BLOCK_BYTES = (200 << 20) + 65536


def fixture(afc):
    root = Path("payload")
    factory = runpy.run_path(str(HERE.parent / "make_fixtures.py"))
    factory["write_payload"](root)
    subprocess.run(
        [afc, "create", "../payload.7z", "data", "zz", "--solid"],
        cwd=root,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    files = sorted((root / "data").glob("*.txt")) + [root / "zz/last.txt"]
    if len(files) != 101 or sum(p.stat().st_size for p in files) != BLOCK_BYTES:
        raise ValueError("Unexpected change to the synthetic input")
    # Use a second implementation to locate the end marker and confirm
    # that the first stream alone produces every input file in order.
    decoder = lzma.LZMADecompressor(
        format=lzma.FORMAT_RAW,
        filters=[{"id": lzma.FILTER_LZMA2, "dict_size": 1 << 20}],
    )
    packed = Path("payload.7z").read_bytes()[32:]
    chunk = packed
    for path in files:
        expected = path.read_bytes()
        if decoder.decompress(chunk, max_length=len(expected)) != expected:
            raise ValueError(f"Different content at {path}")
        chunk = b""
    if not decoder.eof and decoder.decompress(b"", max_length=1):
        raise ValueError("Unexpected bytes after the last file")
    if not decoder.eof:
        raise ValueError("Missing end marker")
    size = len(packed) - len(decoder.unused_data)
    Path("block.lzma2").write_bytes(packed[:size])
    return files, size


def compare_stream(command, files):
    with tempfile.TemporaryFile() as output:
        subprocess.run(command, check=True, stdout=output)
        output.seek(0)
        for path in files:
            expected = path.read_bytes()
            if output.read(len(expected)) != expected:
                raise ValueError(f"{command[0]} returned different content at {path}")
        if output.read(1):
            raise ValueError(f"{command[0]} returned extra data")


def sample(command, selected):
    with tempfile.TemporaryDirectory(dir=".") as scratch:
        # afc creates the destination. Prepare a different path each time.
        dest = Path(scratch) / "out"
        argv = [dest if arg == "{dest}" else arg for arg in command]
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        start = time.perf_counter_ns()
        subprocess.run(argv, check=True, stdout=subprocess.DEVNULL)
        elapsed = time.perf_counter_ns() - start
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        cpu = after.ru_utime - before.ru_utime + after.ru_stime - before.ru_stime
        if selected and (dest / selected).read_bytes() != (
            Path("payload") / selected
        ).read_bytes():
            raise ValueError(f"Different content in {selected}")
        return [round(elapsed / 1e6, 3), round(cpu * 1000, 3)]


def measure(afc, reader, repeats, baseline):
    files, size = fixture(afc)
    stream = ["bsdtar", "-xOf", "payload.7z"]
    raw = ["xz", "-dc", "--format=raw", "--lzma2=dict=1MiB", "block.lzma2"]
    for command in [stream, [reader], raw]:
        compare_stream(command, files)
    last = "zz/last.txt"
    first = "data/part000.txt"
    selective = subprocess.run([*stream, last], capture_output=True)
    bsdtar_last = (
        selective.returncode == 0 and selective.stdout == files[-1].read_bytes()
    )
    extract = [afc, "extract", "payload.7z", "-o", "{dest}", "--include"]
    cases = [
        ("afc_last", [*extract, last], last),
        ("bsdtar_stream", stream, None),
        ("rust_block", [reader], None),
        ("xz_block", raw, None),
        ("afc_first", [*extract, first], first),
    ]
    if baseline:
        previous_afc, previous_reader = baseline
        compare_stream([previous_reader], files)
        # Run each build on the very same archive and raw stream. Each pair
        # trades places every round, as do the raw and end-to-end trials.
        paired = []
        for key, command, selected in cases:
            if command[0] == afc:
                paired.append(("old_" + key, [previous_afc, *command[1:]], selected))
            elif command[0] == reader:
                paired.append(("old_" + key, [previous_reader], None))
            paired.append((key, command, selected))
        cases = paired
    data = {key: [] for key, _, _ in cases}
    before = os.getloadavg()[0]
    for i in range(-2, repeats):
        order = cases if i % 2 == 0 else reversed(cases)
        for key, command, selected in order:
            result = sample(command, selected)
            if i >= 0:
                data[key].append(result)
    return {
        "machine": platform.machine(),
        "bsdtar": subprocess.check_output(["bsdtar", "--version"], text=True).strip(),
        "xz": subprocess.check_output(["xz", "--version"], text=True).strip(),
        "bsdtar_last_matches": bsdtar_last,
        "decoded_bytes": BLOCK_BYTES,
        "packed_bytes": size,
        "load_before_after": [round(before, 2), round(os.getloadavg()[0], 2)],
        "wall_and_cpu_ms": data,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("afc", type=Path)
    parser.add_argument("reader", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int, default=8)
    parser.add_argument(
        "--compare", type=Path, nargs=2, metavar=("OLD_AFC", "OLD_READER"),
        help="Interleave two binaries built from the unmodified checkout",
    )
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("Use an even number of rounds, at least two")
    afc, reader = args.afc.resolve(strict=True), args.reader.resolve(strict=True)
    baseline = [path.resolve(strict=True) for path in args.compare or []]
    if args.output.exists():
        parser.error("Choose a new results file")
    with tempfile.TemporaryDirectory(prefix="solid-") as scratch:
        previous = Path.cwd()
        try:
            os.chdir(scratch)
            report = measure(afc, reader, args.rounds, baseline)
        finally:
            os.chdir(previous)
    with args.output.open("x", encoding="utf-8") as out:
        json.dump(report, out, indent=2)
        out.write("\n")
    print("bsdtar last member matched:", report["bsdtar_last_matches"])
    for key, observations in report["wall_and_cpu_ms"].items():
        wall, cpu = zip(*observations)
        print(
            f"{key:16} {statistics.median(wall):7.1f} ms wall"
            f" {statistics.median(cpu):7.1f} ms CPU"
        )


if __name__ == "__main__":
    main()
