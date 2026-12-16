"""Compare stock KIO with the study reader. Use a fresh Linux lab directory."""

import json
import os
from pathlib import Path
import subprocess
import sys
import warnings
import zipfile

from test_preview import HELPER


def samples():
    for key, name, extra in [
        ("control", "Февраль & Café", "Holiday"),
        ("duplicate", "Февраль & Café 2", "Tuesday"),
        ("duplicate-ascii", "repeated", "Tuesday"),
    ]:
        names = [
            "Notes.txt", "Plans/Tuesday.txt", "Plans/Archive/Report.pdf",
            "Plans/._hidden", f"Plans/{extra}.txt", "Fonts/",
        ]
        yield key, name + ".zip", names, "Plans/"
    yield "percent", "Raw %25 å.zip", ["Valid.txt"], ""
    yield "native-byte", os.fsdecode(b"Raw % \xff.zip"), ["Original.txt"], ""
    yield "replacement", "Raw % \ufffd.zip", ["Other.txt"], ""


def make_archive(path, names):
    with zipfile.ZipFile(path, "x") as archive, warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Duplicate name:", UserWarning)
        for i, name in enumerate(names):
            info = zipfile.ZipInfo(name, (2026, 1, 1, 12, 30, 0))
            archive.writestr(info, b"" if name.endswith("/") else f"row {i}".encode())


def check_reader(path, names):
    reply = subprocess.run(
        [HELPER.resolve(), path.as_uri()], capture_output=True, timeout=5, check=True
    )
    rows = json.loads(reply.stdout)["rows"]
    entries = sorted((r["entry"], r["label"]) for r in rows if r["entry"] is not None)
    if entries != [(i, Path(name).name) for i, name in enumerate(names)]:
        raise RuntimeError("The study reader lost a record or read the wrong ZIP")
    return [i for i, label in entries if label == "Tuesday.txt"]


def observe(directory):
    directory.mkdir(mode=0o700)
    before = {}
    for _, name, names, _ in samples():
        path = directory / name
        make_archive(path, names)
        before[path] = path.read_bytes()
    # Have both neighbors on disk before asking KIO to resolve either of them.
    for key, name, names, suffix in samples():
        path = directory / name
        indexes = check_reader(path, names)
        uri = path.as_uri().replace("file:", "zip:", 1) + "/" + suffix
        result = subprocess.run(["kioclient", "ls", uri], capture_output=True, timeout=20)
        listing = sorted(x for x in result.stdout.decode().splitlines() if x not in ("", "."))
        if key == "control" and (result.returncode or "Holiday.txt" not in listing):
            raise RuntimeError("The stock zip: worker did not pass the control")
        # A future host may reject ambiguous paths or return both duplicate names.
        # Report what the installed version actually does without requiring a bug.
        study = {"tuesday": indexes} if suffix else {"file": names[0]}
        print(json.dumps(dict(case=key, study=study, status=result.returncode, kio=listing)))
    if set(directory.iterdir()) != before.keys() or any(
        path.read_bytes() != content for path, content in before.items()
    ):
        raise RuntimeError("The fixture directory or a source changed")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Pass a new directory for the fixtures")
    observe(Path(sys.argv[1]).absolute())
