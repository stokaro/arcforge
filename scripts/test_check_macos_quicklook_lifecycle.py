"""Tests for the parts of check_macos_quicklook_lifecycle.py that run anywhere."""

import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_macos_quicklook_lifecycle as check  # noqa: E402

# `pluginkit -m -A -D -vvv -p com.apple.quicklook.preview` on macOS 15.7,
# shortened: an Apple extension at the default election, the competitor
# turned on, ArcForge's turned off and a superseded copy of it.
LISTING = """\
     com.apple.Notes.QuickLookExtension(4.12.7)
\t            Path = /System/Applications/Notes.app/Contents/PlugIns/com.apple.Notes.QuickLookExtension.appex
\t            UUID = FA6337A5-E905-5608-9352-3F6A8B7164E6
\t       Timestamp = 2026-06-04 06:01:19 +0000
\t   Parent Bundle = /System/Applications/Notes.app

+    test.arcforge.quicklook-competitor.preview(1.0)
\t            Path = /Users/admin/Applications/ArcForgeLifecycleCompetitor.app/Contents/PlugIns/CompetitorPreview.appex
\t       Timestamp = 2026-12-10 11:49:22 +0000

-    com.stokaro.arcforge.quicklook(0.1.0)
\t            Path = /Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex
\t       Timestamp = 2026-12-10 11:47:29 +0000

=    com.stokaro.arcforge.quicklook(0.0.9)
\t            Path = /Users/admin/Downloads/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex
"""


class PluginkitTests(unittest.TestCase):
    def test_reads_identifier_version_election_and_fields(self):
        entries = check.parse_pluginkit(LISTING)
        self.assertEqual(
            [(entry["id"], entry["version"], entry["election"]) for entry in entries],
            [
                ("com.apple.Notes.QuickLookExtension", "4.12.7", ""),
                ("test.arcforge.quicklook-competitor.preview", "1.0", "+"),
                ("com.stokaro.arcforge.quicklook", "0.1.0", "-"),
                ("com.stokaro.arcforge.quicklook", "0.0.9", "="),
            ],
        )
        self.assertEqual(entries[0]["fields"]["Parent Bundle"], "/System/Applications/Notes.app")
        self.assertEqual(entries[2]["fields"]["Path"], "/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex")
        self.assertEqual(check.parse_pluginkit("  (no matches)\n"), [])

    def test_unrelated_extensions_leave_out_arcforge_and_registration_details(self):
        others = check.unrelated(check.parse_pluginkit(LISTING))
        self.assertEqual([entry[0] for entry in others],
                         ["com.apple.Notes.QuickLookExtension", "test.arcforge.quicklook-competitor.preview"])
        # A new UUID or time of the same registration is not a change.
        again = check.unrelated(check.parse_pluginkit(LISTING.replace("FA6337A5", "00000000")))
        self.assertEqual(others, again)
        # A changed election is.
        changed = check.unrelated(check.parse_pluginkit(LISTING.replace("+    test.", "-    test.")))
        self.assertNotEqual(others, changed)


