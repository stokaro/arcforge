"""Check Mac workspace results with Python's ZIP reader and 7-Zip for split archives."""

import argparse
import csv
from email import policy
from email.parser import BytesParser
from functools import lru_cache
import hashlib
import io
import os
from pathlib import Path
import random
import re
import struct
import subprocess
import unicodedata
import warnings
from zipfile import ZIP_STORED, ZipFile
import zlib

from generate_image_browser_fixture import png
from generate_ui_fixture import color_study_png, entry


FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
SOURCE = "Field notes.zip"
FIRST = "Illustrations/Alpine lake.png"
SECOND = "Illustrations/Blue hour.png"
THIRD = "Illustrations/First light.png"
OLD = {FIRST: b"Earlier drawing.\n", SECOND: b"Earlier study.\n"}


@lru_cache(maxsize=1)
def notes():
    # Distinct, original test images make a stale preview detectable. The
    # PNGs in the guide are design references and never enter a test run.
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        for name, data in [
            (FIRST, color_study_png()),
            (SECOND, png((30, 50, 201))),
            (THIRD, png((237, 167, 63))),
            ("Documents/Boarding passes.pdf", (FIXTURES / "previews/boarding-passes.pdf").read_bytes()),
            ("Documents/Guide.txt", b"Archive field notes.\n"),
            ("Documents/Cre\u0300me/\u6d77.txt", b"Decomposed and non-Latin names.\n"),
            ("Documents/Empty/", b""),
            (".Private.txt", b"Hidden item.\n"),
            ("README.txt", b"Choose a drawing from Illustrations.\n"),
        ]:
            archive.writestr(entry(name), data)
        for i in range(80):
            archive.writestr(entry(f"Survey/{i:02}.txt"), f"Sample {i}.\n")
    return result.getvalue()


def documents(root):
    """Offer the packaged Mac viewer complete, independent source files."""
    from probe_macos_pdf_ranges import write_pdf

    root.mkdir()
    pdf = bytes.fromhex((FIXTURES / "embedded-preview-page.hex").read_text())
    for mode in ("pdf", "relaunch", "rtf", "large"):
        folder = root / mode
        folder.mkdir()
        member = folder / ("Note.rtf" if mode == "rtf" else "Pages.pdf")
        if mode == "large":
            # 8,192 x 5,120 RGB pixels make the middle page 120 MiB.
            write_pdf(member, scan_height=5120)
        elif mode == "rtf":
            member.write_bytes((FIXTURES / "embedded-preview-note.rtf").read_bytes())
        else:
            member.write_bytes(pdf)
        with ZipFile(member.with_suffix(".zip"), "x", compression=ZIP_STORED) as archive:
            archive.write(member, member.name)


BATCH = {
    "Rain.txt": b"Brief showers.\n",
    "Route.csv": b"day,distance\n1,14\n",
    "Lake.tsv": b"shore\tcount\nnorth\t3\n",
    "Wind.log": b"Light breeze at noon.\n",
}
TAKEN = {"Rain.txt", "Route.csv"}


def prepare(root):
    root.mkdir()
    exports = root / "Field exports"
    exports.mkdir()
    # Keep unnumbered outputs away from the inputs whose Finder names
    # would otherwise match when the .zip extension is hidden.
    readings = root / "Field readings"
    readings.mkdir()
    for name, data in BATCH.items():
        source = exports if name in TAKEN else readings
        (source / name).write_bytes(data)
        if name in TAKEN:
            (exports / f"{name}.zip").write_bytes(b"Keep this file.\n" + data)
    original = notes()
    (root / SOURCE).write_bytes(original)
    with ZipFile(root / "Delivery.zip", "x") as archive:
        archive.writestr(entry(SOURCE), original)
    with ZipFile(root / "Duplicates.zip", "x") as archive, warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Duplicate name:", category=UserWarning)
        for data in (b"First physical record.\n", b"Second physical record.\n"):
            archive.writestr(entry("Report.txt"), data)
    with ZipFile(root / "Large.zip", "x") as archive:
        for i in range(10000):
            archive.writestr(entry(f"Records/{i:05}.txt", ZIP_STORED), f"{i}\n")
    damaged = io.BytesIO()
    with ZipFile(damaged, "w") as archive:
        archive.writestr(entry("Intact.txt"), b"Keep this record.\n")
        archive.writestr(entry("Damaged.txt", ZIP_STORED), b"Original payload")
    (root / "Damaged.zip").write_bytes(damaged.getvalue().replace(b"Original payload", b"Modified payload"))
    with ZipFile(io.BytesIO(original)) as archive:
        (root / "Partial.zip").write_bytes(original[:archive.start_dir])
    for name in ("nested.eml", "mailbox.mbox", "broken.eml"):
        (root / name).write_bytes((FIXTURES / "mail" / name).read_bytes())
    protected = (FIXTURES / "7zip-26.04-aes-headers.hex").read_text()
    (root / "Protected.7z").write_bytes(bytes.fromhex(protected))
    packed = (FIXTURES / "split-zip-sets.hex").read_text()
    parts = re.findall(r"^(Field\.(?:z01|z02|zip))\n((?:[0-9a-f]+\n)+)", packed, re.M)
    if [name for name, _ in parts] != ["Field.z01", "Field.z02", "Field.zip"]:
        raise ValueError("Expected the three Info-ZIP Field volumes")
    for name, data in parts:
        (root / name).write_bytes(zlib.decompress(bytes.fromhex(data), -15))
    (root / "Projects/Illustrations").mkdir(parents=True)
    for name, data in OLD.items():
        path = root / "Projects" / name
        path.write_bytes(data)
        os.utime(path, (1609459200, 1609459200))


