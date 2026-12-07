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
    extracted = subprocess.run(
        [reader, "-xOf", archive, "--", expected_name],
        capture_output=True, check=True, timeout=15,
    )
    if extracted.stderr or extracted.stdout != expected:
        raise RuntimeError(f"Unexpected extraction output: {extracted!r}")
    print(f"Independent reader returned all {len(expected)} expected bytes.")
