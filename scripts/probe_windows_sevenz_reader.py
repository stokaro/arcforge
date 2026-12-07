"""Verify the hosted Windows 7-Zip reader against an ArcForge-authored 7z."""

import os
from pathlib import Path
import platform
import shutil
import subprocess
from tempfile import TemporaryDirectory

reader = Path(shutil.which("7z") or (Path(os.environ["ProgramFiles"]) / "7-Zip" / "7z.exe"))
version = subprocess.check_output([reader, "i"], timeout=10).splitlines()
print(platform.machine(), next(line for line in version if line.startswith(b"7-Zip")).decode())

# The fixture comes from the clean macOS ARM64 package of 2aa28fcb, created
# at level 5 with an empty PATH. It contains only this synthetic file.
expected_name = "ArcForge Привет.txt"
expected = b"Verified creation from the unpacked CLI.\n"
fixture = Path("tests/fixtures/packaged-sevenz-writer-probe.hex")
with TemporaryDirectory(prefix="arcforge-7z-reader-") as directory:
    archive = Path(directory) / "written.7z"
    archive.write_bytes(bytes.fromhex(fixture.read_text()))
    result = subprocess.run(
        [reader, "x", "-so", "-y", archive, expected_name],
        capture_output=True, timeout=15,
    )
    if result.returncode or result.stderr or result.stdout != expected:
        raise RuntimeError(f"Unexpected extraction output: {result!r}")
    print(f"Independent reader returned all {len(expected)} expected bytes.")
