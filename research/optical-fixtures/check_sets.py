"""Read the same synthetic frame patterns as ArcForge's disc tests with libMirage."""

import tempfile
import unittest
from pathlib import Path

import wrappers


class DiscSets(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_cdg(self):
        sheet = self.root / "Disc.cue"
        sheet.write_text('FILE "Concert.bin" BINARY\n  TRACK 01 CDG\n    INDEX 01 00:00:00\n')
        (self.root / "Concert.bin").write_bytes(wrappers.with_subcode(wrappers.AUDIO))
        [(number, kind, pcm, _, sector)] = wrappers.mirage_read(sheet)
        self.assertEqual((number, kind, sector), (1, "audio", 0))
        self.assertEqual(len(pcm), 75 * 2352)
        self.assertTrue(pcm == wrappers.AUDIO)


if __name__ == "__main__":
    unittest.main()