def prepare_sidecars(root):
    root.mkdir()
    (root / SOURCE).write_bytes(notes())
    elsewhere = root / "Elsewhere"
    elsewhere.mkdir()
    for i in range(1, 4):
        part = (FIXTURES / f"rars/rar50/multivol.part{i}.rar").read_bytes()
        folder = elsewhere if i == 2 else root
        (folder / f"Survey.part{i}.rar").write_bytes(part)

    def caption(name, content):
        representation = io.BytesIO()
        with ZipFile(representation, "w") as archive:
            archive.writestr(entry(name), content)
        return representation.getvalue()

    (root / "Cover.png").write_bytes(color_study_png() + caption("Caption.txt", b"An alpine lake.\n"))
    # Match program_with_rar_and_zip in the open failure tests. The
    # signature and padding contain no code. Only ArcForge reads this file.
    prefix = b"MZ\x90".ljust(4096, b"\0")
    rar = (FIXTURES / "rars/rar50/multifile.rar").read_bytes()
    (root / "Albums.bin").write_bytes(prefix + rar + caption("Index.txt", b"Album index.\n"))

    corpus = (FIXTURES / "everyday-corpus.txt").read_text().splitlines()
    for name, output in [("delta.wim", root / "Update.wim"), ("base.wim", elsewhere / "Base.wim")]:
        packed, = [line.split()[1] for line in corpus if line.startswith(name + " ")]
        output.write_bytes(zlib.decompress(bytes.fromhex(packed)))


def members(source):
    with ZipFile(source) as archive:
        rows = archive.infolist()
        if len(set(archive.namelist())) != len(rows):
            raise ValueError("Unexpected duplicate record in the saved document")
        return {row.filename: archive.read(row) for row in rows}


def check_projects(root, state):
    if (root / SOURCE).read_bytes() != notes():
        raise ValueError("Extraction changed the source")
    expected = {"Illustrations": None, **OLD}
    if state in ("canceled", "completed"):
        expected[THIRD] = None  # The late directory must survive.
    if state in ("completed", "written"):
        inputs = members(io.BytesIO(notes()))
        expected["Illustrations/Alpine lake 2.png"] = inputs[FIRST]
        expected[SECOND] = inputs[SECOND]
        expected["Illustrations/First light 2.png" if state == "completed" else THIRD] = inputs[THIRD]
    projects = root / "Projects"
    if projects.is_symlink() or not projects.is_dir():
        raise ValueError("Missing or redirected Projects directory")
    actual = set()
    for path in projects.rglob("*"):
        name = path.relative_to(projects).as_posix()
        if (state == "completed" and name in (".DS_Store", "Illustrations/.DS_Store")
                and not path.is_symlink() and path.is_file()):
            continue
        actual.add(name)
        if path.is_symlink() or name not in expected:
            raise ValueError(f"Unexpected output {name}")
        data = expected[name]
        if data is None:
            if not path.is_dir():
                raise ValueError(f"Expected directory at {name}")
        elif not path.is_file() or path.read_bytes() != data:
            raise ValueError(f"Wrong contents at {name}")
    if expected.keys() != actual:
        raise ValueError(f"Missing outputs {sorted(expected.keys() - actual)}")


def check_nested(root):
    child = root / "Projects" / SOURCE
    parent = root / "Delivery.zip"
    if child.is_symlink() or child.parent.is_symlink() or parent.is_symlink():
        raise ValueError("A nested save redirected a document")
    expected = members(io.BytesIO(notes()))
    expected["Revised.txt"] = expected.pop("README.txt")
    if members(child) != expected or members(parent) != {SOURCE: child.read_bytes()}:
        raise ValueError("Delivery.zip must contain the exact independently verified child")
    if (root / SOURCE).read_bytes() != notes():
        raise ValueError("The unrelated ZIP with the same name was replaced")


