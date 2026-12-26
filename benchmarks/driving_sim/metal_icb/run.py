"""Build and run the isolated Metal indirect-command experiment on Apple silicon."""

import argparse
import hashlib
import re
import platform
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = "//benchmarks:traffic_bench"
HAL = "rules_rust++crate+crates__wgpu-hal-30.0.1"


def overlay() -> Path:
    """Make a private copy. Never patch a shared Bazel repository in place."""
    output = subprocess.check_output(
        ["bazel", "info", "output_base"], cwd=ROOT, text=True
    )
    source = Path(output.strip()) / "external" / HAL
    # A preceding override can leave the external repository pointing at
    # our overlay. Resolve the pinned package again before applying a patch.
    if not source.is_dir() or (source / ".ready").exists():
        subprocess.run(["bazel", "fetch", TARGET], cwd=ROOT, check=True)
    if not source.is_dir():
        raise SystemExit(
            "Metal experiment requires the pinned wgpu-hal 30.0.1 Bazel repository."
        )
    patch = HERE / "wgpu-hal-30.0.1.patch"
    key = hashlib.sha256(patch.read_bytes() + (source / "BUILD.bazel").read_bytes())
    location = ROOT / ".tools" / "metal-icb" / key.hexdigest()[:16]
    if not location.exists():
        shutil.copytree(source, location)
        subprocess.run(
            [
                "git",
                "apply",
                "--directory",
                str(location.relative_to(ROOT)),
                str(patch),
            ],
            cwd=ROOT,
            check=True,
        )
        (location / ".ready").touch()
    if not (location / ".ready").exists():
        raise SystemExit(f"Incomplete Metal overlay at {location}")
    return location


def main() -> None:
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        raise SystemExit("This benchmark requires Apple silicon.")
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "--require-icb",
        action="store_true",
        help="Fail if any palette batch fell back to ordinary draws",
    )
    options, args = parser.parse_known_args()
    command = [
        "bazel",
        "run",
        f"--override_repository={HAL}={overlay()}",
        TARGET,
        "--",
        *args,
    ]
    if not options.require_icb:
        subprocess.run(command, cwd=ROOT, check=True)
        return
    # The renderer reports measured frames only. The native completion
    # handler also observes the equal-length warm-up in this workload.
    counts: dict[str, int] = {}
    with subprocess.Popen(
        command, cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    ) as process:
        assert process.stdout is not None
        for line in process.stdout:
            print(line, end="", flush=True)
            for key, value in re.findall(r"\b(mdi|grouped|metal_icb_\w+)=(\d+)", line):
                counts[key] = int(value)
        if process.wait():
            raise SystemExit(process.returncode)
    if (
        not counts.get("mdi")
        or not counts.get("grouped")
        or counts.get("metal_icb_batches") != 2 * counts["mdi"]
        or counts.get("metal_icb_draws") != 2 * counts["grouped"]
        or counts.get("metal_icb_errors") != 0
        or counts.get("metal_icb_pipeline_fallback")
    ):
        raise SystemExit(f"Incomplete native Metal execution: {counts}")


if __name__ == "__main__":
    main()
