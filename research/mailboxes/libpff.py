#!/usr/bin/env python3
"""List what pffexport of libpff extracted with the paths that ArcForge uses.

    pffexport -q -f all -m items -t OUT STORE
    python3 -I libpff.py OUT.export [TOP]          path, size and SHA-256
    python3 -I libpff.py OUT.export TOP DIRECTORY  compare with the files that
                                                   `afc extract` wrote there

TOP is the folder that a mail program shows as the top one, "Top of Outlook
data file" when it is left out. The naming rules are written again here, from
docs/outlook.md, so that a mistake in ArcForge's shows as a difference.

Files that ArcForge makes itself (Properties.txt) are left out of a comparison,
and so are the ones that only pffexport makes: OutlookHeaders.txt,
Recipients.txt, ConversationIndex.txt and the like. HTML and text that ArcForge
took out of the RTF have no counterpart and are shown as "only ArcForge". This
version of libpff adds one zero byte to unpacked RTF, which is not compared.
"""

import hashlib
import pathlib
import re
import sys

PARTS = [("InternetHeaders.txt", "Headers.txt"), ("Message.txt",) * 2, ("Message.html",) * 2, ("Message.rtf",) * 2]
# FolderNNNNN is the second folder of the same name.
ITEM = re.compile(r"(?!Folder)[A-Z][A-Za-z ]+\d{5}$")


def clean(name):
    name = re.sub(r'[<>:"|?*/\\\x00-\x1f\x7f]', "_", name).strip().rstrip(". ")
    return name


def unique(name, used):
    stem, dot, end = name.rpartition(".")
    if not stem:
        stem, dot, end = name, "", ""
    copy, chosen = 1, name
    while chosen.lower() in used:
        copy += 1
        chosen = f"{stem} ({copy}){dot}{end}"
    used.add(chosen.lower())
    return chosen


def subject(item):
    for path in sorted(item.glob("*.txt"), key=lambda path: path.name != "OutlookHeaders.txt"):
        if path.name not in ("InternetHeaders.txt", "Message.txt"):
            found = re.search(r"^Subject:\t+(.*)$", path.read_text(encoding="utf-8", errors="replace"), re.M)
            if found:
                return found.group(1)
    return ""


def short(text):
    data = text.encode()[:80]
    return data.decode(errors="ignore").rstrip(". ")


def read_item(item, path, rows):
    used = set()
    for theirs, ours in PARTS:
        if (item / theirs).exists():
            data = (item / theirs).read_bytes()
            if ours.endswith(".rtf"):
                data = data.removesuffix(b"\0")
            rows.append((f"{path}/{unique(ours, used)}", data))
    folder = item / "Attachments"
    if not folder.exists():
        return

    def number(entry):
        found = re.match(r"(?:Attachment)?0*(\d+)", entry.name)
        return int(found.group(1))

    for entry in sorted(folder.iterdir(), key=number):
        if entry.is_dir():
            for inner in entry.iterdir():
                name = unique(clean(subject(inner)) or "Attached message", used)
                rows.append((f"{path}/{name}", None))
                read_item(inner, f"{path}/{name}", rows)
        else:
            name = clean(entry.name.split("_", 1)[1])
            rows.append((f"{path}/{unique(name, used)}", entry.read_bytes()))


def read_folder(folder, path, rows, skip=None, rank=str):
    """ArcForge lists the messages of a folder before the folders in it.
    `rank` puts the folders in order, because a file system does not keep it."""
    items = sorted((e for e in folder.iterdir() if ITEM.match(e.name)), key=lambda e: e.name[-5:])
    width = max(4, len(str(len(items))))
    prefix = f"{path}/" if path else ""
    for index, item in enumerate(items):
        name = f"{index + 1:0{width}} {short(clean(subject(item)))}".strip()
        rows.append((prefix + name, None))
        read_item(item, prefix + name, rows)
    used = set()
    for entry in sorted(folder.iterdir(), key=rank):
        if entry.is_dir() and entry not in items and entry != skip:
            name = unique(clean(entry.name), used)
            before = len(rows)
            rows.append((prefix + name, None))
            read_folder(entry, prefix + name, rows, skip, rank)
            if skip is not None and all(data is None for _, data in rows[before:]):
                del rows[before:]


def read_export(export, top, rank=str):
    rows, others = [], []
    read_folder(export / top if top else export, "", rows, rank=rank)
    if top:
        read_folder(export, "Other folders", others, export / top, rank)
        if others:
            rows += [("Other folders", None), *others]
    return rows


def main(args):
    export = pathlib.Path(args[0])
    rows = read_export(export, args[1] if len(args) > 1 else "Top of Outlook data file")
    if len(args) < 3:
        for path, data in rows:
            print(f"{path}\t-\t-" if data is None else f"{path}\t{len(data)}\t{hashlib.sha256(data).hexdigest()}")
        return 0
    root = pathlib.Path(args[2])
    ours = {str(p.relative_to(root)): p for p in root.rglob("*") if p.name != "Properties.txt"}
    same, wrong = 0, 0
    for path, data in rows:
        found = ours.pop(path, None)
        if found is None:
            print("only libpff:", path, "" if data is None else len(data))
        elif data is not None and found.read_bytes() != data:
            wrong += 1
            print("differs:", path, len(data), found.stat().st_size)
        else:
            same += data is not None
    for path, found in sorted(ours.items()):
        print("only ArcForge:", path, "" if found.is_dir() else found.stat().st_size)
    print(f"{same} files are the same, {wrong} differ")
    return wrong


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]) and 1)
