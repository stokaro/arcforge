"""Exercise the Quick Look check's log and provider parsing without a Mac."""

from contextlib import ExitStack, redirect_stdout
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import check_macos_quicklook as check
import check_macos_store_quicklook as store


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


class LhaOpenWithTests(unittest.TestCase):
    def test_only_the_installed_app_and_an_unchanged_existing_default_pass(self):
        app = Path("/Applications/ArcForge.app")
        before = {"Japanese Names.lzh": {"default": "/Applications/Other.app"},
                  "Damaged Member.lha": {"default": None}}
        after = {name: {"default": prior["default"] or str(app), "handlers": [str(app)]}
                 for name, prior in before.items()}
        self.assertEqual(check.open_with_problems(before, after, app), [])
        after["Japanese Names.lzh"]["default"] = str(app)
        self.assertEqual(len(check.open_with_problems(before, after, app)), 1)
        after["Damaged Member.lha"]["handlers"] = ["/tmp/ArcForge.app"]
        self.assertEqual(len(check.open_with_problems(before, after, app)), 2)
        del after["Damaged Member.lha"]
        self.assertEqual(len(check.open_with_problems(before, after, app)), 2)


class StoreCleanupTests(unittest.TestCase):
    app = Path("/Applications/ArcForge.app")
    fixture = Path("/tmp/Preview.zip")

    def test_store_finder_open_refuses_a_running_app(self):
        with (patch.object(store.open_documents, "executable_processes", return_value=[11]),
              patch.object(check, "run") as run, patch.object(store.open_documents, "quit_application") as quit_app):
            with self.assertRaises(RuntimeError):
                store.open_after_preview(self.fixture, self.app)
            run.assert_not_called()
            quit_app.assert_not_called()

    def test_store_finder_open_requires_the_original_zip_and_clean_exit(self):
        for held, quit_status, success in [
            (True, "quit (asked)", True),
            (False, "quit (asked)", False),
            (True, "killed after timeout", False),
        ]:
            with (self.subTest(held=held, quit_status=quit_status),
                  patch.object(store.open_documents, "executable_processes", side_effect=[[], [12], [12]]),
                  patch.object(check, "run", return_value=completed("ArcForge\n")) as run,
                  patch.object(check, "wait_for_panel_archives") as opened,
                  patch.object(store.open_documents, "quit_application", return_value=quit_status) as quit_app):
                if not held:
                    opened.side_effect = store.open_documents.CheckFailed("not the same file")
                if success:
                    self.assertEqual(store.open_after_preview(self.fixture, self.app), "ArcForge")
                else:
                    with self.assertRaises((RuntimeError, store.open_documents.CheckFailed)):
                        store.open_after_preview(self.fixture, self.app)
                self.assertEqual(run.call_args.args[-1], self.fixture)
                opened.assert_called_once_with(12, [self.fixture], 35)
                quit_app.assert_called_once_with(12, 20)

    def test_store_finder_open_requires_the_arcforge_menu_item(self):
        for caption in ["", "ArcForge Unpacker", "ArcForge\nArcForge"]:
            with (self.subTest(caption=caption),
                  patch.object(store.open_documents, "executable_processes", return_value=[]),
                  patch.object(check, "run", return_value=completed(caption)),
                  patch.object(store.open_documents, "quit_application") as quit_app,
                  patch.object(store.open_documents, "wait_for", side_effect=AssertionError("unexpected launch")) as wait):
                with self.assertRaisesRegex(RuntimeError, "Open With"):
                    store.open_after_preview(self.fixture, self.app)
                wait.assert_not_called()
                quit_app.assert_not_called()

    def test_store_finder_open_preserves_the_reason_for_a_menu_failure(self):
        response = subprocess.CompletedProcess([], 1, stdout="ArcForge", stderr="ZIP selection changed\n")
        with (patch.object(store.open_documents, "executable_processes", return_value=[]),
              patch.object(check, "run", return_value=response),
              patch.object(store.open_documents, "wait_for", side_effect=AssertionError("unexpected launch"))):
            with self.assertRaisesRegex(RuntimeError, "ZIP selection changed"):
                store.open_after_preview(self.fixture, self.app)

    def test_handler_query_checks_both_the_default_and_the_open_with_list(self):
        for handlers, default, expected in [
            ([str(self.app)], None, True),
            (["/Applications/Other.app"], str(self.app), True),
            (["/Applications/Other.app"], None, False),
        ]:
            with self.subTest(handlers=handlers, default=default):
                record = {"handlers": handlers, "default": default}
                answer = {"status": "observed", "files": {self.fixture.name: record}}
                with patch.object(check, "run", return_value=completed(json.dumps(answer))):
                    self.assertEqual(store.offered("probe", self.fixture, self.app), expected)

    def test_a_failed_database_dump_does_not_count_as_an_empty_database(self):
        failed = subprocess.CompletedProcess([], 1, stdout="path:    /Applications/Other.app")
        with patch.object(store.open_documents, "run", return_value=failed):
            with self.assertRaises(subprocess.CalledProcessError):
                store.open_documents.registered_bundles()

    def test_slow_launch_services_query_preserves_the_second_observation(self):
        documents = store.open_documents
        with (patch.object(documents, "LSREGISTER"), patch.object(documents, "run"),
              patch.object(documents.time, "sleep"),
              patch.object(documents.time, "monotonic", side_effect=[0, 15, 30]),
              patch.object(documents, "registered_bundles", return_value={"/Applications/Other.app"}) as probes):
            self.assertEqual(documents.unregister(self.app), "unregistered")
            self.assertEqual(probes.call_count, 2)

    def test_a_missing_database_does_not_skip_the_callers_cleanup(self):
        documents = store.open_documents
        with (patch.object(documents, "LSREGISTER"), patch.object(documents, "run"),
              patch.object(documents.time, "sleep"),
              patch.object(documents, "registered_bundles", side_effect=subprocess.TimeoutExpired("lsregister", 120))):
            self.assertEqual(documents.unregister(self.app), "Launch Services query failed")

    def test_an_empty_query_cannot_prove_removal(self):
        for answer in [{"status": "failed"}, {"status": "observed", "files": {
                self.fixture.name: {"handlers": [], "default": None}}}]:
            with self.subTest(answer=answer), patch.object(check, "run", return_value=completed(json.dumps(answer))):
                with self.assertRaises(RuntimeError):
                    store.offered("probe", self.fixture, self.app)

    def test_only_two_consecutive_observations_without_a_handler_or_provider_pass(self):
        # Launch Services can briefly register an app again while the provider exits.
        provider = {"id": check.BUNDLE_ID}
        for handlers, plugins, expected in [
            ([False, True, False, False], [[], [], [], []], True),
            ([False, False, False, False], [[], [provider], [], []], True),
            ([True, True, True, False], [[], [], [], []], False),
            ([False, False, False, False], [[provider]] * 4, False),
        ]:
            with (self.subTest(handlers=handlers, plugins=plugins),
                  patch.object(store, "offered", side_effect=handlers),
                  patch.object(check, "providers", side_effect=plugins),
                  patch.object(store.time, "sleep"),
                  tempfile.TemporaryDirectory() as scratch):
                removed = Path(scratch) / check.APP_NAME
                observations = store.after_removal("probe", self.fixture, removed, attempts=4)
                self.assertEqual(len(observations), 4)
                self.assertEqual(store.inactive(observations), expected)

    def test_teardown_attempts_every_step_after_a_finder_timeout(self):
        with tempfile.TemporaryDirectory() as root:
            installed = Path(root) / check.APP_NAME
            installed.mkdir()
            timeout = subprocess.TimeoutExpired("osascript", 10)
            failure = subprocess.CalledProcessError(1, ["pluginkit"])
            with patch.object(check, "run", side_effect=[timeout, failure, completed("")]) as run:
                errors = store.remove_test_app(installed)
            self.assertEqual(len(errors), 2)
            self.assertEqual([call.args[0] for call in run.call_args_list],
                             ["osascript", "pluginkit", check.LSREGISTER])
            self.assertFalse(installed.exists())

    def test_tree_removal_failure_is_reported(self):
        with tempfile.TemporaryDirectory() as root:
            installed = Path(root) / check.APP_NAME
            installed.mkdir()
            with (patch.object(check, "run", return_value=completed("")),
                  patch.object(store.shutil, "rmtree", side_effect=OSError("busy"))):
                errors = store.remove_test_app(installed)
            self.assertEqual(len(errors), 1)
            self.assertIn("busy", errors[0])

    def test_leftover_bundle_or_missing_sample_is_a_failure(self):
        clean = {"bundle_exists": False, "offered": False, "providers": 0}
        self.assertFalse(store.inactive([clean]))
        self.assertFalse(store.inactive([clean, dict(clean, bundle_exists=True)]))
        self.assertTrue(store.inactive([clean, clean]))


