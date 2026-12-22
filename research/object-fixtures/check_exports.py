"""Compare afc exports with the original inputs, Poppler and vgio 1.3.0.

Run in an environment with pdfdetach and vgio, with AFC set to the built
executable. All input files are synthetic. No network or desktop required.
"""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from vgio.quake import pak, wad


ROOT = Path(__file__).resolve().parents[2]
GAMES = ROOT / "research" / "game-archives" / "fixtures"
PDF = ROOT / "research" / "documents-debug-media" / "fixtures" / "stored-files.pdf"
PE = ROOT / "tests" / "fixtures" / "object-views"


def contents(folder):
    return {p.relative_to(folder).as_posix(): p.read_bytes() for p in folder.rglob("*") if p.is_file()}


class ExportChecks(unittest.TestCase):
    def setUp(self):
        tool = shutil.which(os.environ.get("AFC", "afc"))
        self.assertIsNotNone(tool, "Set AFC to the built afc executable")
        self.afc = Path(tool).resolve()
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)

    def exported(self, sample, *options):
        before = sample.read_bytes()
        dest = self.work / "export"
        subprocess.run(
            [self.afc, "extract", sample, *options, "-o", dest], cwd=self.work, check=True
        )
        self.assertEqual(sample.read_bytes(), before)
        return contents(dest)

    def test_pdf(self):
        expected = self.work / "poppler"
        expected.mkdir()
        subprocess.run(["pdfdetach", "-saveall", "-o", expected, PDF], cwd=self.work, check=True)
        reference = contents(expected)
        self.assertEqual(set(reference), {"part.bin", "readme.txt"})
        self.assertEqual(self.exported(PDF, "--open-as", "pdf"), reference)

    def test_pak(self):
        source = GAMES / "quake.pak"
        with pak.PakFile(str(source)) as archive:
            reference = {name: archive.read(name) for name in archive.namelist()}
        self.assertEqual(reference, contents(GAMES / "inputs"))
        self.assertEqual(self.exported(source), reference)

    def test_wad2(self):
        source = GAMES / "quake.wad"
        with wad.WadFile(str(source)) as archive:
            reference = {f"{name}.40.lmp": archive.read(name) for name in archive.namelist()}
        self.assertEqual(len(reference), 4)
        self.assertEqual(self.exported(source), reference)

    def test_wad3(self):
        inputs = contents(GAMES / "inputs")
        source = GAMES / "goldsrc.wad"
        start = 12 + sum(map(len, inputs.values()))
        reference = {f"{Path(name).stem}.40.lmp": body for name, body in inputs.items()}
        reference["bricks.43.lmp"] = source.read_bytes()[start : start + 1150]
        self.assertEqual(self.exported(source), reference)

    def test_pe(self):
        exports = self.exported(PE / "program.bin")
        for path, name, offset, raw in (
            ("GROUP_ICON/101/1033.ico", "badge.ico", 22, "ICON/1/1033.bin"),
            ("BITMAP/103/1033.bmp", "card.bmp", 14, "BITMAP/103/1033.bin"),
        ):
            original = (PE / name).read_bytes()
            self.assertEqual(exports["Converted/" + path], original)
            self.assertEqual(exports["Resources/" + raw], original[offset:])
        self.assertEqual(
            exports["Converted/STRING/63/1033.txt"], b'1001\t"Paper & ink"\n1007\t"Line two"\n'
        )
        self.assertEqual(
            exports["Converted/VERSION/109/1033.txt"], b"File version 4.3.2.1\nProduct version 4.3.2.1\n"
        )


if __name__ == "__main__":
    unittest.main()
