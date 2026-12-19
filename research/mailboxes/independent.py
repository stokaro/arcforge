#!/usr/bin/env python3
"""Hash the attachments of PST and OST files with libpff's Python binding.

    python3 -I independent.py FILE...

Runs in Debian with python3-pypff (see README.md). Each line is the node ID
of a top-level message, the size and the SHA-256 of one attachment; compare
them with the prototype's `list`.
"""

import hashlib
import sys

import pypff


def files(message, counts):
    for n in range(message.get_number_of_attachments()):
        try:
            attachment = message.get_attachment(n)
            size = attachment.get_size()
            data = attachment.read_buffer(size) if size else b""
        except OSError:
            counts["unreadable"] += 1  # an attached message or a link
            continue
        yield len(data), hashlib.sha256(data).hexdigest()


def walk(folder, counts):
    counts["folders"] += 1
    for n in range(folder.get_number_of_sub_messages()):
        message = folder.get_sub_message(n)
        counts["messages"] += 1
        for size, digest in files(message, counts):
            print(f"{message.get_identifier():#x}\t{size}\t{digest}")
    for n in range(folder.get_number_of_sub_folders()):
        walk(folder.get_sub_folder(n), counts)


for path in sys.argv[1:]:
    store = pypff.file()
    store.open(path)
    counts = {"folders": 0, "messages": 0, "unreadable": 0}
    try:
        walk(store.get_root_folder(), counts)
    except OSError as error:
        counts["stopped"] = str(error).split(".")[0]
    print(path, counts, file=sys.stderr)
