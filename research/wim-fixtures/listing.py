"""Record what wimlib-imagex lists and extracts from the WIM fixtures.

Run it in a disposable Debian container with wimtools and python3. It reads
the packed fixtures of one folder and writes listings.json, which
scripts/update_conformance_manifest.py compares ArcForge with: the entries of
each image in the order the file keeps them, with the place of solid data.
DISM's images are not here: DISM sorts names in another way, and wimlib-imagex
lists every image in its own order.
"""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

# Fixture: the other parts of its set.
FIXTURES = {
    "none.wim": [],
    "xpress-32k.wim": [],
    "lzx-32k.wim": [],
    "lzms-128k.wim": [],
    "two-images.wim": [],
    "solid-lzms.esd": [],
    "split.swm": ["split2.swm", "split3.swm"],
}
LINKS = ("0xa000000c", "0xa0000003")


def run(*arguments):
    return subprocess.run(["wimlib-imagex", *map(str, arguments)], check=True,
                          capture_output=True, text=True).stdout


def entries(wim, image, more, scratch):
    out = scratch / f"tree-{image}"
    run("extract", wim, image, f"--dest-dir={out}", "--no-acls", "--no-attributes", *more)
    found = []
    for block in run("dir", "--detailed", wim, image, *more).split("-" * 76):
        path = re.search(r'^Full Path +="? ?"?/?(.*)"$', block, re.M)
        if not path or not path.group(1):
            continue
        name = path.group(1)
        tag = re.search(r"^Reparse Tag += (0x[0-9a-fA-F]+)", block, re.M)
        if tag and tag.group(1).lower() in LINKS:
            found.append({"path": name, "kind": "symlink"})
        elif "FILE_ATTRIBUTE_DIRECTORY" in block:
            found.append({"path": name, "kind": "directory"})
        else:
            body = (out / name).read_bytes()
            item = {"path": name, "kind": "file", "size": len(body),
                    "sha256": hashlib.sha256(body).hexdigest()}
            solid = re.search(r"^Solid offset += (\d+)", block, re.M)
            if solid:
                item["solid_offset"] = int(solid.group(1))
            found.append(item)
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("out", type=Path, help="a new file")
    arguments = parser.parse_args()
    version = subprocess.check_output(["wimlib-imagex", "--version"], text=True)
    recorded = {"tool": version.splitlines()[0], "files": {}}
    with tempfile.TemporaryDirectory() as folder:
        for number, (name, others) in enumerate(FIXTURES.items()):
            scratch = Path(folder) / str(number)
            scratch.mkdir()
            for part in [name, *others]:
                (scratch / part).write_bytes(
                    gzip.decompress((arguments.fixtures / (part + ".gz")).read_bytes()))
            wim = scratch / name
            more = [f"--ref={scratch}/{Path(name).stem}*.swm"] if others else []
            images = re.findall(r"^Name: +(.*)$", run("info", wim), re.M)
            recorded["files"][name] = [
                {"name": image, "entries": entries(wim, index, more, scratch)}
                for index, image in enumerate(images, 1)]
    with arguments.out.open("x", encoding="utf-8") as file:
        json.dump(recorded, file, ensure_ascii=False, indent=1)
        file.write("\n")


if __name__ == "__main__":
    main()