class StoreReportTests(unittest.TestCase):
    def test_only_the_result_reaches_the_job_log(self):
        runner = {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}
        marker = "synthetic diagnostic detail"
        for status, exit_code, message in [
            ("passed", 0, "Finder Quick Look verification passed.\n"),
            ("failed", 1, "Finder Quick Look verification failed. See the report artifact.\n"),
        ]:
            with self.subTest(status=status), tempfile.TemporaryDirectory() as directory:
                output = Path(directory) / "evidence"
                arguments = ["check", "--app", directory, "--output", str(output), "--commit", "test"]
                evidence = {"status": status, "detail": marker}
                console = io.StringIO()
                with (patch.dict(store.os.environ, runner), patch.object(sys, "argv", arguments),
                      patch.object(store, "inspect", return_value=evidence), redirect_stdout(console)):
                    self.assertEqual(store.main(), exit_code)
                self.assertEqual(json.loads((output / "report.json").read_text()), evidence)
                self.assertEqual(console.getvalue(), message)


class LogTests(unittest.TestCase):
    def test_requested_finder_checks_cannot_disappear_in_either_package(self):
        for variant in ["full", "free"]:
            scenes = [{"fixture": name, "finder": {"status": "unavailable"}}
                      for name, _ in check.package_scenes(variant)]
            scenes[1].pop("finder")
            self.assertEqual(len(check.finder_failures(scenes, True)), 30)
            self.assertEqual(check.finder_failures(scenes, False), [])
            for scene in scenes:
                scene["finder"] = {"passed": True}
            self.assertEqual(check.finder_failures(scenes, True), [])

    def test_only_the_expected_edition_can_decline_a_request(self):
        declined = PREPARING.split("preparing")[0] + "declining request 1: above the level"
        scene = {}
        check.evaluate(scene, [PREPARING, declined, CLOSED], "Declined(Level)", "0.1.0 (0.1.0)")
        self.assertTrue(scene["matches_expected"])
        self.assertTrue(scene["version_matches"])
        self.assertFalse(scene["shown"])
        for log in (
            [], [PREPARING], [declined], [declined, PREPARING],
            [PREPARING, declined.replace("1:", "2:")],
            [PREPARING, declined.replace("[33976:", "[33000:")],
            [PREPARING, declined.replace("above the level", "excluded by settings")],
            [PREPARING, declined, SHOWN], [PREPARING, SHOWN, declined],
            [PREPARING, declined, PREPARING],
        ):
            with self.subTest(log=log):
                check.evaluate(scene, log, "Declined(Level)", "0.1.0 (0.1.0)")
                self.assertFalse(scene["matches_expected"])
        check.evaluate(scene, [PREPARING, declined], "Declined(Level)", "another version")
        self.assertFalse(scene["version_matches"])
        check.evaluate(scene, [PREPARING, declined], "Complete", "0.1.0 (0.1.0)")
        self.assertFalse(scene["matches_expected"])
        check.evaluate(scene, [PREPARING, declined, SHOWN], "Complete", "0.1.0 (0.1.0)")
        self.assertFalse(scene["matches_expected"])

    def test_the_manifest_selects_only_the_free_exceptions(self):
        with tempfile.TemporaryDirectory() as directory:
            app = Path(directory)
            info = app / "Contents/Resources/BUILD-INFO.json"
            info.parent.mkdir(parents=True)
            for variant in ["full", "free"]:
                info.write_text(json.dumps({"variant": variant}))
                self.assertEqual(check.package_variant(app), variant)
                expected = dict(check.package_scenes(variant))
                self.assertEqual(len(expected), len(check.SCENES))
                self.assertEqual(expected["Sample.tar.gz"], "Complete")
                self.assertEqual(expected["Sample.tar.xz"], "Complete")
                self.assertEqual(expected["Truncated.zip"], "Unavailable(Corrupt)")
                self.assertEqual(expected["Sample.7z"], "Complete" if variant == "full" else "Declined(Level)")
                self.assertEqual(list(expected.values()).count("Declined(Level)"), 0 if variant == "full" else 20)
            info.write_text('{"variant":"app-store"}')
            with self.assertRaises(ValueError):
                check.package_variant(app)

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

    def test_the_second_space_must_end_the_same_finder_preview_before_cleanup(self):
        closed = CLOSED.replace("[34332:", "[33976:")
        for log, status, expected in [
            ([PREPARING, SHOWN, closed], 0, True),
            ([PREPARING, SHOWN, CLOSED], 0, False),
            ([PREPARING, SHOWN], 0, False),
            ([PREPARING, SHOWN, closed], 1, False),
        ]:
            with (self.subTest(log=log, status=status),
                  patch.object(check, "run", return_value=subprocess.CompletedProcess([], status)) as run,
                  patch.object(check, "log_lines", return_value=log),
                  patch.object(check.time, "sleep")):
                self.assertEqual(check.close_outline_with_space("start"), expected)
                self.assertIn("keystroke space", run.call_args.args[-1])

    def test_a_scene_records_the_close_without_requiring_it(self):
        scene = {}
        check.evaluate(scene, [PREPARING, SHOWN], "Complete", "0.1.0 (0.1.0)")
        self.assertTrue(scene["matches_expected"])
        self.assertTrue(scene["version_matches"])
        self.assertTrue(scene["focus_ok"])
        self.assertFalse(scene["closed_logged"])
        check.evaluate(scene, [PREPARING, SHOWN, CLOSED], "Complete", "0.1.0 (0.1.0)")
        self.assertFalse(scene["closed_logged"], "a different process closed")
        closed = CLOSED.replace("[34332:", "[33976:")
        check.evaluate(scene, [PREPARING, closed, SHOWN], "Complete", "0.1.0 (0.1.0)")
        self.assertFalse(scene["closed_logged"], "the close came before the response")
        check.evaluate(scene, [PREPARING, SHOWN, closed], "Complete", "0.1.0 (0.1.0)")
        self.assertTrue(scene["closed_logged"])
        for shown in [SHOWN.replace("[33976:", "[101:"), SHOWN.replace("request 1:", "request 2:")]:
            check.evaluate(scene, [PREPARING, shown, closed], "Complete", "0.1.0 (0.1.0)")
            self.assertFalse(scene["matches_expected"])

    def test_another_version_does_not_match(self):
        scene = {}
        check.evaluate(scene, [PREPARING, SHOWN], "Complete", "0.2.0 (0.2.0)")
        self.assertFalse(scene["version_matches"])


