"""Time a packaged ArcForge CLI beside ouch and the system archivers on ouch's benchmark.

ouch publishes six cases (create and extract for TAR, TAR.GZ and ZIP), timed
by hyperfine with four warm-up runs on the Rust 1.65.0 source tree. This
driver runs the same cases with ArcForge's `afc` added, from one run on one
machine, and checks every archive and extracted tree outside the timed runs.
"""

import argparse
from decimal import Decimal, ROUND_DOWN, ROUND_FLOOR
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import shlex
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import time
import zipfile


RUST_URL = "https://github.com/rust-lang/rust"
RUST_TAG = "1.65.0"
RUST_COMMIT = "897e37553bba8b42751c67658967889d11ecd120"
WARMUP = 4
SYSTEM_PATH = "/usr/bin:/bin"
METRICS = "time_wall_clock,time_cpu,time_user,time_system,memory_peak_resident"
BUSY_PROCESSES = ("cargo", "rustc", "xtask")
CASE_IDS = ("tar-create", "tar-extract", "tar.gz-create", "tar.gz-extract", "zip-create", "zip-extract")


class Row:
    """One benchmarked command of a case."""

    def __init__(self, tool, name, command, prepare, prints_names):
        self.tool = tool
        self.name = name
        self.command = command
        self.prepare = prepare
        self.prints_names = prints_names


class Case:
    def __init__(self, case_id, kind, form, source, archive, rows):
        self.id = case_id
        self.kind = kind
        self.format = form
        self.source = source
        self.archive = archive
        self.rows = rows


def cases():
    """The six cases with ouch's exact commands and the quiet variants beside them."""
    def create(case_id, form, source, archive, afc, ouch, system, quiet):
        prepare = f"rm -f {archive}"
        rows = [
            Row("arcforge", "afc", afc, prepare, False),
            Row("ouch", "ouch", ouch, prepare, True),
            Row("ouch", "ouch --quiet", ouch.replace("ouch compress", "ouch compress --quiet"), prepare, False),
            Row("system", system.split()[0], system, prepare, True),
            Row("system", f"{quiet.split()[0]} quiet", quiet, prepare, False),
        ]
        return Case(case_id, "create", form, source, archive, rows)

    def extract(case_id, form, source, archive, ouch, system, quiet, system_prepare):
        prepare = "rm -rf output"
        rows = [
            Row("arcforge", "afc", f"afc extract {archive} -o output", prepare, False),
            # tar, unzip and ouch restore modification times and permissions
            # by default; afc does with --preserve-metadata.
            Row("arcforge", "afc --preserve-metadata", f"afc extract {archive} -o output --preserve-metadata",
                prepare, False),
            Row("ouch", "ouch", ouch, prepare, True),
            Row("ouch", "ouch --quiet", ouch.replace("ouch decompress", "ouch decompress --quiet"), prepare, False),
            Row("system", system.split()[0], system, system_prepare, True),
            Row("system", f"{quiet.split()[0]} quiet", quiet, system_prepare, False),
        ]
        return Case(case_id, "extract", form, source, archive, rows)

    tar_prepare = "rm -rf output && mkdir output"
    return [
        create("tar-create", "tar", "rust", "output.tar", "afc create output.tar rust",
               "ouch compress rust output.tar", "tar -cvf output.tar rust", "tar -cf output.tar rust"),
        extract("tar-extract", "tar", "rust", "input.tar", "ouch decompress input.tar --dir output",
                "tar -xv -C output -f input.tar", "tar -x -C output -f input.tar", tar_prepare),
        create("tar.gz-create", "tar.gz", "compiler", "output.tar.gz", "afc create output.tar.gz compiler",
               "ouch compress compiler output.tar.gz", "tar -cvzf output.tar.gz compiler",
               "tar -czf output.tar.gz compiler"),
        extract("tar.gz-extract", "tar.gz", "compiler", "input.tar.gz", "ouch decompress input.tar.gz --dir output",
                "tar -xvz -C output -f input.tar.gz", "tar -xz -C output -f input.tar.gz", tar_prepare),
        create("zip-create", "zip", "compiler", "output.zip", "afc create output.zip compiler",
               "ouch compress compiler output.zip", "zip output.zip -r compiler", "zip -q -r output.zip compiler"),
        extract("zip-extract", "zip", "compiler", "input.zip", "ouch decompress input.zip --dir output",
                "unzip input.zip -d output", "unzip -q input.zip -d output", "rm -rf output"),
    ]


