"""Menu expectations shared by the Linux desktop replays."""

import unittest

from linux_menu_bar import go_round_trip, menu_bar


class LinuxMenuBarTest(unittest.TestCase):
    def test_edit_preferences_does_not_add_a_heading(self):
        for desktops in ("", "GNOME", "KDE-like", "ubuntu:GNOME"):
            with self.subTest(desktops=desktops):
                self.assertEqual(menu_bar(desktops), [
                    ("f", "File"), ("e", "Edit"), ("v", "View"), ("g", "Go"), ("h", "Help"),
                ])
                self.assertEqual(go_round_trip(desktops), [
                    ("Right", "Help"), ("Right", "File"), ("Left", "Help"), ("Left", "Go"),
                ])

    def test_plasma_adds_settings_between_go_and_help_in_both_directions(self):
        for desktops in ("KDE", "ubuntu:kde", "KDE:Other"):
            with self.subTest(desktops=desktops):
                self.assertEqual(menu_bar(desktops), [
                    ("f", "File"), ("e", "Edit"), ("v", "View"), ("g", "Go"), ("s", "Settings"), ("h", "Help"),
                ])
                self.assertEqual(go_round_trip(desktops), [
                    ("Right", "Settings"), ("Right", "Help"), ("Right", "File"),
                    ("Left", "Help"), ("Left", "Settings"), ("Left", "Go"),
                ])