class OpenFromPanelTests(unittest.TestCase):
    def test_warm_open_keeps_both_archive_identities_in_one_process(self):
        with tempfile.TemporaryDirectory() as directory:
            cold = Path(directory) / "Cold Open.zip"
            warm = Path(directory) / "Warm Open.tar.gz"
            cold.touch()
            warm.touch()
            cold_id = check.open_documents.identity(cold)
            warm_id = check.open_documents.identity(warm)

            def wait_for_both(_description, condition, hold, timeout):
                self.assertEqual(hold, check.open_documents.HOLD_SECONDS)
                self.assertEqual(timeout, 60)
                self.assertFalse(condition(), "The original archive alone cannot satisfy a warm open")
                self.assertFalse(condition(), "Opening the new archive must keep the original open")
                self.assertTrue(condition(), "Both archives are open in the existing process")

            with patch.object(check.open_documents, "open_files", side_effect=[{cold_id}, {warm_id}, {cold_id, warm_id}]) as files, \
                    patch.object(check.open_documents, "wait_steadily", side_effect=wait_for_both):
                check.wait_for_panel_archives(42, [cold, warm], 60)
            self.assertEqual([call.args for call in files.call_args_list], [(42,), (42,), (42,)])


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
                state = "Declined" if path.suffix[1:] in excluded else "Complete"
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
        finder = {"panel": {"id": 24, "pid": 42}, "shown": [{"state": "Complete"}]}
        title = {"shows": False, "capture": {"capture_kind": "native-window"}}
        with patch.object(check, "show_in_finder", return_value=finder), \
                patch.object(check, "wait_for_title", return_value=title), \
                patch.object(check, "run", return_value=completed("")):
            result = check.policy_preview(Path("Sample.zip"), Path("capture.png"), Path("helper"), "Complete", SimpleNamespace(timeout=0))
        self.assertFalse(result["matched"])

    def test_declined_zip_needs_the_generic_card_in_the_observed_finder_panel(self):
        finder = {"panel": {"id": 24, "pid": 42}, "shown": [], "declined": True}
        title = {"shows": True, "texts": ["ZIP", "Sample.zip", "Uncompress"],
                 "capture": {"capture_kind": "native-window", "window_id": 24}}
        with patch.object(check, "show_in_finder", return_value=finder), \
                patch.object(check, "wait_for_title", return_value=title), \
                patch.object(check, "run", return_value=completed("")):
            args = (Path("Sample.zip"), Path("capture.png"), None, "Declined", SimpleNamespace(timeout=0))
            self.assertTrue(check.policy_preview(*args)["matched"])
            title["capture"]["window_id"] = 25
            self.assertFalse(check.policy_preview(*args)["matched"])
            title["capture"]["window_id"] = 24
            title["texts"].remove("ZIP")
            self.assertFalse(check.policy_preview(*args)["matched"])
            title["texts"].append("ZIP")
            finder["declined"] = False
            self.assertFalse(check.policy_preview(*args)["matched"])