def check_recovery(root):
    original = notes()
    if (root / SOURCE).read_bytes() != original or (root / "Revised.zip").read_bytes() != original:
        raise ValueError("An interrupted save or recovery changed an existing archive")
    if (root / "Revised (recovered).zip").read_bytes() != b"Already here.\n":
        raise ValueError("Recovery replaced the file under the first alternate name")
    expected = members(io.BytesIO(original))
    expected["Illustrations/Braies.png"] = expected.pop(FIRST)
    if members(root / "Revised (recovered 2).zip") != expected:
        raise ValueError("The recovered ZIP does not contain exactly the reviewed rename")
    if list(root.glob(".arcforge-save-*")) or (root / "Revised (recovered 3).zip").exists():
        raise ValueError("Discard left a stage or another recovered archive behind")


def repair_volumes():
    corpus = (FIXTURES / "rar-recovery-volumes.hex").read_text()
    parts = re.findall(r"^rev5\.(part\d+\.r(?:ar|ev))\n((?:[a-f0-9]+\n)+)", corpus, re.M)
    return {name: bytes.fromhex(payload) for name, payload in parts}


def repair_files(*, completed):
    volumes = repair_volumes()
    pristine = (FIXTURES / "rars/rar15_40/rar300/with_recovery_rar300.rar").read_bytes()
    damaged = bytearray(pristine)
    damaged[5000] ^= 0x55
    files = {"Survey.rar": bytes(damaged)}
    for leaf, content in volumes.items():
        if leaf != "part2.rar" or completed:
            files["Range." + leaf] = content
        if leaf not in ("part2.rar", "part3.rar", "part2.rev"):
            files["Sparse." + leaf] = content
    if completed:
        files["Survey repaired.rar"] = pristine
    return files


def folder_files(replaced):
    return {"One.txt": b"other", "New.txt": b"third"} if replaced else {
        "One.txt": b"first", "Two.bin": b"x" * (16 << 20)}


def prepare_folders(root):
    for name in ("Photos.zip", "Replacement.zip"):
        with ZipFile(root / name, "x") as archive:
            for item, content in folder_files(name == "Replacement.zip").items():
                archive.writestr(entry(item), content)
    with ZipFile(root / "Portfolio.zip", "x") as archive:
        archive.writestr(entry("Public.txt"), b"For everyone.\n")
    # Info-ZIP produces a real password-protected entry and keeps the
    # original public entry readable without credentials.
    private = root / "Private.txt"
    with private.open("xb") as file:
        file.write(b"Only in the archive.\n")
    try:
        subprocess.run(["/usr/bin/zip", "-q", "-P", "sample", "Portfolio.zip", private.name],
                       check=True, cwd=root)
    finally:
        private.unlink()


def check_folders(root):
    for name in ("Photos.zip", "Replacement.zip", "Portfolio.zip"):
        expected = ({"Public.txt": b"For everyone.\n", "Private.txt": b"Only in the archive.\n"}
                    if name == "Portfolio.zip" else folder_files(True))
        with ZipFile(root / name) as archive:
            if archive.namelist() != list(expected):
                raise ValueError(f"{name} has unexpected entries")
            for info in archive.infolist():
                if bool(info.flag_bits & 1) != (info.filename == "Private.txt"):
                    raise ValueError("The password boundary changed")
                if archive.read(info, pwd=b"sample") != expected[info.filename]:
                    raise ValueError(f"{name} has unexpected contents")


def prepare_repair(root):
    folder = root / "Survey"
    folder.mkdir()
    for name, content in repair_files(completed=False).items():
        (folder / name).write_bytes(content)


def check_repair(root):
    folder = root / "Survey"
    expected = repair_files(completed=True)
    if folder.is_symlink() or {p.name for p in folder.iterdir() if p.name != ".DS_Store"} != set(expected):
        raise ValueError("Repair or rebuild published an unexpected set of files")
    for name, content in expected.items():
        path = folder / name
        if path.is_symlink() or path.read_bytes() != content:
            raise ValueError(f"{name} did not match the reviewed RAR data")


def damaged_notes():
    """Keep both headers intact and damage a byte in a stored member."""
    data = io.BytesIO()
    with ZipFile(io.BytesIO(notes())) as original, ZipFile(data, "w") as copy:
        for name in original.namelist():
            info = entry(name, ZIP_STORED) if name == THIRD else entry(name)
            copy.writestr(info, original.read(name))
        offset = copy.getinfo(THIRD).header_offset
    result = bytearray(data.getvalue())
    name_size, extra_size = struct.unpack_from("<HH", result, offset + 26)
    result[offset + 30 + name_size + extra_size] ^= 1
    return bytes(result)


