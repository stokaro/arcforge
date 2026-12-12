"""Independently verify the extracted copy from the ZIP editor acceptance scenario."""

import os
from pathlib import Path
import stat
import struct
import sys
import zipfile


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


def verify(archive, destination, editor_utc):
    if destination.is_symlink() or not destination.is_dir():
        raise SystemExit("missing editor ZIP extraction directory")
    with zipfile.ZipFile(archive) as source:
        entries = {entry.filename.rstrip("/"): entry for entry in source.infolist()}
        outputs = {
            output.relative_to(destination).as_posix(): output
            for output in destination.rglob("*")
        }
        if len(entries) != len(source.infolist()) or outputs.keys() != entries.keys():
            raise SystemExit("the extracted hierarchy differs from the saved editor ZIP")

        restored_times = set()
        for name, entry in entries.items():
            output = outputs[name]
            info = output.lstat()
            expected_kind = stat.S_ISDIR if entry.is_dir() else stat.S_ISREG
            if not expected_kind(info.st_mode):
                raise SystemExit(f"unexpected extracted file type for {name}")
            if not entry.is_dir() and output.read_bytes() != source.read(entry):
                raise SystemExit(f"unexpected extracted bytes for {name}")

            mode = (entry.external_attr >> 16) & 0o777
            if os.name != "nt" and entry.create_system == 3 and stat.S_IMODE(info.st_mode) != mode:
                raise SystemExit(f"unexpected extracted permissions for {name}")
            utc = utc_modification_time(entry.extra)
            if utc is not None:
                if name == "Documents/Guide.txt" and utc != editor_utc:
                    raise SystemExit("the saved ZIP changed the known editor timestamp")
                if info.st_mtime_ns != utc * 1_000_000_000:
                    raise SystemExit(f"unexpected extracted modification time for {name}")
                restored_times.add(name)
        if restored_times != {"Documents/Guide.txt"}:
            raise SystemExit("only the saved external edit should have an explicit UTC time")


if __name__ == "__main__":
    verify(Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]))
