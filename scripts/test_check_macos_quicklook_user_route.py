"""Tests for the parts of check_macos_quicklook_user_route.py that run anywhere."""

import datetime
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_macos_quicklook_user_route as route  # noqa: E402

# `pluginkit -m -A -D -v -i com.stokaro.arcforge.quicklook` on macOS 14.8,
# switched off, then a second copy at the default election.
OFF = (
    "-    com.stokaro.arcforge.quicklook(0.1.0)\tD38A1D46-53D6-4445-91D7-3B0704A1DBFF\t"
    "2026-12-19 16:33:09 +0000\t/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex\n"
    "     com.stokaro.arcforge.quicklook(0.0.9)\t11111111-2222-3333-4444-555555555555\t"
    "2026-12-19 16:40:00 +0000\t/Users/admin/Downloads/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex\n"
    " (2 plug-ins)\n"
)

LOG = """\
Timestamp               Ty Process[PID:TID]
2026-12-19 16:34:06.041 Df arcforge-quicklook[1319:3160] ArcForge Quick Look: building the view
2026-12-19 16:34:06.101 Df arcforge-quicklook[1319:3160] ArcForge Quick Look: showing request 1: state Complete, 1 rows, 10 ms, focus outline
2026-12-19 16:35:10.500 Df arcforge-quicklook[1400:3200] ArcForge Quick Look: showing request 1: state Complete, 1 rows, 9 ms, focus outline
2026-12-19 16:35:11.000 Df log[1322:31bd] [com.apple.log:] log run noninteractively, args: 'eventMessage CONTAINS "ArcForge Quick Look: showing request"'
"""


class RegistrationTests(unittest.TestCase):
    def test_reads_mark_version_and_path(self):
        entries = route.parse_registration(OFF)
        self.assertEqual([entry["mark"] for entry in entries], ["-", ""])
        self.assertEqual(entries[0]["id"], "com.stokaro.arcforge.quicklook")
        self.assertEqual(entries[0]["version"], "0.1.0")
        self.assertEqual(entries[0]["path"], route.APPEX_PATH)
        self.assertEqual(entries[1]["version"], "0.0.9")

    def test_no_matches_is_no_registration(self):
        self.assertEqual(route.parse_registration("  (no matches)\n"), [])
        self.assertEqual(route.parse_registration(""), [])

    def test_switched_on_is_plus(self):
        entries = route.parse_registration(OFF.replace("-    com", "+    com", 1))
        self.assertEqual(entries[0]["mark"], "+")


class LogTests(unittest.TestCase):
    def test_counts_only_lines_after_space_was_pressed(self):
        since = datetime.datetime(2026, 12, 19, 16, 35, 0)
        lines = route.showing_lines(LOG, since)
        self.assertEqual(len(lines), 1)
        self.assertIn("[1400:3200]", lines[0])

    def test_ignores_other_processes_quoting_the_text(self):
        since = datetime.datetime(2026, 12, 19, 16, 35, 10, 600000)
        self.assertEqual(route.showing_lines(LOG, since), [])

    def test_the_whole_log_counts_from_the_start(self):
        self.assertEqual(len(route.showing_lines(LOG, datetime.datetime(2026, 12, 19))), 2)


class RedactionTests(unittest.TestCase):
    def test_home_and_mac_names_are_replaced(self):
        text = "/Users/admin/Desktop/ql-test on admins-Virtual-Machine.local"
        self.assertEqual(
            route.redact(text, "/Users/admin", ["admins-Virtual-Machine.local", "admins-Virtual-Machine"]),
            "~/Desktop/ql-test on <mac>",
        )

    def test_empty_names_are_skipped(self):
        self.assertEqual(route.redact("a/Users/admin", "/Users/admin", [""]), "a~")


if __name__ == "__main__":
    unittest.main()
