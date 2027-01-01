"""Check both generated menu tables against the Windows workflow review."""
import csv
from collections import Counter
from pathlib import Path

DOCS = Path(__file__).resolve().parents[1] / "docs"


def commands(platform):
    source = (DOCS / "commands.md").read_text(encoding="utf-8")
    table = source.split(f"<!-- commands: {platform} -->", 1)[1].split("<!-- end -->", 1)[0]
    lines = [line for line in table.splitlines() if line.startswith("| ")][2:]
    for line in lines:
        menu, title, shortcut = (part.strip() for part in line.strip("|").split("|"))
        yield f"{menu} › {title}" + (f" ({shortcut})" if shortcut else "")


def main():
    directory = DOCS / "verification"
    contracts = (directory / "windows-workspace.md").read_text(encoding="utf-8")
    with (directory / "windows-workspace.csv").open(encoding="utf-8", newline="") as stream:
        header, *rows = csv.reader(stream)
    for number, row in enumerate(rows, 2):
        if len(row) != len(header) or not all(row) or f"| {row[4]} |" not in contracts:
            raise SystemExit(f"Missing route, disposition or contract on inventory line {number}")
    for column, platform in [(1, "macos"), (2, "windows")]:
        expected = Counter(commands(platform))
        actual = Counter(row[column] for row in rows if row[column] != "—")
        if not expected or actual != expected:
            raise SystemExit(f"{platform} missing {expected - actual}, stale {actual - expected}")
        print(platform, sum(expected.values()), "static menu routes accounted for")


if __name__ == "__main__":
    main()
