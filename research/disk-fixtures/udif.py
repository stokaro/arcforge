"""Create and verify UDIF fixtures from a regular disk file on macOS, with no mounts."""

import argparse
import base64
import gzip
import hashlib
from pathlib import Path
import plistlib
import struct
import subprocess
import tempfile


def build(work, out, raw, fmt):
    target = work / (fmt + ".dmg")
    back = work / (fmt + ".cdr")
    if fmt in ("ULFO", "ULMO"):
        # Disk images created by diskutil have a different skip offset convention.
        def convert(src, dst, kind):
            subprocess.run(["diskutil", "image", "create", "from",
                            "--format", kind, src, dst], check=True)

        convert(raw, target, fmt)
        # diskutil writes the random image ID inside the resource fork.
        data = target.read_bytes()
        start, length = struct.unpack_from(">QQ", data, len(data) - 296)
        resources = plistlib.loads(data[start:start + length])["resource-fork"]
        value = resources["uuid"][0]["Data"]
        encoded = base64.b64encode(value)
        assert len(value) == 16 and data.count(encoded) == 1
        stable = bytes.fromhex("7fd55078e8824619a47d582cfad51576")
        target.write_bytes(data.replace(encoded, base64.b64encode(stable)))
        convert(target, back, "RAW")
    else:
        subprocess.run(["hdiutil", "convert", raw, "-format", fmt, "-o", target],
                       check=True)
        data = bytearray(target.read_bytes())
        assert data[-512:-508] == b"koly"
        assert struct.unpack_from(">II", data, len(data) - 456) == (1, 1)
        # Stabilize the randomly generated ID of this single segment.
        data[-448:-432] = bytes.fromhex("7fd55078e8824619a47d582cfad51576")
        target.write_bytes(data)
        subprocess.run(["hdiutil", "convert", target, "-format", "UDTO", "-o", back],
                       check=True)
    subprocess.run(["hdiutil", "verify", target], check=True)
    assert back.read_bytes() == raw.read_bytes()
    image = target.read_bytes()
    print(fmt, len(image), hashlib.sha256(image).hexdigest(),
          hashlib.sha256(back.read_bytes()).hexdigest())
    with (out / (fmt.lower() + ".dmg")).open("xb") as file:
        file.write(image)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    parser.add_argument("disk", type=Path, help="journal.img.gz from fat.py")
    args = parser.parse_args()
    args.out.mkdir()
    with tempfile.TemporaryDirectory() as workdir:
        work = Path(workdir)
        raw = work / "Journal.img"
        with gzip.open(args.disk, "rb") as file:
            content = file.read()
        # The eight trailing sentinel sectors are outside the partition.
        assert len(content) == (2048 + 2880 + 8) * 512
        raw.write_bytes(content[:-8 * 512])
        for kind in ("UDRO", "UDZO", "UDBZ", "ULFO", "ULMO"):
            build(work, args.out, raw, kind)
