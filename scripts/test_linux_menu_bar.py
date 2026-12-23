"""Menu expectations shared by the Linux desktop replays."""

import unittest

from linux_menu_bar import go_round_trip, menu_bar


class LinuxMenuBarTest(unittest.TestCase):
    def test_edit_preferences_does_not_add_a_heading(self):
        for desktops in ("", "GNOME", "KDE-like", "ubuntu:GNOME"):
            with self.subTest(desktops=desktops):
                self.assertEqual(menu_bar(desktops), [
                    ("f", "File"), ("e", "Edit"), ("v", "View"), ("g", "Go"),
                    ("a", "Archive"), ("h", "Help"),
                ])
                self.assertEqual(go_round_trip(desktops), [
                    ("Right", "Archive"), ("Right", "Help"), ("Right", "File"),
                    ("Left", "Help"), ("Left", "Archive"), ("Left", "Go"),
                ])

    def test_plasma_adds_settings_between_archive_and_help_in_both_directions(self):
        for desktops in ("KDE", "ubuntu:kde", "KDE:Other"):
            with self.subTest(desktops=desktops):
                self.assertEqual(menu_bar(desktops), [
                    ("f", "File"), ("e", "Edit"), ("v", "View"), ("g", "Go"),
                    ("a", "Archive"), ("s", "Settings"), ("h", "Help"),
                ])
                self.assertEqual(go_round_trip(desktops), [
                    ("Right", "Archive"), ("Right", "Settings"), ("Right", "Help"), ("Right", "File"),
                    ("Left", "Help"), ("Left", "Settings"), ("Left", "Archive"), ("Left", "Go"),
                ])