class HostLogTests(unittest.TestCase):
    def test_finds_the_extensions_the_host_launched(self):
        lines = [
            "2026-12-10 11:46:38.556 Df qlmanage[768:1aff] [com.apple.runningboard:process] Hit the server for a "
            "process handle 912509500000302 that resolved to: [xpcservice<test.arcforge.quicklook-competitor."
            "preview([anon<qlmanage>(501):768])(501)>{vt hash: 0}:770]",
            "2026-12-10 11:47:50.900 Df qlmanage[880:2200] [com.apple.runningboard:process] "
            "[xpcservice<com.stokaro.arcforge.quicklook([anon<qlmanage>(501):880])(501)>{vt hash: 0}:900]",
            "2026-12-10 11:47:50.901 Df qlmanage[880:2200] again "
            "[xpcservice<com.stokaro.arcforge.quicklook([anon<qlmanage>(501):880])(501)>{vt hash: 0}:900]",
        ]
        self.assertEqual(check.launched_extensions(lines),
                         ["test.arcforge.quicklook-competitor.preview", "com.stokaro.arcforge.quicklook"])
        self.assertEqual(check.launched_extensions([]), [])

    def test_judges_the_preview_by_the_extensions_own_lines(self):
        arcforge = [
            "2026-12-10 11:47:50.940 Df arcforge-quicklook[900:2241] ArcForge Quick Look: building the view",
            "2026-12-10 11:47:50.973 Df arcforge-quicklook[900:2241] ArcForge Quick Look: showing request 1: "
            "state Complete, 1 rows, 7 ms, focus outline",
        ]
        competitor = [
            "2026-12-10 11:48:41.979 Df competitor-preview[988:263a] [test.arcforge.quicklook-competitor:preview] "
            "ArcForge lifecycle competitor: showing .zip",
        ]
        self.assertEqual(check.served_by(arcforge, []), "arcforge")
        self.assertEqual(check.served_by([], competitor), "competitor")
        self.assertEqual(check.served_by(arcforge, competitor), "both")
        # Building the view is not showing a preview.
        self.assertEqual(check.served_by(arcforge[:1], []), "none")
        self.assertEqual(check.log_pid(arcforge[0], "arcforge-quicklook"), 900)
        self.assertIsNone(check.log_pid(competitor[0], "arcforge-quicklook"))

    def test_reads_the_executable_inode_from_lsof(self):
        text = "p900\nftxt\ni1234\nn/usr/lib/dyld\nftxt\ni98765\nn/Applications/ArcForge.app/Contents/PlugIns/" \
               "ArcForgeQuickLook.appex/Contents/MacOS/arcforge-quicklook\n"
        self.assertEqual(check.lsof_executable(text, "arcforge-quicklook"), {
            "inode": 98765,
            "path": "/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex/Contents/MacOS/arcforge-quicklook",
        })
        self.assertIsNone(check.lsof_executable("p900\nftxt\ni1\nn/usr/lib/dyld\n", "arcforge-quicklook"))


