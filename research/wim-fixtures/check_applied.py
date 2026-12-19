"""Compare what DISM applied, as apply.ps1 wrote it down, with what is expected.

Usage: check_applied.py APPLIED_JSON EDITED TREE

EDITED is the output of edit.py. TREE is the folder that the files
made-*.wim were created from.
"""
import hashlib
import json
import os
import sys

applied, edits, source_tree = sys.argv[1:]
report = {row["file"]: row for row in json.load(open(applied, encoding="utf-8-sig"))}
plan = json.load(open(os.path.join(edits, "plan.json"), encoding="utf-8"))
top = os.path.basename(source_tree)


def disk(folder):
    found = {}
    for top, folders, files in os.walk(folder):
        for name in folders:
            found[os.path.relpath(os.path.join(top, name), folder)] = None
        for name in files:
            data = open(os.path.join(top, name), "rb").read()
            found[os.path.relpath(os.path.join(top, name), folder)] = (len(data), hashlib.sha256(data).hexdigest())
    return found


def moved(path, steps):
    for step in steps:
        if step[0] == "rename" and (path == step[1] or path.startswith(step[1] + "/")):
            path = step[2] + path[len(step[1]):]
        elif step[0] == "delete" and path == step[1]:
            return None
    return path


def listed(value):
    return value if isinstance(value, list) else [value] if value else []


tree = disk(source_tree)
for name in ("made-stored", "made-xpress", "made-lzx"):
    if f"{name}.wim" not in report:
        print(f"{name}: not given to DISM")
        continue
    images = listed(report[name + ".wim"]["images"])
    rows = listed(images[0]["items"])
    assert [row["path"] for row in rows if "/" not in row["path"]] == [top], name
    items = {row["path"].removeprefix(f"{top}/"): row for row in rows if row["path"] != top}
    found = {path: None if "Directory" in row["attributes"] else (row["size"], row["sha256"]) for path, row in items.items()}
    assert found == tree, (name, sorted(set(found.items()) ^ set(tree.items()), key=str)[:10])
    # The stored time is a FILETIME; the source was written by macOS.
    wrong = [path for path, row in items.items() if abs(
        row["written"] / 1e7 - 11644473600 - os.stat(os.path.join(source_tree, path)).st_mtime) > 0.001]
    print(f"{name}: DISM applied {len(found)} items, contents and folders equal, {len(wrong)} modification times differ", wrong[:3])

added = disk(os.path.join(edits, "added"))
for name, info in plan.items():
    if f"{name}.source.wim" not in report:
        print(f"{name}: not given to DISM")
        continue
    source, edited = report[f"{name}.source.wim"], report[f"{name}.edited.wim"]
    if source["info"]:
        print(f"{name}: DISM refuses the original too (exit {source['info']}, edited exit {edited['info']})")
        continue
    assert listed(source["names"]) == listed(edited["names"]), name
    for number, (old, new) in enumerate(zip(listed(source["images"]), listed(edited["images"]), strict=True), 1):
        assert old["exit"] == new["exit"] == 0
        before = {row["path"]: row for row in listed(old["items"])}
        after = {row["path"]: row for row in listed(new["items"])}
        prefix = info["prefix"]
        steps = [[step[0], *(path.removeprefix(prefix) for path in step[1:])] for step in info["steps"]] if number == 1 else []
        wanted, differ = {}, []
        for path, row in before.items():
            place = moved(path, steps)
            if place is None:
                continue
            wanted[place] = row
            now = after.get(place)
            if now is None:
                differ.append((path, "missing"))
                continue
            for key in row:
                if key == "path":
                    continue
                if row[key] != now.get(key):
                    differ.append((path, key, row[key], now.get(key)))
        extra = set(after) - set(wanted)
        expected = set()
        if number == 1:
            folder = steps[-1][1]
            expected = {"New folder", folder, *(f"{folder}/{path}" for path in added)}
        assert extra == expected, (name, number, extra ^ expected)
        for path, value in added.items() if number == 1 else ():
            row = after[f"{folder}/{path}"]
            assert (row["size"], row["sha256"]) == value, (name, path)
        print(f"{name} image {number}: {len(wanted)} kept items, {len(extra)} new, {len(differ)} differences", differ[:8])
