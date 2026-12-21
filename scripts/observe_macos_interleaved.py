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


def main():
    key = "interleaved"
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

    command = [sys.executable, "-Bu", __file__, "--compare"]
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


def orders(count):
    # A balanced Latin square and its reversals. In odd dimensions each
    # position occurs twice per tool, as does each directed adjacent pair.
    assert count in (3, 5)
    offsets = (0, 1, -1, 2, -2)[:count]
    out = []
    for i in range(count):
        turn = [(i+j) % count for j in offsets]
        out.extend([turn, list(reversed(turn))])
    return out * (2 if count == 3 else 1)


def measure(case, inputs, work, envs, driver):
    import resource
    import shlex
    import statistics

    trials = {}
    meta = driver.archive_metadata(work / case.archive, case.format) if case.kind == "extract" else None
    for row in case.rows:
        if row.tool == "arcforge":
            for build in ("baseline", "ordered"):
                name = row.name.replace("afc", build)
                trials[name] = (row, envs[build])
        elif row.name == "ouch":
            trials["ouch"] = (row, envs["ordered"])

    report = {"case": case.id, "groups": [], "checks": {}, "warmups": 4}
    def inspect(phase):
        checks = {}
        for label, (row, env) in trials.items():
            value = driver.validate(case, row, work, env, inputs[case.source]["inventory"], meta)
            assert value["round_trip"], (label, value)
            checks[label] = value
        report["checks"][phase] = checks

    inspect("before")
    report["load_before"] = driver.wait_until_quiet(3, driver.BUSY_PROCESSES, 20)
    ordering = orders(len(trials))
    labels = list(trials)
    for position, group in enumerate(ordering[:4] + ordering):
        round_data = {}
        for order in group:
            name = labels[order]
            row, env = trials[name]
            subprocess.run(["/bin/sh", "-ec", row.prepare], cwd=work, env=env, check=True)
            argv = shlex.split(row.command)
            start_cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
            start = time.monotonic_ns()
            subprocess.run(argv, env=env, cwd=work, stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
            elapsed = time.monotonic_ns() - start
            end_cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
            round_data[name] = {"ns": elapsed, "user_s": end_cpu.ru_utime-start_cpu.ru_utime,
                                "system_s": end_cpu.ru_stime-start_cpu.ru_stime}
        if position >= 4:
            report["groups"].append(round_data)
    report["load_after"] = os.getloadavg()
    assert not driver.busy(driver.BUSY_PROCESSES)
    inspect("after")
    for label in labels:
        values = [g[label]["ns"] / 1e6 for g in report["groups"]]
        print(case.id, label, len(values), round(statistics.median(values), 2), "ms", flush=True)
    return report


def compare():
    import shlex
    sys.path.insert(0, str(Path("ordered/scripts").resolve()))
    import benchmark_ouch_comparison as driver

    work = results / "work"
    work.mkdir()
    with (results/"groups.jsonl").open("x") as log:
        envs = {}
        hashes = {}
        for version in ("baseline", "ordered"):
            program = tools / version / "afc"
            envs[version] = dict(PATH=driver.command_path(program, tools / "ouch"), LC_ALL="C",
                                 HOME=str(work), TMPDIR=str(work), COPYFILE_DISABLE="1")
            hashes[version] = driver.file_sha256(program)
        hashes["ouch"] = driver.file_sha256(tools / "ouch")
        commit, inputs = driver.make_inputs(work, tools / "rust-clone")
        archives = {}
        for archive, command in driver.EXTRACTION_INPUTS.items():
            driver.run(shlex.split(command), cwd=work, env=envs["ordered"], timeout=1800)
            form = archive.removeprefix("input.")
            source = "rust" if form == "tar" else "compiler"
            found, details = driver.archive_details(work/archive, form)
            assert not driver.differences(inputs[source]["inventory"], found)["count"]
            archives[archive] = {"bytes": details["bytes"], "sha256": driver.file_sha256(work/archive)}
        contents = {key:v["inventory_sha256"] for key,v in inputs.items()}
        print(json.dumps(dict(commit=commit, programs=hashes, inputs=contents, archives=archives)), file=log, flush=True)
        for case in driver.cases():
            row = measure(case, inputs, work, envs, driver)
            for path, entry in archives.items():
                assert driver.file_sha256(work/path) == entry["sha256"]
            print(json.dumps(row), file=log, flush=True)


results = Path(os.environ["RUNNER_TEMP"]) / "results"
tools = Path(os.environ["RUNNER_TEMP"]) / "bench"
if __name__ == "__main__":
    if len(sys.argv) == 1:
        main()
    else:
        assert sys.argv[1:] == ["--compare"]
        compare()
