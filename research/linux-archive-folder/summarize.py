#!/usr/bin/env python3
"""Print the median of each measurement in RESULTS.jsonl as Markdown tables.

    python3 -I summarize.py results.jsonl
"""

import json
import statistics
import sys
from collections import defaultdict

LIST_COLUMNS = [
    ("mount_ms", "Mount"),
    ("first_listing_ms", "Mount + root"),
    ("folder_ms", "Folder"),
    ("folder_again_ms", "Folder again"),
    ("rss_mib", "Peak RSS MiB"),
]
READ_COLUMNS = [
    ("mount_ms", "Mount"),
    ("read_ms", "Read"),
    ("first_byte_total_ms", "Mount + read"),
    ("read_again_ms", "Read again"),
    ("held_mib", "Decoded copy MiB"),
    ("rss_mib", "Peak RSS MiB"),
]


def main():
    rows = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
    groups = defaultdict(list)
    tools, archives = [], defaultdict(list)
    for row in rows:
        if row.get("kind") not in ("list", "read"):
            if row.get("kind") == "index":
                print(f"Index files of {row['tool']}: {row['sizes']}\n")
            continue
        key = (row["kind"], row["tool"], row["archive"])
        groups[key].append(row)
        if row["tool"] not in tools:
            tools.append(row["tool"])
        if row["archive"] not in archives[row["kind"]]:
            archives[row["kind"]].append(row["archive"])
    for kind, columns in (("list", LIST_COLUMNS), ("read", READ_COLUMNS)):
        for archive in archives[kind]:
            print(f"### {archive}\n")
            print("| Reader | " + " | ".join(label for _, label in columns) + " |")
            print("| --- |" + " ---: |" * len(columns))
            for tool in tools:
                runs = groups.get((kind, tool, archive))
                if not runs:
                    continue
                errors = [run["error"] for run in runs if "error" in run]
                good = [run for run in runs if "error" not in run]
                if not good:
                    print(f"| {tool} | failed: {errors[0][:90]} |" + " |" * (len(columns) - 1))
                    continue
                cells = []
                for name, _ in columns:
                    values = [run[name] for run in good if run.get(name) is not None]
                    if not values:
                        cells.append("")
                    elif name == "mount_ms" and tool == "ratarmount" and len(values) > 1:
                        # The first run writes the index; later runs reuse it.
                        cells.append(f"{values[0]} / {statistics.median(values[1:]):g}")
                    else:
                        cells.append(f"{statistics.median(values):g}")
                print(f"| {tool} | " + " | ".join(cells) + " |")
            print()


if __name__ == "__main__":
    main()
