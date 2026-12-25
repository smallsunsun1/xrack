#!/usr/bin/env python3
"""Run control, rendering and native host checks with their required fixtures."""

from __future__ import annotations

import argparse
from collections.abc import Iterator, Sequence
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import threading

ROOT: Path = Path(__file__).resolve().parents[2]
DESKTOP: tuple[str, ...] = (
    "//tests:control_states_test",
    "//examples/code-editor:editor_test",
    "//crates/xrack-testing:lifecycle_test",
    "//crates/xrack-platform-winit:async_test",
    "//crates/xrack-layout:layout_test",
    "//crates/xrack-preview:preview_test",
    "//tests:interpreter_parity_test",
    "//crates/xrack-interpreter:interpreter_test",
)
NETWORK_PHOTO: str = "//examples/mobile-remote-image:ios_ui_test"
MEDIA_CASES: frozenset[str] = frozenset(
    {
        "//examples/mobile-video-picker:ios_ui_test",
        "//examples/mobile-voice:ios_note_ui_test",
        "//crates/xrack-media:voice_input_ios_test",
    }
)


class PhotoHandler(BaseHTTPRequestHandler):
    """Only the fixture is public, never the caller's working directory."""

    def do_GET(self) -> None:
        if self.path != "/photo.png":
            self.send_error(404)
            return
        payload: bytes = (ROOT / "examples/media/assets/landscape.png").read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "image/png")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


@contextmanager
def photo_server() -> Iterator[int]:
    with ThreadingHTTPServer(("127.0.0.1", 0), PhotoHandler) as server:
        thread: threading.Thread = threading.Thread(
            target=server.serve_forever, daemon=True
        )
        thread.start()
        try:
            yield server.server_port
        finally:
            server.shutdown()
            thread.join()


def ios_targets() -> list[str]:
    output: str = subprocess.check_output(
        ["bazel", "query", 'kind("ios_(ui|unit)_test rule", tests(//tests:ci_device))'],
        cwd=ROOT,
        text=True,
    )
    return sorted(output.splitlines())


def run_tests(labels: Sequence[str], *flags: str) -> int:
    if not labels:
        raise ValueError("no tests selected")
    return subprocess.run(
        [
            "bazel",
            "test",
            "--build_tests_only",
            "--keep_going",
            "--test_output=errors",
            *flags,
            *labels,
        ],
        cwd=ROOT,
        check=False,
    ).returncode


def ios(labels: list[str], device: str, version: str) -> int:
    flags: list[str] = [
        "--config=ios-sim",
        "--local_test_jobs=1",
        "--test_timeout=1200",
    ]
    for setting, value in (("device", device), ("version", version)):
        if value:
            flags.append(
                f"--@rules_apple//apple/build_settings:ios_simulator_{setting}={value}"
            )
    catalog: list[str] = ios_targets()
    if unknown := set(labels).difference(catalog):
        raise ValueError(f"expected registered XCTest labels, got {sorted(unknown)}")
    selected: list[str] = labels or catalog
    if not selected:
        raise ValueError("no native iOS tests in //tests:ci_device")
    # A random port must not invalidate cached results for unrelated tests.
    ordinary: list[str] = [
        name for name in selected if name != NETWORK_PHOTO and name not in MEDIA_CASES
    ]
    media: list[str] = [name for name in selected if name in MEDIA_CASES]
    result: int = 0
    if NETWORK_PHOTO in selected:
        with photo_server() as port:
            result = run_tests(
                [NETWORK_PHOTO], *flags, f"--test_env=NETWORK_PHOTO_TEST_PORT={port}"
            )
    if ordinary:
        status: int = run_tests(ordinary, *flags)
        result = result or status
    if media:
        status = run_tests(media, *flags, "--config=mobile-media")
        result = result or status
    return result


def main() -> int:
    parser: argparse.ArgumentParser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=["desktop", "pixels", "ios", "android"])
    parser.add_argument(
        "targets", nargs="*", help="Optional XCTest or Android suite labels"
    )
    parser.add_argument("--device", default="", help="iOS Simulator device type")
    parser.add_argument("--version", default="", help="iOS Simulator runtime")
    parser.add_argument("--serial", help="Dedicated Android emulator serial")
    parser.add_argument(
        "--retry-failed", type=Path, help="Previous Android results.json"
    )

    args: argparse.Namespace = parser.parse_intermixed_args()
    if args.retry_failed and (args.suite != "android" or args.targets):
        parser.error(
            "--retry-failed is only for an Android report without explicit targets"
        )
    if args.suite == "ios":
        return ios(args.targets, args.device, args.version)
    if args.suite == "android":
        if not args.serial or not args.serial.startswith("emulator-"):
            parser.error("provide a dedicated Android emulator with --serial")
        return subprocess.run(
            [
                "bazel",
                "run",
                "//examples/android:device_suite",
                "--",
                "--serial",
                args.serial,
                *(
                    ["--retry-failed", str(args.retry_failed)]
                    if args.retry_failed
                    else []
                ),
                *args.targets,
            ],
            cwd=ROOT,
            check=False,
        ).returncode
    if args.targets:
        parser.error("only mobile suites accept explicit targets")
    if args.suite == "pixels":
        return run_tests(
            ["//tests:gpu_test"], "--test_arg=gpu_control_states", "--local_test_jobs=1"
        )
    return run_tests(DESKTOP)


if __name__ == "__main__":
    raise SystemExit(main())
