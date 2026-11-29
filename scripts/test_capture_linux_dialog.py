"""The native alert observer must never accept an unrelated zenity process."""

import io
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import capture_linux_dialog as capture


class ZenityOwnershipTests(unittest.TestCase):
    def setUp(self):
        self.app = {"pid": 41, "parent_pid": 40, "executable": "/build/arcforge", "start_ticks": "10"}
        self.child = {"pid": 42, "parent_pid": 41, "executable": "/usr/bin/zenity", "start_ticks": "11"}

    def inspect(self, identity, command=b"zenity\0--question\0--title\0ArcForge\0"):
        with patch.object(capture, "process_identity", return_value=identity), \
                patch.object(Path, "open", return_value=io.BytesIO(command)):
            return capture.zenity_identity(42, self.app)

    def test_accepts_the_direct_question_child(self):
        self.assertEqual(self.inspect(self.child), self.child)

    def test_rejects_another_applications_zenity(self):
        with self.assertRaisesRegex(capture.CaptureError, "direct zenity child"):
            self.inspect({**self.child, "parent_pid": 99})

    def test_rejects_another_executable_with_the_same_parent(self):
        with self.assertRaisesRegex(capture.CaptureError, "direct zenity child"):
            self.inspect({**self.child, "executable": "/usr/bin/other-dialog"})

    def test_rejects_file_choosers_and_question_text_inside_an_argument(self):
        for command in (b"zenity\0--file-selection\0", b"zenity\0--text=--question\0"):
            with self.subTest(command=command), self.assertRaisesRegex(capture.CaptureError, "question dialog"):
                self.inspect(self.child, command)

    def test_rejects_unbounded_command_lines(self):
        with self.assertRaisesRegex(capture.CaptureError, "bounded question"):
            self.inspect(self.child, b"zenity\0--question\0" + b"x" * 8192)


