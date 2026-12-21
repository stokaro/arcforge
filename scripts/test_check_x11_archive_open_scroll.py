"""Regression cases for X11 focus changes during GTK window creation."""

import subprocess
import unittest
from unittest.mock import patch

import check_x11_archive_open_scroll as replay


def missing_focus():
    return subprocess.CalledProcessError(
        1, ["xdotool", "getactivewindow"],
        stderr="XGetWindowProperty[_NET_ACTIVE_WINDOW] failed (code=1)\nxdo_get_active_window reported an error\n",
    )


DIALOG = "WM_TRANSIENT_FOR: window id # 0x10\n_NET_WM_WINDOW_TYPE = _NET_WM_WINDOW_TYPE_DIALOG\n"


class FocusTest(unittest.TestCase):
    def test_wait_for_chooser_survives_the_gap_between_active_windows(self):
        replies = [missing_focus(), "32", DIALOG, "42", "32"]
        with (patch.object(replay, "active_helper", return_value=42),
              patch.object(replay.time, "sleep") as pause,
              patch.object(subprocess, "check_output", side_effect=replies)):
            self.assertEqual(replay.await_chooser(None, "16"), "32")
        pause.assert_called_once()

    def test_dialog_must_still_have_focus_and_belong_to_the_exact_document(self):
        gone = subprocess.CalledProcessError(1, ["xprop"], stderr="BadWindow (invalid Window parameter)")
        for answers in (
            [missing_focus()], ["16"], ["32", gone],
            ["32", DIALOG.replace("0x10", "0x101")],
            ["32", DIALOG.replace("TYPE_DIALOG", "TYPE_NORMAL")],
            ["32", DIALOG, "33"], ["32", DIALOG, missing_focus()],
        ):
            with self.subTest(answers=answers), patch.object(subprocess, "check_output", side_effect=answers):
                self.assertIsNone(replay.active_dialog("16"))
        with patch.object(subprocess, "check_output", side_effect=["32", DIALOG, "32"]):
            self.assertEqual(replay.active_dialog("16"), "32")

    def test_chooser_must_match_the_requested_helper_or_caption(self):
        for criteria in ({"pid": 42}, {"title": "Choose a folder for extraction"}):
            with patch.object(subprocess, "check_output", side_effect=["32", DIALOG, "43"]):
                self.assertIsNone(replay.active_dialog("16", **criteria))

    def test_other_query_errors_are_fatal(self):
        for error in (
            subprocess.CalledProcessError(1, ["xdotool"], stderr="Can't open display"),
            subprocess.CalledProcessError(2, ["xdotool"], stderr=missing_focus().stderr),
            subprocess.TimeoutExpired(["xdotool"], 7),
        ):
            with self.subTest(error=error), patch.object(subprocess, "check_output", side_effect=error):
                with self.assertRaises(type(error)):
                    replay.active_window()
        error = subprocess.CalledProcessError(1, ["xprop"], stderr="unknown option")
        with patch.object(subprocess, "check_output", side_effect=["32", error]):
            with self.assertRaises(subprocess.CalledProcessError):
                replay.active_dialog("16")
