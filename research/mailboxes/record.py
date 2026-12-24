#!/usr/bin/env python3
"""Write tests/fixtures/outlook/manifest.txt from what pffexport extracts.

    python3 -I record.py tests/fixtures/outlook

It runs in the container that README.md describes. Only the stores in FILES
are recorded: every message in them has transport headers, so ArcForge adds no
list of properties that no other reader has.
"""

import hashlib
import pathlib
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import pypff  # noqa: E402
from libpff import clean, read_export  # noqa: E402

PST, OST = "Top of Outlook data file", "Root - Mailbox/IPM_SUBTREE"
# The top folder, and the code page of an ANSI file.
FILES = {
    "unicode-permute.pst": (PST, None),
    "unicode-cyclic.pst": (PST, None),
    "ansi-permute.pst": (PST, 1251),
    "unicode-permute.ost": (OST, None),
    "large-pages.ost": (OST, None),
}
# pffexport does not take HTML and text out of RTF, and it refuses stored RTF
# without a checksum. What it wrote of this one is recorded as parts.
PARTS_OF = "rich.pst"
ABOUT = """\
# Synthetic Outlook stores, written by research/mailboxes/generate.py with `tests`.
# pffexport 20180714 (libpff) read the ones that have entries here; research/mailboxes/record.py wrote this file from
# what it extracted, with the names that docs/outlook.md describes. pypff of the same library gave the order.
# A line with `part` is one of the files that it wrote of a store that it does not read to the end.
# The zero byte that it adds to unpacked RTF is not counted.
# items.pst has contacts, a meeting and attachments without contents. The generator is the only record of it.
# export.pst has what is hard to write as a mail file: see eml.txt.
# gaps.pst has messages without a part that they should have, pages.pst 8-bit text without a code page, and hostile.pst
# heaps and names that no program writes. The generator is the only record of them too.
"""


def folders_of(store, code_page):
    """The path of every folder, in the order of the store."""
    file = pypff.file()
    if code_page:
        file.set_ascii_codepage(f"cp{code_page}")
    file.open(str(store))
    found = []

    def walk(folder, path):
        for number in range(folder.number_of_sub_folders):
            inner = folder.get_sub_folder(number)
            found.append((*path, clean(inner.name or "")))
            walk(inner, found[-1])

    walk(file.get_root_folder(), ())
    file.close()
    return found


def main(folder):
    lines = [ABOUT]
    for path in sorted(folder.iterdir()):
        if path.suffix in (".pst", ".ost"):
            lines.append(f"file {path.name} {hashlib.sha256(path.read_bytes()).hexdigest()}\n")
    for name, (top, code_page) in FILES.items():
        options = ["-c", f"windows-{code_page}"] if code_page else []
        order = folders_of(folder / name, code_page)
        with tempfile.TemporaryDirectory() as scratch:
            out = pathlib.Path(scratch) / "out"
            subprocess.run(["pffexport", "-q", "-f", "all", "-m", "items", *options, "-t", out, folder / name],
                           check=True, stdout=subprocess.DEVNULL)  # fmt: skip
            export = out.with_name("out.export")

            def rank(path):
                path = tuple(clean(part) for part in path.relative_to(export).parts)
                return order.index(path) if path in order else -1

            for entry, data in read_export(export, top, rank):
                if data is None:
                    lines.append(f"folder {name} {entry}\n")
                else:
                    lines.append(f"entry {name} {len(data)} {hashlib.sha256(data).hexdigest()} {entry}\n")
    with tempfile.TemporaryDirectory() as scratch:
        out = pathlib.Path(scratch) / "out"
        subprocess.run(["pffexport", "-q", "-f", "all", "-m", "items", "-t", out, folder / PARTS_OF],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)  # fmt: skip
        for entry, data in read_export(out.with_name("out.export"), PST):
            if data:
                lines.append(f"part {PARTS_OF} {len(data)} {hashlib.sha256(data).hexdigest()} {entry}\n")
    (folder / "manifest.txt").write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main(pathlib.Path(sys.argv[1]))
