"""Exercise the Quick Look check's log and provider parsing without a Mac."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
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

    def test_the_corpus_states_are_spelled_as_the_extension_logs_them(self):
        self.assertEqual(check.logged_state({"kind": "complete"}), "Complete")
        self.assertEqual(
            check.logged_state({"kind": "unavailable", "reason": {"kind": "password_required"}}),
            "Unavailable(PasswordRequired)",
        )
        self.assertEqual(
            check.logged_state({"kind": "partial", "reason": {"kind": "limit", "detail": "nodes"}}),
            "Partial(Limit(Nodes))",
        )

    def test_the_corpus_holds_the_archives_its_script_writes(self):
        made = check.corpus.archives()
        for case in check.corpus.cases():
            if "fixture" not in case:
                self.assertEqual(check.corpus.content(case), made[case["file"]], case["file"])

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


class PreviewPolicyTests(unittest.TestCase):
    def test_both_policy_versions_are_observed_and_the_desktop_profile_is_restored(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = root / "Library/Application Support/ArcForge/settings.json"
            settings.parent.mkdir(parents=True)
            original = b'{"relative_dates":true}\n'
            settings.write_bytes(original)
            fixtures = root / "fixtures"
            fixtures.mkdir()
            (fixtures / "Trip Photos.zip").write_bytes(b"fixture ZIP")
            (fixtures / "Sample.7z").write_bytes(b"fixture 7z")
            seen = []
            published = []

            def publish(installed, options):
                published.append(json.loads(settings.read_text()))
                return "quit (asked)"

            def preview(path, png, helper, expected, options):
                excluded = published[-1]["not_archives"]
                seen.append((path.name, excluded))
                state = "System ZIP preview" if path.suffix[1:] in excluded else "Complete"
                return {"matched": state == expected}

            with patch.object(Path, "home", return_value=root), \
                    patch.object(check, "publish_preview_policy", side_effect=publish), \
                    patch.object(check, "policy_preview", side_effect=preview), \
                    patch.object(check.open_documents, "executable_processes", return_value=[]):
                result = check.not_archives_policy(
                    root / "ArcForge.app", fixtures, root, root, None, SimpleNamespace(timeout=0),
                )
            self.assertTrue(result["passed"])
            self.assertEqual(seen, [("excluded-zip.zip", ["zip"]), ("unlisted-7z.7z", ["zip"]), ("restored-zip.zip", [])])
            self.assertEqual(published[-1], {"relative_dates": True})
            self.assertEqual(settings.read_bytes(), original)

    def test_a_complete_preview_without_the_target_title_cannot_pass(self):
        finder = {"panel": {"pid": 42, "id": 129}, "shown": [{"state": "Complete"}]}
        title = {"shows": False, "capture": {"capture_kind": "native-window", "window_id": 129}}
        with patch.object(check, "show_in_finder", return_value=finder), \
                patch.object(check, "wait_for_title", return_value=title) as read_title, \
                patch.object(check, "run", return_value=completed("")):
            result = check.policy_preview(Path("Sample.zip"), Path("capture.png"), Path("helper"), "Complete", SimpleNamespace(timeout=0))
        self.assertFalse(result["matched"])
        self.assertEqual(read_title.call_args.kwargs, {"window_id": 129, "required_text": None})

    def test_an_explicit_panel_capture_does_not_fall_back_to_the_screen(self):
        helper_error = completed('{"status":"unavailable","reason":"window gone"}')
        with patch.object(check, "run", return_value=helper_error) as run:
            result = check.capture(Path("capture.png"), Path("helper"), 42, window_id=129)
        self.assertEqual(result["status"], "unavailable")
        run.assert_called_once_with(Path("helper"), 42, Path("capture.png"), 129, check=False, timeout=30)

    def test_an_excluded_zip_requires_the_host_fallback_and_a_decline(self):
        finder = {"panel": {"pid": 42, "id": 129}, "shown": [], "declined_for_policy": True}
        title = {"shows": True, "texts": ["Last modified today"],
                 "capture": {"capture_kind": "native-window", "window_id": 129}}
        with patch.object(check, "show_in_finder", return_value=finder) as show, \
                patch.object(check, "wait_for_title", return_value=title) as read_title, \
                patch.object(check, "run", return_value=completed("")):
            options = SimpleNamespace(timeout=0)
            arguments = (Path("Sample.zip"), Path("capture.png"), Path("helper"), "System ZIP preview", options)
            self.assertTrue(check.policy_preview(*arguments)["matched"])
            finder["declined_for_policy"] = False
            self.assertFalse(check.policy_preview(*arguments)["matched"])
        self.assertEqual(show.call_args.kwargs, {"policy_decline": True})
        self.assertEqual(read_title.call_args.kwargs, {"window_id": 129, "required_text": "Last modified"})


class PanelTests(unittest.TestCase):
    def test_the_panel_title_is_read_from_the_capture(self):
        recognized = completed('{"status": "observed", "texts": ["< > [DEBUG] Sample. 7z", "Name"]}')
        with patch.object(check, "run", return_value=recognized), \
                patch.object(check, "capture", return_value={"status": "captured"}), \
                patch.object(Path, "exists", return_value=True):
            title = check.panel_title(Path("helper"), 1, Path("after.png"), "Sample.7z")
        self.assertTrue(title["shows"])

    def test_the_host_metadata_must_appear_alongside_the_title(self):
        title_only = {"status": "observed", "shows": True, "texts": ["Sample.zip"]}
        preview = {**title_only, "texts": ["Sample.zip", "Last modified today"]}
        with patch.object(check, "panel_title", side_effect=[title_only, preview]) as read_panel, \
                patch.object(check.time, "sleep"):
            observed = check.wait_for_title(
                None, 1, Path("preview.png"), "Sample.zip", 5, window_id=129, required_text="Last modified",
            )
        self.assertEqual(observed, preview)
        self.assertEqual([call.args[-1] for call in read_panel.call_args_list], [129, 129])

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

    def test_url_types_are_read_from_the_app_info_plist(self):
        seen = []

        def run(*arguments, check=True, timeout=120, stdin=None):
            seen.append(arguments)
            return completed(answers.pop(0))

        answers = [
            '{"CFBundleIdentifier": "com.stokaro.arcforge"}',
            '{"CFBundleURLTypes": [{"CFBundleURLSchemes": ["com.stokaro.arcforge"]}]}',
        ]
        with patch.object(check, "run", run):
            self.assertEqual(check.url_types(Path("/A/ArcForge.app")), [])
            self.assertEqual(
                check.url_types(Path("/A/ArcForge.app")),
                [{"CFBundleURLSchemes": ["com.stokaro.arcforge"]}],
            )
        self.assertEqual(
            seen[0], ("plutil", "-convert", "json", "-o", "-", Path("/A/ArcForge.app/Contents/Info.plist")),
        )

    def test_an_unreadable_info_plist_is_recorded_not_raised(self):
        def run(*arguments, check=True, timeout=120, stdin=None):
            raise subprocess.CalledProcessError(1, arguments, stderr="file does not exist")

        with patch.object(check, "run", run):
            result = check.declared_url_types(Path("/A/ArcForge.app"))
        self.assertIsNone(result["url_types"])
        self.assertIn("returned non-zero exit status 1", result["url_types_error"])
        with patch.object(check, "run", lambda *arguments, **options: completed("not json")):
            self.assertIn("url_types_error", check.declared_url_types(Path("/A/ArcForge.app")))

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
