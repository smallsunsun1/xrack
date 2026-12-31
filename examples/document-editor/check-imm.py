"""Receive Windows IME messages on a private desktop with synthetic candidates."""

from __future__ import annotations

import argparse
import os
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests" / "support"))
import windows_desktop


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "executable", type=Path, help="Built //crates/xrack-platform-winit:async_test"
    )
    args = parser.parse_args()
    executable = args.executable.resolve(strict=True)
    with (
        tempfile.TemporaryDirectory(prefix="xrack-imm-") as tmp,
        windows_desktop.isolated_desktop() as desk,
    ):
        log = Path(tmp) / "events.txt"
        os.environ["XRACK_TEST_IMM_LOG"] = str(log)
        os.environ["RUST_MIN_STACK"] = str(32 * 1024 * 1024)
        with windows_desktop.run(
            executable,
            desk,
            Path(tmp),
            "--ignored",
            "--test-threads=1",
            "windows_ime_rectangles_follow_rich_text_between_windows",
        ) as test:
            waited = windows_desktop.kernel.WaitForSingleObject(test.process, 60000)
            code = windows_desktop.stopped(test)
        output = log.read_text(encoding="utf8") if log.exists() else ""
        print(output, end="")
        if waited or code != "0" or "Passed Windows IMM" not in output:
            raise SystemExit(
                f"IMM probe failed or timed out (wait {waited}, exit {code})."
            )


if __name__ == "__main__":
    main()
