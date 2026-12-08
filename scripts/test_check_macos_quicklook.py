"""Exercise the Quick Look check's log and provider parsing without a Mac."""

import subprocess
import unittest
from pathlib import Path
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
    def test_the_panel_title_is_read_from_the_capture(self):
        recognized = completed('{"status": "observed", "texts": ["< > [DEBUG] Sample. 7z", "Name"]}')
        with patch.object(check, "run", return_value=recognized), \
                patch.object(check, "capture", return_value={"status": "captured"}), \
                patch.object(Path, "exists", return_value=True):
            title = check.panel_title(Path("helper"), 1, Path("after.png"), "Sample.7z")
        self.assertTrue(title["shows"])

    def test_an_unreadable_title_stops_the_wait_without_a_move(self):
        unreadable = {"status": "unavailable", "reason": "the panel was not captured", "shows": False}
        with patch.object(check, "panel_title", return_value=unreadable):
            self.assertFalse(check.wait_for_title(None, 1, Path("after.png"), "Sample.7z", 5)["shows"])

    def test_a_move_fails_only_when_the_first_title_was_read(self):
        first = {"status": "observed", "texts": ["[DEBUG] Trip Photos.zip"]}
        stayed = {"status": "observed", "texts": ["[DEBUG] Trip Photos.zip"], "shows": False}
        went = {"status": "observed", "texts": ["[DEBUG] Sample.7z"], "shows": True}
        untitled = {"status": "observed", "texts": ["Name", "Trip Photos"]}
        self.assertTrue(check.moved(first, went, "Trip Photos.zip"))
        self.assertFalse(check.moved(first, stayed, "Trip Photos.zip"))
        self.assertIsNone(check.moved(untitled, {**untitled, "shows": False}, "Trip Photos.zip"))
        self.assertIsNone(check.moved(first, {"status": "unavailable"}, "Trip Photos.zip"))


class StallTests(unittest.TestCase):
    QUIET = {
        "qlmanage_running": True,
        "windows": {"status": "observed", "windows": 0},
        "extension_launched": True,
        "extension_processes": [42],
        "crash_reports": [],
    }
    BUILDING = (
        "2026-12-08 12:15:02.700 Df arcforge-quicklook[33976:17362] ArcForge Quick Look: building the view"
    )

    def test_times_are_measured_from_the_launch(self):
        start = check.log_time(PREPARING) - 2.5
        self.assertEqual(check.timings([PREPARING, SHOWN], start), {
            "preparing_after_seconds": 2.5, "shown_after_seconds": 2.51,
        })
        self.assertEqual(check.timings([], start), {
            "preparing_after_seconds": None, "shown_after_seconds": None,
        })

    def test_only_a_stall_before_the_extension_code_ran_is_retried(self):
        quiet = self.QUIET
        self.assertTrue(check.host_stall({"log": [], "diagnosis": quiet}))
        self.assertFalse(check.host_stall({"log": [PREPARING, SHOWN]}))
        self.assertFalse(check.host_stall({"log": [self.BUILDING], "diagnosis": quiet}))
        self.assertFalse(check.host_stall({"log": [], "diagnosis": {**quiet, "crash_reports": ["a.ips"]}}))
        self.assertFalse(check.host_stall({"log": [], "diagnosis": {**quiet, "qlmanage_running": False}}))
        self.assertFalse(check.host_stall({"log": [], "diagnosis": {
            **quiet, "windows": {"status": "observed", "windows": 1},
        }}))
        self.assertFalse(check.host_stall({"log": [], "diagnosis": {
            **quiet, "windows": {"status": "unavailable"},
        }}))

    def test_a_stalled_preview_is_started_once_more(self):
        stalled = {"log": [], "diagnosis": dict(self.QUIET)}
        shown = {"log": [PREPARING, SHOWN]}
        with patch.object(check, "quick_look", side_effect=[stalled, shown]) as preview, \
                patch.object(Path, "exists", return_value=False):
            result = check.previewed([Path("a.zip")], Path("out/a.png"), None, None)
        self.assertEqual(preview.call_count, 2)
        self.assertIs(result, shown)
        self.assertEqual(result["stalled_attempt"]["diagnosis"]["system_log"], "a-stalled.system.log")

    def test_a_preview_that_reached_the_extension_is_not_started_again(self):
        failed = {"log": [self.BUILDING], "diagnosis": dict(self.QUIET)}
        with patch.object(check, "quick_look", return_value=failed) as preview:
            self.assertIs(check.previewed([Path("a.zip")], Path("out/a.png"), None, None), failed)
        self.assertEqual(preview.call_count, 1)


if __name__ == "__main__":
    unittest.main()