class PanelTests(unittest.TestCase):
    def test_the_panel_title_is_read_from_the_capture(self):
        recognized = completed('{"status": "observed", "texts": ["< > [DEBUG] Sample. 7z", "Name"]}')
        with patch.object(check, "run", return_value=recognized), \
                patch.object(check, "capture", return_value={"status": "captured"}), \
                patch.object(Path, "exists", return_value=True):
            title = check.panel_title(Path("helper"), 1, Path("after.png"), "Sample.7z")
        self.assertTrue(title["shows"])

    def test_a_named_panel_waits_for_the_generic_zip_card_when_required(self):
        title = {"status": "observed", "shows": True, "texts": ["Sample.zip"]}
        card = {**title, "texts": ["Sample.zip", "ZIP"]}
        with patch.object(check, "panel_title", side_effect=[title, card]) as capture, \
                patch.object(check.time, "sleep"):
            observed = check.wait_for_title(None, 1, Path("card.png"), "Sample.zip", 5, require_zip_card=True)
        self.assertEqual(observed, card)
        self.assertEqual(capture.call_count, 2)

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
        # The panel shows a spinner while it waits for the extension.
        waiting = {**quiet, "windows": {"status": "observed", "windows": 1}}
        self.assertTrue(check.host_stall({"log": [], "diagnosis": waiting}))
        self.assertFalse(check.host_stall({"log": [self.BUILDING], "diagnosis": waiting}))
        self.assertFalse(check.host_stall({"log": [], "diagnosis": {**waiting, "extension_launched": False}}))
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


