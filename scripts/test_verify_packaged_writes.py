"""Tests for verify_packaged_writes.py: which UnRAR it runs."""

import json
import os
import pathlib
import shutil
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import verify_packaged_writes as writes  # noqa: E402


class UnrarProgramTests(unittest.TestCase):
    def program(self, variable):
        """The program chosen with ARCFORGE_UNRAR set to `variable` and another unrar on PATH."""
        environment = {} if variable is None else {"ARCFORGE_UNRAR": variable}
        with (
            mock.patch.dict(os.environ, environment),
            mock.patch.object(shutil, "which", return_value="/usr/bin/unrar"),
        ):
            if variable is None:
                os.environ.pop("ARCFORGE_UNRAR", None)
            return writes.unrar_program()

    def test_takes_the_named_program_before_the_one_on_path(self):
        with tempfile.NamedTemporaryFile() as named:
            self.assertEqual(self.program(named.name), named.name)
        self.assertEqual(self.program(None), "/usr/bin/unrar")

    def test_refuses_a_named_program_that_is_missing(self):
        with self.assertRaisesRegex(ValueError, "ARCFORGE_UNRAR"):
            self.program("/nonexistent/unrar")


class CabReaderReportTests(unittest.TestCase):
    def test_records_the_cab_reader_version_from_either_7_zip_banner(self):
        for banner, version in [
            ("7-Zip 23.01 (x64) : Copyright (c) 1999-2023 Igor Pavlov", "23.01"),
            ("7-Zip (z) 26.06 (arm64) : Copyright (c) 1999-2026 Igor Pavlov", "26.06"),
        ]:
            with self.subTest(banner=banner), tempfile.TemporaryDirectory() as directory:
                directory = pathlib.Path(directory)
                request = directory / "request.json"
                report = directory / "report.json"
                request.write_text(json.dumps({"archives": [
                    {"file": "packaged.cab", "container": "cab"},
                ]}), encoding="utf-8")
                with (
                    mock.patch.object(writes, "read", return_value=(banner, [])),
                    mock.patch.object(sys, "argv", [
                        "verify_packaged_writes.py", "--directory", str(directory),
                        "--request", str(request), "--report", str(report),
                    ]),
                ):
                    writes.main()
                record = json.loads(report.read_text(encoding="utf-8"))["archives"][0]
                self.assertEqual(record["reader"], banner)
                self.assertEqual(record["version"], version)


if __name__ == "__main__":
    unittest.main()
