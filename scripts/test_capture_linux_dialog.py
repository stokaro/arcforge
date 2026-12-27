"""The native alert observer must never accept an unrelated alert process."""

import io
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import capture_linux_dialog as capture


class WorkspaceOwnershipTests(unittest.TestCase):
    def setUp(self):
        self.window = Mock(id=100)
        self.window.get_wm_transient_for.return_value = None
        self.session = capture.X11Capture.__new__(capture.X11Capture)
        self.session.kind = "workspace"
        self.session.portal = {"pid": 45}
        self.session.title = "Field notes.zip — ArcForge"
        self.session.window_title = Mock(return_value=self.session.title)
        self.session.Xatom = Mock()
        self.session.app = {"pid": 42, "start_ticks": "99"}
        self.session.number = Mock(return_value=42)
        self.session.frame = Mock(return_value=Mock(id=200))
        identity = patch.object(capture, "process_identity", return_value=self.session.app)
        self.process = identity.start()
        self.addCleanup(identity.stop)

    def test_workspace_uses_the_process_and_frame_instead_of_a_transient_dialog(self):
        self.assertEqual(self.session.verify_owner(self.window).id, 200)
        self.window.get_wm_transient_for.return_value = Mock(id=40)
        with self.assertRaises(capture.CaptureError):
            self.session.verify_owner(self.window)

    def test_reject_foreign_same_title_window_and_reused_pid(self):
        self.session.number.return_value = 43
        with self.assertRaises(capture.CaptureError):
            self.session.verify_owner(self.window)
        self.session.number.return_value = 42
        self.process.return_value = {"pid": 42, "start_ticks": "100"}
        with self.assertRaises(capture.CaptureError):
            self.session.verify_owner(self.window)


class ZenityOwnershipTests(unittest.TestCase):
    def setUp(self):
        self.app = {"pid": 41, "parent_pid": 40, "executable": "/build/arcforge", "start_ticks": "10"}
        self.child = {"pid": 42, "parent_pid": 41, "executable": "/usr/bin/zenity", "start_ticks": "11"}

    def inspect(self, identity, command=b"zenity\0--question\0--title\0ArcForge\0",
                progress_pid=None):
        with patch.object(capture, "process_identity", return_value=identity), \
                patch.object(Path, "open", return_value=io.BytesIO(command)):
            return capture.alert_identity(42, self.app, progress_pid)

    def test_accepts_the_direct_question_child(self):
        self.assertEqual(self.inspect(self.child), self.child)

    def test_rejects_another_applications_zenity(self):
        with self.assertRaisesRegex(capture.CaptureError, "direct alert child"):
            self.inspect({**self.child, "parent_pid": 99})

    def test_rejects_another_executable_with_the_same_parent(self):
        with self.assertRaisesRegex(capture.CaptureError, "direct alert child"):
            self.inspect({**self.child, "executable": "/usr/bin/other-dialog"})

    def test_rejects_file_choosers_and_question_text_inside_an_argument(self):
        for command in (b"zenity\0--file-selection\0", b"zenity\0--text=--question\0"):
            with self.subTest(command=command), self.assertRaisesRegex(capture.CaptureError, "question dialog"):
                self.inspect(self.child, command)

    def test_rejects_unbounded_command_lines(self):
        with self.assertRaisesRegex(capture.CaptureError, "bounded question"):
            self.inspect(self.child, b"zenity\0--question\0" + b"x" * 8192)

    def test_accepts_the_gtk_helper_installed_next_to_the_application(self):
        helper = {**self.child, "executable": "/build/arcforge-alert-gtk"}
        command = b"arcforge-alert-gtk\0--heading=Save?\0--body=\0"
        self.assertEqual(self.inspect(helper, command), helper)

    def test_progress_requires_the_exact_owned_helper_and_mode(self):
        helper = {**self.child, "executable": "/build/arcforge-alert-gtk"}
        progress = b"arcforge-alert-gtk\0--extraction-progress\0"
        self.assertEqual(self.inspect(helper, progress, 42), helper)
        for command, expected in ((progress, 43), (progress, None),
                                  (b"arcforge-alert-gtk\0--heading=Extract Archive\0", 42)):
            with self.subTest(command=command, pid=expected), self.assertRaises(capture.CaptureError):
                self.inspect(helper, command, expected)

    def test_rejects_a_gtk_helper_elsewhere_or_without_a_question(self):
        command = b"arcforge-alert-gtk\0--heading=Save?\0"
        with self.assertRaisesRegex(capture.CaptureError, "direct alert child"):
            self.inspect({**self.child, "executable": "/tmp/arcforge-alert-gtk"}, command)
        with self.assertRaisesRegex(capture.CaptureError, "question dialog"):
            self.inspect({**self.child, "executable": "/build/arcforge-alert-gtk"},
                         b"arcforge-alert-gtk\0--body=--heading=x\0")


