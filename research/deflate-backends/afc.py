"""Time afc builds beside ouch with hyperfine, in rounds (#874, #875).

    python3 -I afc.py --work WORK --hyperfine HYPERFINE --ouch OUCH \\
        --build miniz=/path/afc --build zlib-rs=/path/afc --rounds 2 \\
        --case zip-create --case targz-create --out REPORT_DIR

WORK holds `compiler`, the tree to archive, and `input.zip` and
`input.tar.gz`, which Info-ZIP and the system tar made from it. Each round
times every case with every build and then with ouch, so a change in the
machine's load falls on all of them. Before the first round each command
runs once and what it wrote is read back with Python's own readers, which
share no code with any of the tools, and checked against the tree; a gzip
is also tested with `gzip -t` and listed with bsdtar where it is installed.
The helpers come from scripts/benchmark_ouch_comparison.py, so the checks
are those of the comparison page.
"""

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import benchmark_ouch_comparison as ouch_page  # noqa: E402

CASES = {
    "zip-create": ("create", "zip", "output.zip", ["create", "output.zip", "compiler"],
                   ["compress", "compiler", "output.zip"]),
    "targz-create": ("create", "tar.gz", "output.tar.gz", ["create", "output.tar.gz", "compiler"],
                     ["compress", "compiler", "output.tar.gz"]),
    "zip-extract": ("extract", "zip", "output", ["extract", "input.zip", "-o", "output"],
                    ["decompress", "input.zip", "--dir", "output"]),
    "targz-extract": ("extract", "tar.gz", "output", ["extract", "input.tar.gz", "-o", "output"],
                      ["decompress", "input.tar.gz", "--dir", "output"]),
}
BUILD_TOOLS = ("cargo", "rustc", "xtask")


