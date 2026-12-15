"""Generate one redistributable ZIP and pixel manifest for native raster replays."""

import hashlib
from itertools import permutations
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from zipfile import ZIP_STORED, ZipFile

from generate_ui_fixture import color_study_png, entry


ARCHIVE = "Raster previews.zip"
MANIFEST = "raster-manifest.json"
COLORS = ((252, 24, 32), (24, 228, 50), (31, 60, 252), (28, 227, 238), (238, 35, 223))
FORMATS = ("bmp", "dds", "exr", "ff", "gif", "hdr", "ico", "jpg", "pnm", "qoi", "tga", "tiff", "webp")
POSITIONS = tuple(permutations(COLORS, 2))
UNSUPPORTED = "16 Unsupported.avif"


def artwork(colors):
    """Two solid color tiles separated from each other and the border."""
    rows = bytearray(b"P6\n128 96\n255\n")
    for y in range(96):
        for x in range(128):
            color = (242, 240, 233)
            if 12 <= y < 84:
                if 8 <= x < 60:
                    color = colors[0]
                elif 68 <= x < 120:
                    color = colors[1]
            rows.extend(color)
    return bytes(rows)


def run(args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL, timeout=60)


def generate(output):
    convert = shutil.which("magick") or shutil.which("convert")
    ffmpeg = shutil.which("ffmpeg")
    if not convert or not ffmpeg:
        raise SystemExit("Install ImageMagick and FFmpeg to generate the raster fixture.")
    output.mkdir()
    specimens = [{"name": "01 Color-study.png", "format": "png",
                  "colors": [[36, 85, 143], [232, 205, 145]], "minimum_separation": 22}]
    with tempfile.TemporaryDirectory(prefix="encoders-", dir=output) as temp:
        temp = Path(temp)
        source = temp / "Art.ppm"
        with ZipFile(output / ARCHIVE, "x", compression=ZIP_STORED) as archive:
            archive.writestr(entry(specimens[0]["name"], ZIP_STORED), color_study_png())
            for index, (extension, colors) in enumerate(zip(FORMATS, POSITIONS), 2):
                name = f"{index:02} Swatches.{extension}"
                path = temp / name
                source.write_bytes(artwork(colors))
                if extension == "exr":
                    run([ffmpeg, "-nostdin", "-v", "error", "-i", str(source), "-frames:v", "1",
                         "-c:v", "exr", "-pix_fmt", "gbrpf32le", str(path)])
                else:
                    options = ["-define", "dds:compression=dxt1"] if extension == "dds" else []
                    run([convert, str(source), "-strip", *options, str(path)])
                archive.writestr(entry(name, ZIP_STORED), path.read_bytes())
                specimens.append({"name": name, "format": extension, "colors": colors, "minimum_separation": 22})

            name = "15 Large thumbnail.jpg"
            path = temp / name
            colors = POSITIONS[len(FORMATS)]
            source.write_bytes(artwork(colors))
            run([convert, str(source), "-strip", "-sample", "8000x6000!", "-quality", "85", str(path)])
            archive.writestr(entry(name, ZIP_STORED), path.read_bytes())
            specimens.append({"name": name, "format": "large-jpeg", "colors": colors,
                              "minimum_separation": 22, "source_size": [8000, 6000]})
            path = temp / UNSUPPORTED
            source.write_bytes(artwork(POSITIONS[len(FORMATS) + 1]))
            attempt = subprocess.run([convert, str(source), "-strip", str(path)], capture_output=True, timeout=60)
            data = path.read_bytes() if attempt.returncode == 0 and path.is_file() else b""
            if data[4:12] != b"ftypavif":
                run([ffmpeg, "-nostdin", "-v", "error", "-y", "-i", str(source), "-frames:v", "1",
                     "-c:v", "libaom-av1", "-still-picture", "1", "-pix_fmt", "yuv420p", str(path)])
                data = path.read_bytes()
            if data[4:12] != b"ftypavif":
                raise ValueError("The unsupported fixture is not an AVIF file.")
            archive.writestr(entry(UNSUPPORTED, ZIP_STORED), data)
    with (output / ARCHIVE).open("rb") as stream:
        checksum = hashlib.file_digest(stream, "sha256").hexdigest()
    manifest = {"archive": ARCHIVE, "sha256": checksum, "supported": specimens,
                "unsupported": {"name": UNSUPPORTED, "hex_marker": "66 74 79 70 61 76 69 66"}}
    (output / MANIFEST).write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