class QuickSelectionTests(unittest.TestCase):
    FILES = ["Trip Photos.zip", "Links and Hidden.tar", "Compressed.tar.gz", "Stream.txt.gz"]

    def title(self, *texts, status="observed"):
        return {"status": status, "texts": list(texts)}

    def test_prefetch_controllers_can_both_start_at_request_one(self):
        version = "0.1.0 (0.1.0)"
        neighbor = SHOWN.replace("11 rows", "4 rows")
        # Two controllers in one process prepared before either replied.
        pair = [PREPARING, PREPARING, neighbor, SHOWN]
        dropped = PREPARING.split("preparing")[0] + "dropped request 1: no longer current"
        excluded = PREPARING.split("preparing")[0] + "declining request 1: excluded by settings"
        self.assertTrue(check.shows_outline(pair, version, 11))
        self.assertTrue(check.shows_outline(pair, version, 4))
        self.assertTrue(check.shows_outline([PREPARING, PREPARING, dropped, SHOWN], version, 11))
        self.assertEqual(check.preview_responses(pair), [])  # Single-file check stays strict.
        for log in [
            [PREPARING, neighbor, SHOWN],
            [PREPARING, PREPARING.replace("[33976:", "[101:"), neighbor, SHOWN],
            [PREPARING, PREPARING.replace("request 1", "request 2"), neighbor, SHOWN],
            [PREPARING, PREPARING, neighbor, neighbor, SHOWN],
            [PREPARING, PREPARING, dropped, neighbor, SHOWN],
            [PREPARING, PREPARING, excluded, neighbor, SHOWN],
        ]:
            self.assertFalse(check.shows_outline(log, version, 11), log)

    def test_last_panel_needs_the_expected_rows_as_well_as_its_title(self):
        texts = ["[DEBUG] Trip Photos.zip", "> empty|", "÷ Readme.txt |", "> Trip Photos"]
        self.assertTrue(check.shows_trip_photos(self.title(*texts)))
        for index in range(len(texts)):
            self.assertFalse(check.shows_trip_photos(self.title(*texts[:index], *texts[index + 1:])))
        # A stale Solid.7z outline also contains Empty and README.txt.
        self.assertFalse(check.shows_trip_photos(self.title("Trip Photos.zip", "Empty", "README.txt", "Solid")))
        self.assertFalse(check.shows_trip_photos(self.title(*texts, status="unavailable")))

    def test_two_titles_and_two_outlines_are_required_even_with_prefetch(self):
        second = SHOWN.replace("11 rows", "8 rows")
        for variant, name in [("free", "Sample.tar.gz"), ("full", "Sample.7z")]:
            options = SimpleNamespace(variant=variant, automation=True)
            for logs, passed in [
                ([PREPARING, SHOWN, PREPARING, second, PREPARING, SHOWN], True),
                ([PREPARING, SHOWN], False),
                ([PREPARING, SHOWN, PREPARING, second, "declining request 1: above the level"], False),
            ]:
                captures = [
                    {"log": [PREPARING, line], "capture": {}} for line in (SHOWN, second)
                ]
                captures.append({"log": logs, "capture": {}, "before_key": self.title("Trip Photos.zip"),
                                 "titles": {**self.title(name), "shows": True}, "next_key": {"status": "pressed"}})
                with patch.object(check, "previewed", side_effect=captures):
                    result = check.reselect(Path("fixtures"), Path("output"), None, options, "0.1.0 (0.1.0)")
                self.assertEqual(result["passed"], passed)
                self.assertEqual(result["second"]["fixture"], name)

    def test_title_and_neighboring_previews_are_not_the_last_file(self):
        cases = check.selection_cases()
        self.assertCountEqual([c["file"] for c in cases], [c["file"] for c in check.corpus.cases()])
        last = cases[-1]
        self.assertEqual(last["file"], "Trip Photos.zip")
        self.assertEqual([len(c["preview"].get("rows", [])) for c in cases].count(11), 1)
        version = "0.1.0 (0.1.0)"
        other = SHOWN.replace("11 rows", "8 rows")
        self.assertTrue(check.shows_outline([PREPARING, SHOWN, PREPARING, other], version, 11))
        for log in [[PREPARING, other], [SHOWN], [PREPARING, SHOWN.replace("1:", "2:")],
                    [PREPARING, SHOWN.replace("[33976:", "[101:")], [PREPARING, SHOWN.replace("outline", "none")],
                    [PREPARING.replace("0.1", "0.2"), SHOWN]]:
            self.assertFalse(check.shows_outline(log, version, 11), log)
        self.assertIsNone(check.moved(self.title("Untitled"), {"shows": True}, "Trip Photos.zip"))

    def test_read_the_same_panel_again_without_combining_incomplete_observations(self):
        labels = ["[DEBUG] Trip Photos.zip", "> • Trip Photos", "empty", "Readme.txt"]
        first = dict(self.title(labels[0], "1 Trip Photos", *labels[2:]), capture={"status": "captured"})
        self.assertFalse(check.shows_trip_photos(first))
        png = Path("final.png")
        for missing in [None, *labels]:
            observed = [{"text": name} for name in labels if name != missing]
            with patch.object(check, "helper_json", return_value={"status": "observed", "observations": observed}) as read:
                report = dict(first)
                self.assertEqual(check.verify_final_outline(report, Path("helper"), png), missing is None)
                read.assert_called_once_with(Path("helper"), "--find-text", png)
                self.assertEqual(report["texts"], first["texts"])
                self.assertEqual(report["detail_read"]["texts"], [item["text"] for item in observed])
        with patch.object(check, "helper_json") as read:
            self.assertTrue(check.verify_final_outline(self.title(*labels), None, png))
            self.assertFalse(check.verify_final_outline(dict(first, capture={}), Path("helper"), png))
            self.assertFalse(check.verify_final_outline(dict(first, texts=["Compressed.tar.gz"]), Path("helper"), png))
            read.assert_not_called()

    def test_a_second_read_timeout_keeps_the_failed_capture_in_the_report(self):
        first = dict(self.title("Trip Photos.zip", "1 Trip Photos", "empty", "Readme.txt"),
                     capture={"status": "captured"})
        with patch.object(check, "helper_json", side_effect=subprocess.TimeoutExpired("helper", 60)):
            self.assertFalse(check.verify_final_outline(first, Path("helper"), Path("final.png")))
        self.assertEqual(first["detail_read"], {"status": "timeout"})
        self.assertEqual(first["capture"]["status"], "captured")

    def test_a_panel_one_file_short_lost_one_press(self):
        title = self.title("8 < > [DEBUG] Compressed.tar.gz", "Name", "7 items, 24 bytes, 1 hidden")
        self.assertEqual(check.presses_short(title, self.FILES), 1)

    def replay_burst(self, after, before_keys, final="Trip Photos.zip", fail_key=False):
        # A prefetched 11-row response is present even in the wraparound case.
        def panel(name):
            return dict(self.title(name), shows=name == "Trip Photos.zip", capture={"window_id": 662})

        calls = []

        def send(*args, **kwargs):
            calls.append(args)
            failed = fail_key and len(calls) > 1 and "key code 124" in args
            return SimpleNamespace(returncode=int(failed), stderr="failed" if failed else "", stdout="51")

        with ExitStack() as stack:
            stack.enter_context(patch.object(check, "run", side_effect=send))
            for name, value in {
                "stop": None, "now_for_log": "start", "wait_for_shown": [SHOWN],
                "shown_requests": [SHOWN], "extension_processes": [],
                "log_lines": [PREPARING, SHOWN], "system_log": {"crash_reports": []},
            }.items():
                stack.enter_context(patch.object(check, name, return_value=value))
            stack.enter_context(patch.object(check.time, "sleep"))
            stack.enter_context(patch.object(check.subprocess, "Popen", return_value=SimpleNamespace(pid=51)))
            stack.enter_context(patch.object(check, "wait_for_title", side_effect=[panel(after), panel(final)]))
            last = panel(final)
            last["texts"].extend(["Trip Photos", "Empty", "Readme.txt"])
            stack.enter_context(patch.object(check, "panel_title", side_effect=[*map(panel, before_keys), last]))
            result = check.rapid_selection(
                Path("fixtures"), Path("output"), None, SimpleNamespace(timeout=2, settle=1), "0.1.0 (0.1.0)",
            )
        self.assertIn("delay 0.08", calls[0])
        return result, [args for args in calls[1:] if "key code 124" in args]

    def test_a_delayed_final_title_must_not_trigger_an_extra_right_arrow(self):
        result, presses = self.replay_burst("Weather.xapk", ["Trip Photos.zip"])
        self.assertEqual(presses, [])
        self.assertEqual(result["status"], "passed")

    def test_recheck_each_lost_press_and_never_accept_a_wrap_to_the_first_file(self):
        for titles, expected in [
            (["Weather.apk", "Weather.xapk"], 2), (["Weather.xapk"], 1), (["Weather.apk", "Trip Photos.zip"], 1),
        ]:
            result, presses = self.replay_burst("Weather.apk", titles)
            self.assertEqual(len(presses), expected)
            self.assertEqual(result["lost_presses"], expected)
            self.assertEqual(result["status"], "passed")
        result, presses = self.replay_burst("Weather.apk", ["Weather.apk", "Weather.apk"])
        self.assertEqual(len(presses), 1)
        self.assertEqual(result["status"], "failed")
        result, presses = self.replay_burst("Weather.xapk", ["Weather.xapk"], "Compressed.tar.gz")
        self.assertEqual(len(presses), 1)
        self.assertEqual(result["status"], "failed")

    def test_do_not_guess_a_new_position_or_ignore_a_failed_arrow(self):
        for title in ["Untitled", "Weather.apk", "Compressed.tar.gz"]:
            result, presses = self.replay_burst("Weather.xapk", [title])
            self.assertEqual(presses, [])
            self.assertEqual(result["status"], "failed")
        result, presses = self.replay_burst("Weather.xapk", ["Weather.xapk"], fail_key=True)
        self.assertEqual(len(presses), 1)
        self.assertEqual(result["status"], "failed")

    def test_the_count_is_the_distance_to_the_last_file(self):
        self.assertEqual(check.presses_short(self.title("TripPhotos.zip"), self.FILES), 3)

    def test_the_last_file_an_unknown_title_or_no_reading_is_not_short(self):
        self.assertIsNone(check.presses_short(self.title("Stream.txt.gz"), self.FILES))
        self.assertIsNone(check.presses_short(self.title("Untitled"), self.FILES))
        self.assertIsNone(check.presses_short(self.title(status="unavailable"), self.FILES))


if __name__ == "__main__":
    unittest.main()
