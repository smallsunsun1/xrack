"""Select the host regressions for one complete main-branch push."""

import argparse
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "dev"))

from target_graph import TargetGraph
from xrack_dev import CheckPlan, PARITY

ROOT = Path(__file__).resolve().parents[2]

# Always exercise both execution backends, including pushes that move files
# across packages. Only select additional tests from ordinary Linux suites.
REQUIRED = {
    "//crates/xrack-runtime:property_test",
    "//crates/xrack-layout:layout_test",
    "//crates/xrack-interpreter:interpreter_test",
    PARITY,
    "//tests:host_behavior_test",
}
GROUPS = ("core", "regression", "games_smoke", "editor", "hosts")
MAX_FANOUT = 16
MEDIA_INPUTS = (
    "bazel/media.",
    "bazel/ffmpeg_",
    "crates/xrack-media/",
    "crates/xrack-runtime/src/host/media/",
    "crates/xrack-platform-winit/src/video_capture",
    "examples/media/",
    "examples/voice/",
    "tests/media/",
)


def batches_for(targets: list[str], files: list[str] | None) -> list[list[str]]:
    # The default FFmpeg graph omits the input protocols required by these
    # suites. Avoid changing the configuration of ordinary host tests.
    batches = [targets]
    if files and any(path.startswith(MEDIA_INPUTS) for path in files):
        batches.append(["--config=media", "//tests:ci_media", "//tests:ci_voice"])
    return batches


def select_tests(
    graph: TargetGraph, files: list[str] | None, root: Path = ROOT
) -> tuple[list[str], int]:
    eligible = set().union(*(graph.inputs[f"//tests:ci_{group}"] for group in GROUPS))
    eligible &= graph.tests
    if missing := REQUIRED - eligible:
        raise ValueError(
            f"Missing main checks in the test inventory: {sorted(missing)}"
        )
    if files is None:
        return sorted(REQUIRED | (graph.inputs["//tests:ci_core"] & eligible)), 0
    affected = set(graph.affected_tests(root, files)) & eligible
    # A runtime change reaches hundreds of tests. Keep the domain-specific
    # rules and directly edited tests, deferring the complete graph to nightly.
    selected = set(REQUIRED)
    selected.update(set(CheckPlan.for_files(files).tests) & eligible)
    if len(affected) <= MAX_FANOUT:
        selected.update(affected)
    else:
        edited = set(files)
        for label in affected:
            package = label[2:].split(":")[0]
            prefix = f"//{package}:"
            if any(
                item.startswith(prefix) and f"{package}/{item[len(prefix) :]}" in edited
                for item in graph.inputs[label]
            ):
                selected.add(label)
    return sorted(selected), len(affected - selected)


def changed_files(before: str) -> list[str] | None:
    result = subprocess.run(
        [
            "git",
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            f"{before}^{{commit}}",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if result.returncode:
        # Fall back to the complete core suite for rewritten history.
        return None
    raw = subprocess.check_output(
        [
            "git",
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            result.stdout.strip(),
            "HEAD",
            "--",
        ],
        cwd=ROOT,
    )
    return [
        name.decode("utf-8", "surrogateescape") for name in raw.split(b"\0") if name
    ]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True)
    parser.add_argument("--run", action="store_true")
    options = parser.parse_args()
    graph = TargetGraph.load(ROOT, include_tools=True)
    files = changed_files(options.before)
    targets, deferred = select_tests(graph, files)
    count = len(files) if files is not None else "unknown"
    print(
        f"{count} files, {len(targets)} selected tests, {deferred} additional tests deferred to nightly",
        flush=True,
    )
    batches = batches_for(targets, files)
    failures = 0
    for batch in batches:
        print(*batch, sep="\n", flush=True)
        if not options.run:
            continue
        result = subprocess.run(
            [
                "bazel",
                "test",
                "--jobs=4",
                "--local_test_jobs=2",
                "--lockfile_mode=update",
                "--test_output=errors",
                "--keep_going",
                *batch,
            ],
            cwd=ROOT,
            check=False,
        )
        failures += int(result.returncode != 0)
    if failures:
        sys.exit(f"Main-branch tests failed in {failures} of {len(batches)} batches")


if __name__ == "__main__":
    main()
