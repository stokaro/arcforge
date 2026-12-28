#!/usr/bin/env python3
"""Check review coverage against docs/commands.md. Does not launch ArcForge."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent
HOSTS = ("linux", "windows", "macos")
STATE = re.compile(r"[A-N][0-9]{2}")


def parse(text, host):
    token = f"<!-- commands: {host} -->"
    if text.count(token) != 1:
        raise ValueError(f"{host} must have one inventory")
    table, end, _ = text.split(token, 1)[1].partition("<!-- end -->")
    lines = table.strip().splitlines()
    if not end or len(lines) < 3 or "Shortcut" not in lines[0]:
        raise ValueError(f"Missing table or end marker for {host}")
    for line in lines[2:]:
        cells = tuple(c.strip() for c in line.strip("|").split("|"))
        if not line.startswith("|") or not line.endswith("|") or len(cells) != 3:
            raise ValueError(f"Malformed {host} row {line!r}")
        yield cells


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inventory", type=Path, default=ROOT.parents[1] / "commands.md")
    args = parser.parse_args()
    table = args.inventory.read_text(encoding="utf-8")
    data = json.loads((ROOT / "parity.json").read_text(encoding="utf-8"))
    problems = []
    routes = data["routes"]
    rest = data["other_macos_rows"]
    expected = {p: Counter(parse(table, p)) for p in HOSTS}
    for host in HOSTS:
        mapped = Counter(tuple(r[host]) for r in routes + rest if r.get(host))
        # Two mutually exclusive Linux preferences routes share one Mac command.
        if host == "macos":
            alias = ("ArcForge", "Settings…", "Command-Comma")
            left = {tuple(r["linux"]) for r in routes if tuple(r.get(host) or ()) == alias}
            if left != {("Edit (except Plasma)", "Preferences…", "Ctrl+,"),
                        ("Settings (Plasma)", "Configure ArcForge…", "Ctrl+,")}:
                problems.append("Recheck both Linux preference routes")
            elif mapped[alias] == 2:
                mapped[alias] -= 1
        for row in (expected[host] - mapped).elements():
            problems.append(f"Unmapped {host} entry {row}")
        for row in (mapped - expected[host]).elements():
            problems.append(f"Stale {host} mapping {row}")
        print(f"{host} inventory: {sum(expected[host].values())} rows")

    states = set()
    for chapter in sorted(ROOT.glob("[A-N].md")):
        body = chapter.read_text(encoding="utf-8")
        for record in re.findall(r"^## ([A-N]\d\d)$", body, re.MULTILINE):
            if record in states or not record.startswith(chapter.stem):
                problems.append(f"Duplicate or misplaced {record}")
            states.add(record)
            if not re.search(r"!\[[^\]]+\]\(" + record + r"\.png\)", body):
                problems.append(f"No inline image for {record}")
    for row in routes + rest:
        if row["id"] not in states or not row["outcome"].strip():
            problems.append(f"Missing state or review outcome {row!r}")
    for page in ROOT.glob("*.md"):
        for target in re.findall(r"\]\(([^)]+)\)", page.read_text(encoding="utf-8")):
            if target.startswith(("https://", "../")):
                continue
            name, _, anchor = target.partition("#")
            dest = page if not name else ROOT / name
            if dest.parent != ROOT or not dest.is_file():
                problems.append(f"Missing target in {page.name} {target}")
            elif STATE.fullmatch(anchor.upper()) and (
                dest.stem != anchor[0].upper() or anchor.upper() not in states
            ):
                problems.append(f"Broken state link in {page.name} {target}")
    assets = json.loads((ROOT / "images.json").read_text(encoding="utf-8"))
    want = states | {f"S{i:02}" for i in range(1, 11)}
    actual = {p.stem for p in ROOT.glob("*.png")}
    if set(assets) != want or actual != want:
        problems.append(f"Image inventory differs: {sorted((set(assets) ^ want) | (actual ^ want))}")
    for record in sorted(want & actual & set(assets)):
        blob = (ROOT / f"{record}.png").read_bytes()
        digest = hashlib.sha256(blob).hexdigest()
        if not blob.startswith(b"\x89PNG\r\n\x1a\n") or digest != assets[record]:
            problems.append(f"Unexpected image content {record}.png")
    print(f"{len(states)} states, {len(actual)} images")
    for problem in problems:
        print(problem, file=sys.stderr)
    if not problems:
        print("Inventory, design references and asset checks passed. Runtime parity is untested.")
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