def prepare_damage(root):
    with (root / "Field damage.zip").open("xb") as target:
        target.write(damaged_notes())


def check_damage(root):
    path = root / "Field damage.zip"
    if path.is_symlink() or path.read_bytes() != damaged_notes():
        raise ValueError("Testing or selecting a damaged member changed the source")
    with ZipFile(path) as archive:
        if archive.testzip() != THIRD:
            raise ValueError("The test input did not have the expected CRC failure")


def check_save(root):
    expected = members(io.BytesIO(notes()))
    if members(root / SOURCE) != {**expected, "Concurrent.txt": b"Keep my work.\n"}:
        raise ValueError("The other editor's revision was lost")
    expected["Illustrations/Braies.png"] = expected.pop(FIRST)
    if members(root / "Revised.zip") != expected:
        raise ValueError("Save As did not preserve the reviewed members and rename")


INSTRUCTIONS = b"Keep the original until Save.\n"


def prepare_records(root):
    with ZipFile(root / "Versions.zip", "x") as archive, warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Duplicate name:", category=UserWarning)
        for index in range(42):
            name = {0: ".Private.txt", 1: "README.txt", 15: "Reports/Notes.txt",
                    41: "Reports/Notes.txt"}.get(index, f"Filler/{index}.txt")
            archive.writestr(entry(name, ZIP_STORED), b"correct" if index == 41 else b"old")


def prepare_move(root):
    with ZipFile(root / "Delivery.zip", "a") as archive:
        archive.writestr(entry("Instructions.txt"), INSTRUCTIONS)


def check_move(root, final):
    source, destination = root / "Delivery.zip", root / SOURCE
    if source.is_symlink() or destination.is_symlink():
        raise ValueError("A document was replaced with a link")
    expected = members(io.BytesIO(notes()))
    expected["Documents/Instructions.txt"] = INSTRUCTIONS
    if members(destination) != expected:
        raise ValueError("The destination did not commit the reviewed copy")
    retained = {SOURCE: notes()}
    if not final:
        retained["Instructions.txt"] = INSTRUCTIONS
    if members(source) != retained:
        raise ValueError("The source changed at the wrong step or lost its nested ZIP")


def check_split_members(listing, payload, groups=110, members=1000):
    """Compare the synthetic F22 set in the reader's order, without extracting to disk."""
    directories = {"Print"} | {f"Print/Session {i:02}" for i in range(groups)}
    seen = set()
    pattern = re.compile(r"Print/Session (\d{2,3})/Alpine lake, evening light and clouds over the mountain ridge (\d{4})\.raw")
    for line in listing:
        if not line.startswith("Path = "):
            continue
        path = line.removeprefix("Path = ").rstrip("\r\n")
        kind = next(listing, "").strip()
        size = next(listing, "").strip()
        if path in directories and kind == "Folder = +" and size == "Size = 0":
            directories.remove(path)
            continue
        match = pattern.fullmatch(path)
        if not match or kind != "Folder = -" or size != "Size = 220":
            raise ValueError(f"Unexpected split ZIP entry: {path}")
        group, index = map(int, match.groups())
        if (group >= groups or index >= members or (group, index) in seen
                or match[1] != f"{group:02}"):
            raise ValueError(f"Unexpected or repeated member: {path}")
        if payload.read(220) != random.Random(group * members + index).randbytes(220):
            raise ValueError(f"Split ZIP data differs: {path}")
        seen.add((group, index))
    if directories or len(seen) != groups * members or payload.read(1):
        raise ValueError("Incomplete split ZIP listing or extra data")


def check_split(root):
    archive = root / "Alpine prints (2).zip"
    first = archive.with_suffix(".z01")
    if any(p.is_symlink() or not p.is_file() for p in (archive, first)) or first.stat().st_size != 32 * 1024**2:
        raise ValueError("Expected the opening ZIP and its 32 MiB companion")
    test = subprocess.run(["7zz", "t", archive], stdout=subprocess.PIPE, text=True, check=True)
    expected = {"Type = zip", "Multivolume = +", "Volume Index = 1", "Volumes = 2",
                f"Physical Size = {archive.stat().st_size}",
                f"Total Physical Size = {first.stat().st_size + archive.stat().st_size}"}
    if not expected.issubset(test.stdout.splitlines()):
        raise ValueError("7-Zip did not account for both ZIP volumes")
    with subprocess.Popen(["7zz", "l", "-slt", "-ba", archive], stdout=subprocess.PIPE, text=True) as listing, \
            subprocess.Popen(["7zz", "x", "-so", archive], stdout=subprocess.PIPE) as payload:
        check_split_members(listing.stdout, payload.stdout)
        if listing.wait() or payload.wait():
            raise ValueError("7-Zip could not finish reading the split set")


