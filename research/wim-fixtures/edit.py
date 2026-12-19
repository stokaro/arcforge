"""Edit each fixture with the ArcForge CLI, for other programs to read.

Usage: edit.py CLI FIXTURES ADDED OUTPUT

ADDED is a folder the edit adds. OUTPUT, a new folder, gets NAME.source.wim,
NAME.edited.wim, a copy of ADDED as "added", and plan.json with the steps.
"""
import gzip
import json
import os
import shutil
import subprocess
import sys

cli, fixtures, added, output = sys.argv[1:]
os.makedirs(output, exist_ok=False)


def run(*arguments):
    result = subprocess.run([cli, *arguments], capture_output=True, text=True)
    if result.returncode:
        raise SystemExit(f"{arguments}: {result.stdout}{result.stderr}")
    return json.loads(result.stdout)


def entries(archive):
    rows = run("list", "--json", "--container", "--", archive)["data"]["entries"]
    return {row["path"].rstrip("/"): row for row in rows}


plan = {}
for name in ("none", "xpress-4k", "xpress-32k", "xpress-64k", "lzx-32k", "lzx-64k", "lzx-2m",
             "two-images", "ntfs", "empty", "dism-xpress", "dism-lzx"):
    source = os.path.join(output, f"{name}.source.wim")
    with gzip.open(os.path.join(fixtures, f"{name}.wim.gz")) as packed, open(source, "xb") as file:
        file.write(packed.read())
    before = open(source, "rb").read()
    listed = entries(source)
    tops = [path for path in listed if "/" not in path]
    images = len(tops) == 2 and all(path.startswith("Image ") for path in tops)
    prefix = f"{sorted(tops)[0]}/" if images else ""
    files = [path for path, row in listed.items()
             if path.startswith(prefix) and row["kind"] == "file"]
    steps, current, number = [], source, 0

    def step(arguments, note):
        global current, number
        number += 1
        target = os.path.join(output, f"{name}.{number}.wim")
        run(*arguments[:1], "--json", *arguments[1:], "--output", target, "--", current)
        steps.append(note)
        if current != source:
            os.remove(current)
        current = target

    def entry(path):
        return str(entries(current)[path]["id"]["id"])

    if files:
        renamed = files[0]
        folder = renamed.rpartition("/")[0]
        new = "Renamed by ArcForge.txt"
        step(["rename", "--entry", entry(renamed), "--name", new], ["rename", renamed, f"{folder}/{new}".lstrip("/")])
        step(["delete", "--entry", entry(files[-1])], ["delete", files[-1]])
        folders = sorted(path for path, row in listed.items()
                         if path.startswith(prefix) and row["kind"] == "directory"
                         and path.count("/") == prefix.count("/") and path + "/" != prefix)
        if folders:
            new = "Переименовано"
            step(["rename", "--folder", folders[0] + "/", "--name", new],
                 ["rename", folders[0], prefix + new])
    step(["new-folder", "--name", "New folder", *(["--parent", prefix] if prefix else [])],
         ["folder", f"{prefix}New folder"])
    number += 1
    final = os.path.join(output, f"{name}.edited.wim")
    result = subprocess.run([cli, "update", "--json", "--to", prefix + "New folder", "--output", final,
                             "--", current, added], capture_output=True, text=True)
    if result.returncode:
        raise SystemExit(f"{name}: update: {result.stdout}{result.stderr}")
    steps.append(["add", f"{prefix}New folder/{os.path.basename(added)}"])
    os.remove(current)
    assert open(source, "rb").read() == before, f"{name}: the source changed"
    tested = run("test", "--json", "--", final)["data"]["report"]["outcome"]
    plan[name] = {"images": 2 if images else 1, "prefix": prefix, "steps": steps}
    print(name, tested, os.path.getsize(source), os.path.getsize(final), steps)

with open(os.path.join(output, "plan.json"), "x", encoding="utf-8") as file:
    json.dump(plan, file, ensure_ascii=False, indent=1)
shutil.copytree(added, os.path.join(output, "added"))