class ZenityCancellationTests(unittest.TestCase):
    def setUp(self):
        # Native X11/process APIs are the boundaries; use the real ownership
        # validator and cancellation loop with an already-observed dialog.
        self.session = capture.X11Capture.__new__(capture.X11Capture)
        self.session.app = {"pid": 41, "executable": "/build/arcforge", "start_ticks": "10"}
        self.session.backend = {"pid": 42, "parent_pid": 41, "executable": "/usr/bin/zenity", "start_ticks": "11"}
        self.session.kind = "message-box"
        self.session.title = "ArcForge"
        self.session.root = SimpleNamespace(id=1)
        self.session.progress_pid = None
        self.session.X = SimpleNamespace(IsViewable=2, CurrentTime=0)
        self.session.Xatom = SimpleNamespace(CARDINAL=6, ATOM=4)
        self.session.error = SimpleNamespace(BadWindow=type("BadWindow", (Exception,), {}))
        self.session.protocol = SimpleNamespace(event=SimpleNamespace(ClientMessage=Mock()))
        self.session.display = Mock()
        self.session.revalidate = Mock()
        self.session.window_title = Mock(return_value="ArcForge")
        self.session.atom = {
            "_NET_WM_WINDOW_TYPE_DIALOG": 1, "WM_DELETE_WINDOW": 2, "WM_PROTOCOLS": 3,
            "_NET_WM_WINDOW_TYPE_NORMAL": 5, "_NET_WM_WINDOW_TYPE_UTILITY": 7,
            "_NET_WM_STATE_MODAL": 9,
        }.__getitem__
        self.session.property = Mock(return_value=[1])
        self.parent = Mock(id=99)
        self.parent.get_attributes.return_value = SimpleNamespace(map_state=2)
        self.window = Mock(id=100)
        self.window.get_wm_transient_for.return_value = None
        self.window.get_wm_protocols.return_value = [2]
        self.session.managed_windows = Mock(return_value=[self.parent])
        self.session.number = lambda window, *_: 42 if window.id == 100 else 41

    def identity_after_backend_exit(self, pid):
        if pid == self.session.app["pid"]:
            return self.session.app
        raise FileNotFoundError("zenity exited")

    def cancel_after_exit(self):
        with patch.object(capture, "process_identity", side_effect=self.identity_after_backend_exit), \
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

    def test_closing_gtk_review_waits_for_unmap_after_its_command_line_disappears(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        self.window.get_wm_transient_for.return_value = self.parent
        self.window.get_attributes.side_effect = [
            SimpleNamespace(map_state=2),
            SimpleNamespace(map_state=0),
        ]
        identities = {41: self.session.app, 42: self.session.backend}
        with patch.object(capture, "process_identity", side_effect=identities.__getitem__), \
                patch.object(Path, "open", return_value=io.BytesIO(b"")), \
                patch.object(capture.time, "sleep"):
            result = self.session.wait_for_close(self.window, 5, "WM_DELETE_WINDOW")
        self.assertEqual(result["closure_observation"], "unmapped")
        self.assertEqual(self.window.get_attributes.call_count, 2)

    def test_native_open_enters_the_fixture_and_waits_for_the_same_window(self):
        fixture = Path("/capture/Agenda.txt")
        observed = {"parent_window_id": self.parent.id}
        with patch.object(self.session, "press") as press, patch.object(self.session, "wait_for_close") as wait:
            self.session.open_agenda(self.window, observed, fixture)
        self.assertEqual([operation.args[2:] for operation in press.call_args_list], [
            ("key", "--clearmodifiers", "ctrl+l"),
            ("type", "--clearmodifiers", "--", str(fixture)),
            ("key", "--clearmodifiers", "Return"),
        ])
        wait.assert_called_once_with(self.window, capture.CANCEL_SECONDS, "GTK FileChooser Open")

    def test_stage_mnemonic_is_rejected_for_the_unverified_backend(self):
        with patch.object(self.session, "press") as press:
            with self.assertRaisesRegex(capture.CaptureError, "requires ArcForge"):
                self.session.stage_changes(self.window, {})
        press.assert_not_called()

    def test_stage_mnemonic_rejects_other_owned_gtk_reviews(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        with patch.object(self.session, "press") as press, patch.object(
            Path, "open", return_value=io.BytesIO(
                b"--heading=Save this ZIP copy?\0--response=action-0:suggested:_Save Copy\0"
            )
        ):
            with self.assertRaisesRegex(capture.CaptureError, "requested heading and action"):
                self.session.stage_changes(self.window, {})
        press.assert_not_called()

    def test_alert_mnemonic_checks_exact_native_review_and_button(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        heading, response = "Repaired “Notes.rar”.", "action-0:suggested:Open _Repaired Archive"
        key, label = "r", "Open Repaired Archive"
        for actual_heading, actual_id, valid in (
            ("Extraction complete", "action-0", False),
            (heading, "action-1", False),
            (heading, "action-0", True),
        ):
            command = f"--heading={actual_heading}\0--response={actual_id}:suggested:Open _Repaired Archive\0".encode()
            with self.subTest(command=command), patch.object(Path, "open", return_value=io.BytesIO(command)), \
                    patch.object(self.session, "press") as press, patch.object(self.session, "wait_for_close") as wait:
                observed = {"parent_window_id": self.parent.id}
                if valid:
                    self.session.activate_alert_action(self.window, observed, heading, response, key, f"GTK {label}")
                    press.assert_called_once_with(self.window, observed, "key", "--clearmodifiers", "alt+r")
                    wait.assert_called_once_with(self.window, capture.CANCEL_SECONDS, "GTK Open Repaired Archive")
                else:
                    with self.assertRaisesRegex(capture.CaptureError, "requested heading and action"):
                        self.session.activate_alert_action(self.window, observed, heading, response, key, f"GTK {label}")
                    press.assert_not_called()
                    wait.assert_not_called()

    def test_memory_consent_checks_the_owned_question_and_matching_button(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        for action, heading, button in (
            ("OpenAnyway", "“Long Window.zst” needs 514 MiB of memory to open.",
             "Open _Anyway"),
            ("Continue", "Allow ArcForge to use 514 MiB of memory?", "_Continue"),
        ):
            expected_heading, response, label = capture.MEMORY_ACTIONS[action]
            for actual_button in (button, "_Cancel"):
                command = (
                    f"--heading={heading}\0--response=action-0:suggested:{actual_button}\0"
                    "--default=action-0\0"
                ).encode()
                with self.subTest(action=action, button=actual_button), patch.object(
                    Path, "open", return_value=io.BytesIO(command)
                ), patch.object(self.session, "press") as press, patch.object(
                    self.session, "wait_for_close"
                ) as wait:
                    def activate():
                        self.session.activate_alert_action(
                            self.window, {}, expected_heading, response, None,
                            f"GTK {label}", default="action-0")
                    if actual_button == button:
                        activate()
                        press.assert_called_once_with(
                            self.window, {}, "key", "--clearmodifiers", "Return")
                        wait.assert_called_once_with(
                            self.window, capture.CANCEL_SECONDS, f"GTK {label}")
                    else:
                        with self.assertRaisesRegex(capture.CaptureError, "requested heading and action"):
                            activate()
                        press.assert_not_called()
                        wait.assert_not_called()

    def test_report_done_checks_the_default_response_before_sending_input(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        for default in (b"action-0", b"dismiss"):
            command = b"--heading=Extraction complete\0--response=dismiss:default:_Done\0--default=" + default + b"\0"
            with self.subTest(default=default), patch.object(Path, "open", return_value=io.BytesIO(command)), \
                    patch.object(self.session, "press") as press, patch.object(self.session, "wait_for_close") as wait:
                def done():
                    self.session.activate_alert_action(self.window, {}, "Extraction complete",
                                                       "dismiss:default:_Done", "d", "GTK Done", default="dismiss")
                if default == b"dismiss":
                    done()
                    press.assert_called_once_with(self.window, {}, "key", "--clearmodifiers", "alt+d")
                    wait.assert_called_once_with(self.window, capture.CANCEL_SECONDS, "GTK Done")
                else:
                    with self.assertRaises(capture.CaptureError):
                        done()
                    press.assert_not_called()

    def test_password_prompt_requires_the_gtk_alert_with_one_password_field(self):
        for executable, command, valid in (
            ("/build/arcforge-alert-gtk",
             "--heading=Enter the password for “locked.rar”.\0--body=x\0--field=Password\0", True),
            ("/build/arcforge-alert-gtk",
             "--heading=Enter a password\0--field=Password\0--confirm=Confirm Password\0", False),
            ("/build/arcforge-alert-gtk", "--heading=Save?\0--body=--field=Password\0", False),
            ("/usr/bin/zenity", "--forms\0--add-password=Password\0", False),
        ):
            self.session.backend["executable"] = executable
            with self.subTest(command=command), patch.object(
                Path, "open", return_value=io.BytesIO(command.encode())
            ):
                if valid:
                    self.session.verify_password_prompt()
                else:
                    with self.assertRaises(capture.CaptureError):
                        self.session.verify_password_prompt()

    def test_expiry_observation_closes_without_sending_input(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=0)
        result = self.session.wait_for_close(self.window, 22, "observed application dismissal")
        self.assertEqual(result["method"], "observed application dismissal")
        self.assertTrue(result["window_closed"])
        self.window.send_event.assert_not_called()

    def test_process_disappearance_alone_is_not_window_closure(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        with patch.object(capture, "process_identity", side_effect=self.identity_after_backend_exit), \
                patch.object(capture.time, "sleep"), \
                patch.object(capture.time, "monotonic", side_effect=[0, 1, 6]):
            with self.assertRaisesRegex(capture.CaptureError, "did not close"):
                self.session.cancel(self.window, {})

    def test_reused_process_identity_is_still_rejected(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        identities = {41: self.session.app, 42: {**self.session.backend, "start_ticks": "12"}}
        with patch.object(capture, "process_identity", side_effect=identities.__getitem__):
            with self.assertRaisesRegex(capture.CaptureError, "identity changed"):
                self.session.cancel(self.window, {})

    def test_disappearing_app_is_not_treated_as_a_closing_zenity(self):
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        with patch.object(capture, "process_identity", side_effect=FileNotFoundError("ArcForge exited")):
            with self.assertRaises(FileNotFoundError):
                self.session.cancel(self.window, {})

    def verify_with_type(self, window_type, state=(9,)):
        self.session.property = lambda window, name, *_: (
            list(state) if name == "_NET_WM_STATE" else [window_type])
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "alert_identity", return_value=self.session.backend):
            return self.session.verify_owner(self.window)

    def test_first_progress_observation_keeps_the_expected_helper_identity(self):
        helper = {**self.session.backend, "executable": "/build/arcforge-alert-gtk"}
        self.session.backend = None
        self.session.progress_pid = helper["pid"]
        self.session.verify_owner = Mock(return_value=self.parent)
        self.window.get_attributes.return_value = SimpleNamespace(map_state=2)
        self.window.get_wm_class.return_value = ("arcforge-alert-gtk", "ArcForge")
        self.session.frame = Mock(return_value=self.parent)
        self.session.bounds = Mock(return_value={"x": 0, "y": 0, "width": 420, "height": 260})
        self.session.screen = SimpleNamespace(width_in_pixels=1280, height_in_pixels=850)
        self.session.property = Mock(return_value=[1, 1, 1, 1])
        self.session.undecorated = Mock(return_value=False)
        self.session.unobscured = Mock(return_value=True)
        self.session.focused = Mock(return_value=True)
        with patch.object(capture, "process_identity", return_value=helper), \
                patch.object(Path, "open", return_value=io.BytesIO(
                    b"arcforge-alert-gtk\0--extraction-progress\0")):
            observation = self.session.observe(self.window)
        self.assertEqual(self.session.backend, helper)
        self.assertEqual(observation["parent_window_id"], self.parent.id)

    def test_a_gtk4_question_without_a_transient_parent_is_accepted(self):
        # zenity 4 has no transient parent, so GTK 4 gives it the normal type.
        self.assertIs(self.verify_with_type(5), self.parent)
        self.assertIs(self.verify_with_type(1), self.parent)

    def test_the_gtk_helper_must_be_a_transient_dialog(self):
        # The helper sets the transient parent and the dialog type itself, so
        # neither the owner-window search nor the normal type applies to it.
        self.session.backend = {**self.session.backend, "executable": "/build/arcforge-alert-gtk"}
        with self.assertRaisesRegex(capture.CaptureError, "not transient"):
            self.verify_with_type(1)
        self.window.get_wm_transient_for.return_value = self.parent
        self.assertIs(self.verify_with_type(1), self.parent)
        with self.assertRaisesRegex(capture.CaptureError, "not identified as a native dialog"):
            self.verify_with_type(5)
        with self.assertRaisesRegex(capture.CaptureError, "not modal"):
            self.verify_with_type(1, state=())

    def test_gtk_helper_can_drop_modality_before_its_window_unmaps(self):
        self.session.backend["executable"] = "/build/arcforge-alert-gtk"
        self.window.get_wm_transient_for.return_value = self.parent
        self.assertIs(self.verify_with_type(1), self.parent)
        self.session.property = lambda window, name, *_: [] if name == "_NET_WM_STATE" else [1]
        self.window.get_attributes.side_effect = [
            SimpleNamespace(map_state=2),
            SimpleNamespace(map_state=0),
        ]
        identities = {41: self.session.app, 42: self.session.backend}
        with patch.object(capture, "process_identity", side_effect=identities.__getitem__), \
                patch.object(capture.time, "sleep"):
            result = self.session.wait_for_close(self.window, 5, "GTK Store")
        self.assertEqual(result["closure_observation"], "unmapped")
        self.assertEqual(self.window.get_attributes.call_count, 2)

    def test_other_window_types_are_rejected(self):
        with self.assertRaisesRegex(capture.CaptureError, "not identified as a native dialog"):
            self.verify_with_type(7)

    def test_a_save_panel_still_needs_the_dialog_type(self):
        # The normal type is allowed for the zenity question only.
        self.session.kind = "save"
        self.session.portal = {"pid": 42, "executable": "/usr/libexec/xdg-desktop-portal-gtk", "start_ticks": "12"}
        self.window.get_wm_transient_for.return_value = self.parent
        identities = {41: self.session.app, 42: self.session.portal}
        for window_type, accepted in [(1, True), (5, False)]:
            self.session.property = Mock(return_value=[window_type])
            with patch.object(capture, "process_identity", side_effect=identities.__getitem__):
                if accepted:
                    self.assertIs(self.session.verify_owner(self.window), self.parent)
                else:
                    with self.assertRaisesRegex(capture.CaptureError, "not identified as a native dialog"):
                        self.session.verify_owner(self.window)

    def test_only_a_request_for_no_decorations_counts_as_client_side(self):
        for hints, expected in [
            ([2, 0, 0, 0, 0], True),  # decorations flag set, none wanted
            ([2, 0, 1, 0, 0], False),  # decorations wanted
            ([0, 0, 0, 0, 0], False),  # decorations field not in use
            (None, False),
        ]:
            self.session.property = Mock(return_value=hints)
            self.assertEqual(self.session.undecorated(self.window), expected, hints)

    def test_missing_backend_is_rejected_outside_cancellation(self):
        with patch.object(capture, "process_identity", return_value=self.session.app), \
                patch.object(capture, "alert_identity", side_effect=FileNotFoundError("zenity exited")):
            with self.assertRaises(FileNotFoundError):
                self.session.verify_owner(self.window)


if __name__ == "__main__":
    unittest.main()