def check_batch(root):
    directory = root / "Field exports"
    readings = root / "Field readings"
    expected = TAKEN | {f"{name}.zip" for name in BATCH} | {f"{name} (1).zip" for name in TAKEN}
    for folder, names in [(directory, expected), (readings, BATCH.keys() - TAKEN)]:
        if folder.is_symlink() or not folder.is_dir():
            raise ValueError("Missing or redirected batch directory")
        if {file.name for file in folder.iterdir() if file.name != ".DS_Store"} != names:
            raise ValueError("Unexpected batch output names or temporary files")
        if any((folder / name).is_symlink() or not (folder / name).is_file() for name in names):
            raise ValueError("Batch inputs and outputs must be regular files")
    if (root / SOURCE).read_bytes() != notes():
        raise ValueError("New Archive changed the open document")
    for name, data in BATCH.items():
        source = directory if name in TAKEN else readings
        if (source / name).read_bytes() != data:
            raise ValueError(f"Creating a batch changed {name}")
        if name in TAKEN and (directory / f"{name}.zip").read_bytes() != b"Keep this file.\n" + data:
            raise ValueError(f"Creating a batch changed the existing {name}.zip")
        output = f"{name} (1).zip" if name in TAKEN else f"{name}.zip"
        if members(directory / output) != {name: data}:
            raise ValueError(f"The new ZIP has the wrong contents for {name}")


def name_sources():
    # One inferred CP437 reading, and a different codec for the comment.
    raw = io.BytesIO()
    with ZipFile(raw, "w") as archive:
        item = entry("Tromso.txt", ZIP_STORED)
        item.comment = b"Caf\xe9"
        archive.writestr(item, b"A walk in Norway.\n")
        archive.writestr(entry("Weather.txt", ZIP_STORED), b"Light snow.\n")
    legacy = raw.getvalue().replace(b"Tromso.txt", b"Troms\x9b.txt")

    # Record 7 has two valid Unicode path fields for the same legacy
    # bytes. The local and central paths have the same encoded length.
    raw = io.BytesIO()
    with ZipFile(raw, "w") as archive:
        for n in range(7):
            archive.writestr(entry(f"Route {n}.txt", ZIP_STORED), bytes([n]))
        item = entry("Legacy.txt", ZIP_STORED)
        path = b"North.txt"
        item.extra = struct.pack("<HHBI", 0x7075, 5 + len(path), 1, zlib.crc32(b"Legacy.txt")) + path
        archive.writestr(item, b"Header conflict.\n")
    conflict = raw.getvalue().replace(b"North.txt", b"South.txt", 1)
    return {"Postcards.zip": legacy, "Headings.zip": conflict}


def tools_zip():
    """Two comments, one verified fork, an orphan and three lookalikes."""
    fork = struct.pack(">II16xHIII", 0x00051607, 0x00020000, 1, 2, 38, 4) + b"fork"
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        for name, payload, comment in [
            ("Notes.txt", b"Keep both notes.\n", b"First note"),
            ("README.md", b"Read before opening.\n", b"Second note"),
            ("._Notes.txt", fork, b""),
            ("._Loose.txt", fork, b""),
            ("._README.md", fork[:-1], b""),
            (".DS_Store", b"Ordinary document.\n", b""),
            ("Large.bin", b"Data fork", b""),
            ("._Large.bin", b"x" * (4 * 1024 * 1024 + 1), b""),
        ]:
            info = entry(name, ZIP_STORED)
            info.comment = comment
            archive.writestr(info, payload)
    return result.getvalue()


def prepare_tools(root):
    root.mkdir(exist_ok=True, parents=True)
    (root / "Workshop.zip").write_bytes(tools_zip())


def check_tools(root):
    source = (root / "Workshop.zip").read_bytes()
    if source != tools_zip():
        raise ValueError("The original ZIP changed")
    with ZipFile(io.BytesIO(source)) as archive:
        expected = {item.filename: (archive.read(item), item.comment) for item in archive.infolist()}
    target = root / "Workshop converted.7z"
    if not target.read_bytes().startswith(b"7z\xbc\xaf\x27\x1c"):
        raise ValueError("Expected 7z output")
    # Use macOS libarchive independently of ArcForge. Never extract paths.
    names = subprocess.check_output(["/usr/bin/tar", "-tf", target]).decode().splitlines()
    if sorted(names) != sorted(expected):
        raise ValueError("The converted archive has missing, duplicated or unexpected paths")
    for name in expected:
        data = subprocess.check_output(["/usr/bin/tar", "-xOf", target, name])
        if data != expected[name][0]:
            raise ValueError(f"Incorrect converted payload for {name}")
    check_cleaned(root, expected)


