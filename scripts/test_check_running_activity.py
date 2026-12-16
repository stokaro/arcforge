"""Check the evidence for stopping a real archive test in Activity."""

import json
import os
from pathlib import Path
import tempfile
import unittest
from zipfile import ZipFile, ZIP_BZIP2

from check_running_activity import CANARY, make_archive, verify


class ActivityEvidence(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.archive = root / "Survey logs.zip"
        self.log = root / "activity.jsonl"
        path = str(self.archive)
        if os.name == "nt":
            source = {"encoding": "windows-wide-le-hex", "value": path.encode("utf-16le").hex()}
        else:
            source = {"encoding": "unix-bytes-hex", "value": os.fsencode(path).hex()}
        self.entry = {
            "version": 1, "kind": "test", "outcome": "canceled", "source": source,
            "started": 1730000000, "finished": 1730000002,
            "summary": "The test of “Survey logs.zip” was canceled.",
        }

    def test_real_archive_with_ordinary_notes_and_a_stream_to_test(self):
        make_archive(self.archive, parts=1)
        with ZipFile(self.archive) as archive:
            self.assertEqual(len(archive.infolist()), 2)
            self.assertIn(CANARY.encode(), archive.read("Notes.txt"))
            self.assertEqual(archive.infolist()[-1].compress_type, ZIP_BZIP2)
            self.assertIsNone(archive.testzip())
        with self.assertRaises(FileExistsError):
            make_archive(self.archive, parts=1)

    def test_only_the_expected_canceled_test(self):
        self.log.write_text(json.dumps(self.entry) + "\n", encoding="utf-8")
        verify(self.archive, self.log)
        for changes in ({"outcome": "completed"}, {"kind": "extract"}, {"finished": 1},
                        {"source": dict(self.entry["source"], value="01")},
                        {"report": "password=not-the-canary"}, {"warnings": [CANARY]},
                        {"summary": "Test canceled " + CANARY}, {"source": None}):
            with self.subTest(field=next(iter(changes))):
                self.log.write_text(json.dumps({**self.entry, **changes}), encoding="utf-8")
                with self.assertRaises(ValueError) as failure:
                    verify(self.archive, self.log)
                self.assertNotIn(CANARY, str(failure.exception))

    def test_no_extra_or_missing_records(self):
        for count in (0, 2):
            self.log.write_text((json.dumps(self.entry) + "\n") * count, encoding="utf-8")
            with self.assertRaises(ValueError):
                verify(self.archive, self.log)
