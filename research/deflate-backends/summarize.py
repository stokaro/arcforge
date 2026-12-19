"""Print the Markdown tables of a run.py report.

    python3 -I summarize.py levels levels.json [--baseline deflate-miniz]
    python3 -I summarize.py parallel parallel.json
    python3 -I summarize.py afc REPORT/report.json

Times are the median of a round's timed runs; a cell gives each round's
median, separated by a slash. `levels` gives CPU time (user plus system),
which on one thread is the wall time without the waits of a busy machine;
`parallel` gives wall time and CPU time.
"""

import argparse
import json
from collections import defaultdict


def fmt_ms(value):
    return f"{value:,.0f}" if value >= 100 else f"{value:.1f}"


def rounds(values):
    return " / ".join(fmt_ms(value) for value in values)


def levels(report, baseline):
    # (input name, kind, level) -> binary -> {"bytes": n, "compress": [..], "decompress": [..]}
    table = defaultdict(lambda: defaultdict(lambda: {"compress": [], "decompress": []}))
    names = []
    for run in report["runs"]:
        name = run["binary"]
        if name not in names:
            names.append(name)
        body = run["report"]
        folder = body["files"]["path"].rstrip("/").split("/")[-1]
        for row in body["results"]:
            cell = table[(folder, row["input"], row["level"])][name]
            cell["bytes"] = row["compressed_bytes"]
            cell["compress"].append(row["compress"]["cpu_ms"]["median"])
            cell["decompress"].append(row["decompress"]["cpu_ms"]["median"])
    others = [name for name in names if name != baseline]
    for folder, kind in sorted({(key[0], key[1]) for key in table}):
        print(f"\n{folder}, {'each file alone, as ZIP' if kind == 'files' else 'the TAR as one gzip stream'}\n")
        header = ["Level", f"{baseline} bytes"]
        for name in others:
            header += [f"{name} bytes", "size"]
        header += [f"{baseline} compress"] + [f"{name} compress" for name in others]
        header += [f"{baseline} decompress"] + [f"{name} decompress" for name in others]
        print("| " + " | ".join(header) + " |")
        print("| " + " | ".join(["---"] + ["---:"] * (len(header) - 1)) + " |")
        for level in sorted({key[2] for key in table if key[:2] == (folder, kind)}):
            cells = table[(folder, kind, level)]
            base = cells[baseline]
            row = [str(level), f"{base['bytes']:,}"]
            for name in others:
                change = (cells[name]["bytes"] - base["bytes"]) / base["bytes"] * 100
                row += [f"{cells[name]['bytes']:,}", f"{change:+.2f} %"]
            row += [rounds(base["compress"])] + [rounds(cells[name]["compress"]) for name in others]
            row += [rounds(base["decompress"])] + [rounds(cells[name]["decompress"]) for name in others]
            print("| " + " | ".join(row) + " |")


def parallel(report):
    table = defaultdict(lambda: {"wall": [], "cpu": []})
    order = []
    for run in report["runs"]:
        body = run["report"]
        tar = body["tar"]["path"].rstrip("/").split("/")[-1]
        for row in body["results"]:
            key = (tar, run["binary"], row["writer"])
            if key not in order:
                order.append(key)
            table[key]["bytes"] = row["compressed_bytes"]
            table[key]["wall"].append(row["timing"]["wall_ms"]["median"])
            table[key]["cpu"].append(row["timing"]["cpu_ms"]["median"])
    for tar in dict.fromkeys(key[0] for key in order):
        first = next(key for key in order if key[0] == tar)
        base = table[first]["bytes"]
        print(f"\n{tar}, sizes against {first[2]} of {first[1]}\n")
        print("| Binary | Writer | Bytes | Size | Wall ms | CPU ms |")
        print("| --- | --- | ---: | ---: | ---: | ---: |")
        for key in order:
            if key[0] != tar:
                continue
            cell = table[key]
            change = (cell["bytes"] - base) / base * 100
            print(f"| {key[1]} | {key[2]} | {cell['bytes']:,} | {change:+.2f} % "
                  f"| {rounds(cell['wall'])} | {rounds(cell['cpu'])} |")


def afc(report):
    cells = defaultdict(list)
    order = []
    for row in report["rounds"]:
        key = (row["case"], row["build"])
        if key not in order:
            order.append(key)
        cells[key].append(row)
    print("| Case | Build | Wall, mean ± σ | Median | User | System | Peak memory | Archive bytes |")
    print("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for case, build in order:
        rows = cells[(case, build)]
        wall = " / ".join(f"{row['wall']['mean'] * 1000:,.1f} ± {row['wall']['stddev'] * 1000:.1f}"
                          for row in rows)
        median = " / ".join(f"{row['wall']['median'] * 1000:,.1f}" for row in rows)
        user = " / ".join(f"{row['user']['mean'] * 1000:,.0f}" for row in rows)
        system = " / ".join(f"{row['system']['mean'] * 1000:,.0f}" for row in rows)
        peak = " / ".join(f"{row['peak_bytes']['mean'] / 2**20:.1f}" for row in rows)
        check = report["validations"].get(f"{case} {build}", {})
        size = f"{check['bytes']:,}" if "bytes" in check else ""
        print(f"| {case} | {build} | {wall} | {median} | {user} | {system} | {peak} MiB | {size} |")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["levels", "parallel", "afc"])
    parser.add_argument("report")
    parser.add_argument("--baseline", default="deflate-miniz")
    args = parser.parse_args()
    with open(args.report) as stream:
        report = json.load(stream)
    if args.mode == "levels":
        levels(report, args.baseline)
    elif args.mode == "parallel":
        parallel(report)
    else:
        afc(report)


if __name__ == "__main__":
    main()
