"""The Windows observer reports the peak for the test process in bytes."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import measure_archive_transfers as transfers


class TransferFixture(unittest.TestCase):
    def test_zip_uses_the_same_creator_on_every_host(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "payload.zip"
            with patch.multiple(transfers, SIZE=transfers.MIB, MEMBER=transfers.MIB):
                transfers.write_zip(path)
            with ZipFile(path) as archive:
                self.assertEqual(archive.getinfo("part-00.bin").create_system, 0)
                self.assertEqual(archive.read("part-00.bin"), transfers.block(0))


class PeakMemory(unittest.TestCase):
    def run_preview(self, system, stdout, stderr):
        sample = {"job": "preview", "elapsed_us": 50, "stop_us": None, "bytes": transfers.SIZE}
        rows = [json.dumps({**sample, "pass": label}) for label in ("first", "repeat")]
        stdout = "\n".join([*(f"TRANSFER | {row}" for row in rows), stdout,
                            "test result: ok. 1 passed; 0 failed"])
        result = subprocess.CompletedProcess([], 0, stdout, stderr)
        with patch.object(transfers.platform, "system", return_value=system), \
                patch.object(transfers.subprocess, "run", return_value=result) as invoke:
            report = transfers.run("example.exe", Path("."), "preview")
            if system == "Windows":
                self.assertEqual(invoke.call_args.args[0][0], "example.exe")
        return report["peak_rss_bytes"]

    def test_native_units(self):
        self.assertEqual(self.run_preview("Linux", "", "Maximum resident set size (kbytes): 32"), 32768)
        self.assertEqual(self.run_preview("Darwin", "", " 32768 maximum resident set size"), 32768)
        self.assertEqual(self.run_preview("Windows", "PEAK-WORKING-SET | 32768", ""), 32768)

    def test_require_one_valid_peak(self):
        for text in ("", "PEAK-WORKING-SET | 0", "PEAK-WORKING-SET | 4 MiB",
                     "PEAK-WORKING-SET | 6\nPEAK-WORKING-SET | 9"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                self.run_preview("Windows", text, "Maximum resident set size (kbytes): 1024")


if __name__ == "__main__":
    unittest.main()
