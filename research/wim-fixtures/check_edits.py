"""Check what edit.py made with wimlib-imagex and 7-Zip, in a container.

Usage: check_edits.py DIRECTORY
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

root = sys.argv[1]
plan = json.load(open(os.path.join(root, "plan.json"), encoding="utf-8"))


def run(*command, accept=(0,)):
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode not in accept:
        raise SystemExit(f"{command}: {result.returncode}\n{result.stdout[-3000:]}\n{result.stderr[-3000:]}")
    return result.stdout


def tree(folder):
    found = {}
    for top, folders, files in os.walk(folder):
        for name in folders + files:
            path = os.path.join(top, name)
            relative = os.path.relpath(path, folder)
            if os.path.islink(path):
                found[relative] = ("link", os.readlink(path))
            elif os.path.isdir(path):
                found[relative] = ("folder",)
            else:
                data = open(path, "rb").read()
                found[relative] = ("file", len(data), hashlib.sha256(data).hexdigest())
    return found


def applied(archive, image):
    folder = os.path.join(root, "applied")
    shutil.rmtree(folder, ignore_errors=True)
    os.mkdir(folder)
    run("wimlib-imagex", "apply", archive, str(image), folder, "--check")
    result = tree(folder)
    shutil.rmtree(folder)
    return result


def details(archive, image):
    """The blocks of the detailed listing by path."""
    text = run("wimlib-imagex", "dir", archive, str(image), "--detailed")
    blocks = {}
    for block in re.split(r"^-{20,}$", text, flags=re.M):
        match = re.search(r'^Full Path\s*=\s*"?(.*?)"?$', block, flags=re.M)
        if match:
            blocks[match.group(1)] = block.strip()
    return blocks


def moved(path, steps):
    """Where the steps leave a path of the old tree, or None."""
    for step in steps:
        if step[0] == "rename" and (path == step[1] or path.startswith(step[1] + "/")):
            path = step[2] + path[len(step[1]):]
        elif step[0] == "delete" and path == step[1]:
            return None
    return path


added = tree(os.path.join(root, "added"))
for name, info in plan.items():
    source, edited = (os.path.join(root, f"{name}.{kind}.wim") for kind in ("source", "edited"))
    run("wimlib-imagex", "verify", edited)
    run("7z", "t", edited)
    for image in range(1, info["images"] + 1):
        old = applied(source, image)
        new = applied(edited, image)
        before, after = details(source, image), details(edited, image)
        if image == 1:
            prefix = info["prefix"]
            steps = [[step[0], *(path.removeprefix(prefix) for path in step[1:])]
                     for step in info["steps"]]
            folder = steps[-1][1]
            wanted = {}
            for path, value in old.items():
                place = moved(path, steps)
                if place is not None:
                    wanted[place] = value
            wanted["New folder"] = ("folder",)
            wanted[folder] = ("folder",)
            wanted.update({f"{folder}/{path}": value for path, value in added.items()})
        else:
            steps, wanted = [], old
        assert new == wanted, (name, image, set(new.items()) ^ set(wanted.items()))
        same = changed = 0
        for path, block in before.items():
            place = moved(path.strip("/"), steps)
            if place is None:
                continue
            now = after["/" + place]
            # Where data lies and how many entries use it may change.
            drop = r"^(Full Path|Reference Count|Offset in WIM|Link Group ID).*$"
            if any(step[0] == "rename" and step[1] == path.strip("/") for step in steps):
                drop = drop.replace("(Full Path", "(Full Path|Name|Short Name")
            clean = [re.sub(drop, "", text, flags=re.M | re.I).split("\n") for text in (block, now)]
            clean = [[line for line in lines if line] for lines in clean]
            if clean[0] != clean[1]:
                changed += 1
                print("DIFFERS", name, image, path, [pair for pair in zip(*clean) if pair[0] != pair[1]])
            else:
                same += 1
        print(f"{name} image {image}: contents equal ({len(new)} items), metadata of {same} kept entries equal, {changed} differ")
