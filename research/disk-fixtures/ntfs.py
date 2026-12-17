"""Generate an unmounted NTFS 3.1 sample with ntfs-3g and check it with Sleuth Kit."""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile


def build(path):
    os.environ.update(TZ="UTC", LC_ALL="C.UTF-8")
    with path.open("xb") as file:
        file.truncate(8 << 20)
    clock = ["faketime", "-f", "2026-01-16 12:30:00"]
    subprocess.run(clock + ["mkntfs", "-F", "-Q", "-T", "-L", "JOURNAL",
                            "-s", "512", "-c", "4096", "-S", "63", "-H", "255",
                            "-p", "0", path], check=True)
    records = {"Field notes.txt": b"Blue notes.\n", "Palette.bin": bytes(range(256)) * 49}
    for name, payload in records.items():
        local = path.parent / name
        local.write_bytes(payload)
        os.utime(local, (1768566600, 1768566600))
        subprocess.run(clock + ["ntfscp", "-t", path, local, "/" + name], check=True)
    image = bytearray(path.read_bytes())
    # No bootstrap program in the sample. Retain the native sector
    # layout, signature, geometry and backup copy.
    assert image[:512] == image[-512:]
    for offset in (0, len(image) - 512):
        image[offset+84:offset+510] = bytes(426)
    assert image[512:8192] == bytes(8192-512)
    path.write_bytes(image)
    info = subprocess.check_output(["ntfsinfo", "-m", path], text=True)
    assert "Volume Version: 3.1" in info
    names = subprocess.check_output(["fls", "-f", "ntfs", path], text=True)
    for name, payload in records.items():
        inode, = [line.split()[1].rstrip(":") for line in names.splitlines()
                  if line.endswith("\t" + name)]
        assert subprocess.check_output(["icat", "-f", "ntfs", path, inode]) == payload
        assert subprocess.check_output(["ntfscat", path, "/" + name]) == payload
        print(name, inode, hashlib.sha256(payload).hexdigest())
    return image


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    folder = parser.parse_args().out.absolute()
    folder.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        data = build(Path(workdir) / "notes.img")
        with (folder / "ntfs.img.gz").open("xb") as file:
            with gzip.GzipFile(filename="", mode="wb", fileobj=file, mtime=0) as stream:
                stream.write(data)
