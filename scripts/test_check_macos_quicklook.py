"""Exercise the Quick Look check's log and provider parsing without a Mac."""

import subprocess
import unittest
from unittest.mock import patch

import check_macos_quicklook as check


SHOWN = (
    "2026-12-08 12:15:02.756 Df arcforge-quicklook[33976:17362] ArcForge Quick Look: "
    "showing request 1: state Complete, 11 rows, 11 ms, focus outline"
)
PREPARING = (
    "2026-12-08 12:15:02.743 Df arcforge-quicklook[33976:17362] ArcForge Quick Look: "
    "preparing request 1, version 0.1.0 (0.1.0)"
)
CLOSED = "2026-12-08 12:15:14.259 Df arcforge-quicklook[34332:17737] ArcForge Quick Look: preview closed"
LOG_TOOL = (
    "2026-12-08 12:15:01.003 Df log[33972:1732e] [com.apple.log:] log run noninteractively, "
    "args: '/usr/bin/log' 'show' '--predicate' 'eventMessage CONTAINS \"ArcForge Quick Look:\"'"
)


def completed(stdout):
    return subprocess.CompletedProcess([], 0, stdout=stdout, stderr="")


class LogTests(unittest.TestCase):
    def test_only_the_extension_lines_are_kept(self):
        with patch.object(check, "run", return_value=completed("\n".join([LOG_TOOL, PREPARING, SHOWN]))):
            self.assertEqual(check.log_lines("2026-12-08 12:14:59"), [PREPARING, SHOWN])

    def test_a_shown_request_records_state_rows_and_focus(self):
        self.assertEqual(check.shown_requests([PREPARING, SHOWN]), [
            {"request": 1, "state": "Complete", "rows": 11, "ms": 11, "focus": "outline"},
        ])

    def test_a_scene_records_the_close_without_requiring_it(self):
        scene = {}
        check.evaluate(scene, [PREPARING, SHOWN], "Complete", "0.1.0 (0.1.0)")
        self.assertTrue(scene["matches_expected"])
        self.assertTrue(scene["version_matches"])
        self.assertTrue(scene["focus_ok"])
        self.assertFalse(scene["closed_logged"])
        check.evaluate(scene, [PREPARING, SHOWN, CLOSED], "Complete", "0.1.0 (0.1.0)")
        self.assertTrue(scene["closed_logged"])

    def test_another_version_does_not_match(self):
        scene = {}
        check.evaluate(scene, [PREPARING, SHOWN], "Complete", "0.2.0 (0.2.0)")
        self.assertFalse(scene["version_matches"])


class ProviderTests(unittest.TestCase):
    LISTING = "\n".join([
        "+    com.stokaro.arcforge.quicklook(0.1.0)",
        "\t            Path = /Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex",
        "     com.example.archiver.quicklook(6.0)",
        "\t            Path = /Applications/Archiver.app/Contents/PlugIns/Preview.appex",
        "-    com.example.off.quicklook(1)",
        "\t            Path = /Applications/Off.app/Contents/PlugIns/Preview.appex",
        "=    com.example.old.quicklook(1)",
        "\t            Path = /Applications/Old.app/Contents/PlugIns/Preview.appex",
    ])

    def test_pluginkit_entries_keep_their_election(self):
        with patch.object(check, "run", return_value=completed(self.LISTING)):
            entries = check.providers()
        self.assertEqual(
            [(entry["id"], entry["election"]) for entry in entries],
            [
                ("com.stokaro.arcforge.quicklook", "+"),
                ("com.example.archiver.quicklook", ""),
                ("com.example.off.quicklook", "-"),
                ("com.example.old.quicklook", "="),
            ],
        )

    def test_only_enabled_other_providers_compete(self):
        with patch.object(check, "run", return_value=completed(self.LISTING)):
            entries = check.providers()
        with patch.object(check, "declared_types", return_value=["public.zip-archive"]):
            table = check.providers_by_type(["public.zip-archive", "public.tar-archive"], entries)
        self.assertEqual(len(table["public.zip-archive"]), 4)
        self.assertEqual(table["public.tar-archive"], [])
        self.assertEqual(check.competitors(table, "public.zip-archive"), ["com.example.archiver.quicklook"])
        self.assertEqual(check.competitors(table, "public.tar-archive"), [])


class PanelTests(unittest.TestCase):
    def test_the_move_is_seen_in_the_panel_title(self):
        names = {"status": "observed", "names": ["[DEBUG] Sample.7z"]}
        with patch.object(check, "window_names", return_value=names):
            self.assertTrue(check.wait_for_title(None, 1, "Sample.7z", 5)["shows"])

    def test_an_unreadable_title_stops_the_wait_without_a_move(self):
        names = {"status": "unavailable", "reason": "no screen-recording permission"}
        with patch.object(check, "window_names", return_value=names):
            self.assertFalse(check.wait_for_title(None, 1, "Sample.7z", 5)["shows"])


if __name__ == "__main__":
    unittest.main()
