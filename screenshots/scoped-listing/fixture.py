"""Generate an original ZIP and check desktop listing output with the standard library."""

import csv
import json
from pathlib import Path
import sys
from zipfile import ZIP_STORED, ZipFile, ZipInfo

QUERY = "Guide"
SELECTED = "Guide 02 日本語.txt"
DISTRACTOR = "Unrelated.txt"
NAMES = ["Guide 03 Přehled.txt", "Guide 01 café, résumé.txt", DISTRACTOR, SELECTED]


def create(path):
    with ZipFile(path, "w", compression=ZIP_STORED) as archive:
        for index, name in enumerate(NAMES):
            info = ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            archive.writestr(info, f"Original scoped listing fixture entry {index}\n")


def verify(fixture, output):
    report_path = output / "replay.json"
    report = json.loads(report_path.read_text(encoding="utf-8-sig"))
    assert report["status"] == "passed", report
    assert report["original_archive_unchanged"], report
    with ZipFile(fixture) as archive:
        assert archive.testzip() is None
        names = archive.namelist()
    assert names == NAMES
    assert names != sorted(names)
    expected_by_scope = {
        "current_view": sorted(name for name in names if QUERY in name),
        "selection": [next(name for name in names if name == SELECTED)],
    }
    validated = {}
    files = set()
    for scope, paths in expected_by_scope.items():
        validated[scope] = {}
        for extension, delimiter in [("csv", ","), ("txt", "\t")]:
            name = f"Scoped {scope.replace('_', ' ')} listing.{extension}"
            files.add(name)
            with (output / name).open(encoding="utf-8-sig", newline="") as stream:
                records = list(csv.DictReader(stream, delimiter=delimiter, quoting=(
                    csv.QUOTE_NONE if extension == "txt" else csv.QUOTE_MINIMAL
                )))
            assert len(records) == len(paths) + 1, (name, records)
            manifest, *entries = records
            assert manifest["row_type"] == "listing" and manifest["scope"] == scope, (name, manifest)
            assert manifest["filter"] == QUERY and manifest["folder"] == "", (name, manifest)
            assert manifest["staged_changes"] == "false", (name, manifest)
            assert all(row["row_type"] == "entry" for row in entries), (name, entries)
            assert [row["path"] for row in entries] == paths, (name, entries)
            validated[scope][extension] = paths
    assert {p.name for p in output.glob("* listing.*")} == files
    report["verified_exports"] = validated
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    action, fixture, *args = sys.argv[1:]
    if action == "create":
        create(Path(fixture))
    elif action == "verify":
        verify(Path(fixture), Path(args[0]))
    else:
        raise SystemExit(f"Unknown action {action!r}")
