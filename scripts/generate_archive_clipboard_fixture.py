"""Generate the grouped clipboard replay's synthetic ZIP."""

import sys
from zipfile import ZipFile, ZipInfo


with ZipFile(sys.argv[1], "x") as archive:
    for name in ("Amber", "Bravo", "Target/Keep.txt"):
        archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)),
                         f"Clipboard fixture for {name}.\n")
