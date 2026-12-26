"""Build and run the isolated Metal indirect-command experiment on Apple silicon."""

import hashlib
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
    if not source.is_dir():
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
    subprocess.run(
        [
            "bazel",
            "run",
            f"--override_repository={HAL}={overlay()}",
            TARGET,
            "--",
            *sys.argv[1:],
        ],
        cwd=ROOT,
        check=True,
    )


if __name__ == "__main__":
    main()
