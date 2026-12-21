"""Check the scheduled desktop ZIP64 or workspace replay against its timing budgets."""

import argparse
import json
from pathlib import Path
import re
from statistics import median


OPEN = re.compile(
    r'^(?:test (?:tests::)?large_open::measure_desktop_open \.\.\. )?'
    r'DESKTOP \| ZIP64, (\d+) entries \| \d+ statuses \| first progress (\d+) ms'
    r' \| longest gap (\d+) ms before ".*" \| preparing the list (\d+) ms \| total (\d+) ms \|$',
    re.MULTILINE,
)
STOP = re.compile(
    r'^DESKTOP-CANCEL \| ZIP64, 200000 entries, Stop while (.*?) \| '
    r'(?:Stop shown after \d+ ms \| )?the next open done (\d+) ms after Stop \|$',
    re.MULTILINE,
)
STAGES = ("reading", "checking", "preparing the list", "a read stalls")
LIMITS = {
    "200000.progress_ms": 250,
    "200000.longest_gap_ms": 500,
    "200000.total_ms": 8000,
    "1000000.progress_ms": 250,
    "1000000.longest_gap_ms": 500,
    "1000000.total_ms": 20000,
    **{f"stop.{stage}_ms": 250 for stage in STAGES},
    "index.first_rows_ms": 3000,
    "index.indexed_ms": 4000,
    "index.page_ms": 250,
    "index.stop_to_next_row_ms": 250,
    "index.filter_ms": 350,
    "index.select_ms": 250,
    "index.frame_p95_ms": 50,
}


def read_repeat(path):
    log = path.read_text(encoding="utf-8")
    if "test result: ok. 1 passed; 0 failed" not in log:
        raise ValueError(f"{path.name}: the functional replay did not pass")
    opens = OPEN.findall(log)
    stops = STOP.findall(log)
    if sorted(row[0] for row in opens) != ["1000000", "200000"]:
        raise ValueError(f"{path.name}: expected one complete measurement for each ZIP64 size")
    if sorted(stage for stage, _ in stops) != sorted(STAGES):
        raise ValueError(f"{path.name}: expected one measurement for each Stop stage")
    sample = {}
    for count, first, gap, preparing, total in opens:
        sample[f"{count}.progress_ms"] = int(first)
        sample[f"{count}.longest_gap_ms"] = int(gap)
        sample[f"{count}.preparing_ms"] = int(preparing)
        sample[f"{count}.total_ms"] = int(total)
    sample.update((f"stop.{stage}_ms", int(value)) for stage, value in stops)
    return sample


def read_workspace(path):
    log = path.read_text(encoding="utf-8")
    marker = "DESKTOP-INDEX | "
    if log.count(marker) != 1 or log.count("test result: ok. 1 passed; 0 failed") != 1:
        raise ValueError(f"{path.name}: expected one completed workspace replay")
    record = json.loads(log.split(marker, 1)[1].split("\n", 1)[0])
    if not isinstance(record, dict) or record.get("entries") != 100_000:
        raise ValueError(f"{path.name}: wrong archive size")

    def read_ms(value):
        if type(value) is not int or value < 0:
            raise ValueError(f"{path.name}: expected a nonnegative integer, got {value!r}")
        return value

    if not read_ms(record.get("frames")):
        raise ValueError(f"{path.name}: no frames observed")
    sample = {}
    for key in ("first_rows_ms", "indexed_ms", "page_ms", "stop_to_next_row_ms", "frame_p95_ms", "frame_max_ms"):
        sample[key] = read_ms(record.get(key))
    for key in ("filter_ms", "select_ms"):
        values = record.get(key)
        if not isinstance(values, list) or len(values) != 3:
            raise ValueError(f"{path.name}: expected one {key} value per query")
        sample[key] = max(map(read_ms, values))
    partial = record.get("partial_rows")
    if type(partial) is not bool or (not partial and sample["first_rows_ms"] != sample["indexed_ms"]):
        raise ValueError(f"{path.name}: inconsistent first-row observation")
    if (sample["first_rows_ms"] > sample["indexed_ms"]
            or sample["frame_p95_ms"] > sample["frame_max_ms"]):
        raise ValueError(f"{path.name}: inconsistent workspace timings")
    return {f"index.{key}": value for key, value in sample.items()}


def compare(repeats):
    metrics = {}
    over_budget = []
    for metric in repeats[0]:
        samples = [repeat[metric] for repeat in repeats]
        middle = median(samples)
        limit = LIMITS.get(metric)
        metrics[metric] = {"samples": samples, "median": middle, "limit": limit}
        if limit is not None and middle > limit:
            over_budget.append(metric)
    return {"metrics_ms": metrics, "over_budget": over_budget}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("repeats", type=Path, nargs=3)
    parser.add_argument("--workspace", action="store_true", help="check the 100,000-entry workspace replay")
    args = parser.parse_args()
    if len({path.resolve() for path in args.repeats}) != 3:
        parser.error("supply three separate replay logs")
    try:
        read = read_workspace if args.workspace else read_repeat
        repeats = [read(path) for path in args.repeats]
    except (OSError, ValueError) as error:
        parser.exit(2, f"{error}\n")
    report = compare(repeats)
    over_budget = report["over_budget"]
    for metric in over_budget:
        row = report["metrics_ms"][metric]
        print(f"{metric}: median {row['median']} ms exceeds {row['limit']} ms (samples: {row['samples']})")
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if not over_budget:
        print("The scheduled desktop archive-open measurements met their median budgets.")
    return int(bool(over_budget))


if __name__ == "__main__":
    raise SystemExit(main())
