"""Verify timing confirmation and the minimum history for a comparable run."""

import unittest
from unittest.mock import Mock
import ui_trend


class TrendTests(unittest.TestCase):
    def test_uses_distinct_thresholds_and_requires_reproduction(self) -> None:
        history = [{"submit/p50": 10, "submit/p95": 20}] * 3
        retry = Mock(
            side_effect=[
                {"submit/p50": 10, "submit/p95": 29},
                {"submit/p50": 11, "submit/p95": 27},
            ]
        )
        result = ui_trend.compare({"submit/p50": 14, "submit/p95": 27}, history, retry)
        self.assertEqual(result["confirmed"], ["submit/p95"])
        self.assertEqual(result["measurements"]["submit/p50"], 11)
        self.assertEqual(retry.call_count, 2)

    def test_cold_history_and_normal_variance_do_not_launch_followup_jobs(self) -> None:
        retry = Mock()
        self.assertEqual(
            ui_trend.compare({"a": 4}, [{"a": 1}] * 2, retry)["baseline"], {}
        )
        summary = ui_trend.compare(
            {"a": 12, "b/p95": 13}, [{"a": 10, "b/p95": 10}] * 8, retry
        )
        self.assertEqual(summary["confirmed"], [])
        retry.assert_not_called()

    def test_history_excludes_retries_and_different_machines(self) -> None:
        other = [{"commit": "a", "metrics": {"cost": 1.0}}]
        history = {
            "old": other,
            "current": [
                {"commit": revision, "metrics": {"cost": cost}}
                for revision, cost in [("a", 4.0), ("b", 5.0), ("a", 4.5), ("c", 6.0)]
            ],
        }
        retry = Mock()
        summary = ui_trend.record(history, "current", "b", {"cost": 9.0}, retry)
        self.assertEqual(summary["reference_commits"], ["a", "c"])
        self.assertEqual(summary["baseline"], {})
        self.assertEqual(history["old"], other)
        runs = history["current"]
        self.assertEqual([r["commit"] for r in runs], ["a", "c", "b"])
        self.assertEqual([r["metrics"]["cost"] for r in runs], [4.5, 6.0, 9.0])
        retry.assert_not_called()

    def test_window_and_retention_are_bounded_independently(self) -> None:
        history: dict[str, list[ui_trend.Report]] = {}
        retry = Mock()
        for i in range(1, 33):
            summary = ui_trend.record(
                history, "mac", str(i), {"cost": 100.0 - i}, retry
            )
        self.assertEqual(len(history["mac"]), ui_trend.RETAIN)
        self.assertEqual(summary["reference_commits"], [str(i) for i in range(25, 32)])
        self.assertEqual(summary["baseline"], {"cost": 72.0})
        retry.assert_not_called()

    def test_partial_or_invalid_measurements_are_not_a_baseline(self) -> None:
        sample = {"table": {}, "generation": {}, "ns_per_query": {"bad": float("nan")}}
        with self.assertRaises(KeyError):
            ui_trend.metrics(sample)
        for backend in ("aot", "interpreter"):
            for mode in ("known_row_table", "headless_table"):
                sample["table"][f"{mode}/{backend}"] = {
                    "rows": 10000,
                    **{
                        k: {"p50": 1.0, "p95": 1.2}
                        for k in ("prepare_ms", "immediate_ms", "batch_ms")
                    },
                }
        with self.assertRaises(ValueError):
            ui_trend.metrics(sample)
