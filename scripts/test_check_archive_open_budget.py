"""The desktop response budgets need three complete independent replays."""

import json
from pathlib import Path
import tempfile
import unittest

import check_archive_open_budget as budget


def report(total):
    return {
        "entries": 100_000,
        "frames": 45,
        "partial_rows": True,
        "first_rows_ms": 360,
        "indexed_ms": total,
        "page_ms": 8,
        "stop_to_next_row_ms": 21,
        "frame_p95_ms": 12,
        "frame_max_ms": 26,
        "filter_ms": [40, 30, 70],
        "select_ms": [10, 20, 12],
    }


class WorkspaceBudget(unittest.TestCase):
    def setUp(self):
        cache = tempfile.TemporaryDirectory()
        self.addCleanup(cache.cleanup)
        self.root = Path(cache.name)

    def replay(self, data, name="index.log", passed=True):
        path = self.root / name
        result = "ok. 1 passed; 0 failed" if passed else "FAILED. 0 passed; 1 failed"
        path.write_text(
            "test tests::workspace_response::measure_workspace_response ... DESKTOP-INDEX | "
            + json.dumps(data) + "\n\ntest result: " + result + "\n", encoding="utf-8"
        )
        return path

    def evaluate(self, totals):
        paths = [self.replay(report(value), str(i)) for i, value in enumerate(totals)]
        return budget.compare([budget.read_workspace(path) for path in paths])

    def test_one_slow_repeat_does_not_fail_the_median(self):
        result = self.evaluate([800, 4000, 9000])
        self.assertEqual(result["over_budget"], [])
        self.assertEqual(result["metrics_ms"]["index.indexed_ms"]["median"], 4000)
        self.assertEqual(result["metrics_ms"]["index.filter_ms"]["samples"], [70] * 3)
        self.assertIsNone(result["metrics_ms"]["index.frame_max_ms"]["limit"])

    def test_two_slow_repeats_are_a_regression(self):
        result = self.evaluate([800, 4001, 9000])
        self.assertEqual(result["over_budget"], ["index.indexed_ms"])

    def test_a_missing_or_malformed_observation_is_not_a_fast_result(self):
        for key, value in [
            ("partial_rows", None), ("partial_rows", "true"), ("partial_rows", False),
            ("entries", 1_000), ("frames", 0), ("filter_ms", [2, 1]),
            ("select_ms", [1, -3, 5]), ("first_rows_ms", 1001),
            ("frame_p95_ms", 27), ("page_ms", True), ("stop_to_next_row_ms", None),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                budget.read_workspace(self.replay({**report(1000), key: value}))

    def test_the_first_row_can_arrive_with_the_full_index(self):
        path = self.replay({**report(802), "first_rows_ms": 802, "partial_rows": False})
        self.assertEqual(budget.read_workspace(path)["index.first_rows_ms"], 802)

    def test_slow_first_row_even_when_the_full_index_passes(self):
        path = self.replay({**report(3600), "first_rows_ms": 3200})
        repeats = [budget.read_workspace(path)] * 3
        self.assertEqual(budget.compare(repeats)["over_budget"], ["index.first_rows_ms"])

    def test_failed_or_duplicated_run_is_not_accepted(self):
        with self.assertRaises(ValueError):
            budget.read_workspace(self.replay(report(600), passed=False))
        path = self.replay(report(600))
        path.write_bytes(path.read_bytes() * 2)
        with self.assertRaises(ValueError):
            budget.read_workspace(path)


if __name__ == "__main__":
    unittest.main()
