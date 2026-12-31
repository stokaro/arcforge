"""Exercise the direct edition branches without driving a desktop."""

import tempfile
import unittest
from contextlib import nullcontext
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

import check_macos_minimized_windows as replay


class QuitTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.one = Path(scratch.name) / "One.zip"
        self.one.write_bytes(b"fixture")
        self.app = Mock()
        self.app.use.return_value = SimpleNamespace(returncode=0, stderr="")

    @patch.object(replay.time, "sleep", return_value=None)
    def test_dock_check_retries_an_incomplete_window_list(self, _sleep):
        app = replay.ArcForge.__new__(replay.ArcForge)
        app.windows = Mock(side_effect=[[], [("General", False, 0)], [("Two.zip", True, 0)]])
        app.stays_in_the_dock("Two.zip")
        self.assertEqual(app.windows.call_count, 3)

    @patch.object(replay.time, "sleep", return_value=None)
    def test_dock_check_rejects_the_first_visible_observation(self, _sleep):
        app = replay.ArcForge.__new__(replay.ArcForge)
        app.windows = Mock(side_effect=[[("Two.zip", False, 0)], [("Two.zip", True, 0)]])
        with self.assertRaisesRegex(replay.Failed, "left the Dock.*False"):
            app.stays_in_the_dock("Two.zip")
        app.windows.assert_called_once_with()

    @patch.object(replay.time, "sleep", return_value=None)
    def test_dock_check_cannot_pass_without_its_document(self, _sleep):
        app = replay.ArcForge.__new__(replay.ArcForge)
        app.windows = Mock(return_value=[("Other.zip", True, 0)])
        with self.assertRaisesRegex(replay.Failed, "Two.zip"):
            app.stays_in_the_dock("Two.zip")

    @patch.object(replay.subprocess, "run")
    def test_minimized_windows_share_only_their_own_recovery_directory(self, run):
        app = replay.ArcForge(Path("ArcForge.app"), self.one.parent)
        app.running = Mock(return_value=[12])
        app.window = app.shows = Mock(return_value=True)
        app.open(self.one, self.one)
        commands = [args[0][0] for args in run.call_args_list if args[0][0][0] == "open"]
        self.assertEqual(len(commands), 2)
        temporary = self.one.parent / "temporary"
        for argv in commands:
            self.assertIn(f"TMPDIR={temporary}/", argv)
            self.assertIn(f"ARCFORGE_PORTABLE_HOME={app.home}", argv)
        self.assertTrue(temporary.is_dir())

    def free(self, code=1, message="No menu item New Folder"):
        self.app.use.side_effect = [
            SimpleNamespace(returncode=0),
            SimpleNamespace(returncode=code, stderr=message),
        ]
        replay.check_quit(self.app, self.one, nullcontext, "free")

    def test_free_requires_a_working_archive_menu_and_no_edit_item(self):
        self.free()
        self.assertEqual(self.app.use.call_args_list, [
            call("available", "Archive", "Test Archive"),
            call("available", "Archive", "New Folder"),
        ])
        self.app.menu.assert_called_once_with("ArcForge", "Quit ArcForge")
        self.app.ends.assert_called_once_with(unseen=True)

    def test_free_rejects_an_enabled_or_disabled_item_and_a_missing_parent(self):
        for code, error in [(0, ""), (1, "The menu item is disabled"), (1, "No menu item Archive")]:
            with self.subTest(error=error), self.assertRaises(replay.Failed):
                self.free(code, error)
        self.app.ends.assert_not_called()

    def test_free_rejects_changes_during_quit(self):
        self.app.ends.side_effect = lambda **_: self.one.write_bytes(b"changed")
        with self.assertRaisesRegex(replay.Failed, "changed the ZIP"):
            self.free()

    @patch.object(replay.subprocess, "run")
    def test_minimized_state_must_be_explicit(self, run):
        app = replay.ArcForge.__new__(replay.ArcForge)
        app.pid = 14
        run.return_value.stdout = "One.zip\tunknown\t1\nOther.zip\tfalse\t0\nTwo.zip\ttrue\t0"
        self.assertEqual(app.windows(), [("Other.zip", False, 0), ("Two.zip", True, 0)])
        self.assertIsNone(app.window("One.zip"))

    @patch.object(replay.time, "sleep", return_value=None)
    def test_an_unrelated_save_prompt_never_gets_a_reply(self, _sleep):
        self.app.window.return_value = ("One.zip – Edited", False, 1)
        self.app.shows.return_value = True
        self.app.use.return_value = SimpleNamespace(returncode=1, stderr="No matching sheet")
        with self.assertRaisesRegex(replay.Failed, "No matching sheet"):
            replay.check_quit(self.app, self.one, nullcontext, "full")
        self.app.use.assert_called_once_with("save-sheet", "One.zip – Edited", "One.zip", "Cancel")
        self.app.press.assert_not_called()
        self.app.ends.assert_not_called()

    @patch.object(replay.time, "sleep", return_value=None)
    def test_full_must_cancel_and_ask_again_before_discarding(self, _sleep):
        question = ("One.zip – Edited", False, 1)
        self.app.window.side_effect = [None, question, ("One.zip – Edited", False, 0), None, question]
        self.app.running.return_value = [self.app.pid]
        replay.check_quit(self.app, self.one, nullcontext, "full")
        self.assertEqual(self.app.window.call_args_list, [call(self.one.name)] * 5)
        self.assertEqual(self.app.menu.call_args_list, [
            call("Archive", "New Folder"), call("ArcForge", "Quit ArcForge"), call("ArcForge", "Quit ArcForge")
        ])
        self.assertEqual(self.app.use.call_args_list, [
            call("save-sheet", question[0], self.one.name, "Cancel"),
            call("save-sheet", question[0], self.one.name, "Don’t Save"),
        ])
        self.app.press.assert_not_called()
        self.app.ends.assert_called_once_with()

    @patch.object(replay.time, "sleep", return_value=None)
    def test_full_never_answers_a_missing_or_minimized_owner(self, _sleep):
        question = (self.one.name, False, 1)
        self.app.running.return_value = [self.app.pid]
        for attempt in (1, 2):
            for bad in [None, (self.one.name, None, 1), (self.one.name, False, 0),
                        (self.one.name, False, 2), (self.one.name, True, 1), ("NotOne.zip", False, 1)]:
                with self.subTest(attempt=attempt, observation=bad):
                    self.app.reset_mock()
                    prefix = [question, (self.one.name, False, 0)] if attempt == 2 else []
                    self.app.window.side_effect = prefix + [bad] * 5 + [question]
                    with self.assertRaisesRegex(replay.Failed, "One.zip"):
                        replay.check_quit(self.app, self.one, nullcontext, "full")
                    cancel = call("save-sheet", self.one.name, self.one.name, "Cancel")
                    self.assertEqual(self.app.use.call_args_list, [cancel] if attempt == 2 else [])
                    self.app.press.assert_not_called()
                    self.app.ends.assert_not_called()

    @patch.object(replay.time, "sleep", return_value=None)
    def test_full_rejects_an_owner_that_returns_to_the_dock(self, _sleep):
        self.app.window.side_effect = [(self.one.name, True, 1), (self.one.name, False, 1)]
        with self.assertRaisesRegex(replay.Failed, "Dock"):
            replay.check_quit(self.app, self.one, nullcontext, "full")
        self.app.window.assert_called_once_with(self.one.name)
        self.app.press.assert_not_called()

    @patch.object(replay.time, "sleep", return_value=None)
    def test_full_keeps_the_zip_after_discarding_the_edit(self, _sleep):
        question = (self.one.name, False, 1)
        self.app.window.side_effect = [question, (self.one.name, False, 0), question]
        self.app.running.return_value = [self.app.pid]
        self.app.ends.side_effect = lambda: self.one.write_bytes(b"changed")
        with self.assertRaisesRegex(replay.Failed, "changed the ZIP"):
            replay.check_quit(self.app, self.one, nullcontext, "full")

    @patch.object(replay.time, "sleep", return_value=None)
    def test_full_rejects_a_write_on_cancel_before_asking_again(self, _sleep):
        self.app.window.side_effect = [(self.one.name, False, 1), (self.one.name, False, 0)]
        self.app.running.return_value = [self.app.pid]

        def change(*args):
            self.one.write_bytes(b"changed")
            return SimpleNamespace(returncode=0, stderr="")

        self.app.use.side_effect = change
        with self.assertRaisesRegex(replay.Failed, "Cancel changed the ZIP"):
            replay.check_quit(self.app, self.one, nullcontext, "full")
        self.app.use.assert_called_once_with("save-sheet", self.one.name, self.one.name, "Cancel")
        self.app.ends.assert_not_called()
