"""Build the two-dialog replay from ArcForge's test inventory and check real answers.

Set ARCFORGE_ALERT_INVENTORY to a new alerts.jsonl while running the two
zstd_native_ workspace flows. Run prepare in that directory before the
platform driver and check afterwards. The app writes one line per key.
"""

import hashlib
import json
from pathlib import Path
import platform
import sys
import zipfile


def read(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]


def prepare(root):
    platform_id = platform.system()
    windows = platform_id == "Windows"
    reveal = {"Linux": "Show in Folder", "Darwin": "Show in Finder", "Windows": "Open file location"}[platform_id]
    questions = [
        ("Zstandard level" if windows else "Zstandard Level",
         "Level 1, the default, is fastest. Level 3 gives the smallest files.",
         ["Level 1", "Level 2", "Level 3"]),
        ("“Meeting notes.txt.zst” needs a Zstandard dictionary.",
         "Choose the file for dictionary 1067990964. ArcForge uses only the file you select.",
         ["Choose file…" if windows else "Choose File…", reveal]),
    ]
    inventory = read(root / "alerts.jsonl")
    with (root / "shown.jsonl").open("x", encoding="utf-8") as output:
        for title, detail, actions in questions:
            found = [record for record in inventory if record["question"] == title]
            if not found or any(record != found[0] for record in found):
                raise ValueError(f"Expected one consistent alert for {title!r} in {inventory!r}")
            record = found[0]
            if (record["detail"] != detail or record["details"] or record["kind"] != "question"
                    or [item["label"] for item in record["actions"]] != actions
                    or record["default"] != actions[0] or record["dismiss"] != "cancel"):
                raise ValueError(f"Unexpected dialog: {record!r}")
            output.write(json.dumps(record, ensure_ascii=False) + "\n")

    # The existing alert presenter requires a real archive and a selected row.
    # This separate background document never receives either operation.
    with zipfile.ZipFile(root / "Workshop.zip", "x", zipfile.ZIP_DEFLATED) as archive:
        for name in ("Agenda", "Budget", "Calendar", "Checklist", "Equipment", "Feedback",
                     "Materials", "Meeting notes", "Presentations", "Schedule", "Travel", "Venue"):
            archive.writestr(zipfile.ZipInfo(name + ".txt", (2026, 1, 16, 11, 0, 0)),
                             f"{name} for the winter workshop.\n", zipfile.ZIP_DEFLATED)
    (root / "before").write_text(hashlib.sha256((root / "Workshop.zip").read_bytes()).hexdigest())


def check(root):
    original = (root / "before").read_text()
    if original != hashlib.sha256((root / "Workshop.zip").read_bytes()).hexdigest():
        raise ValueError("The replay changed its background document.")
    expected = []
    for index, record in enumerate(read(root / "shown.jsonl")):
        for key, result in [("Return", {"action": record["default"]}), ("Escape", {"dismissed": "Cancel"})]:
            expected.append({"alert": index, "round": key, "question": record["question"], "answer": result})
    actual = read(root / "answers.jsonl")
    if len(actual) != 4 or actual != expected:
        raise ValueError(f"Unexpected responses: {actual!r}")
    for name in ("01-level", "02-dictionary"):
        if (root / (name + ".png")).read_bytes()[:8] != b"\x89PNG\r\n\x1a\n":
            raise ValueError(f"No native capture for {name}.")
    print(f"{platform.system()} {platform.release()} {platform.machine()}: both defaults and cancellations passed.")


if __name__ == "__main__":
    {"prepare": prepare, "check": check}[sys.argv[1]](Path(sys.argv[2]))
