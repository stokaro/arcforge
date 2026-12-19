"""Run the measurement program built with each backend, in rounds, and keep
every report with the host and its load (#874, #875).

    python3 -I run.py levels --bin-dir BIN --rounds 2 --runs 3 \\
        --input compiler compiler.tar --input Corpus corpus.tar \\
        --binary deflate-miniz --binary deflate-zlib-rs-detect --out levels.json
    python3 -I run.py parallel --bin-dir BIN --rounds 2 --runs 5 \\
        --tar compiler.tar --threads 1,2,4,8 --blocks 131072 \\
        --binary deflate-zlib-rs-detect-gzp --out parallel.json --keep OUT
    python3 -I run.py ways --bin-dir BIN --rounds 3 --runs 3 \
        --input compiler compiler.tar --input Corpus corpus.tar \
        --binary deflate-zlib-rs-detect --ways m1-9,z1-9 --out ways.json
    python3 -I run.py files --bin-dir BIN --rounds 1 --runs 5 --folder Corpus \
        --binary deflate-zlib-rs-detect --ways m1,z1,z2,m2 --out files.json

Each round runs every binary on every input once, so the binaries take turns
and a change in the machine's load falls on all of them.
"""

import argparse
import json
import os
import platform
import subprocess
import time
from pathlib import Path


def host():
    record = {"system": platform.system(), "release": platform.release(),
              "machine": platform.machine(), "cpus": os.cpu_count()}
    if platform.system() == "Darwin":
        for key in ("machdep.cpu.brand_string", "hw.model"):
            record[key] = subprocess.run(["sysctl", "-n", key], capture_output=True,
                                         text=True).stdout.strip()
    else:
        with open("/proc/cpuinfo") as info:
            record["cpu"] = next((line.split(":", 1)[1].strip() for line in info
                                  if line.startswith("model name")), "")
    return record


def run(argv):
    before = os.getloadavg()
    started = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    result = subprocess.run(argv, capture_output=True, text=True, check=True)
    return {"argv": argv, "started": started, "load_before": before,
            "load_after": os.getloadavg(), "report": json.loads(result.stdout)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["levels", "parallel", "ways", "files"])
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--binary", action="append", required=True)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--input", nargs=2, action="append", metavar=("FOLDER", "TAR"))
    parser.add_argument("--levels", default="1-9")
    parser.add_argument("--ways", default="m1-9,z1-9")
    parser.add_argument("--tar", action="append")
    parser.add_argument("--folder", action="append")
    parser.add_argument("--level", default="6")
    parser.add_argument("--threads")
    parser.add_argument("--blocks", default="131072")
    parser.add_argument("--keep", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    runs = []
    for round_index in range(args.rounds):
        for name in args.binary:
            binary = str(args.bin_dir / name)
            if args.mode == "levels":
                for folder, tar in args.input:
                    argv = [binary, "levels", folder, tar, "--levels", args.levels,
                            "--runs", str(args.runs)]
                    runs.append({"round": round_index + 1, "binary": name, **run(argv)})
            elif args.mode == "files":
                for folder in args.folder:
                    argv = [binary, "files", folder, "--ways", args.ways, "--runs", str(args.runs)]
                    runs.append({"round": round_index + 1, "binary": name, **run(argv)})
            elif args.mode == "ways":
                for folder, tar in args.input:
                    argv = [binary, "ways", folder, tar, "--ways", args.ways,
                            "--runs", str(args.runs)]
                    if args.threads:
                        argv += ["--threads", args.threads]
                    runs.append({"round": round_index + 1, "binary": name, **run(argv)})
            else:
                for tar in args.tar:
                    keep = args.keep / f"round{round_index + 1}-{name}-{Path(tar).stem}"
                    argv = [binary, "parallel", tar, str(keep), "--level", args.level,
                            "--runs", str(args.runs), "--blocks", args.blocks]
                    if args.threads:
                        argv += ["--threads", args.threads]
                    runs.append({"round": round_index + 1, "binary": name, **run(argv)})
    args.out.write_text(json.dumps({"host": host(), "runs": runs}, indent=1) + "\n")


if __name__ == "__main__":
    main()
