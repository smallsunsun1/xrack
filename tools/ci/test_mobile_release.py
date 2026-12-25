"""Mobile release planning must never promote an unrelated workflow's SDKs."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from typing import Any
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import mobile_artifacts as mobile

REPO: str = "owner/xrack"
SHA: str = "a" * 40


def run_metadata(**changes: Any) -> dict[str, Any]:
    return {
        "id": 42,
        "path": ".github/workflows/release-preflight.yml",
        "event": "workflow_dispatch",
        "head_branch": "main",
        "head_sha": SHA,
        "status": "completed",
        "conclusion": "success",
        "head_repository": {"full_name": REPO},
        **changes,
    }


def sdk(platform: str, run: int = 42, **changes: Any) -> dict[str, Any]:
    return {
        "name": f"mobile-sdk-{platform}",
        "size_in_bytes": 1024,
        "expired": False,
        "workflow_run": {"id": run, "head_sha": SHA},
        **changes,
    }


class MobileReleaseTest(unittest.TestCase):
    def test_reuse_both_skips_all_builds(self) -> None:
        responses: list[dict[str, Any]] = [
            {"workflow_runs": [run_metadata()]},
            {"artifacts": [sdk("ios"), sdk("android")]},
        ]
        with patch.object(mobile, "api", side_effect=responses) as api:
            self.assertEqual(
                mobile.plan(mobile.sources(REPO, SHA)),
                {"android": "42", "ios": "42", "platforms": "[]"},
            )
            api.assert_any_call(
                f"repos/{REPO}/actions/workflows/release-preflight.yml/runs",
                branch="main",
                event="workflow_dispatch",
                status="success",
                head_sha=SHA,
            )

    def test_build_only_missing_expired_or_untrusted_platform(self) -> None:
        for invalid in (
            [],
            [sdk("ios", expired=True)],
            [sdk("ios", size_in_bytes=0)],
            [sdk("ios", run=55)],
            [sdk("ios", workflow_run={"id": 42, "head_sha": "other"})],
            [sdk("ios"), sdk("ios")],
        ):
            with (
                self.subTest(invalid=invalid),
                patch.object(
                    mobile,
                    "api",
                    side_effect=[
                        {"workflow_runs": [run_metadata()]},
                        {"artifacts": [sdk("android"), *invalid]},
                    ],
                ),
            ):
                self.assertEqual(
                    mobile.plan(mobile.sources(REPO, SHA)),
                    {"android": "42", "platforms": '["ios"]'},
                )

    def test_use_previous_success_for_missing_platform_on_same_commit(self) -> None:
        with patch.object(
            mobile,
            "api",
            side_effect=[
                {"workflow_runs": [run_metadata(), run_metadata(id=40)]},
                {"artifacts": [sdk("ios")]},
                {"artifacts": [sdk("ios", 40), sdk("android", 40)]},
            ],
        ):
            self.assertEqual(mobile.sources(REPO, SHA), {"ios": 42, "android": 40})

    def test_reject_untrusted_runs_before_listing_artifacts(self) -> None:
        runs: list[dict[str, Any]] = [
            run_metadata(path=".github/workflows/ci.yml"),
            run_metadata(event="pull_request"),
            run_metadata(head_branch="testing"),
            run_metadata(head_repository={"full_name": "fork/xrack"}),
            run_metadata(head_sha="b" * 40),
            run_metadata(status="in_progress"),
            run_metadata(conclusion="failure"),
        ]
        with patch.object(mobile, "api", return_value={"workflow_runs": runs}) as api:
            result: dict[str, str] = mobile.plan(mobile.sources(REPO, SHA))
            self.assertEqual(json.loads(result["platforms"]), ["android", "ios"])
            api.assert_called_once()

    def test_api_error_is_not_a_cache_miss(self) -> None:
        with patch.object(
            mobile, "api", side_effect=subprocess.CalledProcessError(1, "gh")
        ):
            with self.assertRaises(subprocess.CalledProcessError):
                mobile.sources(REPO, SHA)

    def test_manual_run_forces_both_builds(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output: Path = Path(directory) / "output"
            env: dict[str, str] = {
                "GITHUB_REPOSITORY": REPO,
                "GITHUB_EVENT_NAME": "workflow_dispatch",
                "GITHUB_OUTPUT": str(output),
                "GITHUB_STEP_SUMMARY": str(Path(directory) / "summary"),
            }
            with patch.dict(os.environ, env), patch.object(mobile, "api") as api:
                mobile.main()
                api.assert_not_called()
            self.assertEqual(
                json.loads(output.read_text().split("=", 1)[1]), ["android", "ios"]
            )
