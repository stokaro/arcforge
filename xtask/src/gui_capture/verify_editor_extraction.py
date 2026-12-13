"""Independently verify the extracted copy from the ZIP editor acceptance scenario."""

import os
from pathlib import Path
import stat
import struct
import sys
import zipfile


GUIDE = "Documents/Guide.txt"
# Keep multiple retained members away from the default extraction modes so
# the replay detects a writer and extractor that both fall back to defaults.
INPUT_MODES = {
    "Documents/": 0o750,
    GUIDE: 0o644,
    "Documents/Old.txt": 0o640,
    "README.txt": 0o600,
}
SAVED_MODES = {
    "Documents": INPUT_MODES["Documents/"],
    GUIDE: INPUT_MODES[GUIDE],
    "Documents/Old.txt": INPUT_MODES["Documents/Old.txt"],
    "Index.txt": INPUT_MODES["README.txt"],
    "Agenda.txt": 0o644,
}


def fixture_entries(guide):
    return {
        "Documents/": None,
        GUIDE: guide.encode("utf-8"),
        "Documents/Old.txt": b"Undo must restore this entry.\n",
        "README.txt": b"Rename this entry before saving.\n",
    }


def prepare_inputs(directory, utc, guide):
    directory.mkdir()
    sources = fixture_entries(guide)
    for name, payload in sources.items():
        path = directory / name
        if payload is None:
            path.mkdir()
        else:
            path.write_bytes(payload)
    # Set folder timestamps after making their children.
    for name in sources:
        path = directory / name
        if os.name == "posix":
            path.chmod(INPUT_MODES[name])
        os.utime(path, (utc, utc))


def verify_created(archive, input_utc, guide):
    sources = fixture_entries(guide)
    with zipfile.ZipFile(archive) as source:
        entries = source.infolist()
        if len(entries) != len(sources) or {entry.filename for entry in entries} != sources.keys():
            raise SystemExit("New Archive did not write the intended fixture hierarchy")
        for entry in entries:
            expected = sources[entry.filename]
            if source.read(entry) != (expected or b""):
                raise SystemExit(f"New Archive wrote unexpected bytes for {entry.filename}")
            if utc_modification_time(entry.extra) != input_utc:
                raise SystemExit(f"New Archive changed the input time for {entry.filename}")
            if os.name == "posix":
                verify_archive_mode(entry, INPUT_MODES[entry.filename])


def verify_archive_mode(entry, expected):
    mode = stat.S_IMODE(entry.external_attr >> 16)
    if entry.create_system not in (3, 19) or mode != expected:
        raise SystemExit(
            f"unexpected ZIP permissions for {entry.filename}: expected {expected:04o}, "
            f"got {mode:04o} from host {entry.create_system}"
        )


def utc_modification_time(extra):
    while extra:
        if len(extra) < 4:
            raise SystemExit("truncated ZIP extra header")
        tag, size = struct.unpack_from("<HH", extra)
        if size > len(extra) - 4:
            raise SystemExit("truncated ZIP extra field")
        if tag == 0x5455 and size >= 5 and extra[4] & 1:
            return struct.unpack_from("<I", extra, 5)[0]
        extra = extra[4 + size:]
    return None


def verify(archive, destination, source_utc, editor_utc, added_utc):
    if destination.is_symlink() or not destination.is_dir():
        raise SystemExit("missing editor ZIP extraction directory")
    with zipfile.ZipFile(archive) as source:
        entries = {entry.filename.rstrip("/"): entry for entry in source.infolist()}
        outputs = {
            output.relative_to(destination).as_posix(): output
            for output in destination.rglob("*")
        }
        if len(entries) != len(source.infolist()) or entries.keys() != SAVED_MODES.keys():
            raise SystemExit("the saved ZIP does not contain the expected editor fixture")
        if outputs.keys() != entries.keys():
            raise SystemExit("the extracted hierarchy differs from the saved editor ZIP")

        times = {GUIDE: editor_utc, "Agenda.txt": added_utc}
        for name, entry in entries.items():
            output = outputs[name]
            info = output.lstat()
            expected_kind = stat.S_ISDIR if entry.is_dir() else stat.S_ISREG
            if not expected_kind(info.st_mode):
                raise SystemExit(f"unexpected extracted file type for {name}")
            if not entry.is_dir() and output.read_bytes() != source.read(entry):
                raise SystemExit(f"unexpected extracted bytes for {name}")

            if os.name == "posix":
                mode = SAVED_MODES[name]
                verify_archive_mode(entry, mode)
                if stat.S_IMODE(info.st_mode) != mode:
                    raise SystemExit(f"unexpected extracted permissions for {name}")
            utc = times.get(name, source_utc)
            if utc_modification_time(entry.extra) != utc:
                raise SystemExit(f"the saved ZIP changed the known timestamp for {name}")
            if info.st_mtime_ns != utc * 1_000_000_000:
                raise SystemExit(f"unexpected extracted modification time for {name}")


if __name__ == "__main__":
    if sys.argv[1] == "prepare":
        prepare_inputs(Path(sys.argv[2]), int(sys.argv[3]), sys.argv[4])
    elif sys.argv[1] == "created":
        verify_created(Path(sys.argv[2]), int(sys.argv[3]), sys.argv[4])
    elif sys.argv[1] == "extracted":
        verify(Path(sys.argv[2]), Path(sys.argv[3]), *(int(value) for value in sys.argv[4:]))
    else:
        raise SystemExit("unrecognized editor ZIP verification stage")
