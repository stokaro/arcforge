import unittest

from probe_macos_quicklook_betterzip import EXTENSION_ID, observed_provider


class ProviderTests(unittest.TestCase):
    def setUp(self):
        self.finder = {"panel": {"id": 129}, "shown": []}
        self.title = {
            "shows": True, "texts": ["Lifecycle.7z", "source.txt"],
            "capture": {"capture_kind": "native-window", "window_id": 129},
        }

    def test_a_competitor_launch_without_a_visible_member_does_not_pass_for_its_preview(self):
        self.title["texts"] = ["Lifecycle.7z", "Last modified yesterday"]
        self.assertEqual(observed_provider(self.finder, self.title, [EXTENSION_ID]), "system")

    def test_either_provider_requires_content_of_the_target_panel(self):
        self.assertEqual(observed_provider(self.finder, self.title, [EXTENSION_ID]), "betterzip")
        self.finder["shown"] = [{"state": "Complete"}]
        self.assertEqual(observed_provider(self.finder, self.title, [EXTENSION_ID]), "arcforge")
        self.title["capture"]["window_id"] = 130
        self.assertEqual(observed_provider(self.finder, self.title, [EXTENSION_ID]), "unobserved")

    def test_missing_panel_never_counts_as_observed(self):
        self.finder["panel"] = None
        self.assertEqual(observed_provider(self.finder, self.title, []), "unobserved")
