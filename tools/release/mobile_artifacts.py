"""Select verified mobile SDKs for the exact release commit, before starting Bazel."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
from typing import Any
from urllib.parse import urlencode

PLATFORMS: tuple[str, ...] = ("android", "ios")
PREFLIGHT: str = "release-preflight.yml"


def api(path: str, **filters: str) -> dict[str, Any]:
    query: str = urlencode({"per_page": 100, **filters})
    response: bytes = subprocess.check_output(["gh", "api", f"{path}?{query}"])
    return json.loads(response)


def sources(repository: str, commit: str) -> dict[str, int]:
    base: str = f"repos/{repository}/actions"
    runs: dict[str, Any] = api(
        f"{base}/workflows/{PREFLIGHT}/runs",
        branch="main",
        event="workflow_dispatch",
        status="success",
        head_sha=commit,
    )
    selected: dict[str, int] = {}
    for run in runs["workflow_runs"]:
        if not (
            run["path"] == f".github/workflows/{PREFLIGHT}"
            and run["event"] == "workflow_dispatch"
            and run["head_branch"] == "main"
            and run["head_sha"] == commit
            and run["status"] == "completed"
            and run["conclusion"] == "success"
            and (run.get("head_repository") or {}).get("full_name") == repository
        ):
            continue
        run_id: int = int(run["id"])
        artifacts: list[dict[str, Any]] = api(f"{base}/runs/{run_id}/artifacts")[
            "artifacts"
        ]
        for platform in PLATFORMS:
            matches: list[dict[str, Any]] = [
                item for item in artifacts if item["name"] == f"mobile-sdk-{platform}"
            ]
            if len(matches) != 1:
                continue
            item: dict[str, Any] = matches[0]
            origin: dict[str, Any] = item.get("workflow_run") or {}
            if (
                item["expired"] is False
                and item["size_in_bytes"] > 0
                and origin.get("id") == run_id
                and origin.get("head_sha") == commit
            ):
                selected.setdefault(platform, run_id)
        if len(selected) == len(PLATFORMS):
            break
    return selected


def plan(selected: dict[str, int]) -> dict[str, str]:
    missing: list[str] = [name for name in PLATFORMS if name not in selected]
    return {
        "platforms": json.dumps(missing),
        **{name: str(run) for name, run in selected.items()},
    }


def main() -> None:
    repository: str = os.environ["GITHUB_REPOSITORY"]
    selected: dict[str, int] = {}
    if os.environ["GITHUB_EVENT_NAME"] == "push":
        commit: str = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], text=True
        ).strip()
        selected = sources(repository, commit)
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        for key, value in plan(selected).items():
            print(f"{key}={value}", file=output)
    with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as summary:
        for platform in PLATFORMS:
            run: int | None = selected.get(platform)
            source: str = (
                f"[preflight {run}]({os.environ['GITHUB_SERVER_URL']}/{repository}/actions/runs/{run})"
                if run
                else "build and test in this run"
            )
            print(f"- {platform} SDK: {source}", file=summary)


if __name__ == "__main__":
    main()
