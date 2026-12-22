"""Read the same synthetic frame patterns as ArcForge's disc tests with libMirage."""

import hashlib
import struct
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

    def write_mds(self, descriptor, footer, a, b):
        names = b"part1.mdf\0part2.mdf\0"
        table = struct.pack("<I12xI12x", footer + 32, footer + 42)
        path = self.root / "Disc.mds"
        path.write_bytes(descriptor[:footer] + table + names)
        (self.root / "part1.mdf").write_bytes(a)
        (self.root / "part2.mdf").write_bytes(b)
        return wrappers.mirage_read(path)

    def test_split_dvd(self):
        image = hashlib.shake_256(b"ArcForge split DVD").digest(256 * 2048)
        block = (1, 0xAA, 2048, 0, 0, 0, 0, 256)
        descriptor = bytearray(wrappers.mds_descriptor([[block]], dvd=True))
        struct.pack_into("<I", descriptor, 112 + 48, 2)
        cut = 93 * 2048
        [track] = self.write_mds(descriptor, 192, image[:cut], image[cut:])
        self.assertTrue(track[2] == image)

    def test_two_cd_files(self):
        tracks = [(i + 1, 0xA9, 2352, 0, i * 75, 0, 0, 75) for i in range(2)]
        descriptor = bytearray(wrappers.mds_descriptor([tracks]))
        struct.pack_into("<I", descriptor, 112 + 4 * 80 + 52, 544)
        other = wrappers.AUDIO[::-1]
        a, b = self.write_mds(descriptor, 528, wrappers.AUDIO, other)
        self.assertTrue(a[2] == wrappers.AUDIO and b[2] == other)
        self.assertEqual((a[4], b[4]), (0, 75))


if __name__ == "__main__":
    unittest.main()
