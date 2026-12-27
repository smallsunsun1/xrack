"""The release gate accepts only complete, same-run candidates from main."""

from pathlib import Path
import subprocess
import sys
from typing import Any
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
try:
    import candidate
finally:
    sys.path.pop(0)


REPO = "owner/xrack"
SHA = "a" * 40


def run_info(**changes: Any) -> dict[str, Any]:
    return {
        "id": 91, "path": ".github/workflows/release-preflight.yml",
        "head_sha": SHA, "head_branch": "main", "event": "workflow_dispatch",
        "head_repository": {"full_name": REPO}, "status": "completed",
        "conclusion": "success", **changes,
    }


def inventory(run_id: int = 91) -> list[dict[str, Any]]:
    return [
        {"name": name, "expired": False, "size_in_bytes": 4096,
         "workflow_run": {"head_sha": SHA, "id": run_id}}
        for name in sorted(candidate.REQUIRED)
    ]


class CandidateTest(unittest.TestCase):
    def test_complete_candidate(self) -> None:
        self.assertEqual(len(candidate.REQUIRED), 23)
        with patch.object(candidate, "api", side_effect=[
            {"workflow_runs": [run_info()]}, {"artifacts": inventory()},
        ]) as api:
            self.assertEqual(candidate.resolve(REPO, SHA), 91)
            api.assert_any_call(
                f"repos/{REPO}/actions/workflows/release-preflight.yml/runs",
                branch="main", event="workflow_dispatch", status="success", head_sha=SHA,
            )

    def test_ordinary_push_fork_and_failed_candidates_cannot_publish(self) -> None:
        runs = [
            run_info(event="push"), run_info(event="pull_request"),
            run_info(path=".github/workflows/ci.yml"), run_info(head_sha="f" * 40),
            run_info(head_branch="dev"), run_info(head_repository={"full_name": "fork/xrack"}),
            run_info(status="in_progress"), run_info(conclusion="failure"),
            run_info(conclusion="cancelled"),
        ]
        with patch.object(candidate, "api", return_value={"workflow_runs": runs}) as api:
            with self.assertRaises(RuntimeError):
                candidate.resolve(REPO, SHA)
            api.assert_called_once()

    def test_incomplete_or_untrusted_artifacts(self) -> None:
        items = inventory()
        for change in [
            {"expired": True}, {"size_in_bytes": 0}, {"workflow_run": None},
            {"workflow_run": {"id": 92, "head_sha": SHA}},
            {"workflow_run": {"id": 91, "head_sha": "other"}},
        ]:
            invalid = [*items[1:], {**items[0], **change}]
            self.assertEqual(candidate.invalid_artifacts(invalid, 91, SHA), [items[0]["name"]])
        for invalid in (items[1:], items + [items[0]]):
            self.assertEqual(candidate.invalid_artifacts(invalid, 91, SHA), [items[0]["name"]])

    def test_never_merge_partial_runs(self) -> None:
        with patch.object(candidate, "api", side_effect=[
            {"workflow_runs": [run_info(), run_info(id=92)]},
            {"artifacts": inventory()[1:]}, {"artifacts": inventory(92)[:1]},
        ]):
            with self.assertRaises(RuntimeError):
                candidate.resolve(REPO, SHA)

    def test_api_failure_blocks_release(self) -> None:
        with patch.object(candidate, "api", side_effect=subprocess.CalledProcessError(1, "gh")):
            with self.assertRaises(subprocess.CalledProcessError):
                candidate.resolve(REPO, SHA)
            with self.assertRaises(subprocess.CalledProcessError):
                candidate.resolve(REPO, SHA, optional=True)

    def test_duplicate_dispatch_reuses_only_a_complete_run(self) -> None:
        with patch.object(candidate, "api", side_effect=[
            {"workflow_runs": [run_info(id=92), run_info()]},
            {"artifacts": []}, {"artifacts": inventory()},
        ]):
            self.assertEqual(candidate.resolve(REPO, SHA, optional=True), 91)
        with patch.object(candidate, "api", return_value={"workflow_runs": []}):
            self.assertIsNone(candidate.resolve(REPO, SHA, optional=True))
