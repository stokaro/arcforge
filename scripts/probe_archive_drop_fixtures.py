from pathlib import Path
import sys
import zipfile

directory = Path(sys.argv[1])
for archive, entry in (("Original.zip", "Guide.txt"), ("Incoming.zip", "Replacement.txt")):
    with zipfile.ZipFile(directory / archive, "x") as output:
        member = zipfile.ZipInfo(entry, (2026, 12, 5, 15, 0, 0))
        output.writestr(member, b"ArcForge disk drop fixture.\n")
