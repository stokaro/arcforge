#!/usr/bin/env python3
"""List the headers and parts of rebuilt EML files with Python's parser.

    python3 -I parse_eml.py FILE
    python3 -I parse_eml.py --record AFC STORE... > tests/fixtures/outlook/eml.txt

With --record, `afc export message` writes the messages of each store. A test of
ArcForge has the hash of each file in the list, so what Python finds in them is
what ArcForge writes.
"""

import email
import email.policy
import hashlib
import pathlib
import subprocess
import sys
import tempfile

FIELDS = ("From", "Sender", "To", "Cc", "Bcc", "Subject", "Date", "Message-ID", "X-ArcForge-Note", "X-Last")


def describe(message, indent="  "):
    """A line for each field and each part. Python names what is wrong in `defects`."""
    for name in FIELDS:
        for value in message.get_all(name, []):
            yield f"{indent}{name}: {value}"
    yield f"{indent}fields {len(message.keys())}"
    yield from parts(message, indent)


def parts(part, indent):
    kind = part.get_content_type()
    line = f"{indent}{kind} {part.get('Content-Transfer-Encoding', '-')}"
    for label, value in (("name", part.get_filename()), ("id", part.get("Content-ID")), ("charset", part.get_content_charset())):
        if value:
            line += f" {label}={value}"
    for defect in part.defects:
        line += f" DEFECT {type(defect).__name__}"
    if kind == "message/rfc822":
        yield line
        yield from describe(part.get_payload(0), indent + "  ")
    elif part.is_multipart():
        yield line
        for inner in part.get_payload():
            yield from parts(inner, indent + "  ")
    else:
        data = part.get_payload(decode=True)
        yield f"{line} {len(data)} {hashlib.sha256(data).hexdigest()}"


def parsed(path):
    return email.message_from_bytes(path.read_bytes(), policy=email.policy.default)


def record(afc, stores):
    print("# What CPython's email package finds in the files that `afc export message` writes for these stores.")
    print("# Written by research/mailboxes/parse_eml.py --record.")
    for store in map(pathlib.Path, stores):
        with tempfile.TemporaryDirectory() as folder:
            run = [afc, "export", "message", str(store), "--directory", folder]
            subprocess.run(run, check=True, stdout=subprocess.DEVNULL)
            for path in sorted(path for path in pathlib.Path(folder).rglob("*") if path.is_file()):
                digest = hashlib.sha256(path.read_bytes()).hexdigest()
                print(f"file {store.name} {digest} {path.relative_to(folder)}")
                print("\n".join(describe(parsed(path))))


if __name__ == "__main__":
    if sys.argv[1] == "--record":
        record(sys.argv[2], sys.argv[3:])
    else:
        print("\n".join(describe(parsed(pathlib.Path(sys.argv[1])), "")))
