#!/usr/bin/env python3
"""Run high-value game contracts against one revision of a local checkout."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
# This is a local selection across CI suites, not a second test registration.
TARGETS = (
    "//crates/xrack-game:game_test",
    "//crates/xrack-game-editor:editor_test",
    "//examples/emberwatch:playthrough_test",
    "//examples/game-editor:studio_test",
    "//examples/game-editor:export_test",
    "//examples/game-editor:watchtower_test",
    "//tests:compiler_test",
    "//tests:interpreter_parity_test",
    "//tests:frame_consistency_test",
)


def snapshot(root: Path) -> tuple[str, dict[str, str]]:
    """Include local edits and new sources. Ignore Bazel outputs and Git internals."""

    def git(*args: str) -> bytes:
        return subprocess.check_output(["git", *args], cwd=root)

    revision = git("rev-parse", "HEAD").decode().strip()
    files = {}
    for name in git(
        "ls-files", "--cached", "--others", "--exclude-standard", "-z"
    ).split(b"\0"):
        if not name:
            continue
        key = os.fsdecode(name)
        p = root / key
        if p.is_symlink():
            files[key] = "link:" + os.readlink(p)
        elif p.is_file():
            digest = hashlib.sha256()
            with p.open("rb") as f:
                for block in iter(lambda: f.read(1 << 20), b""):
                    digest.update(block)
            files[key] = f"{p.stat().st_mode & 0o111}:{digest.hexdigest()}"
    return revision, files


def compare_sources(before, after) -> list[str]:
    errors = []
    if before[0] != after[0]:
        errors.append(f"HEAD moved from {before[0]} to {after[0]}")
    old, new = before[1], after[1]
    changes = sorted(p for p in old.keys() | new.keys() if old.get(p) != new.get(p))
    if changes:
        errors.append(
            f"{len(changes)} source changes during the run: " + ", ".join(changes[:12])
        )
    return errors


def audit(events, targets, repeat):
    """Check individual executions. Retries, missing runs and stale hits are failures."""
    errors = []
    runs = {name: {} for name in targets}
    for event in events:
        result = event.get("testResult")
        if result is None:
            continue
        key = event["id"]["testResult"]
        name = key["label"].lstrip("@")
        if name not in runs:
            continue
        run = key.get("run", 1)
        prefix = f"{name} run {run}"
        if run in runs[name] or key.get("attempt", 1) != 1:
            errors.append(f"{prefix}: duplicate or retried execution")
        status = result.get("status", "UNKNOWN")
        if status != "PASSED":
            errors.append(f"{prefix}: {status}")
        if result.get("cachedLocally") or result.get("executionInfo", {}).get(
            "cachedRemotely"
        ):
            errors.append(f"{prefix}: cached result")
        runs[name][run] = status
    for name, results in runs.items():
        if set(results) != set(range(1, repeat + 1)):
            errors.append(
                f"{name}: expected runs 1 through {repeat}, found {sorted(results)}"
            )
    return runs, errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--repeat",
        type=int,
        default=1,
        help="Independent runs per target, all must pass",
    )
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument(
        "--gpu",
        action="store_true",
        help="Include offscreen golden and retained damage comparisons",
    )
    parser.add_argument(
        "--seed", type=int, help="Replay one decimal u64 seed in all generated cases"
    )
    args = parser.parse_args()
    if args.seed is not None and not 0 <= args.seed < 2**64:
        parser.error("--seed must fit in an unsigned 64-bit integer")
    targets = TARGETS + (("//tests:frame_golden_test",) if args.gpu else ())
    if args.repeat < 1 or args.jobs < 1:
        parser.error("--repeat and --jobs must be positive")
    base = ROOT / ".tools/game-verification"
    base.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(dir=base, prefix="run-"))
    report = out / "report.json"
    print(f"Verification report: {report}", flush=True)
    before = snapshot(ROOT)
    with tempfile.TemporaryDirectory(dir=out) as temp:
        events = Path(temp) / "events.jsonl"
        invocation = [
            "bazel",
            "test",
            "--config=fast-ui",
            "--keep_going",
            "--test_output=errors",
            "--nocache_test_results",
            "--noruns_per_test_detects_flakes",
            "--flaky_test_attempts=1",
            "--local_test_jobs=2",
            f"--jobs={args.jobs}",
            f"--runs_per_test={args.repeat}",
            f"--build_event_json_file={events}",
            *(
                [f"--test_env=XRACK_TEST_SEED={args.seed}"]
                if args.seed is not None
                else []
            ),
            *targets,
        ]
        result = subprocess.run(
            invocation, cwd=ROOT, env={"CARGO_BAZEL_ISOLATED": "false", **os.environ}
        )
        after = snapshot(ROOT)
        errors = compare_sources(before, after)
        if result.returncode:
            errors.append(f"Bazel exited {result.returncode}")
        runs = {}
        try:
            with events.open(encoding="utf-8") as stream:
                runs, issues = audit(
                    (json.loads(line) for line in stream), targets, args.repeat
                )
                errors.extend(issues)
        except (OSError, ValueError, KeyError) as e:
            errors.append(f"Invalid or missing Bazel event stream: {e}")
    identity = hashlib.sha256(
        json.dumps(before[1], sort_keys=True).encode()
    ).hexdigest()
    report.write_text(
        json.dumps(
            {
                "revision": before[0],
                "source_digest": identity,
                "repeat": args.repeat,
                "seed": args.seed,
                "runs": runs,
                "passed": not errors,
                "errors": errors,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    for issue in errors:
        print(issue)
    if not errors:
        print(
            f"Verified {len(targets)} targets x {args.repeat} at {before[0][:12]} ({identity[:12]})"
        )
    return int(bool(errors))


if __name__ == "__main__":
    raise SystemExit(main())
