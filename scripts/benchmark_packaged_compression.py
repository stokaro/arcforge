"""Measure and independently verify compression by a packaged ArcForge CLI."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import statistics
import subprocess
import tarfile
import time
import tomllib
import zipfile


RUNS = 3
TIMEOUT = 120
ROOT = "Corpus"
PARTS = (
    ("zip-stored", "zip", ".zip", ("--compression", "stored"), None),
    ("zip-deflate", "zip", ".zip", ("--compression", "deflate", "--level", "6"), 6),
    ("7z-individual", "7z", ".7z", ("--level", "5"), 5),
    ("7z-solid", "7z", ".7z", ("--level", "5", "--solid"), 5),
    ("tar-gzip", "tar.gz", ".tar.gz", ("--level", "6"), 6),
    ("tar-zstandard", "tar.zst", ".tar.zst", ("--level", "1"), 1),
)
FIXED_MTIME = 1768473000  # 2026-01-15 10:30:00 UTC


def run(argv, *, cwd=None, environment=None):
    return subprocess.run(argv, cwd=cwd, env=environment, stdin=subprocess.DEVNULL,
                          capture_output=True, check=True, timeout=TIMEOUT)


def digest(stream):
    return hashlib.file_digest(stream, "sha256").hexdigest()


def corpus(work):
    root = work / ROOT
    paths = {}
    total = 0
    shared = hashlib.shake_256(b"ArcForge cross-format corpus 1").digest(128 * 1024)
    line = b"2026-01-15T10:30:00Z floor=3 zone=east status=clear sequence=000042\n"
    text = (line * (64 * 1024 // len(line) + 1))[:64 * 1024]
    for index in range(36):
        category = "records" if index < 32 else "media"
        path = root / category / f"part-{index:02}.bin"
        path.parent.mkdir(parents=True, exist_ok=True)
        seed = f"ArcForge cross-format corpus 1 / {index}".encode("ascii")
        prefix = hashlib.shake_256(seed)
        if category == "records":
            data = prefix.digest(1024) + text + shared
        else:
            data = prefix.digest(1024 * 1024)
        path.write_bytes(data)
        os.chmod(path, 0o644)
        paths[path.relative_to(work).as_posix()] = hashlib.sha256(data).hexdigest()
        total += len(data)
    for path in (root, *root.rglob("*")):
        if path.is_dir():
            os.chmod(path, 0o755)
        os.utime(path, (FIXED_MTIME, FIXED_MTIME))
    return paths, {"files": len(paths), "bytes": total, "sha256": inventory_digest(paths)}


def inventory_digest(paths):
    manifest = "".join(f"{key}\t{paths[key]}\n" for key in sorted(paths))
    return hashlib.sha256(manifest.encode("ascii")).hexdigest()


def add_file(found, name, stream):
    if name in found:
        raise ValueError(f"Duplicate decoded file {name}")
    found[name] = digest(stream)


def zip_inventory(path, compression):
    found = {}
    with zipfile.ZipFile(path) as archive:
        for member in archive.infolist():
            if not member.is_dir():
                if member.compress_type != compression or stat.S_ISLNK(member.external_attr >> 16):
                    raise ValueError(f"Unexpected ZIP method or member type for {member.filename}")
                with archive.open(member) as stream:
                    add_file(found, member.filename, stream)
    return found


def tar_inventory(stream):
    found = {}
    with tarfile.open(fileobj=stream, mode="r|") as archive:
        for member in archive:
            if not member.isdir():
                if not member.isfile():
                    raise ValueError(f"Unexpected TAR member type for {member.name}")
                with archive.extractfile(member) as contents:
                    add_file(found, member.name, contents)
    # Consume the entire codec stream, including its checksum and end marker.
    while stream.read(1024 * 1024):
        pass
    return found


def sevenzip_inventory(path, sevenzip, directory, solid):
    listing = run([sevenzip, "l", "-slt", str(path)]).stdout.decode("utf-8")
    main, separator, members = listing.partition("----------")
    if not separator or f"Solid = {'+' if solid else '-'}" not in main.splitlines():
        raise ValueError(f"Unexpected solid mode in {path.name}")
    names = set()
    files = set()
    methods = set()
    for entry in members.strip("\n").split("\n\n"):
        fields = dict(line.split(" = ", 1) for line in entry.splitlines())
        name = fields["Path"]
        if name in names:
            raise ValueError(f"Duplicate 7z member {name}")
        names.add(name)
        parts = name.split("/")
        if parts[0] != ROOT or any(part in {"", ".", ".."} for part in parts):
            raise ValueError(f"Unexpected 7z path {name}")
        if fields["Block"]:
            method = fields["Method"]
            if re.fullmatch(r"LZMA2:\d+", method) is None:
                raise ValueError(f"Unexpected 7z method for {name}: {method}")
            methods.add(method)
            files.add(name)
        elif fields["Size"] != "0":
            raise ValueError(f"Nonempty 7z member {name} has no compression block")
    if not files:
        raise ValueError(f"No LZMA2 files in {path.name}")
    run([sevenzip, "x", "-y", f"-o{directory}", str(path)])
    found = {}
    for item in directory.rglob("*"):
        if item.is_symlink() or not (item.is_dir() or item.is_file()):
            raise ValueError(f"Unexpected 7z member type for {item.name}")
        if item.is_file():
            with item.open("rb") as stream:
                add_file(found, item.relative_to(directory).as_posix(), stream)
    shutil.rmtree(directory)
    if found.keys() != files:
        raise ValueError(f"7-Zip listing does not match the extracted files in {path.name}")
    return found, sorted(methods)


def independent_inventory(path, recipe, directory, sevenzip, zstd):
    if recipe.startswith("zip-"):
        method = zipfile.ZIP_STORED if recipe == "zip-stored" else zipfile.ZIP_DEFLATED
        return zip_inventory(path, method), []
    if recipe.startswith("7z-"):
        return sevenzip_inventory(path, sevenzip, directory, recipe == "7z-solid")
    if recipe == "tar-gzip":
        with gzip.open(path, "rb") as stream:
            return tar_inventory(stream), []
    listing = run([zstd, "-l", "-v", "--", str(path)]).stdout.decode("utf-8")
    window = re.search(r"^Window Size:\s+.+?\((\d+) B\)", listing, re.M)
    if window is None:
        raise ValueError(f"Could not read the Zstandard frame window from {path.name}: {listing}")
    # The independent CLI checks the frame before tarfile sees its TAR.
    with directory.open("xb") as raw_tar:
        subprocess.run([zstd, "-d", "-q", "-c", "--", str(path)], stdin=subprocess.DEVNULL,
                       stdout=raw_tar, check=True, timeout=TIMEOUT)
    with directory.open("rb") as stream:
        found = tar_inventory(stream)
    directory.unlink()
    return found, [int(window.group(1))]


def timed_create(cli, arguments, work):
    system = platform.system()
    if system == "Darwin":
        flags, pattern, scale = ["-l"], r"^\s*(\d+)\s+maximum resident set size$", 1
    elif system == "Linux":
        flags, pattern, scale = ["-v"], r"Maximum resident set size \(kbytes\):\s+(\d+)", 1024
    else:
        raise ValueError("This benchmark reads peak RSS through BSD or GNU /usr/bin/time.")
    env = dict(os.environ, PATH="", LC_ALL="C", TZ="UTC")
    start = time.perf_counter_ns()
    proc = run(["/usr/bin/time", *flags, str(cli), *arguments], cwd=work, environment=env)
    milliseconds = (time.perf_counter_ns() - start) / 1_000_000
    memory = re.search(pattern, proc.stderr.decode("ascii"), re.M)
    if memory is None:
        raise RuntimeError(f"No peak RSS from /usr/bin/time: {proc.stderr!r}")
    return {"elapsed_ms": round(milliseconds, 3), "peak_rss_bytes": int(memory.group(1)) * scale}


def tool_version(tool, *args):
    return next(line.strip() for line in run([tool, *args]).stdout.decode().splitlines() if line.strip())


def settings(recipe, level, methods, versions):
    if recipe == "zip-stored":
        return {"method": "Stored", "level": None, "window_or_dictionary": None,
                "encoder": "ArcForge ZIP provider"}
    if recipe.startswith("7z-"):
        return {"method": "LZMA2", "level": level, "window_or_dictionary": methods,
                "encoder": f"sevenz-rust2 {versions['sevenz-rust2']}",
                "solid_block_limit": 256 * 1024 * 1024 if recipe == "7z-solid" else None}
    if recipe == "tar-zstandard":
        return {"method": "Zstandard Fastest", "level": level,
                "window_or_dictionary": {"frame_window_bytes": methods, "external_dictionary": False},
                "encoder": f"ruzstd {versions['ruzstd']}"}
    return {"method": "Deflate", "level": level, "window_or_dictionary": "32 KiB Deflate window",
            "encoder": f"flate2 {versions['flate2']}"}


def benchmark(bundle, lockfile, expected_source, output):
    info = json.loads((bundle / "BUILD-INFO.json").read_text())
    if info["source_commit"] != expected_source or info["source_dirty"] is not False:
        raise ValueError("The package does not match the requested clean source commit.")
    cli = bundle / "arcforge-cli"
    product = json.loads(run([cli, "version", "--json"]).stdout)["data"]["version"]
    sevenzip = shutil.which("7zz") or shutil.which("7z")
    zstd = shutil.which("zstd")
    if not (sevenzip and zstd):
        raise SystemExit("Install 7zz (or 7z) and zstd for independent decoding.")
    lock = lockfile.read_bytes()
    versions = {item["name"]: item["version"] for item in tomllib.loads(lock.decode())["package"]
                if item["name"] in {"flate2", "sevenz-rust2", "ruzstd"}}
    output.mkdir()
    expected, corpus_record = corpus(output)
    machine = platform.uname()
    if machine.system == "Darwin":
        cpu = tool_version("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string")
        system_version = tool_version("/usr/bin/sw_vers", "-productVersion")
    else:
        cpu = tool_version("/usr/bin/uname", "-m")
        system_version = machine.release
    with cli.open("rb") as stream:
        binary_sha256 = digest(stream)
    report = {
        "schema_version": 1, "source": expected_source, "version": product, "target": info["target"],
        "binary_sha256": binary_sha256, "lock_sha256": hashlib.sha256(lock).hexdigest(),
        "host": {"os": machine.system, "version": system_version, "kernel": machine.release, "architecture": machine.machine,
                 "cpu": cpu, "logical_cpus": os.cpu_count()},
        "independent_readers": {"python": platform.python_version(),
                                "7zip": tool_version(sevenzip, "i").split(" : ")[0],
                                "zstd": tool_version(zstd, "--version")},
        "corpus": corpus_record, "runs_per_recipe": RUNS, "cases": {},
    }
    for recipe, format_name, suffix, flags, level in PARTS:
        samples = []
        observed_methods = set()
        for index in range(RUNS):
            archive = output / f"{recipe}-{index + 1}{suffix}"
            arguments = ["create", "--format", format_name, *flags, "--output", archive.name,
                         "--json", "--", ROOT]
            sample = timed_create(cli, arguments, output)
            verified, methods = independent_inventory(archive, recipe, output / "verify", sevenzip, zstd)
            if verified != expected:
                differences = sorted(name for name in set(verified) | set(expected)
                                     if verified.get(name) != expected.get(name))
                raise ValueError(f"Independent bytes differ for {recipe}: {differences}")
            observed_methods.update(methods)
            with archive.open("rb") as stream:
                sample.update({"archive_bytes": archive.stat().st_size, "archive_sha256": digest(stream),
                               "decoded_inventory_sha256": inventory_digest(verified)})
            archive.unlink()
            samples.append(sample)
        read_settings = settings(recipe, level, sorted(observed_methods), versions)
        report["cases"][recipe] = {
            "format": format_name, "cli_options": list(flags), "settings": read_settings,
            "compression_workers": 1, "solid": recipe == "7z-solid",
            "samples": samples,
            "median_elapsed_ms": round(statistics.median(s["elapsed_ms"] for s in samples), 3),
            "median_peak_rss_bytes": int(statistics.median(s["peak_rss_bytes"] for s in samples)),
        }
        print(f"{recipe}: {len(samples)} independent round trips", flush=True)
    (output / "compression.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--lockfile", type=Path, required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    benchmark(args.bundle.resolve(), args.lockfile.resolve(), args.source, args.output.resolve())
