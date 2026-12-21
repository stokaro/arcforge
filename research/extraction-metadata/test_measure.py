"""Regression checks for the Linux syscall counter."""

from pathlib import Path
import tempfile
import unittest

import measure


class FileCreation(unittest.TestCase):
    def test_only_completed_exclusive_creates_count_even_when_interleaved(self):
        call = ('openat2(4</root>, "project-0001/folder-01/notes-0.txt", '
                '{flags=O_CREAT|O_EXCL, resolve=RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS}, 24')
        lines = [
            f"11 {call} <unfinished ...>",
            f"22 {call} <unfinished ...>",
            f"33 {call} <unfinished ...>",
            "22 <... openat2 resumed>) = 12</root/output>",
            "11 <... openat2 resumed>) = -1 EPERM (Operation not permitted)",
            f"44 {call}) = 14</root/output>",
            f"44 {call}) = -1 EEXIST (File exists)",
            f"44 {call.replace('O_EXCL', 'O_RDWR')}) = 14</root/output>",
        ]
        with tempfile.TemporaryDirectory() as tmp:
            trace = Path(tmp) / "operations"
            trace.write_text("\n".join(lines))
            calls = measure.trace_counts(trace)
            self.assertEqual(calls["created_beneath"], 2)
