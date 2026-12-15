"""Check the scheduled desktop ZIP64 replay against its timing budgets."""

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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("repeats", type=Path, nargs=3)
    args = parser.parse_args()
    if len({path.resolve() for path in args.repeats}) != 3:
        parser.error("supply three separate replay logs")
    try:
        repeats = [read_repeat(path) for path in args.repeats]
    except (OSError, ValueError) as error:
        parser.exit(2, f"{error}\n")
    metrics = {}
    over_budget = []
    for metric in repeats[0]:
        samples = [repeat[metric] for repeat in repeats]
        middle = median(samples)
        limit = LIMITS.get(metric)
        metrics[metric] = {"samples": samples, "median": middle, "limit": limit}
        if limit is not None and middle > limit:
            over_budget.append(metric)
            print(f"{metric}: median {middle} ms exceeds {limit} ms (samples: {samples})")
    report = {"metrics_ms": metrics, "over_budget": over_budget}
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if not over_budget:
        print("The scheduled desktop archive-open measurements met their median budgets.")
    return int(bool(over_budget))


if __name__ == "__main__":
    raise SystemExit(main())
