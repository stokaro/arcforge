"""Print the Markdown tables of a run.py report.

    python3 -I summarize.py levels levels.json [--baseline deflate-miniz]
    python3 -I summarize.py parallel parallel.json
    python3 -I summarize.py afc REPORT/report.json
    python3 -I summarize.py ways ways-mac.json ways-linux.json --zip m1,m2,z5,... --tar m1,z3,...
    python3 -I summarize.py candidates ways-mac.json ways-linux.json

`ways` takes the lowest of the rounds' medians, and compares each level's
way, as `--zip` and `--tar` name them, with miniz_oxide at that level as
ArcForge wrote it before: each file alone for ZIP, and the TAR on one
thread for TAR.GZ, against the parallel writer now. `candidates` lists,
for each level and writer, the ways within 1 percent of that size on both
inputs with their CPU time summed over the inputs on each host.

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


def way_cells(report):
    """(folder, input, way) -> {"bytes", "compress", "wall", "decompress"},
    each time the lowest of the rounds' medians."""
    table = defaultdict(lambda: {"compress": [], "wall": [], "decompress": []})
    for run in report["runs"]:
        body = run["report"]
        folder = body["files"]["path"].rstrip("/").split("/")[-1]
        for row in body["results"]:
            cell = table[(folder, row["input"], row["way"])]
            cell["bytes"] = row["compressed_bytes"]
            cell["compress"].append(row["compress"]["cpu_ms"]["median"])
            cell["wall"].append(row["compress"]["wall_ms"]["median"])
            if "decompress" in row:
                cell["decompress"].append(row["decompress"]["cpu_ms"]["median"])
    return {key: {"bytes": cell["bytes"], "compress": min(cell["compress"]),
                  "wall": min(cell["wall"]),
                  "decompress": min(cell["decompress"]) if cell["decompress"] else None}
            for key, cell in table.items()}


def way_name(short):
    backend = {"m": "miniz_oxide", "z": "zlib-rs"}[short[0]]
    return f"{backend} {short[1:]}"


def change(now, before):
    return f"{(now - before) / before * 100:+.2f} %"


def ways(reports, zip_ways, tar_ways):
    """A size table, the same on every host, then a time table per report."""
    hosts = [way_cells(report) for report in reports]
    folders = ["compiler", "Corpus"]
    writers = [("files", "files", zip_ways), ("tar-one-thread", "tar-blocks", tar_ways)]

    def cell(cells, level, before_shape, now_shape, short, folder):
        before = cells[(folder, before_shape, f"miniz_oxide {level}")]
        now = cells[(folder, now_shape, way_name(short))]
        return before, now

    print("\nBytes now, and the change against miniz_oxide at that level before\n")
    print("| Level | ZIP | `compiler` | Corpus | TAR.GZ | `compiler` | Corpus |")
    print("| ---: | --- | ---: | ---: | --- | ---: | ---: |")
    for level in range(1, 10):
        row = [str(level)]
        for before_shape, now_shape, chosen in writers:
            short = chosen[level - 1]
            row.append(way_name(short))
            for folder in folders:
                sizes = {cell(cells, level, before_shape, now_shape, short, folder)[1]["bytes"]
                         for cells in hosts}
                assert len(sizes) == 1, "the hosts wrote different bytes"
                before, now = cell(hosts[0], level, before_shape, now_shape, short, folder)
                row.append(f"{now['bytes']:,} ({change(now['bytes'], before['bytes'])})")
        print("| " + " | ".join(row) + " |")
    for report, cells in zip(reports, hosts):
        print(f"\n{report['host']['system']}: ZIP, CPU ms before → now; TAR.GZ, ms on one"
              " thread before → CPU (wall) ms of the parallel writer now\n")
        print("| Level | ZIP `compiler` | ZIP Corpus | TAR.GZ `compiler` | TAR.GZ Corpus |")
        print("| ---: | ---: | ---: | ---: | ---: |")
        for level in range(1, 10):
            row = [str(level)]
            for folder in folders:
                before, now = cell(cells, level, "files", "files", zip_ways[level - 1], folder)
                row.append(f"{fmt_ms(before['compress'])} → {fmt_ms(now['compress'])}")
            for folder in folders:
                before, now = cell(cells, level, "tar-one-thread", "tar-blocks",
                                   tar_ways[level - 1], folder)
                row.append(f"{fmt_ms(before['wall'])} → {fmt_ms(now['compress'])}"
                           f" ({fmt_ms(now['wall'])})")
            print("| " + " | ".join(row) + " |")
        slower_and_larger = []
        for level in range(1, 10):
            for (before_shape, now_shape, chosen), time in zip(writers, ["compress", "wall"]):
                for folder in folders:
                    before, now = cell(cells, level, before_shape, now_shape,
                                       chosen[level - 1], folder)
                    if now["bytes"] > before["bytes"] and now[time] > before[time]:
                        slower_and_larger.append((level, now_shape, folder))
        print(f"\nSlower and larger than before: {slower_and_larger or 'none'}")


def candidates(reports):
    hosts = [way_cells(report) for report in reports]
    folders = ["compiler", "Corpus"]
    for title, shape, before_shape in [("ZIP", "files", "files"),
                                       ("TAR.GZ", "tar-blocks", "tar-one-thread")]:
        print(f"\n{title}: CPU ms summed over both inputs, Mac / laptop; * faster on both\n")
        print("| Level | Ways within 1 percent |")
        print("| ---: | --- |")
        for level in range(1, 10):
            base = f"miniz_oxide {level}"
            found = []
            for way in [base] + [f"zlib-rs {k}" for k in range(level, 10)]:
                cells = hosts[0]
                if any(cells[(folder, shape, way)]["bytes"]
                       > 1.01 * cells[(folder, before_shape, base)]["bytes"] for folder in folders):
                    continue
                sums = [sum(host[(folder, shape, way)]["compress"] for folder in folders)
                        for host in hosts]
                found.append((way, sums))
            today = found[0][1]
            text = []
            for way, sums in found:
                mark = "*" if all(now < old for now, old in zip(sums, today)) else ""
                text.append(f"{way} {' / '.join(fmt_ms(value) for value in sums)}{mark}")
            print(f"| {level} | {'; '.join(text)} |")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["levels", "parallel", "afc", "ways", "candidates"])
    parser.add_argument("report", nargs="+")
    parser.add_argument("--baseline", default="deflate-miniz")
    parser.add_argument("--zip")
    parser.add_argument("--tar")
    args = parser.parse_args()
    reports = []
    for path in args.report:
        with open(path) as stream:
            reports.append(json.load(stream))
    report = reports[0]
    if args.mode == "ways":
        ways(reports, args.zip.split(","), args.tar.split(","))
    elif args.mode == "candidates":
        candidates(reports)
    elif args.mode == "levels":
        levels(report, args.baseline)
    elif args.mode == "parallel":
        parallel(report)
    else:
        afc(report)


if __name__ == "__main__":
    main()
