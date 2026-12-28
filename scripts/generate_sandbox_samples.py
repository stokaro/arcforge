#!/usr/bin/env python3
"""Write the inputs of the App Sandbox replays: one small archive of every
format, or a ZIP with a file of each kind that ArcForge previews.

The archives and what they hold come from the conformance manifest. A sample
whose data is in more than one file gets a folder of its own, because the
sandboxed app has to ask for that folder. The list for the driver is written to
standard output.

Usage: generate_sandbox_samples.py formats NEW_FOLDER PART > samples.json
           PART is 1/2 or 2/2 for the formats in one file, or sets for the ones
           with data in files beside them. A window for each takes a while.
       generate_sandbox_samples.py previews NEW_ZIP (macOS, for its sips)
"""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from update_conformance_manifest import source_bytes


ROOT = Path(__file__).resolve().parent.parent


TEXTS = {
    "Guide.html": "<!doctype html><title>Guide</title><h1>Harbor walk</h1><p>Start at the <b>north pier</b>.</p>",
    "Notes.md": "# Harbor walk\n\n- North pier\n- Lighthouse\n\nBring *water*.\n",
    "Plan.txt": "North pier at nine.\nLighthouse at eleven.\n",
    "Times.csv": "place,time\npier,09:00\nlighthouse,11:00\n",
    "Route.json": '{"stops": ["pier", "lighthouse"]}\n',
}


def previews(target):
    fixtures = ROOT / "tests/fixtures/previews"
    photo = fixtures / "harbor-cut.jpg"
    with ZipFile(target, "x", compression=ZIP_DEFLATED) as archive, tempfile.TemporaryDirectory() as name:
        archive.writestr("Harbor.jpg", photo.read_bytes())
        for kind in ("png", "tiff", "gif", "bmp"):
            picture = Path(name) / f"Harbor.{kind}"
            subprocess.run(["/usr/bin/sips", "-Z", "400", "-s", "format", kind, str(photo), "--out", str(picture)],
                           check=True, stdout=subprocess.DEVNULL)
            archive.writestr(f"Harbor {kind}.{kind}", picture.read_bytes())
        archive.writestr("Boarding passes.pdf", (fixtures / "boarding-passes.pdf").read_bytes())
        for name, contents in TEXTS.items():
            archive.writestr(name, contents)


def formats(target, part):
    target.mkdir(parents=True)
    manifest = json.loads((ROOT / "tests/fixtures/conformance-manifest.json").read_text())
    alone, sets, seen = [], [], set()
    for fixture in manifest["fixtures"]:
        # Not another way to read a file that opens as something else, and not a
        # damaged copy.
        if any(key in fixture for key in ("entry_point", "from")):
            continue
        files = [entry["path"] for entry in fixture["entries"] if entry["kind"] == "file"]
        several = fixture.get("sidecars", [])
        if not files or not several and (fixture["provider"], fixture["format"]) in seen:
            continue
        if "locked" in fixture["id"] or "garbled" in fixture["id"]:
            continue
        # The outline shows the first level only.
        top = files[0].split("/", 1)[0]
        name = fixture["name"].split("#", 1)[0]
        if fixture["format"] != "gzip":
            name = name.removesuffix(".gz")
        folder = target / fixture["id"].replace("/", " ")
        folder.mkdir()
        (folder / name).write_bytes(source_bytes(fixture["source"]))
        for other in several:
            (folder / other["name"]).write_bytes(source_bytes(other["source"]))
        sample = {
            "id": fixture["id"], "path": str(folder / name), "folder": str(folder), "entry": top,
            "files": sorted(path.name for path in folder.iterdir()),
        }
        if several:
            sets.append(sample)
        else:
            seen.add((fixture["provider"], fixture["format"]))
            alone.append(sample)
    # The manifest has no set of RAR volumes.
    volumes = sorted((ROOT / "research/rars-eval/corpus/reference").glob("ref-volumes.part*.rar"))
    folder = target / "rar volumes"
    folder.mkdir()
    for volume in volumes:
        (folder / volume.name).write_bytes(volume.read_bytes())
    sets.append({
        "id": "rar/volumes", "path": str(folder / volumes[0].name), "folder": str(folder), "entry": "empty.txt",
        "files": [volume.name for volume in volumes],
    })
    if part == "sets":
        alone = []
    else:
        number, parts = map(int, part.split("/"))
        alone, sets = alone[number - 1::parts], []
    json.dump({"alone": alone, "sets": sets}, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    {"formats": formats, "previews": previews}[sys.argv[1]](Path(sys.argv[2]), *sys.argv[3:])
