"""Run both releases on a single idle macOS VM and retain every sample."""

import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time


def task_busy(names):
    result=[]
    for name in names:
        code=subprocess.run(["pgrep","-x",name],stdout=subprocess.DEVNULL).returncode
        if code not in [0,1]:raise RuntimeError('pgrep failed')
        if code==0: result.append(name)
    return result

def sample(history,initial):
    result=subprocess.check_output(["/usr/sbin/iostat","-C","-c","2","-w","1"],text=True)
    stats=result.strip().splitlines()[-1].split()
    if not all(name in result for name in ("us","sy","id")):raise ValueError("unrecognized iostat headers")
    cpu=list(map(int,stats[-6:-3]))
    assert len(cpu)==3 and 97<=sum(cpu)<=103
    names=["cargo","rustc","xtask"]
    if initial:names.append("hyperfine")
    record=dict(time=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
                load=os.getloadavg(),busy=task_busy(names),user=cpu[0],system=cpu[1],idle=cpu[2])
    print(json.dumps(record),file=history,flush=True)
    return record


def measure(version, revision, cases=()):
    key = version + ("-repeat" if cases else "")
    target = results / key
    with (results / (key + "-preflight.jsonl")).open("x") as samples:
        held = 0
        while held < 4:
            rec = sample(samples, True)
            if not rec["busy"] and rec["load"][0] < 3 and rec["idle"] >= 80:
                held += 1
            else:
                held = 0
            print(key, "preflight", rec, flush=True)
            if held < 4:
                time.sleep(19)

    if shutil.disk_usage(results).free < 4 * 1024**3:
        raise OSError("Need 4 GiB free before starting")

    command = [
        sys.executable, "-Bu", "ordered/scripts/benchmark_ouch_comparison.py",
        "--cli", str(tools / version / "afc"), "--source", revision,
        "--ouch", str(tools / "ouch"), "--hyperfine", str(tools / "hyperfine"),
        "--rust-clone", str(tools / "rust-clone"), "--max-load", "3",
        "--poll", "25", "--output", str(target),
    ]
    for case in cases:
        command.extend(["--case", case])
    with (results / (key + "-load.jsonl")).open("x") as history:
        with subprocess.Popen(command) as process:
            while True:
                rec = sample(history, False)
                try:
                    code = process.wait(timeout=19)
                    break
                except subprocess.TimeoutExpired:
                    continue
    if code:
        raise SystemExit(code)
    report = json.loads((target / "report.json").read_text())
    noisy = []
    for case in report["cases"]:
        assert case["load_before"][0] < 3 and not case["busy_after"]
        assert all(r["validation"]["round_trip"] for r in case["rows"])
        assert all(r["timing"]["runs"] >= 10 for r in case["rows"])
        maximum = max(r["timing"]["stddev_s"] / r["timing"]["mean_s"] for r in case["rows"])
        if maximum > 0.1:
            noisy.append(case["id"])
        print(key, case["id"], "max CV", maximum, flush=True)
    return noisy


results = Path(os.environ["RUNNER_TEMP"]) / "results"
tools = Path(os.environ["RUNNER_TEMP"]) / "bench"
for source in ("baseline", "ordered"):
    commit = subprocess.check_output(["git", "-C", source, "rev-parse", "HEAD"], text=True).strip()
    repeat = measure(source, commit)
    if repeat:
        measure(source, commit, repeat)
