"""Create two sets of small Deflate entries in a new output directory."""

from pathlib import Path
import sys
import zipfile

for count in (1000, 100000):
    output = Path(sys.argv[1]) / f"deflate-{count}.zip"
    with zipfile.ZipFile(output, "x", allowZip64=True) as archive:
        for index in range(count):
            info = zipfile.ZipInfo(f"files/{index:06d}.txt", (2026, 1, 1, 0, 0, 0))
            info.external_attr = 0o100644 << 16
            data = f"entry {index:06d} xyz\n".encode("ascii") * 8
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)
    with zipfile.ZipFile(output) as archive:
        assert len(archive.infolist()) == count
        assert archive.testzip() is None
        print(output.name, output.stat().st_size, count)
