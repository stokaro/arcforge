"""Use a simulated index and clock. No system Spotlight queries run here."""
from pathlib import Path
import unittest
from unittest.mock import patch

import macos_spotlight_check as spotlight


class IndexTests(unittest.TestCase):
    def setUp(self):
        self.folder = Path("archives")
        self.expected = ["plain.tar.xz", "plain.zip", "second.tar.xz"]
        self.clock = 0
        self.calls = []

    def wait(self, hits, **options):
        def sleep(seconds):
            self.clock += seconds

        with (
            patch.object(spotlight, "WAIT", 125),
            patch.object(spotlight.time, "sleep", sleep),
            patch.object(spotlight.time, "monotonic", lambda: self.clock),
            patch.object(spotlight, "state", return_value="diagnostic"),
            patch.object(spotlight, "search", side_effect=lambda *_: hits()),
            patch.object(spotlight, "run", side_effect=lambda *args: self.calls.append((self.clock, args))),
        ):
            return spotlight.wait_for(self.folder, "Itinerary.txt", self.expected, **options)

    def test_only_a_missing_archive_is_requested_again(self):
        def dropped():
            return self.expected if self.calls else self.expected[1:]

        self.assertEqual(self.wait(dropped, retry_missing=True), self.expected)
        self.assertEqual(self.calls, [(60, ("mdimport", "-i", self.folder / "plain.tar.xz"))])

    def test_an_extra_hit_is_still_a_failure(self):
        with self.assertRaisesRegex(AssertionError, "protected.7z"):
            self.wait(lambda: self.expected + ["protected.7z"], retry_missing=True)
        self.assertEqual(self.calls, [])

    def test_a_persistently_missing_name_fails_after_two_requests(self):
        with self.assertRaisesRegex(AssertionError, "plain.tar.xz"):
            self.wait(lambda: self.expected[1:], retry_missing=True)
        self.assertEqual([at for at, _ in self.calls], [60, 120])

    def test_no_intervention_when_checking_removal(self):
        with self.assertRaisesRegex(AssertionError, "plain.tar.xz"):
            self.wait(lambda: self.expected[1:])
        self.assertEqual(self.calls, [])


if __name__ == "__main__":
    unittest.main()