def check_cleaned(root, expected):
    with ZipFile(root / "Portable.zip") as archive:
        kept = [(item.filename, archive.read(item), item.comment) for item in archive.infolist()]
    wanted = [(name, data, comment) for name, (data, comment) in expected.items() if name != "._Notes.txt"]
    if kept != wanted:
        raise ValueError("Cleanup changed a retained file or comment, or removed the wrong record")


def prepare_names(root):
    for name, body in name_sources().items():
        (root / name).write_bytes(body)


def check_names(root):
    for name, body in name_sources().items():
        path = root / name
        if path.is_symlink() or path.read_bytes() != body:
            raise ValueError(f"Filename review rewrote {name}")
    path = root / "Routes.zip"
    if path.is_symlink() or not path.is_file():
        raise ValueError("Missing UTF-8 copy")
    data = path.read_bytes()
    with ZipFile(io.BytesIO(data)) as archive:
        if archive.namelist() != ["Tromsø.txt", "Weather.txt"]:
            raise ValueError("Wrong paths or entry order after conversion")
        for item, flags, name, comment, payload in (
            (archive.infolist()[0], 0x0800, "Tromsø.txt", "Café", b"A walk in Norway.\n"),
            (archive.infolist()[1], 0, "Weather.txt", "", b"Light snow.\n"),
        ):
            offset = item.header_offset
            local_flags = struct.unpack_from("<H", data, offset + 6)[0]
            length = struct.unpack_from("<H", data, offset + 26)[0]
            local_name = data[offset + 30:offset + 30 + length]
            if not (item.flag_bits == local_flags == flags and local_name == name.encode()
                    and item.comment == comment.encode() and archive.read(item) == payload):
                raise ValueError(f"Unexpected header, comment or payload for {name}")


def listing_source():
    # Interleave two descendants of an inferred folder with two root
    # files in reverse display order. Each original index is the ZIP ID.
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        for name in ("Cherry.txt", "Pairs/Grapes.txt", "Apple.txt", "Pairs/Berry.txt"):
            archive.writestr(entry(name), name.encode())
    return result.getvalue()


def prepare_listing(root):
    (root / "Field list.zip").write_bytes(listing_source())
    (root / "Listings").mkdir()


def check_listing(root):
    source = root / "Field list.zip"
    if source.is_symlink() or source.read_bytes() != listing_source():
        raise ValueError("Export wrote the staged folder rename through to the source")
    outputs = root / "Listings"
    scopes = {
        "Field list full archive listing.csv": ("archive", [0, 1, 2, 3]),
        "Field list current view listing.txt": ("current_view", [2, 0]),
        "Field list selection listing.csv": ("selection", [1, 3]),
    }
    if outputs.is_symlink() or {p.name for p in outputs.iterdir() if p.name != ".DS_Store"} != scopes.keys():
        raise ValueError("Expected one new file for each listing scope")
    with ZipFile(source) as archive:
        names = [name.replace("Pairs/", "Plums/") for name in archive.namelist()]
    identities = set()
    for filename, (scope, ids) in scopes.items():
        path = outputs / filename
        if path.is_symlink() or not path.is_file():
            raise ValueError("A listing is not a regular file")
        with path.open(encoding="utf-8", newline="") as stream:
            records = csv.DictReader(stream, delimiter="," if path.suffix == ".csv" else "\t", strict=True)
            manifest = next(records, {})
            if not (manifest.get("row_type") == "listing" and manifest.get("schema_version") == "1"
                    and manifest.get("scope") == scope and manifest.get("staged_changes") == "true"
                    and manifest.get("filter") == manifest.get("folder") == ""):
                raise ValueError(f"Incorrect {scope} export metadata")
            identities.add((manifest.get("snapshot_id"), manifest.get("metadata_revision")))
            observed = [(row.get("row_type"), row.get("entry_id"), row.get("path")) for row in records]
            if observed != [("entry", str(i), names[i]) for i in ids]:
                raise ValueError(f"Wrong IDs, order or names in the {scope} listing")
    if len(identities) != 1 or not all(next(iter(identities))):
        raise ValueError("The listings do not identify the same source revision")


