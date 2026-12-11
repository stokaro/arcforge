"""Tests for verify_packaged_writes.py: which UnRAR it runs."""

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


if __name__ == "__main__":
    unittest.main()
