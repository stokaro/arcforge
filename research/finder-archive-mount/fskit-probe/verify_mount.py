#!/usr/bin/env python3
"""Compare a mounted archive with its manifest from make_fixtures.py.

    python3 -I verify_mount.py MOUNTPOINT MANIFEST.json

Walks the volume with os.scandir, checks every manifest record (kind,
size, SHA-256 of the content read through the volume, link target), that
hidden entries stay hidden, and that writes fail. Prints JSON; exit status
1 when something differs.
"""

import ctypes
import errno
import hashlib
import json
import os
import sys
import unicodedata


def setxattr(path, name, value):
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.setxattr(path.encode(), name.encode(), value, len(value), 0, 0) != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def main():
    root, manifest_path = sys.argv[1], sys.argv[2]
    with open(manifest_path) as stream:
        manifest = json.load(stream)
    problems = []
    checked = 0
    for record in manifest["entries"]:
        path = os.path.join(root, record["path"])
        kind = record["kind"]
        exists = os.path.lexists(path)
        if kind == "absent":
            if exists:
                problems.append(f"visible but should be hidden: {record['path']}")
            continue
        if not exists:
            # Report whether the other Unicode normalization would find it.
            other = unicodedata.normalize("NFD", record["path"])
            if other == record["path"]:
                other = unicodedata.normalize("NFC", record["path"])
            note = " (found as the other normalization)" if os.path.lexists(os.path.join(root, other)) else ""
            problems.append(f"missing {record['path']}{note}")
            continue
        if kind == "dir":
            if not os.path.isdir(path) or os.path.islink(path):
                problems.append(f"{record['path']}: not a folder")
        elif kind == "link":
            if not os.path.islink(path):
                problems.append(f"{record['path']}: not a link")
            elif os.readlink(path) != record["link"]:
                problems.append(f"{record['path']}: link target {os.readlink(path)!r}")
        elif kind == "encrypted":
            try:
                with open(path, "rb") as stream:
                    stream.read(1)
                problems.append(f"{record['path']}: encrypted entry was readable")
            except PermissionError:
                pass
        else:
            size = os.lstat(path).st_size
            if size != record["size"]:
                problems.append(f"{record['path']}: size {size}, expected {record['size']}")
                continue
            digest = hashlib.sha256()
            with open(path, "rb") as stream:
                while True:
                    block = stream.read(1 << 20)
                    if not block:
                        break
                    digest.update(block)
            if digest.hexdigest() != record["sha256"]:
                problems.append(f"{record['path']}: content differs")
        checked += 1

    visible = 0
    for _, dirs, files in os.walk(root):
        visible += len(dirs) + len([f for f in files if f != ".arcforge-probe-stats"])
    if visible != manifest["visible_entries"]:
        problems.append(f"{visible} entries visible, expected {manifest['visible_entries']}")

    writes = {}
    for name, action in [
        ("create", lambda: open(os.path.join(root, "new.txt"), "wb").close()),
        ("mkdir", lambda: os.mkdir(os.path.join(root, "new-folder"))),
        ("unlink", lambda: os.unlink(os.path.join(root, manifest["entries"][0]["path"]))),
        ("chmod", lambda: os.chmod(root, 0o777)),
        ("setxattr", lambda: setxattr(root, "com.example.test", b"x")),
    ]:
        try:
            action()
            writes[name] = "succeeded"
            problems.append(f"{name} succeeded on a read-only volume")
        except OSError as error:
            writes[name] = errno.errorcode.get(error.errno, str(error.errno))
    print(json.dumps({"checked": checked, "visible": visible, "writes": writes, "problems": problems}, indent=2))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