MAIL_SUBJECTS = {
    "Inbox/0001 Bcc.eml": "Bcc",
    "Inbox/0002 Headers.eml": "Headers",
    "Inbox/0003 Page 2.eml": "Page",
    "Inbox/0004 Exchange.eml": "Exchange",
    "Inbox/0005 Отчёт за год Отчёт за год Отчёт за год Отчёт.eml": ("Отчёт за год " * 12).strip(),
    "Inbox/0006 Attached.eml": "Attached",
    "Inbox/Secured/0001 Signed.eml": "Signed",
    "Inbox/Secured/0002 Encrypted.eml": "Encrypted",
    "Inbox/Secured/0003 With a version.eml": "With a version",
    "Inbox/Secured/0004 Two files.eml": "Two files",
}


def damaged_mail():
    # The second picture has its own block in this synthetic Outlook file.
    # Keep the original checksum. This mirrors the UI message export test.
    data = bytearray((FIXTURES / "outlook/export.pst").read_bytes())
    marker = bytes.fromhex("5a4b3f9b98d18dcf")
    if data.count(marker) != 1:
        raise ValueError("The fixture no longer identifies a single image2.png block")
    data[data.index(marker)] ^= 1
    return data


def prepare_mail(root):
    (root / "Field mail.pst").write_bytes(damaged_mail())
    inbox = root / "Mail/Inbox"
    inbox.mkdir(parents=True)
    (inbox / "0003 Page.eml").write_bytes(b"Keep me.\n")


def check_mail(root):
    store = root / "Field mail.pst"
    if store.is_symlink() or store.read_bytes() != damaged_mail():
        raise ValueError("Export changed the original Outlook file")
    folder = root / "Mail"
    expected = set(MAIL_SUBJECTS) | {"Inbox", "Inbox/Secured", "Inbox/0003 Page.eml"}
    seen = set()
    if folder.is_symlink():
        raise ValueError("Mail was redirected")
    for path in folder.rglob("*"):
        name = unicodedata.normalize("NFC", path.relative_to(folder).as_posix())
        if path.is_symlink() or name in seen:
            raise ValueError(f"Unexpected link or duplicate at {name}")
        if path.name == ".DS_Store" and path.is_file() and (
            path.parent == folder or name.rsplit("/", 1)[0] in {"Inbox", "Inbox/Secured"}
        ):
            continue
        seen.add(name)
    if seen != expected:
        raise ValueError(f"Wrong mail hierarchy or incomplete output: {seen ^ expected}")
    if (folder / "Inbox/0003 Page.eml").read_bytes() != b"Keep me.\n":
        raise ValueError("Export overwrote the occupied name")
    for name, subject in MAIL_SUBJECTS.items():
        msg = BytesParser(policy=policy.default).parsebytes((folder / name).read_bytes())
        if msg.defects or msg.get_all("Subject") != [subject]:
            raise ValueError(f"Unexpected message in {name}")
        missing = [part for part in msg.walk() if part.get_filename() == "Not in this file.txt"]
        if subject != "Page":
            if missing:
                raise ValueError(f"An omission belongs to a different message, not {name}")
            continue
        # Match the deterministic attachment bytes in research/mailboxes/generate.py.
        images = [(part.get_filename(), part.get_payload(decode=True))
                  for part in msg.walk() if part.get_content_type() == "image/png"]
        expected_images = [(f"image{n}.png", hashlib.shake_256(f"image {n}".encode()).digest(200))
                           for n in (1, 3)]
        if images != expected_images or len(missing) != 1:
            raise ValueError("The rebuilt Page message changed a good picture or lost its omission notice")
        notice = missing[0].get_payload(decode=True) or b""
        if b"image2.png" not in notice or b"wrong checksum" not in notice:
            raise ValueError("The omission must identify image2.png and its checksum error")


def prepare_installer_home(root):
    home = root / "Home"
    home.mkdir()
    folder = home / ".local/bin"
    folder.mkdir(parents=True)
    (folder / "other-tool").symlink_to("another-command")
    spotlight = home / "Library/Spotlight"
    spotlight.mkdir(parents=True)
    (spotlight / "unrelated.txt").write_bytes(b"keep this file\n")
    for name in (".zshrc", ".bash_profile", ".profile"):
        (home / name).write_bytes(b"# keep this shell profile\n")


