"""Regression cases for claiming that a rendered width was actually displayed."""
import tempfile
from pathlib import Path
import unittest

from summarize_macos_frame_timeline import first_drawable_width_change, pair_composed_frames, read_drawables


def drawable(layout, registered, displayed, width):
    return {
        "layout": layout,
        "registered": registered,
        "onscreen": displayed,
        "widths": (220, width),
    }


class PresentationTests(unittest.TestCase):
    def test_selects_post_dispatch_layout_in_the_requested_direction(self):
        frames = [
            drawable(10, 20, 40, 350),
            drawable(50, 60, 105, 240),  # Old work displayed after the click.
            drawable(120, 130, 140, 370),  # Wrong direction for a closing Inspector.
            drawable(150, 160, 170, 170),
        ]
        self.assertIs(first_drawable_width_change(frames, 1, False, 100, 110, 200), frames[-1])
        self.assertIsNone(first_drawable_width_change(frames, 1, False, 100, 110, 169))
        self.assertIsNone(first_drawable_width_change(frames[1:], 1, False, 100, 110, 200))

    def test_joins_only_a_present_with_a_layout_inside_its_root_redraw(self):
        events = [
            {"phase": "laid_out_widths", "start": 10, "end": 10, "widths": (220, 350)},
            {"phase": "redraw", "start": 15, "end": 35},
            {"phase": "metal_present", "start": 22, "end": 30},
            {"phase": "redraw", "start": 40, "end": 65},
            {"phase": "laid_out_widths", "start": 44, "end": 44, "widths": (220, 170)},
            {"phase": "metal_present", "start": 50, "end": 60},
        ]
        with tempfile.TemporaryDirectory() as output:
            folder = Path(output)
            (folder / "drawable-presentations.tsv").write_text(
                "discarded=0\nregistered_host_ns\tpresented_host_seconds\n"
                "25\t0.000000032\n55\t0.000000070\n58\t0\n59\t\n"
            )
            frames, counts = read_drawables(folder, events)
        self.assertEqual(frames, [{**drawable(44, 55, 70, 170), "present_return": 60}])
        self.assertEqual(counts, {
            "registered": 4, "paired": 1, "unpaired": 1, "zero_presented_time": 1,
            "missing_callback": 1,
        })


class ComposedFrameTests(unittest.TestCase):
    def setUp(self):
        self.events = [
            {"phase": "redraw", "start": 20, "end": 100},
            {"phase": "laid_out_widths", "start": 30, "frame_id": 1, "widths": (220, 350)},
            {"phase": "laid_out_widths", "start": 40, "frame_id": 2, "widths": (220, 250)},
            {"phase": "metal_present", "start": 60, "end": 85},
            {"phase": "redraw", "start": 110, "end": 200},
            {"phase": "laid_out_widths", "start": 150, "frame_id": 3, "widths": (220, 250)},
            {"phase": "metal_present", "start": 160, "end": 180},
        ]

    @staticmethod
    def frame(id_, timestamp, inspector_width=250):
        return {"frameId": id_, "presentation": timestamp / 1e9, "paneWidths": [221, inspector_width]}

    def test_pairs_by_decoded_id_when_layout_widths_repeat(self):
        frames = [self.frame(None, 65), self.frame(2, 90), self.frame(2, 110), self.frame(3, 190)]
        pairs, counts = pair_composed_frames(frames, self.events)
        self.assertEqual([(row["id"], row["layout"], row["present_call"], row["observed"]) for row in pairs],
                         [(2, 40, 60, 90), (3, 150, 160, 190)])
        self.assertEqual(counts, {"complete": 4, "decoded": 3, "repeated": 1, "unpaired": 0,
                                  "paired_surfaces": 2, "same_id_width_updates": 0})

    def test_retains_pane_change_under_the_same_metal_surface(self):
        frames = [self.frame(2, 90, 350), self.frame(2, 95, 250), self.frame(2, 100, 250)]
        pairs, counts = pair_composed_frames(frames, self.events)
        self.assertEqual([(row["id"], row["observed"], row["observed_widths"][1], row["same_surface_as_previous"])
                          for row in pairs], [(2, 90, 350, False), (2, 95, 250, True)])
        self.assertEqual(counts["paired_surfaces"], 1)
        self.assertEqual(counts["same_id_width_updates"], 1)

    def test_never_assigns_the_present_of_a_superseding_layout(self):
        pairs, counts = pair_composed_frames([self.frame(1, 90)], self.events)
        self.assertEqual(pairs, [])
        self.assertEqual(counts["unpaired"], 1)

    def test_rejects_an_unknown_id_or_an_impossible_host_timestamp(self):
        with self.assertRaisesRegex(ValueError, "unknown frame ID"):
            pair_composed_frames([self.frame(4, 190)], self.events)
        with self.assertRaisesRegex(ValueError, "host timestamps"):
            pair_composed_frames([self.frame(3, 149)], self.events)


if __name__ == "__main__":
    unittest.main()
