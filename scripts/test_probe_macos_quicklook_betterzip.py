import unittest

from probe_macos_quicklook_betterzip import observed_provider


class ProviderTests(unittest.TestCase):
    def setUp(self):
        self.finder = {"panel": {"id": 129}, "shown": []}
        self.title = {
            "shows": True, "texts": ["Lifecycle.7z", "source.txt"],
            "capture": {"capture_kind": "native-window", "window_id": 129},
        }

    def test_generic_preview_uses_native_metadata(self):
        self.title["texts"] = ["Lifecycle.7z", "Last modified yesterday"]
        self.assertEqual(observed_provider(self.finder, self.title), "system")

    def test_betterzip_controls_identify_its_panel_with_or_without_rows(self):
        self.finder["shown"] = [{"state": "Complete"}]
        self.title["texts"] = ["Lifecycle.7z", "Extract with Preset"]
        self.assertEqual(observed_provider(self.finder, self.title), "betterzip")
        self.title["texts"].append("source.txt")
        self.assertEqual(observed_provider(self.finder, self.title), "betterzip")

    def test_arcforge_requires_content_of_the_target_panel(self):
        self.assertEqual(observed_provider(self.finder, self.title), "unidentified")
        self.finder["shown"] = [{"state": "Complete"}]
        self.assertEqual(observed_provider(self.finder, self.title), "arcforge")
        self.title["capture"]["window_id"] = 130
        self.assertEqual(observed_provider(self.finder, self.title), "unobserved")

    def test_missing_panel_never_counts_as_observed(self):
        self.finder["panel"] = None
        self.assertEqual(observed_provider(self.finder, self.title), "unobserved")