def check_installers(root, state):
    """Check disk state independently of the button and status text."""
    if state not in {"absent", "installed", "stale", "repaired", "legacy", "removed", "importer", "conflict"}:
        raise ValueError(f"Unknown installer state {state}")
    home = root / "Home"
    folder = home / ".local/bin"
    original = root / "Original/ArcForge.app"
    moved = root / "Moved/ArcForge.app"
    bundle = original if state in {"absent", "installed"} else moved
    tool = Path("Contents/MacOS/afc")
    if not (bundle / tool).is_file() or not os.access(bundle / tool, os.X_OK):
        raise ValueError("The bundled tool is missing or not executable")
    for name in (".zshrc", ".bash_profile", ".profile"):
        if (home / name).read_bytes() != b"# keep this shell profile\n":
            raise ValueError("A shell startup file changed")
    if os.readlink(folder / "other-tool") != "another-command":
        raise ValueError("An unrelated link changed")
    legacy = folder / "arcforge-cli"
    if state == "legacy":
        if not legacy.is_symlink() or Path(os.readlink(legacy)) != moved / tool:
            raise ValueError("The managed legacy link changed")
    elif os.path.lexists(legacy):
        raise ValueError("An unexpected legacy link remains")
    link = folder / "afc"
    if state in {"installed", "repaired", "legacy", "stale"}:
        expected = moved if state in {"repaired", "legacy"} else original
        if not link.is_symlink() or Path(os.readlink(link)) != expected / tool:
            raise ValueError("The link points to the wrong bundle")
        if link.exists() == (state == "stale"):
            raise ValueError("The link did not follow the expected move and repair sequence")
    elif state == "conflict":
        if not link.is_symlink() or os.readlink(link) != "another-command":
            raise ValueError("ArcForge replaced a manual link")
    elif os.path.lexists(link):
        raise ValueError("An unexpected afc link remains")

    name = "ArcForgeSpotlight.mdimporter"
    installed = home / "Library/Spotlight" / name
    sentinel = installed.parent / "unrelated.txt"
    if sentinel.is_symlink() or not sentinel.is_file() or sentinel.read_bytes() != b"keep this file\n":
        raise ValueError("An unrelated file in the Spotlight folder changed")
    if state != "importer":
        if os.path.lexists(installed):
            raise ValueError("An unexpected importer remains")
        return

    def snapshot(directory):
        if directory.is_symlink() or not directory.is_dir():
            raise ValueError("Expected a real importer directory")
        files = {}
        for path in directory.rglob("*"):
            if path.is_symlink() or not (path.is_dir() or path.is_file()):
                raise ValueError("Unexpected item in importer")
            files[path.relative_to(directory)] = (
                path.stat().st_mode & 0o111, None if path.is_dir() else path.read_bytes()
            )
        return files

    source = snapshot(bundle / "Contents/PlugIns" / name)
    if not source or source != snapshot(installed):
        raise ValueError("The installed importer differs from the direct package")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=(
        "prepare", "documents", "before", "canceled", "completed", "written", "saved", "batch", "recovered",
        "prepare-move", "moved", "nested", "prepare-mail", "mail", "prepare-listing", "listing",
        "prepare-names", "names", "prepare-tools", "tools", "prepare-damage",
        "prepare-repair", "repaired", "prepare-records", "prepare-sidecars", "split",
        "prepare-folders", "folders", "prepare-installers", "installers",
    ))
    parser.add_argument("root", type=Path)
    parser.add_argument("--state")
    args = parser.parse_args()
    if (args.step == "installers") != (args.state is not None):
        parser.error("--state is required only for the installers check")
    if args.step == "prepare":
        prepare(args.root)
    elif args.step == "prepare-sidecars":
        prepare_sidecars(args.root)
    elif args.step == "prepare-records":
        prepare_records(args.root)
    elif args.step == "documents":
        documents(args.root)
    elif args.step == "saved":
        check_save(args.root)
        check_damage(args.root)
    elif args.step == "prepare-installers":
        prepare_installer_home(args.root)
    elif args.step == "installers":
        check_installers(args.root, args.state)
    elif args.step == "prepare-folders":
        prepare_folders(args.root)
    elif args.step == "folders":
        check_folders(args.root)
    elif args.step == "prepare-repair":
        prepare_repair(args.root)
    elif args.step == "repaired":
        check_repair(args.root)
    elif args.step == "prepare-damage":
        prepare_damage(args.root)
    elif args.step == "recovered":
        check_recovery(args.root)
    elif args.step == "prepare-move":
        prepare_move(args.root)
    elif args.step == "prepare-mail":
        prepare_mail(args.root)
    elif args.step == "prepare-listing":
        prepare_listing(args.root)
    elif args.step == "prepare-tools":
        prepare_tools(args.root)
    elif args.step == "tools":
        check_tools(args.root)
    elif args.step == "prepare-names":
        prepare_names(args.root)
    elif args.step == "names":
        check_names(args.root)
    elif args.step == "listing":
        check_listing(args.root)
    elif args.step == "mail":
        check_mail(args.root)
    elif args.step == "moved":
        check_move(args.root, final=True)
    elif args.step == "nested":
        check_nested(args.root)
    elif args.step == "batch":
        check_batch(args.root)
    elif args.step == "split":
        check_split(args.root)
    else:
        check_projects(args.root, args.step)


if __name__ == "__main__":
    main()
