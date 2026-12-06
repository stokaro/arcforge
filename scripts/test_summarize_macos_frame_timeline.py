"""Regression cases for claiming that a rendered width was actually displayed."""
import tempfile
from pathlib import Path
import unittest

from summarize_macos_frame_timeline import first_drawable_width_change, read_drawables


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


if __name__ == "__main__":
    unittest.main()
