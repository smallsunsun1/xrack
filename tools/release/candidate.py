"""Resolve one complete, verified candidate run for the checked-out commit."""

import argparse
from collections import Counter
import os
import subprocess
from typing import Any

from mobile_artifacts import PREFLIGHT, api


HOSTS = {
    "macos-26": "aarch64-apple-darwin",
    "ubuntu-24.04": "x86_64-unknown-linux-gnu",
    "ubuntu-24.04-arm": "aarch64-unknown-linux-gnu",
    "windows-2025": "x86_64-pc-windows-msvc",
    "windows-11-arm": "aarch64-pc-windows-msvc",
}
REQUIRED = {
    "cargo-packages", "mobile-sdk-android", "mobile-sdk-ios",
    *(f"xrackc-{os_name}" for os_name in HOSTS),
    *(f"{prefix}-{target}" for target in HOSTS.values()
      for prefix in ("xrack-cpp-sdk", "vscode-vsix", "xrack-python")),
}


def invalid_artifacts(items: list[dict[str, Any]], run_id: int, sha: str) -> list[str]:
    counts = Counter(item.get("name") for item in items)
    valid: set[str] = set()
    for item in items:
        origin = item.get("workflow_run") or {}
        name = item.get("name")
        if (
            name in REQUIRED
            and counts[name] == 1
            and item.get("expired") is False
            and item.get("size_in_bytes", 0) > 0
            and origin.get("id") == run_id
            and origin.get("head_sha") == sha
        ):
            valid.add(name)
    return sorted(REQUIRED - valid)


def check_inventory(repository: str, run_id: int, sha: str) -> list[str]:
    result = api(f"repos/{repository}/actions/runs/{run_id}/artifacts")
    return invalid_artifacts(result["artifacts"], run_id, sha)


def resolve(repository: str, sha: str, *, optional: bool = False) -> int | None:
    result = api(
        f"repos/{repository}/actions/workflows/{PREFLIGHT}/runs",
        branch="main", event="workflow_dispatch", status="success", head_sha=sha,
    )
    rejected: list[str] = []
    for run in result["workflow_runs"]:
        if (
            run.get("path") == f".github/workflows/{PREFLIGHT}"
            and run.get("event") == "workflow_dispatch"
            and run.get("head_branch") == "main"
            and run.get("head_sha") == sha
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
            and (run.get("head_repository") or {}).get("full_name") == repository
        ):
            run_id = int(run["id"])
            missing = check_inventory(repository, run_id, sha)
            if not missing:
                return run_id
            rejected.append(f"{run_id} missing or invalid: {', '.join(missing)}")
    if optional:
        return None
    raise RuntimeError(
        f"No complete Release candidate checks run on main for {sha}. "
        "Run or retry the candidate workflow before tagging. " + " ".join(rejected)
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check-current", action="store_true")
    mode.add_argument("--find-existing", action="store_true")
    args = parser.parse_args()
    repo = os.environ["GITHUB_REPOSITORY"]
    sha = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    if args.check_current:
        run_id = int(os.environ["GITHUB_RUN_ID"])
        if sha != os.environ["GITHUB_SHA"] or os.environ["GITHUB_REF"] != "refs/heads/main":
            raise SystemExit("Candidate must use the main commit selected at dispatch")
        missing = check_inventory(repo, run_id, sha)
        if missing:
            raise SystemExit(f"Missing or invalid artifacts: {', '.join(missing)}")
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(f"Verified {len(REQUIRED)} release artifacts at `{sha}`.", file=summary)
    elif args.find_existing:
        previous = resolve(repo, sha, optional=True)
        if previous is not None:
            print(previous)
    else:
        print(resolve(repo, sha))


if __name__ == "__main__":
    main()
