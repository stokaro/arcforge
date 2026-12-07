"""Verify the bundled Windows tar reader against an ArcForge-authored 7z."""

import os
from pathlib import Path
import platform
import subprocess
from tempfile import TemporaryDirectory

reader = Path(os.environ["SystemRoot"]) / "System32" / "tar.exe"
print(platform.machine(), subprocess.check_output([reader, "--version"], timeout=10).decode().strip())

# The fixture comes from the clean macOS ARM64 package of 2aa28fcb, created
# at level 5 with an empty PATH. It contains only this synthetic file.
expected_name = "ArcForge Привет.txt"
expected = b"Verified creation from the unpacked CLI.\n"
fixture = Path("tests/fixtures/packaged-sevenz-writer-probe.hex")
with TemporaryDirectory(prefix="arcforge-7z-reader-") as directory:
    archive = Path(directory) / "written.7z"
    archive.write_bytes(bytes.fromhex(fixture.read_text()))
    for arguments in (["-tf", archive], ["-xOf", archive, "--", expected_name]):
        result = subprocess.run([reader, *arguments], capture_output=True, timeout=15)
        print(f"Reader exit {result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}")
    destination = archive.parent / "output"
    destination.mkdir()
    result = subprocess.run(
        [reader, "-xf", archive, "-C", destination], capture_output=True, timeout=15,
    )
    if result.returncode or result.stderr:
        raise RuntimeError(f"Extraction failed with {result.returncode}: {result.stderr!r}")
    paths = sorted(path.name for path in destination.iterdir())
    if paths != [expected_name] or (destination / expected_name).read_bytes() != expected:
        raise RuntimeError(f"Unexpected extraction output: {paths!r}")
    print(f"Independent reader returned all {len(expected)} expected bytes.")