class ZenityWindowTests(unittest.TestCase):
    def setUp(self):
        # Native X11/process APIs are the boundaries; use the real ownership
        # validator and cancellation loop with an already-observed dialog.
        self.session = capture.X11Capture.__new__(capture.X11Capture)
        self.session.app = {"pid": 41, "executable": "/build/arcforge", "start_ticks": "10"}
        self.session.backend = {"pid": 42, "parent_pid": 41, "executable": "/usr/bin/zenity", "start_ticks": "11"}
        self.session.kind = "message-box"
        self.session.title = "ArcForge"
        self.session.root = SimpleNamespace(id=1)
        self.session.X = SimpleNamespace(IsViewable=2, CurrentTime=0)
        self.session.Xatom = SimpleNamespace(CARDINAL=6, ATOM=4)
        self.session.error = SimpleNamespace(BadWindow=type("BadWindow", (Exception,), {}))
        self.session.protocol = SimpleNamespace(event=SimpleNamespace(ClientMessage=Mock()))
        self.session.display = Mock()
        self.session.revalidate = Mock()
        self.session.window_title = Mock(return_value="ArcForge")
        self.session.atom = {"_NET_WM_WINDOW_TYPE_DIALOG": 1, "WM_DELETE_WINDOW": 2,
                             "WM_PROTOCOLS": 3, "_NET_WM_WINDOW_TYPE_NORMAL": 4}.__getitem__
        self.session.property = Mock(return_value=[1])
        self.parent = Mock(id=99)
        self.parent.get_attributes.return_value = SimpleNamespace(map_state=2)
        self.window = Mock(id=100)
        self.window.get_wm_transient_for.return_value = None
        self.window.get_wm_protocols.return_value = [2]
        self.session.managed_windows = Mock(return_value=[self.parent])
        self.session.number = lambda window, *_: 42 if window.id == 100 else 41

    def verify_window(self, types):
        self.session.property.return_value = types
        with patch.object(capture, "process_identity", side_effect=lambda pid: (
                self.session.app if pid == 41 else self.session.backend)), \
                patch.object(capture, "zenity_identity", return_value=self.session.backend):
            return self.session.verify_owner(self.window)

    def test_unparented_owned_gtk4_question_accepts_exact_normal_type(self):
        self.assertEqual(self.verify_window([4]), self.parent)

    def test_dialog_type_still_accepts_a_verified_parent(self):
        self.window.get_wm_transient_for.return_value = self.parent
        self.assertEqual(self.verify_window([1]), self.parent)

    def test_parented_normal_window_is_not_a_dialog(self):
        self.window.get_wm_transient_for.return_value = self.parent
        with self.assertRaisesRegex(capture.CaptureError, "native dialog"):
            self.verify_window([4])

    def test_missing_unknown_and_mixed_normal_types_are_rejected(self):
        for types in (None, [], [99], [4, 99], [99, 4], [4, 4], [4, 1], [1, 4]):
            with self.subTest(types=types), self.assertRaisesRegex(capture.CaptureError, "native dialog"):
                self.verify_window(types)

    def test_normal_portal_save_panel_is_not_accepted_as_a_zenity_question(self):
        self.session.kind = "save-panel"
        self.session.portal = self.session.backend
        self.window.get_wm_transient_for.return_value = self.parent
        with self.assertRaisesRegex(capture.CaptureError, "native dialog"):
            self.verify_window([4])

    def test_normal_question_still_requires_verified_process_ownership(self):
        self.session.property.return_value = [4]
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "zenity_identity", side_effect=capture.CaptureError("unrelated question")):
            with self.assertRaisesRegex(capture.CaptureError, "unrelated question"):
                self.session.verify_owner(self.window)

    def test_normal_question_still_requires_one_visible_app_window(self):
        self.session.managed_windows.return_value = []
        with self.assertRaisesRegex(capture.CaptureError, "one visible owner window"):
            self.verify_window([4])

    def cancel_after_exit(self):
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "zenity_identity", side_effect=FileNotFoundError("zenity exited")), \
                patch.object(capture.time, "sleep"), \
                patch.object(capture.time, "monotonic", side_effect=[0, 1, 2]):
            return self.session.cancel(self.window, {})

    def test_process_exit_before_unmap_still_observes_window_closure(self):
        self.window.get_attributes.side_effect = [SimpleNamespace(map_state=2), SimpleNamespace(map_state=0)]
        result = self.cancel_after_exit()
        self.assertEqual(result["closure_observation"], "unmapped")
        self.assertTrue(result["window_closed"])
        self.assertEqual(self.window.get_attributes.call_count, 2)

    def test_process_exit_before_destroy_still_observes_bad_window(self):
        self.window.get_attributes.side_effect = [SimpleNamespace(map_state=2), self.session.error.BadWindow()]
        self.assertEqual(self.cancel_after_exit()["closure_observation"], "destroyed")

    def test_process_disappearance_alone_is_not_window_closure(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "zenity_identity", side_effect=FileNotFoundError("zenity exited")), \
                patch.object(capture.time, "sleep"), \
                patch.object(capture.time, "monotonic", side_effect=[0, 1, 6]):
            with self.assertRaisesRegex(capture.CaptureError, "did not close"):
                self.session.cancel(self.window, {})

    def test_reused_process_identity_is_still_rejected(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "zenity_identity", return_value={**self.session.backend, "start_ticks": "12"}):
            with self.assertRaisesRegex(capture.CaptureError, "identity changed"):
                self.session.cancel(self.window, {})

    def test_disappearing_app_is_not_treated_as_a_closing_zenity(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        with patch.object(capture, "process_identity", side_effect=FileNotFoundError("ArcForge exited")):
            with self.assertRaises(FileNotFoundError):
                self.session.cancel(self.window, {})

    def test_missing_backend_is_rejected_outside_cancellation(self):
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "zenity_identity", side_effect=FileNotFoundError("zenity exited")):
            with self.assertRaises(FileNotFoundError):
                self.session.verify_owner(self.window)


if __name__ == "__main__":
    unittest.main()