# The extraction cases all read one archive made by the system tool.
EXTRACTION_INPUTS = {
    "input.tar": "tar -cf input.tar rust",
    "input.tar.gz": "tar -czf input.tar.gz compiler",
    "input.zip": "zip -q -r input.zip compiler",
}


def run(argv, *, cwd=None, env=None, timeout=600):
    return subprocess.run(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                          check=True, timeout=timeout)


def file_sha256(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def first_line(argv, contains=""):
    result = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
    text = (result.stdout + result.stderr).decode("utf-8", "replace")
    return next((line.strip() for line in text.splitlines() if line.strip() and contains in line), "")


# Inventories map a path below the input folder's parent to ("file", sha256),
# ("link", target) or ("dir", ""). Directories implied by a member path count
# as present, because not every writer stores directory entries.

def tree_inventory(root, prefix):
    found = {prefix: ("dir", "")}
    for current, folders, files in os.walk(root):
        relative = Path(current).relative_to(root)
        for name in folders + files:
            path = Path(current) / name
            key = (Path(prefix) / relative / name).as_posix()
            mode = path.lstat().st_mode
            if stat.S_ISLNK(mode):
                found[key] = ("link", os.readlink(path))
            elif stat.S_ISDIR(mode):
                found[key] = ("dir", "")
            elif stat.S_ISREG(mode):
                found[key] = ("file", file_sha256(path))
            else:
                raise ValueError(f"Unexpected file type at {key}")
        folders[:] = [name for name in folders if not (Path(current) / name).is_symlink()]
    return found


def inventory_digest(found):
    manifest = "".join(f"{kind}\t{path}\t{value}\n" for path, (kind, value) in sorted(found.items()))
    return hashlib.sha256(manifest.encode("utf-8")).hexdigest()


def member_name(name):
    name = name.replace("\\", "/")
    while name.startswith("./"):
        name = name[2:]
    return name.rstrip("/")


def add_member(found, name, entry):
    if not name or name.startswith("/") or ".." in name.split("/"):
        raise ValueError(f"Unsafe member path {name!r}")
    if name in found and not (entry[0] == "dir" and found[name][0] == "dir"):
        raise ValueError(f"Duplicate member {name}")
    found[name] = entry
    parent = name.rpartition("/")[0]
    while parent and parent not in found:
        found[parent] = ("dir", "")
        parent = parent.rpartition("/")[0]


def tar_inventory(stream):
    found = {}
    with tarfile.open(fileobj=stream, mode="r|") as archive:
        for member in archive:
            name = member_name(member.name)
            if member.isdir():
                add_member(found, name, ("dir", ""))
            elif member.issym():
                add_member(found, name, ("link", member.linkname))
            elif member.isfile():
                with archive.extractfile(member) as contents:
                    add_member(found, name, ("file", hashlib.file_digest(contents, "sha256").hexdigest()))
            else:
                raise ValueError(f"Unexpected TAR member type for {name}")
    # Read the rest of the stream, so a gzip trailer and its CRC are checked.
    while stream.read(1 << 20):
        pass
    return found


def tar_dialect(header):
    magic = header[257:265]
    if magic == b"ustar  \x00":
        return "GNU"
    if magic == b"ustar\x0000":
        return "POSIX ustar or pax"
    return "pre-POSIX"


def zip_inventory(path):
    found = {}
    methods = {}
    with zipfile.ZipFile(path) as archive:
        for member in archive.infolist():
            name = member_name(member.filename)
            method = zipfile.compressor_names.get(member.compress_type, str(member.compress_type))
            methods[method] = methods.get(method, 0) + 1
            mode = member.external_attr >> 16
            if member.is_dir():
                add_member(found, name, ("dir", ""))
            elif stat.S_ISLNK(mode):
                add_member(found, name, ("link", archive.read(member).decode("utf-8")))
            else:
                with archive.open(member) as contents:
                    add_member(found, name, ("file", hashlib.file_digest(contents, "sha256").hexdigest()))
    return found, methods


def archive_details(path, form):
    """Read an archive with Python's own readers, independent of the writer."""
    details = {"bytes": path.stat().st_size, "sha256": file_sha256(path)}
    if form == "zip":
        found, methods = zip_inventory(path)
        details["zip_methods"] = methods
        return found, details
    if form == "tar.gz":
        with path.open("rb") as raw:
            header = raw.read(10)
        details["gzip_xfl"] = header[8]
        details["gzip_os"] = header[9]
        with gzip.open(path, "rb") as stream:
            details["tar_dialect"] = tar_dialect(stream.read(512))
        with gzip.open(path, "rb") as stream:
            return tar_inventory(stream), details
    with path.open("rb") as stream:
        details["tar_dialect"] = tar_dialect(stream.read(512))
    with path.open("rb") as stream:
        return tar_inventory(stream), details


def differences(expected, found, limit=20):
    names = sorted(name for name in set(expected) | set(found) if expected.get(name) != found.get(name))
    return {"count": len(names), "first": [
        {"path": name, "expected": expected.get(name), "found": found.get(name)} for name in names[:limit]]}


def extracted_inventory(output, source):
    names = sorted(path.name for path in output.iterdir()) if output.is_dir() else []
    if names != [source]:
        raise ValueError(f"Expected only {source}/ in the output folder, found {names}")
    return tree_inventory(output / source, source)


def zip_utc(extra):
    """The benchmark's Info-ZIP inputs use 0x5455. DOS time has no time zone."""
    while extra:
        if len(extra) < 4:
            raise ValueError("Incomplete ZIP extra field header")
        tag, length = struct.unpack_from("<HH", extra)
        data, extra = extra[4:4 + length], extra[4 + length:]
        if len(data) != length:
            raise ValueError("Incomplete ZIP extra field")
        if tag == 0x5455 and data and data[0] & 1:
            if len(data) < 5:
                raise ValueError("Incomplete extended modification time")
            value = int.from_bytes(data[1:5], "little")
            return value if value < 2**31 else None
    return None


def archive_metadata(path, form):
    """Read the explicit file and directory records of an extraction input."""
    records = {}

    def add(name, directory, mtime, mode):
        name = member_name(name)
        if not name or name.startswith("/") or ".." in name.split("/") or name in records:
            raise ValueError(f"Invalid or duplicate metadata record for {name!r}")
        records[name] = ("dir" if directory else "file", mtime, mode)

    if form == "zip":
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                mode = entry.external_attr >> 16
                if not stat.S_ISLNK(mode):
                    add(entry.filename, entry.is_dir(), zip_utc(entry.extra),
                        mode if entry.create_system == 3 and mode else None)
    else:
        with tarfile.open(path, "r|*") as archive:
            for entry in archive:
                if entry.isdir() or entry.isfile():
                    # tarfile already rounded fractional PAX times to floats.
                    # Take the stored text at nanosecond precision before
                    # finding the UTC second, including before the epoch.
                    seconds = entry.mtime
                    if "mtime" in entry.pax_headers:
                        value = Decimal(entry.pax_headers["mtime"])
                        precise = value.quantize(Decimal("1e-9"), rounding=ROUND_DOWN)
                        seconds = precise.to_integral_value(rounding=ROUND_FLOOR)
                    add(entry.name, entry.isdir(), int(seconds), entry.mode)
    return records


def extracted_metadata(root, records):
    """Compare UTC seconds and safe POSIX modes after the content check.

    Link targets have already been checked. Never follow one for attributes.
    Report differences for every tool, including tools with another policy.
    """
    counts = {kind: {f"{field}_{item}": 0 for field in ("mode", "mtime")
                     for item in ("checked", "unavailable", "mismatches")}
              for kind in ("file", "dir")}
    counts["mismatches"] = 0
    for name, (kind, mtime, mode) in records.items():
        info = (root / name).lstat()
        matches = stat.S_ISDIR if kind == "dir" else stat.S_ISREG
        if not matches(info.st_mode):
            raise ValueError(f"Unexpected output type for {name}")
        safe = None
        if mode is not None and os.name == "posix":
            safe = (mode & 0o755) | (0o700 if kind == "dir" else 0o400)
        expected_ns = None if mtime is None else mtime * 1_000_000_000
        for field, expected, actual in (("mode", safe, stat.S_IMODE(info.st_mode)),
                                        ("mtime", expected_ns, info.st_mtime_ns)):
            if expected is None:
                counts[kind][field + "_unavailable"] += 1
                continue
            counts[kind][field + "_checked"] += 1
            if actual != expected:
                counts[kind][field + "_mismatches"] += 1
                counts["mismatches"] += 1
    return counts


def validate(case, row, work, env, expected, metadata=None):
    """Run one command outside the timed runs and check what it wrote."""
    record = {"exit_code": None, "round_trip": False}
    subprocess.run(["/bin/sh", "-c", row.prepare], cwd=work, check=True, timeout=600)
    started = time.perf_counter()
    result = subprocess.run(shlex.split(row.command), cwd=work, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=1800)
    record["seconds"] = round(time.perf_counter() - started, 3)
    record["exit_code"] = result.returncode
    if result.returncode != 0:
        record["error"] = result.stderr.decode("utf-8", "replace")[-2000:]
        return record
    try:
        if case.kind == "create":
            found, details = archive_details(work / case.archive, case.format)
            record.update(details)
        else:
            found = extracted_inventory(work / "output", case.source)
        record["inventory_sha256"] = inventory_digest(found)
        mismatch = differences(expected, found)
        record["mismatches"] = mismatch
        valid = mismatch["count"] == 0
        if valid and metadata is not None:
            measured = extracted_metadata(work / "output", metadata)
            record["metadata"] = measured
            if row.tool == "arcforge" and "--preserve-metadata" in shlex.split(row.command):
                valid = measured["mismatches"] == 0
        record["round_trip"] = valid
    except (OSError, ValueError, tarfile.TarError, zipfile.BadZipFile, EOFError) as error:
        record["error"] = f"{type(error).__name__}: {error}"
    finally:
        subprocess.run(["/bin/sh", "-c", row.prepare], cwd=work, check=True, timeout=600)
        subprocess.run(["/bin/sh", "-c", "rm -rf output"], cwd=work, check=True, timeout=600)
    return record


def busy(names):
    found = []
    for name in names:
        result = subprocess.run(["pgrep", "-x", name], capture_output=True)
        if result.returncode == 0:
            found.append(name)
    return found


def wait_until_quiet(max_load, names, poll):
    """Wait until the 1-minute load is below `max_load` and no build is running."""
    if max_load <= 0:
        return os.getloadavg()
    while True:
        load = os.getloadavg()
        running = busy(names)
        if load[0] < max_load and not running:
            return load
        print(f"waiting: load {load[0]:.2f}, running {', '.join(running) or 'nothing listed'}", flush=True)
        time.sleep(poll)


def hyperfine_argv(hyperfine, case, rows, raw, warmup, runs):
    argv = [str(hyperfine), "--warmup", str(warmup), "--style", "basic", "--shell", "none",
            "--metrics", METRICS, "--export-json", str(raw / f"{case.id}.json"),
            "--export-markdown", str(raw / f"{case.id}.md")]
    if runs:
        argv += ["--runs", str(runs)]
    for row in rows:
        argv += ["--command-name", row.name]
    for row in rows:
        argv += ["--prepare", row.prepare]
    return argv + [row.command for row in rows]


def summarize(export):
    """Mean, spread and CPU use per command from a hyperfine 2 JSON export."""
    rows = []
    for result in export["results"]:
        summary = result["summary"]
        wall = summary["time_wall_clock"]
        rows.append({
            "name": result["name"], "command": result["command"], "runs": wall["count"],
            "mean_s": wall["mean"], "stddev_s": wall["stddev"], "min_s": wall["min"], "max_s": wall["max"],
            "user_s": summary["time_user"]["mean"], "system_s": summary["time_system"]["mean"],
            "cpu_per_wall": summary["time_cpu"]["mean"] / wall["mean"],
            "peak_rss_bytes": summary["memory_peak_resident"]["max"],
        })
    fastest = min(row["mean_s"] for row in rows)
    for row in rows:
        row["relative"] = row["mean_s"] / fastest
    return rows


def seconds(value):
    if value is None:
        return "n/a"
    return f"{value * 1000:.1f} ms" if value < 1 else f"{value:.3f} s"


CASE_TITLES = {"tar-create": "TAR create", "tar-extract": "TAR extract", "tar.gz-create": "TAR.GZ create",
               "tar.gz-extract": "TAR.GZ extract", "zip-create": "ZIP create", "zip-extract": "ZIP extract"}


def results_table(case_records):
    """One Markdown table for a host: every command of every case, in run order."""
    lines = ["| Case | Command | Mean ± σ | Min | Max | Relative | CPU/wall | Archive bytes |",
             "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |"]
    for case in case_records:
        title = CASE_TITLES.get(case["id"], case["id"])
        for row in case["rows"]:
            size = row["validation"].get("bytes", case.get("archive_bytes"))
            size = f"{size:,}" if size is not None else ""
            timing = row.get("timing")
            if not row["validation"]["round_trip"] or timing is None:
                lines.append(f"| {title} | `{row['command']}` | failed round trip | | | | | {size} |")
                continue
            lines.append(f"| {title} | `{row['command']}` | {seconds(timing['mean_s'])} ± "
                         f"{seconds(timing['stddev_s'])} | {seconds(timing['min_s'])} | {seconds(timing['max_s'])} | "
                         f"{timing['relative']:.2f} | {timing['cpu_per_wall']:.2f} | {size} |")
    return "\n".join(lines) + "\n"


def filesystem(path):
    """The file system type and mount of the folder the commands work in."""
    path = Path(path).resolve().as_posix()
    if platform.system() == "Linux":
        found = ("", "")
        for line in Path("/proc/self/mounts").read_text().splitlines():
            device, mount, kind = line.split()[:3]
            mount = mount.replace("\\040", " ")
            if (path + "/").startswith(mount.rstrip("/") + "/") and len(mount) >= len(found[0]):
                found = (mount, f"{kind} on {mount} ({device})")
        return found[1]
    device = run(["df", "-P", path]).stdout.decode().splitlines()[-1].split()[0]
    return first_line(["/sbin/mount"], f"{device} on ")


def host_record(work):
    machine = platform.uname()
    record = {"os": machine.system, "kernel": machine.release, "architecture": machine.machine,
              "logical_cpus": os.cpu_count(), "filesystem": filesystem(work)}
    if machine.system == "Darwin":
        record["cpu"] = first_line(["/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"])
        record["memory_bytes"] = int(first_line(["/usr/sbin/sysctl", "-n", "hw.memsize"]))
        record["os_version"] = (first_line(["/usr/bin/sw_vers", "-productVersion"]) + " ("
                                + first_line(["/usr/bin/sw_vers", "-buildVersion"]) + ")")
    else:
        cpuinfo = Path("/proc/cpuinfo").read_text()
        record["cpu"] = next(line.split(":", 1)[1].strip() for line in cpuinfo.splitlines()
                             if line.startswith("model name"))
        meminfo = Path("/proc/meminfo").read_text().split()
        record["memory_bytes"] = int(meminfo[meminfo.index("MemTotal:") + 1]) * 1024
        release = dict(line.split("=", 1) for line in Path("/etc/os-release").read_text().splitlines() if "=" in line)
        record["os_version"] = release.get("PRETTY_NAME", "").strip('"')
    return record


def check_sidecar(package):
    sidecar = package.with_name(package.name + ".sha256")
    expected = sidecar.read_text().split()[0].lower()
    actual = file_sha256(package)
    if actual != expected:
        raise ValueError(f"{package.name} has SHA-256 {actual}, its sidecar says {expected}")
    return actual


def unpack_package(package, destination):
    digest = check_sidecar(package)
    destination.mkdir()
    if package.name.endswith(".zip"):
        run(["unzip", "-q", str(package), "-d", str(destination)], env={"PATH": SYSTEM_PATH})
    elif package.name.endswith(".tar.gz"):
        run(["tar", "-xzf", str(package), "-C", str(destination)], env={"PATH": SYSTEM_PATH})
    else:
        raise ValueError(f"Unknown package type: {package.name}")
    # A package holds one folder with BUILD-INFO.json and the CLI at its top.
    roots = list(destination.iterdir())
    if len(roots) != 1 or not (roots[0] / "BUILD-INFO.json").is_file() or not (roots[0] / "afc").is_file():
        raise ValueError(f"{package.name} does not hold one bundle folder with BUILD-INFO.json and afc")
    return roots[0] / "afc", json.loads((roots[0] / "BUILD-INFO.json").read_text()), digest


def make_inputs(work, clone):
    """Copy the Rust 1.65.0 tree as ouch's setup does: `rust` without `.git`, and its `compiler`."""
    if clone is None:
        clone = work / "rust-clone"
        run(["git", "clone", "--quiet", "-b", RUST_TAG, "--depth", "1", RUST_URL, str(clone)], timeout=3600)
    commit = run(["git", "-C", str(clone), "rev-parse", "HEAD"]).stdout.decode().strip()
    if commit != RUST_COMMIT:
        raise ValueError(f"{clone} is at {commit}, not Rust {RUST_TAG} ({RUST_COMMIT})")
    if run(["git", "-C", str(clone), "status", "--porcelain"]).stdout.strip():
        raise ValueError(f"{clone} has local changes")
    shutil.copytree(clone, work / "rust", symlinks=True, ignore=lambda folder, names:
                    [".git"] if Path(folder) == clone else [])
    shutil.copytree(work / "rust" / "compiler", work / "compiler", symlinks=True)
    inputs = {}
    for name in ("rust", "compiler"):
        found = tree_inventory(work / name, name)
        kinds = [kind for kind, _ in found.values()]
        size = sum((work / path).lstat().st_size for path, (kind, _) in found.items() if kind == "file")
        inputs[name] = {"files": kinds.count("file"), "links": kinds.count("link"), "folders": kinds.count("dir"),
                        "file_bytes": size, "inventory_sha256": inventory_digest(found), "inventory": found}
    return commit, inputs


def tools_record(env, afc, ouch, hyperfine):
    def system(name, *args, contains=""):
        path = shutil.which(name, path=env["PATH"])
        return {"path": path, "version": first_line([path, *args], contains), "sha256": file_sha256(path)}

    record = {
        "afc": {"version": json.loads(run([str(afc), "version", "--json"]).stdout)["data"]["version"],
                "sha256": file_sha256(afc)},
        "ouch": {"version": first_line([str(ouch), "--version"]), "sha256": file_sha256(ouch)},
        "hyperfine": {"version": first_line([str(hyperfine), "--version"]), "sha256": file_sha256(hyperfine)},
        "tar": system("tar", "--version"),
        "zip": system("zip", "-v", contains="This is Zip"),
        "unzip": system("unzip", "-v"),
        "git": {"version": first_line(["git", "--version"])},
        "python": {"version": platform.python_version()},
    }
    if shutil.which("gzip", path=SYSTEM_PATH):
        record["gzip"] = system("gzip", "--version")
    return record


def command_path(afc, ouch):
    """PATH for the timed commands, which name the programs as ouch's script does."""
    path = f"{afc.parent}:{ouch.parent}:{SYSTEM_PATH}"
    expected = {"afc": afc, "ouch": ouch}
    for name in ("afc", "ouch", "tar", "zip", "unzip"):
        found = shutil.which(name, path=path)
        if found is None:
            raise SystemExit(f"{name} is not on {path}")
        if name in expected and Path(found).resolve() != expected[name].resolve():
            raise SystemExit(f"{name} resolves to {found}, not {expected[name]}")
        # The system tools come from the system folders, not from a package
        # manager or from a folder of the other programs.
        if name not in expected and str(Path(found).parent) not in SYSTEM_PATH.split(":"):
            raise SystemExit(f"{name} resolves to {found}, outside {SYSTEM_PATH}")
    return path


def benchmark(args):
    output = args.output.resolve()
    output.mkdir()
    work = output / "work"
    raw = output / "raw"
    work.mkdir()
    raw.mkdir()

    if args.package:
        afc, build, package_sha256 = unpack_package(args.package.resolve(), output / "package")
        if args.source and (build.get("source_commit") != args.source or build.get("source_dirty") is not False):
            raise ValueError("The package does not match the requested clean source commit.")
        arcforge = {"kind": "package", "archive": args.package.name, "archive_sha256": package_sha256,
                    "build_info": build}
    else:
        afc = args.cli.resolve()
        arcforge = {"kind": "development build", "source_commit": args.source}
    ouch = args.ouch.resolve()
    hyperfine = args.hyperfine.resolve()
    env = {"PATH": command_path(afc, ouch), "LC_ALL": "C", "HOME": str(work), "TMPDIR": str(work)}
    if platform.system() == "Darwin":
        # macOS tar stores each file's extended attributes as an AppleDouble
        # ._ entry. The inputs carry com.apple.provenance, so that would add
        # one entry per file that ArcForge and ouch do not write.
        env["COPYFILE_DISABLE"] = "1"
    commit, inputs = make_inputs(work, args.rust_clone.resolve() if args.rust_clone else None)
    report = {
        "schema_version": 1,
        "reference": {"project": "ouch", "scripts": "benchmarks/run-benchmarks.sh and setup-benchmarks.sh",
                      "warmup": WARMUP},
        "settings": {"warmup": args.warmup, "runs": args.runs or "hyperfine default (at least 10 runs and 3 s)",
                     "shell": "none", "metrics": METRICS, "max_load": args.max_load,
                     "environment": {key: value for key, value in env.items() if key in {"LC_ALL", "COPYFILE_DISABLE"}},
                     "busy_processes": list(BUSY_PROCESSES)},
        "host": host_record(work),
        "arcforge": arcforge,
        "tools": tools_record(env, afc, ouch, hyperfine),
        "inputs": {"rust_tag": RUST_TAG, "rust_commit": commit,
                   **{name: {key: value for key, value in record.items() if key != "inventory"}
                      for name, record in inputs.items()}},
        "extraction_inputs": {},
        "cases": [],
    }
    for archive, command in EXTRACTION_INPUTS.items():
        run(shlex.split(command), cwd=work, env=env, timeout=1800)
        form = "zip" if archive.endswith(".zip") else "tar.gz" if archive.endswith(".tar.gz") else "tar"
        source = "rust" if form == "tar" else "compiler"
        found, details = archive_details(work / archive, form)
        mismatch = differences(inputs[source]["inventory"], found)
        if mismatch["count"]:
            raise ValueError(f"{command} did not round-trip: {mismatch}")
        report["extraction_inputs"][archive] = {"command": command, **details}

    selected = [case for case in cases() if not args.case or case.id in args.case]
    for case in selected:
        expected = inputs[case.source]["inventory"]
        record = {"id": case.id, "kind": case.kind, "format": case.format, "source": case.source, "rows": []}
        metadata = None
        if case.kind == "extract":
            metadata = archive_metadata(work / case.archive, case.format)
            record["archive_bytes"] = report["extraction_inputs"][case.archive]["bytes"]
        passing = []
        for row in case.rows:
            validation = validate(case, row, work, env, expected, metadata)
            record["rows"].append({"tool": row.tool, "name": row.name, "command": row.command,
                                   "prepare": row.prepare, "prints_names": row.prints_names,
                                   "validation": validation})
            if validation["round_trip"]:
                passing.append(row)
            print(f"{case.id}: {row.name}: {'round trip' if validation['round_trip'] else 'FAILED'}", flush=True)
        if passing:
            record["load_before"] = wait_until_quiet(args.max_load, BUSY_PROCESSES, args.poll)
            argv = hyperfine_argv(hyperfine, case, passing, raw, args.warmup, args.runs)
            subprocess.run(argv, cwd=work, env=env, stdin=subprocess.DEVNULL, check=True)
            record["load_after"] = os.getloadavg()
            record["busy_after"] = busy(BUSY_PROCESSES)
            timings = {row["name"]: row for row in summarize(json.loads((raw / f"{case.id}.json").read_text()))}
            for row in record["rows"]:
                if row["name"] in timings:
                    row["timing"] = timings[row["name"]]
        subprocess.run(["/bin/sh", "-c", "rm -rf output output.tar output.tar.gz output.zip"], cwd=work, check=True)
        report["cases"].append(record)

    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    (output / "summary.md").write_text(results_table(report["cases"]))
    if not args.keep_inputs:
        shutil.rmtree(work)
    failed = [f"{case['id']}: {row['name']}" for case in report["cases"] for row in case["rows"]
              if not row["validation"]["round_trip"]]
    if failed:
        print("Round trip failed for " + "; ".join(failed), file=sys.stderr)
        return 1
    return 0


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    cli = parser.add_mutually_exclusive_group(required=True)
    cli.add_argument("--package", type=Path, help="ArcForge package archive with its .sha256 sidecar beside it")
    cli.add_argument("--cli", type=Path, help="An afc binary that is not from a package; recorded as such")
    parser.add_argument("--source", help="Require the package to be built from this clean commit")
    parser.add_argument("--ouch", type=Path, required=True)
    parser.add_argument("--hyperfine", type=Path, required=True)
    parser.add_argument("--rust-clone", type=Path,
                        help=f"An existing `git clone -b {RUST_TAG} --depth 1 {RUST_URL}`; cloned when omitted")
    parser.add_argument("--output", type=Path, required=True, help="A new folder for the report and the work")
    parser.add_argument("--case", action="append", choices=CASE_IDS, help="Run only this case; repeatable")
    parser.add_argument("--warmup", type=int, default=WARMUP)
    parser.add_argument("--runs", type=int, help="Exact runs per command; hyperfine chooses when omitted")
    parser.add_argument("--max-load", type=float, default=3.0,
                        help="Wait before each case until the 1-minute load is below this; 0 waits for nothing")
    parser.add_argument("--poll", type=int, default=120, help="Seconds between load checks")
    parser.add_argument("--keep-inputs", action="store_true", help="Keep the work folder with the inputs")
    return parser.parse_args(argv)


if __name__ == "__main__":
    sys.exit(benchmark(parse_args()))