class PreviewStallTests(unittest.TestCase):
    def setUp(self):
        # Only the decision and the observations, without touching the desktop.
        self.probe = object.__new__(check.Lifecycle)
        self.probe.preview_version = "1 (123)"
        self.probe.fixtures = Path("fixtures")
        self.quiet = {
            "host": "qlmanage", "served_by": "none", "launched": [check.EXTENSION_ID],
            "alert": None, "arcforge_log": [], "competitor_log": [],
            "diagnosis": {"qlmanage_running": True, "window_count": 0, "crash_reports": []},
        }

    def test_window_observation_precedes_cleanup_and_survives_the_host_log(self):
        viewer = Mock(pid=17)
        viewer.poll.return_value = None
        self.probe.query = Mock(return_value={"status": "observed", "windows": []})
        self.probe.wait = Mock(return_value=None)
        self.probe.extension_lines = Mock(return_value=([], []))
        self.probe.host_lines = Mock(return_value=[f"xpcservice<{check.EXTENSION_ID}([anon<qlmanage>"])
        self.probe.gatekeeper_alert = Mock(return_value=None)
        self.probe.installed_inode = Mock(return_value=4)
        viewer.terminate.side_effect = lambda: self.probe.query.assert_called_once_with("windows", 17)
        with patch.object(check.subprocess, "Popen", return_value=viewer), \
                patch.object(check.time, "sleep"), patch.object(check, "crash_reports", return_value=[]):
            result = self.probe.preview_once(self.probe.fixtures / "Lifecycle.tar", False, 1)
        self.assertEqual(result["launched"], [check.EXTENSION_ID])
        self.assertEqual(result["diagnosis"], self.quiet["diagnosis"])
        viewer.terminate.assert_called_once()
        viewer.wait.assert_called_once()

    def test_a_failed_log_query_cannot_be_taken_for_silence(self):
        with patch.object(check.subprocess, "run", return_value=subprocess.CompletedProcess(
                ["log"], 1, stdout="", stderr="no observation")):
            with self.assertRaises(check.Failure):
                self.probe.extension_lines("today")
            with self.assertRaises(check.Failure):
                self.probe.host_lines("today", ("qlmanage",))

    def test_a_free_7z_decline_requires_the_installed_version_and_no_competitor(self):
        prefix = "2026-12-10 11:47:50.940 Df arcforge-quicklook[900:2241] ArcForge Quick Look: "
        log = [prefix + "preparing request 1, version 1 (123)", prefix + "declining request 1: above the level"]
        self.assertTrue(check.free_decline(log, [], "1 (123)"))
        self.assertFalse(check.free_decline(log, ["served"], "1 (123)"))
        self.assertFalse(check.free_decline(log, [], "older (122)"))
        self.assertFalse(check.free_decline(log[:1], [], "1 (123)"))
        self.assertFalse(check.free_decline(log + [prefix + "showing request 1: state Complete"], [], "1 (123)"))

    def test_only_the_installed_provider_may_answer_after_the_competitor_is_off(self):
        prefix = "2026-12-10 11:47:50.940 Df arcforge-quicklook[900:2241] ArcForge Quick Look: "
        log = [prefix + "preparing request 1, version 1 (123)",
               prefix + "showing request 1: state Complete, 1 rows, 0 ms, focus outline"]
        self.assertTrue(check.installed_outline(log, [], "1 (123)"))
        self.assertFalse(check.installed_outline(log, ["other"], "1 (123)"))
        self.assertFalse(check.installed_outline(log, [], "1 (122)"))
        self.assertFalse(check.installed_outline([log[0], log[1].replace("Complete", "Empty")], [], "1 (123)"))
        self.assertFalse(check.installed_outline(log + [prefix + "declining request 1: above the level"], [], "1 (123)"))
        for expected in ["arcforge", "declined-by-level"]:
            wrong_file = {"matches_expected": True, "installed_inode": 3,
                          "arcforge_executables": [{"status": "observed", "inode": 7}],
                          "installed_outline": True, "declined_by_level": True}
            self.assertFalse(check.matches_installation(wrong_file, expected))

    def test_runningboard_can_launch_a_service_without_a_preview_request(self):
        served = {"host": "qlmanage", "served_by": "arcforge", "launched": [check.EXTENSION_ID],
                  "ran_installed_executable": True}
        with patch.object(self.probe, "preview_once", side_effect=[self.quiet, served]) as preview:
            result = self.probe.preview("tar", "arcforge")
        self.assertEqual(preview.call_count, 2)
        self.assertTrue(result["matches_expected"])
        self.assertEqual(result["stalled_attempt"], self.quiet)

    def test_a_second_stall_still_fails_the_scene(self):
        with patch.object(self.probe, "preview_once", side_effect=[dict(self.quiet), dict(self.quiet)]) as preview:
            result = self.probe.preview("tar", "arcforge")
        self.assertEqual(preview.call_count, 2)
        self.assertFalse(result["matches_expected"])
        self.assertEqual(result["stalled_attempt"], self.quiet)

    def test_an_extension_start_a_crash_or_missing_evidence_cannot_be_retried(self):
        for change in (
                {"arcforge_log": ["building the view"]},
                {"competitor_log": ["opening"]},
                {"alert": {"message": "blocked"}},
                {"launched": [check.COMPETITOR_ID]},
                {"diagnosis": {}},
                *({"diagnosis": {**self.quiet["diagnosis"], field: value}}
                  for field, value in (("qlmanage_running", False), ("crash_reports", ["issue.ips"]),
                                       ("window_count", 1), ("window_count", None), ("crash_reports", None)))):
            for launches in (self.quiet["launched"], []):
                observation = {**self.quiet, "launched": launches, **change}
                with self.subTest(change=change, launches=launches), \
                        patch.object(self.probe, "preview_once", return_value=observation) as preview:
                    result = self.probe.preview("tar", "arcforge")
                    self.assertEqual(preview.call_count, 1)
                    self.assertFalse(result["matches_expected"])

    def test_initial_observations_and_disabled_providers_never_restart(self):
        for expected in (None, "none"):
            with patch.object(self.probe, "preview_once", return_value=dict(self.quiet)) as preview:
                self.probe.preview("tar", expected)
                self.assertEqual(preview.call_count, 1)


