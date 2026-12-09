"""Exercise the Quick Look check's log and provider parsing without a Mac."""

import subprocess
import tempfile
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


def words(*pairs):
    return [{"text": text, "box": box} for text, box in pairs]


class OpenInArcForgeTests(unittest.TestCase):
    FINDER = {"id": 40, "pid": 600, "owner": "Finder", "layer": 0, "alpha": 1.0, "bounds": [52, 87, 920, 436]}
    MENU_BAR = {"id": 3, "pid": 300, "owner": "Window Server", "layer": 24, "alpha": 1.0, "bounds": [0, 0, 1024, 24]}
    PANEL = {"id": 77, "pid": 600, "owner": "Finder", "layer": 3, "alpha": 1.0, "bounds": [127, 104, 770, 523]}
    # Text recognition of a capture of PANEL's bounds on an Apple silicon runner.
    BAR = {
        "text": "Show Hidden Items",
        "box": [0.683, 0.957, 0.134, 0.022],
        "words": words(("Show", [0.683, 0.957, 0.04, 0.022]), ("Hidden", [0.727, 0.957, 0.05, 0.022]),
                       ("Items", [0.781, 0.957, 0.036, 0.022])),
    }
    BUTTON = {
        "text": "Open in ArcForge",
        "box": [0.847, 0.957, 0.122, 0.024],
        "words": words(("Open", [0.847, 0.958, 0.037, 0.022]), ("in", [0.887, 0.959, 0.014, 0.021]),
                       ("ArcForge", [0.904, 0.957, 0.065, 0.024])),
    }

    def test_the_panel_is_the_front_window_that_appeared(self):
        tooltip = {"id": 78, "pid": 600, "layer": 3, "alpha": 1.0, "bounds": [500, 300, 90, 20]}
        cursor = {"id": 2, "pid": 300, "layer": 2147483630, "alpha": 1.0, "bounds": [0, 0, 1024, 768]}
        hidden = {"id": 79, "pid": 600, "layer": 0, "alpha": 0.0, "bounds": [0, 0, 800, 600]}
        before = [self.MENU_BAR, self.FINDER]
        after = [cursor, tooltip, hidden, self.PANEL, self.MENU_BAR, self.FINDER]
        self.assertEqual(check.panel_window(before, after), self.PANEL)
        self.assertIsNone(check.panel_window(before, before))

    def test_the_label_is_found_as_a_run_of_words(self):
        found = {"status": "observed", "observations": [self.BAR, self.BUTTON]}
        box = check.label_box(found, "Open in ArcForge")
        self.assertEqual([round(value, 3) for value in box], [0.847, 0.957, 0.122, 0.024])

    def test_the_label_is_found_in_a_line_with_its_neighbor_or_without_spaces(self):
        merged = {
            "text": "Show Hidden Items Open in ArcForge",
            "box": [0.683, 0.957, 0.286, 0.024],
            "words": self.BAR["words"] + self.BUTTON["words"],
        }
        box = check.label_box({"observations": [merged]}, "Open in ArcForge")
        self.assertEqual([round(value, 3) for value in box], [0.847, 0.957, 0.122, 0.024])
        joined = {"text": "OpeninArcforge", "box": [0.8, 0.9, 0.1, 0.02],
                  "words": words(("OpeninArcforge", [0.8, 0.9, 0.1, 0.02]))}
        box = check.label_box({"observations": [joined]}, "Open in ArcForge")
        self.assertEqual([round(value, 3) for value in box], [0.8, 0.9, 0.1, 0.02])

    def test_advice_that_names_the_app_is_not_the_button(self):
        advice = {
            "text": "Open the archive in ArcForge to enter",
            "box": [0.4, 0.45, 0.19, 0.016],
            "words": words(("Open", [0.4, 0.45, 0.02, 0.016]), ("the", [0.42, 0.45, 0.01, 0.016]),
                           ("archive", [0.44, 0.45, 0.03, 0.016]), ("in", [0.47, 0.45, 0.01, 0.016]),
                           ("ArcForge", [0.48, 0.45, 0.04, 0.016])),
        }
        self.assertIsNone(check.label_box({"observations": [advice, self.BAR]}, "Open in ArcForge"))
        self.assertIsNone(check.label_box({"status": "unavailable"}, "Open in ArcForge"))

    def test_a_box_in_the_capture_maps_to_screen_points(self):
        rect = check.on_screen([0.847, 0.957, 0.122, 0.024], self.PANEL["bounds"])
        self.assertEqual(rect, [779.2, 604.5, 93.9, 12.6])
        self.assertEqual(check.center(rect), [826.2, 610.8])
        self.assertTrue(check.inside(rect, self.PANEL["bounds"]))
        self.assertFalse(check.inside([890, 604, 20, 12], self.PANEL["bounds"]))

    def test_only_files_held_through_a_descriptor_are_listed(self):
        listing = "\n".join([
            "p4242",
            "fcwd", "tDIR", "n/",
            "ftxt", "tREG", "n/Users/runner/Applications/ArcForge.app/Contents/MacOS/arcforge",
            "f0", "tCHR", "n/dev/null",
            "f5", "tREG", "n/private/var/folders/x/T/open-in-arcforge/Cold Open.zip",
            "f6", "tREG", "n/System/Library/Fonts/SFNS.ttf",
            "f7", "tREG", "n/private/var/db/mds/system/mdsObject.db",
            "f9", "tREG", "n/private/var/folders/x/T/arcforge-session/spool/Warm Open.tar",
        ])
        self.assertEqual(check.regular_files(listing), [
            "/private/var/folders/x/T/open-in-arcforge/Cold Open.zip",
            "/private/var/folders/x/T/arcforge-session/spool/Warm Open.tar",
        ])

    def test_a_forged_request_passes_only_when_it_opened_nothing(self):
        refused = {
            "case": "request from another sender", "request_written": True, "request_left": True,
            "held": False, "window_names": ["ArcForge"], "processes": [42],
        }
        self.assertEqual(check.forged_problems(refused, "Forged Open.zip"), [])
        unknown = {**refused, "request_written": False, "request_left": None}
        self.assertEqual(check.forged_problems(unknown, "Forged Open.zip"), [])
        self.assertEqual(check.forged_problems({**refused, "error": "timed out"}, "Forged Open.zip"), ["timed out"])
        for broken in (
            {"held": True},
            {"window_names": ["Forged Open.zip"]},
            {"processes": [42, 43]},
            {"processes": []},
            {"request_left": False},
        ):
            self.assertEqual(len(check.forged_problems({**refused, **broken}, "Forged Open.zip")), 1, broken)

    def test_a_forged_request_names_its_file_only_in_a_private_request(self):
        with tempfile.TemporaryDirectory() as directory:
            requests = Path(directory) / "Open in ArcForge"
            fixture = Path(directory) / "Forged Open.zip"
            fixture.write_bytes(b"PK")
            seen = {}

            def run(*arguments, check=True, timeout=120, stdin=None):
                url = arguments[1]
                token = url.rsplit("/", 1)[1]
                seen["url"] = url
                request = requests / token
                seen["exists"] = request.exists()
                if request.exists():
                    seen["mode"] = request.stat().st_mode & 0o777
                    seen["content"] = request.read_bytes()
                return subprocess.CompletedProcess(arguments, 0, "", "")

            options = type("Options", (), {"timeout": 5})()
            with (
                patch.object(check, "REQUESTS", requests),
                patch.object(check, "FORGED_WATCH_SECONDS", 0.1),
                patch.object(check, "run", run),
                patch.object(check.open_documents, "open_files", lambda pid: set()),
                patch.object(check.open_documents, "executable_processes", lambda executable: [42]),
                patch.object(check, "window_names", lambda helper, pid: {"names": ["ArcForge"]}),
            ):
                record, pid = check.forged_request("written", fixture, True, 42, Path("/x"), None, options)
                self.assertEqual(pid, 42)
                self.assertEqual(record["problems"], [])
                self.assertTrue(seen["url"].startswith("com.stokaro.arcforge://quick-look-open/"))
                self.assertRegex(seen["url"], r"/[0-9a-f]{32}$")
                self.assertEqual((seen["exists"], seen["mode"], seen["content"]), (True, 0o600, bytes(fixture)))
                self.assertEqual(list(requests.iterdir()), [], "the check removes its request")
                record, _ = check.forged_request("unknown", fixture, False, 42, Path("/x"), None, options)
                self.assertFalse(seen["exists"])
                self.assertEqual(record["problems"], [])

    def test_a_step_passes_only_when_arcforge_is_in_front_and_the_panel_closes(self):
        passed = {
            "active": "true", "frontmost": "com.stokaro.arcforge",
            "panel_after_open": False, "panel_after_escape": False, "closed_logged": True,
        }
        self.assertEqual(check.open_problems(passed, "com.stokaro.arcforge"), [])
        self.assertEqual(
            check.open_problems({**passed, "error": "timed out"}, "com.stokaro.arcforge"), ["timed out"],
        )
        behind = {**passed, "active": "false", "frontmost": "com.apple.finder"}
        self.assertEqual(len(check.open_problems(behind, "com.stokaro.arcforge")), 2)
        stuck = {**passed, "panel_after_escape": True, "closed_logged": False}
        self.assertEqual(len(check.open_problems(stuck, "com.stokaro.arcforge")), 2)


if __name__ == "__main__":
    unittest.main()
