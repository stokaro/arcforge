"""Exercise the built afc against isoinfo and a new Video CD made by VCDImager.

Run with Python 3, genisoimage, ffmpeg and vcdimager. Set AFC to the built
CLI or put it on PATH. All input is synthetic and stays in a temporary folder.
"""

import gzip
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

import wrappers


class DiscView(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.afc = shutil.which(os.environ.get("AFC", "afc"))
        self.assertIsNotNone(self.afc, "Set AFC to the built afc executable")
        self.afc = Path(self.afc).resolve()

    def output(self, *args):
        return subprocess.run(
            args, cwd=self.root, env=dict(os.environ, LC_ALL="C"),
            stdout=subprocess.PIPE, check=True,
        ).stdout

    def fixture(self, name):
        path = wrappers.ROOT / "tests" / "fixtures" / "disk" / f"optical-{name}.gz"
        return gzip.decompress(path.read_bytes())

    def test_sessions(self):
        # isoinfo reads the combined image at the start of session 2.
        # afc sees two separate tracks, both with full raw sectors.
        for name in ("mds-sessions.mds", "mds-sessions.mdf"):
            (self.root / name).write_bytes(self.fixture(name))
        with (self.root / "both.iso").open("wb") as target:
            target.write(self.fixture("plain.iso"))
            target.seek(wrappers.SECOND * 2048)
            target.write(self.fixture("session2.iso"))
        self.output(self.afc, "extract", "mds-sessions.mds", "--inner", "1", "-o", "files")
        for name in ("README.TXT", "Session 2.txt", "DATA/SAMPLES.BIN", "BLANK.TXT"):
            reference = self.output(
                "isoinfo", "-T", str(wrappers.SECOND), "-R", "-i", "both.iso", "-x", "/" + name,
            )
            if name != "BLANK.TXT":
                self.assertTrue(reference, name)
            self.assertEqual((self.root / "files" / name).read_bytes(), reference, name)

    def test_video_cd(self):
        self.output(
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=352x288:rate=25",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100", "-t", "3",
            "-target", "pal-vcd", "-threads", "1", "clip.mpg",
        )
        self.output("vcdimager", "-t", "vcd2", "-c", "disc.cue", "-b", "disc.bin", "clip.mpg")
        listing = self.output("vcd-info", "-c", "disc.cue", "--show-filesystem")
        match = re.search(rb"\[LSN\s+(\d+)\]\s+(\d+)\s+\(\s*(\d+)\)\s+AVSEQ01\.DAT;1", listing)
        self.assertIsNotNone(match)
        first, length, iso_length = map(int, match.groups())
        count, rest = divmod(iso_length, 2048)
        self.assertEqual((rest, length), (0, count * 2324))
        raw = (self.root / "disc.bin").read_bytes()
        sectors = range(first, first + count)
        expected = b"".join(raw[i * 2352 + 24:i * 2352 + 2348] for i in sectors)
        self.output(self.afc, "extract", "disc.cue", "--inner", "0", "-o", "files")
        actual = (self.root / "files/MPEGAV/AVSEQ01.DAT").read_bytes()
        self.assertEqual(len(actual), length)
        self.assertTrue(actual == expected, "XA payload differs from raw sectors")
        # vcdxrip removes the leading and trailing padding. The .DAT
        # export keeps it, with the original MPEG stream intact inside.
        self.output("vcdxrip", "--cue-file=disc.cue")
        movie = (self.root / "avseq01.mpg").read_bytes()
        self.assertTrue(movie == (self.root / "clip.mpg").read_bytes())
        self.assertTrue(movie and movie in actual)


if __name__ == "__main__":
    unittest.main()