def sha256(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def environment(work, tool):
    env = {"PATH": f"{Path(tool).parent}:/usr/bin:/bin", "LC_ALL": "C",
           "HOME": str(work), "TMPDIR": str(work)}
    if platform.system() == "Darwin":
        env["COPYFILE_DISABLE"] = "1"
    return env


def check_gzip(path):
    """What other gzip readers say about a written .tar.gz."""
    record = {}
    result = subprocess.run(["gzip", "-t", str(path)], capture_output=True, text=True)
    record["gzip -t"] = result.returncode
    bsdtar = shutil.which("bsdtar")
    if bsdtar:
        result = subprocess.run([bsdtar, "-tzf", str(path)], capture_output=True)
        record["bsdtar -tzf"] = result.returncode
    result = subprocess.run(["tar", "-tzf", str(path)], capture_output=True)
    record["tar -tzf"] = result.returncode
    with open(path, "rb") as stream:
        record["gzip header"] = stream.read(10).hex()
    return record


def validate(work, case, tool, argv, expected):
    kind, form, output, _, _ = CASES[case]
    target = work / output
    subprocess.run(["rm", "-rf", str(target)], check=True)
    result = subprocess.run([tool, *argv], cwd=work, env=environment(work, tool),
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=1800)
    record = {"exit_code": result.returncode}
    if result.returncode != 0:
        record["error"] = result.stderr.decode("utf-8", "replace")[-2000:]
        return record
    if kind == "create":
        found, details = ouch_page.archive_details(target, form)
        record.update(details)
        if form == "tar.gz":
            record["readers"] = check_gzip(target)
    else:
        found = ouch_page.extracted_inventory(target, "compiler")
    mismatch = ouch_page.differences(expected, found)
    record["mismatches"] = mismatch
    record["round_trip"] = mismatch["count"] == 0
    subprocess.run(["rm", "-rf", str(target)], check=True)
    return record


def wait_quiet(max_load, builds):
    """Wait, at most an hour, until no build runs, where `builds` asks for
    that, and the 1-minute load is below `max_load`, where it is set."""
    waited = 0
    while waited < 3600:
        busy = builds and any(
            subprocess.run(["pgrep", "-x", name], capture_output=True).returncode == 0
            for name in BUILD_TOOLS)
        if not busy and (max_load <= 0 or os.getloadavg()[0] < max_load):
            break
        time.sleep(15)
        waited += 15
    return waited


def hyperfine(args, work, tool, argv, prepare, export):
    command = " ".join([tool, *argv])
    started = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    before = os.getloadavg()
    subprocess.run([args.hyperfine, "-N", "--warmup", str(args.warmup), "--min-runs", str(args.runs),
                    "--prepare", prepare, "--export-json", str(export), command],
                   cwd=work, env=environment(work, tool), check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # hyperfine 2's export: a summary of each measured quantity.
    summary = json.loads(export.read_text())["results"][0]["summary"]
    keep = {"runs": summary["time_wall_clock"]["count"]}
    for name, key in (("wall", "time_wall_clock"), ("user", "time_user"),
                      ("system", "time_system"), ("cpu", "time_cpu"),
                      ("peak_bytes", "memory_peak_resident"), ("instructions", "instructions")):
        if key in summary:
            keep[name] = {stat: summary[key][stat]
                          for stat in ("mean", "stddev", "median", "min", "max")}
    return {"command": command, "started": started, "load_before": before,
            "load_after": os.getloadavg(), **keep}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--hyperfine", required=True)
    parser.add_argument("--ouch")
    parser.add_argument("--build", action="append", required=True, metavar="NAME=PATH")
    parser.add_argument("--case", action="append", choices=sorted(CASES), required=True)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--warmup", type=int, default=4)
    parser.add_argument("--runs", type=int, default=10)
    parser.add_argument("--max-load", type=float, default=0)
    parser.add_argument("--wait-for-builds", action="store_true")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    work = args.work.resolve()
    builds = dict(item.split("=", 1) for item in args.build)
    tools = dict(builds)
    if args.ouch:
        tools["ouch"] = args.ouch
    (args.out / "raw").mkdir(parents=True, exist_ok=True)
    expected = ouch_page.tree_inventory(work / "compiler", "compiler")
    report = {
        # The machine without its network name.
        "host": {key: value for key, value in platform.uname()._asdict().items()
                 if key != "node"},
        "cpus": os.cpu_count(),
        "tools": {name: {"path": path, "sha256": sha256(path)} for name, path in tools.items()},
        "inputs": {
            "compiler": ouch_page.inventory_digest(expected),
            **{name: {"bytes": (work / name).stat().st_size, "sha256": sha256(work / name)}
               for name in ("input.zip", "input.tar.gz") if (work / name).exists()},
        },
        "validations": {},
        "rounds": [],
    }
    for case in args.case:
        for name, tool in tools.items():
            argv = CASES[case][4 if name == "ouch" else 3]
            report["validations"][f"{case} {name}"] = validate(work, case, tool, argv, expected)
    (args.out / "report.json").write_text(json.dumps(report, indent=1) + "\n")
    failed = [key for key, value in report["validations"].items() if not value.get("round_trip")]
    for round_index in range(1, args.rounds + 1):
        for case in args.case:
            for name, tool in tools.items():
                if f"{case} {name}" in failed:
                    continue
                waited = wait_quiet(args.max_load, args.wait_for_builds)
                argv = CASES[case][4 if name == "ouch" else 3]
                export = args.out / "raw" / f"round{round_index}-{case}-{name}.json"
                row = hyperfine(args, work, tool, argv, f"rm -rf {CASES[case][2]}", export)
                report["rounds"].append({"round": round_index, "case": case, "build": name,
                                         "waited_seconds": waited, **row})
                (args.out / "report.json").write_text(json.dumps(report, indent=1) + "\n")
    (args.out / "report.json").write_text(json.dumps(report, indent=1) + "\n")
    for key in failed:
        print(f"failed the round trip: {key}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
