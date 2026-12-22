"""Read the same synthetic frame patterns as ArcForge's disc tests with libMirage."""

import gzip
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


class SegmentedImages(unittest.TestCase):
    """Requires libMirage with support for split ISZ (see disc-tracks.md)."""

    @staticmethod
    def fixture(name):
        folder = Path(__file__).resolve().parents[2] / "tests" / "fixtures" / "disk"
        return gzip.decompress((folder / f"optical-{name}.gz").read_bytes())

    def check_parts(self, image, original, first, end, left, names):
        header = bytearray(image[:48])
        count = struct.unpack_from("<I", header, 25)[0]
        offset = 48 + count * 3
        start = offset + 3 * 24
        cut = end - left
        sizes = start + cut, 48 + len(image) - offset - cut
        records = struct.pack(
            "<Q4IQ4I24x", sizes[0], first, 0, start, left,
            sizes[1], count - first, first, 48 + left, 0,
        )
        struct.pack_into("<Q", header, 17, max(sizes))
        struct.pack_into("<III", header, 35, 120, 48, start)
        table = bytes(b ^ 255 ^ b"IsZ!"[i % 4] for i, b in enumerate(records))
        second = bytearray(header)
        second[34] = 1
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / names[0]
            path.write_bytes(header + table + image[48 : offset + cut])
            path.with_name(names[1]).write_bytes(second + image[offset + cut :])
            [track] = wrappers.mirage_read(path)
            self.assertTrue(track[2] == original)

    def test_stored(self):
        original = self.fixture("plain.iso")
        image = wrappers.isz(original, 32768, lambda b: (1, b))
        for names in [
            ("Sample.isz", "Sample.i01"),
            ("Clip.part01.isz", "Clip.part02.isz"),
            ("Copy.part001.isz", "Copy.part002.isz"),
        ]:
            with self.subTest(first=names[0]):
                self.check_parts(image, original, 7, 7 * 32768, 6401, names)

    def test_compressed(self):
        original = self.fixture("hdiutil-joliet.iso")
        for codec, chunks, end in [("zlib", 2, 1140), ("bzip2", 1, 1102)]:
            image = self.fixture(f"isz-{codec}.isz")
            for left in [0, 71]:
                with self.subTest(codec=codec, carry=left):
                    self.check_parts(image, original, chunks, end, left, ("Disc.isz", "Disc.i01"))


if __name__ == "__main__":
    unittest.main()