class ProcessTests(unittest.TestCase):
    def test_finds_the_app_wherever_macos_runs_it(self):
        listing = "\n".join([
            "  412 /Applications/ArcForge.app/Contents/MacOS/arcforge",
            "  855 /private/var/folders/9m/x/T/AppTranslocation/BF95/d/ArcForge.app/Contents/MacOS/arcforge -psn_0_1",
            "  900 /Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex/Contents/MacOS/arcforge-quicklook",
            "  901 /Applications/ArcForge.app/Contents/MacOS/afc --version",
            "  902 /usr/bin/grep /ArcForge.app/Contents/MacOS/arcforge",
            "  903 /Applications/ArcForge.app/Contents/MacOS/arcforgeX",
            "  904 /Volumes/ArcForge Unsigned/ArcForge.app/Contents/MacOS/arcforge",
        ])
        self.assertEqual(check.app_processes(listing), [412, 855, 904])


class TranslocationTests(unittest.TestCase):
    def test_tells_a_translocated_mirror_from_an_installed_copy(self):
        self.assertTrue(check.translocated(
            "/private/var/folders/9m/x/T/AppTranslocation/6F7E/d/ArcForge.app"))
        self.assertFalse(check.translocated("/Applications/ArcForge.app"))
        self.assertFalse(check.translocated("/Volumes/ArcForge Unsigned/ArcForge.app"))


class DamageTests(unittest.TestCase):
    def test_changes_a_padding_byte_of_the_first_page(self):
        header = struct.pack("<8I", 0xFEEDFACF, 0x0100000C, 0, 2, 3, 400, 0, 0) + bytes(0x4000 - 32)
        self.assertEqual(check.damage_offset(header), 32 + 400 + 16)
        with self.assertRaises(check.Failure):
            check.damage_offset(b"\xca\xfe\xba\xbe" + bytes(60))
        with self.assertRaises(check.Failure):
            check.damage_offset(struct.pack("<8I", 0xFEEDFACF, 0x0100000C, 0, 2, 3, 0x4000, 0, 0) + bytes(0x4000))


class OlderAppTests(unittest.TestCase):
    def opens(self, *listings):
        """How often the app is opened when macOS lists these entries, one
        listing after each opening."""
        subject = check.Lifecycle.__new__(check.Lifecycle)
        subject.open_app = Mock(return_value={"started": True})
        subject.wait = Mock(side_effect=[list(listing) for listing in listings])
        return len(subject.open_until_registered("upgrade"))

    def test_opens_the_older_app_again_only_while_macos_misses_it(self):
        self.assertEqual(self.opens(["entry"]), 1)
        self.assertEqual(self.opens([], ["entry"]), 2)
        self.assertEqual(self.opens([], [], []), 3)


class SafetyTests(unittest.TestCase):
    def test_refuses_to_run_outside_a_disposable_mac(self):
        environment = {key: value for key, value in os.environ.items()
                       if key not in ("GITHUB_ACTIONS", "RUNNER_ENVIRONMENT", "ARCFORGE_DISPOSABLE_MAC")}
        environment.update(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="self-hosted")
        with tempfile.TemporaryDirectory() as directory:
            result = subprocess.run(
                [sys.executable, "-B", str(Path(check.__file__)), "--dmg", "missing.dmg",
                 "--output", str(Path(directory) / "report")],
                capture_output=True, text=True, env=environment,
            )
            self.assertEqual(result.returncode, 2)
            self.assertIn("disposable", result.stderr)
            self.assertFalse((Path(directory) / "report").exists())


class LegacyRouteTests(unittest.TestCase):
    def test_system_preferences_through_macos_12(self):
        self.assertEqual(check.legacy_settings_route(12), "System Preferences > Extensions > Quick Look")

    def test_system_settings_on_macos_13_and_14(self):
        for major in (13, 14):
            self.assertEqual(check.legacy_settings_route(major),
                             "System Settings > Privacy & Security > Extensions > Quick Look")


if __name__ == "__main__":
    unittest.main()
