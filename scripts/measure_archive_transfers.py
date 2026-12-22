"""Time provider workflows, ZIP extraction and a late solid read in fresh release processes.

Run at the repository root with Python 3.11+ and GNU time, macOS time or Windows PowerShell.
The output records no paths. Preparation and independent byte checks run
outside the measured process.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
from zipfile import ZipFile, ZipInfo

MIB = 1 << 20
SIZE = 128 * MIB
MEMBER = 8 * MIB
STOP_AT = 32 * MIB + 64 * 1024
JOBS = ("extract", "stop-extract", "preview", "stop-preview")
PROFILES = {"small": "small.zip", "installer": "installer.bin", "zip": "payload.zip",
            "solid": "solid.7z", "nested": "nested.zip"}
TEST = "archive::provider_tests::transfer_response::measure_transfer_response"


def build():
    result = subprocess.run(
        ["cargo", "test", "--locked", "--release", "-p", "arcforge-core",
         "--lib", "--no-run", "--message-format=json-render-diagnostics"],
        check=True, stdout=subprocess.PIPE, text=True,
    )
    artifacts = (json.loads(line) for line in result.stdout.splitlines())
    binaries = [item["executable"] for item in artifacts
                if item["reason"] == "compiler-artifact" and item["profile"]["test"]
                and item.get("executable")]
    if len(binaries) != 1:
        raise ValueError(f"expected a single test executable, found {len(binaries)}")
    return binaries[0]


def run(executable, root, job):
    if platform.system() == "Darwin":
        flags, pattern, scale = ["-l"], r"^\s*(\d+)\s+maximum resident set size$", 1
    else:
        flags, pattern, scale = ["-v"], r"Maximum resident set size \(kbytes\):\s+(\d+)", 1024
    windows = platform.system() == "Windows"
    command = [executable, "--ignored", "--exact", TEST, "--nocapture", "--test-threads=1"]
    if windows:
        pattern, scale = r"^PEAK-WORKING-SET \| (\d+)$", 1
    else:
        command = ["/usr/bin/time", *flags, *command]
    proc = subprocess.run(command, cwd=root, text=True, capture_output=True, timeout=180, env={
        **os.environ, "LC_ALL": "C", "ARCFORGE_TRANSFER_JOB": job,
        "ARCFORGE_TRANSFER_ROOT": str(root),
    })
    if proc.returncode or proc.stdout.count("test result: ok. 1 passed; 0 failed") != 1:
        raise RuntimeError(f"{job} did not complete\n{proc.stdout}\n{proc.stderr}")
    if job == "prepare":
        return None
    peaks = re.findall(pattern, proc.stdout if windows else proc.stderr, re.MULTILINE)
    if len(peaks) != 1 or not int(peaks[0]):
        raise ValueError(f"expected a single peak resident size for {job}: {peaks}")
    if job in PROFILES:
        rows = re.findall(r"PROFILE \| (.+)", proc.stdout)
        if len(rows) != 1:
            raise ValueError(f"{job}: expected one provider profile")
        result = verify_profile(root, job, json.loads(rows[0]))
        return {**result, "peak_rss_bytes": int(peaks[0]) * scale}
    rows = [json.loads(row) for row in re.findall(r"TRANSFER \| (.+)", proc.stdout)]
    expected = ["stop"] if job.startswith("stop-") else ["first", "repeat"]
    if [row["pass"] for row in rows] != expected:
        raise ValueError(f"{job} did not report all passes")
    for row in rows:
        stop = row["stop_us"]
        if row["job"] != job or row["elapsed_us"] <= 0:
            raise ValueError(f"unexpected measurement: {row}")
        if row["pass"] == "stop":
            if not (STOP_AT <= row["bytes"] < SIZE and 0 <= stop <= row["elapsed_us"]):
                raise ValueError(f"invalid stop: {row}")
        elif row["bytes"] != SIZE or stop is not None:
            raise ValueError(f"incomplete read: {row}")
        if job.endswith("extract"):
            verify_output(root / row["pass"], row["bytes"])
    return {"peak_rss_bytes": int(peaks[0]) * scale, "passes": rows}


def leaf(index):
    return f"part-{index:02}.bin"


def block(index):
    return bytes(range(index, 128 + index)) * (MIB // 128)


def write_zip(path):
    with ZipFile(path, "x") as archive:
        for index in range(SIZE // MEMBER):
            info = ZipInfo(leaf(index))
            # The ZIP creator byte otherwise depends on the system running Python.
            info.create_system = 0
            with archive.open(info, "w") as member:
                payload = block(index)
                for _ in range(MEMBER // MIB):
                    member.write(payload)


def verify_output(folder, size):
    count = (size + MEMBER - 1) // MEMBER
    if {entry.name for entry in folder.iterdir()} != {leaf(i) for i in range(count)}:
        raise ValueError("unexpected set of retained files")
    for index in range(count):
        payload = block(index)
        with (folder / leaf(index)).open("rb") as stream:
            for start in range(0, min(MEMBER, size), MIB):
                part = min(MIB, size - start)
                if stream.read(part) != payload[:part]:
                    raise ValueError(f"wrong payload at {leaf(index)} offset {start}")
            if stream.read(1):
                raise ValueError(f"extra bytes in {leaf(index)}")
        size -= MEMBER


def write_profiles(root):
    with ZipFile(root / "small.zip", "x") as archive:
        info = ZipInfo("notes.txt")
        info.create_system = 0
        archive.writestr(info, b"Lab notes.\n")
    with ZipFile(root / "nested.zip", "x") as archive:
        info = ZipInfo("payload.zip")
        info.create_system = 0
        with archive.open(info, "w") as member, (root / "payload.zip").open("rb") as source:
            shutil.copyfileobj(source, member)
    installer = Path(__file__).resolve().parents[1] / "tests/fixtures/nsis/solid-lzma.bin"
    shutil.copyfile(installer, root / "installer.bin")


def verify_profile(root, job, row):
    """Check all measured bytes independently, after the child has exited."""
    format_id, entries, peak = "zip", 1, 0
    if job == "small":
        preview = chunk = b"Lab notes.\n"
        size = len(chunk)
    elif job == "installer":
        format_id, entries = "nsis", 4
        preview = chunk = b"Data from the second file.\n" * 80
        size = len(chunk)
    elif job == "solid":
        format_id, entries = "7z", 2
        preview, chunk, size = b"end of the solid block\n", b"p" * MIB, SIZE
    elif job in ("zip", "nested"):
        chunk, size, entries = block(0), MEMBER, SIZE // MEMBER
        preview = chunk * (MEMBER // MIB)
        if job == "nested":
            peak = (root / "payload.zip").stat().st_size
    else:
        raise ValueError(f"unknown provider profile {job}")
    required = {
        "job": job, "format": format_id, "entries": entries,
        "stream_bytes": size, "preview_bytes": len(preview),
        "preview_sha256": hashlib.sha256(preview).hexdigest(),
        "peak_temp_bytes": peak, "temp_after_bytes": 0,
    }
    if job == "nested":
        required.update(spool_file_bytes=peak, spool_removed=True)
    for key, expected in required.items():
        if type(row.get(key)) is not type(expected) or row[key] != expected:
            raise ValueError(f"{job}: expected {key} {expected}, found {row.get(key)}")
    for key in ("list_ns", "preview_ns", "stream_ns"):
        if type(row.get(key)) is not int or row[key] <= 0:
            raise ValueError(f"{job}: invalid duration for {key}")
    with (root / f"{job}.output").open("rb") as output:
        for start in range(0, size, len(chunk)):
            if output.read(len(chunk)) != chunk:
                raise ValueError(f"{job}: wrong stream bytes at offset {start}")
        if output.read(1):
            raise ValueError(f"{job}: unexpected extra bytes in the stream")
    return {**row, "stream_bytes_per_second": size * 1_000_000_000 // row["stream_ns"]}


def fingerprints(root):
    files = {}
    for name in PROFILES.values():
        with (root / name).open("rb") as stream:
            files[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    return files


def measure():
    executable = build()
    with tempfile.TemporaryDirectory(prefix="arcforge-transfer-") as directory:
        root = Path(directory).resolve()
        write_zip(root / "payload.zip")
        write_profiles(root)
        run(executable, root, "prepare")
        originals = fingerprints(root)
        sizes = {name: (root / name).stat().st_size for name in originals}
        repeats = []
        for _ in range(3):
            with tempfile.TemporaryDirectory(dir=root) as work:
                trial = Path(work)
                for name in originals:
                    os.link(root / name, trial / name)
                observations = {}
                for job in (*PROFILES, *JOBS):
                    observations[job] = run(executable, trial, job)
                    if any(not (trial / name).samefile(root / name) for name in originals):
                        raise ValueError(f"{job} replaced an input")
                    if fingerprints(trial) != originals:
                        raise ValueError(f"{job} modified an input")
                repeats.append(observations)
        if fingerprints(root) != originals:
            raise ValueError("the archive bytes changed during the measurement")
    return {
        "os": platform.system(), "architecture": platform.machine(),
        "rust": subprocess.check_output(["rustc", "-V"], text=True).strip(),
        "profile": "release", "sizes_bytes": sizes, "inputs": PROFILES,
        "sha256": originals, "stop_at_bytes": STOP_AT, "repeats": repeats,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, required=True, help="path for a new JSON file")
    args = parser.parse_args()
    if args.report.exists():
        parser.error("choose a new report name")
    if platform.system() not in ("Linux", "Darwin", "Windows"):
        parser.error("requires GNU time, macOS time or Windows PowerShell")
    result = measure()
    with args.report.open("x", encoding="utf-8") as output:
        json.dump(result, output, indent=2)
        output.write("\n")


if __name__ == "__main__":
    main()
