"""The Windows observer reports the peak for the test process in bytes."""

import hashlib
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


class ProviderWorkflows(unittest.TestCase):
    def test_require_the_named_fixture_complete_bytes_and_released_spool(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "small.zip").write_bytes(b"synthetic fixture")
            payload = b"Lab notes.\n"
            output = root / "small.output"
            output.write_bytes(payload)
            row = {
                "job": "small", "format": "zip", "entries": 1,
                "list_ns": 10, "preview_ns": 20, "stream_ns": 10000,
                "stream_bytes": len(payload), "preview_bytes": len(payload),
                "preview_sha256": hashlib.sha256(payload).hexdigest(),
                "peak_temp_bytes": 0, "temp_after_bytes": 0,
            }
            result = transfers.verify_profile(root, "small", row)
            self.assertEqual(result["stream_bytes_per_second"], len(payload) * 100000)
            for key, wrong in [("job", "nested"), ("format", "7z"), ("entries", 2),
                               ("preview_bytes", 0), ("preview_sha256", "0" * 64),
                               ("stream_bytes", len(payload) - 1), ("stream_ns", 0),
                               ("list_ns", -1), ("preview_ns", None),
                               ("temp_after_bytes", 1), ("peak_temp_bytes", 5)]:
                with self.subTest(field=key), self.assertRaises(ValueError):
                    transfers.verify_profile(root, "small", {**row, key: wrong})
            output.write_bytes(b"x" * len(payload))
            with self.assertRaises(ValueError):
                transfers.verify_profile(root, "small", row)

    def test_nested_listing_must_account_for_the_inner_zip(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "payload.zip").write_bytes(b"original")
            (root / "nested.zip").write_bytes(b"container")
            body = transfers.block(0) * (transfers.MEMBER // transfers.MIB)
            (root / "nested.output").write_bytes(body)
            row = {
                "job": "nested", "format": "zip", "entries": transfers.SIZE // transfers.MEMBER,
                "list_ns": 10, "preview_ns": 20, "stream_ns": 30,
                "stream_bytes": len(body), "preview_bytes": len(body),
                "preview_sha256": hashlib.sha256(body).hexdigest(),
                "peak_temp_bytes": len(b"original"), "temp_after_bytes": 0,
                "spool_file_bytes": len(b"original"), "spool_removed": True,
            }
            transfers.verify_profile(root, "nested", row)
            for field, invalid in (("spool_file_bytes", 0), ("spool_removed", False)):
                with self.subTest(field=field), self.assertRaises(ValueError):
                    transfers.verify_profile(root, "nested", {**row, field: invalid})
            with self.assertRaises(ValueError):
                transfers.verify_profile(root, "nested", {**row, "peak_temp_bytes": 0})


if __name__ == "__main__":
    unittest.main()
