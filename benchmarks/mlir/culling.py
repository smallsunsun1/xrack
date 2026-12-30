"""Compare XRG instance policies on Ironwood and a moving dense view."""

import argparse
import csv
import os
import shutil
import subprocess
from collections.abc import Callable
from functools import partial
from hashlib import sha256
from itertools import permutations
from math import ceil
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from threading import Event, Thread
from time import monotonic, sleep

from ironwood import rows

MODES = ("off", "auto", "hybrid")
HEIGHTS = (720, 2160)


def run(binary: Path, mode: str, dest: Path, *options: str) -> None:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("XRACK_XRG", "XRACK_IRONWOOD", "XRACK_FRAME_PROFILE"))
    }
    env.update(XRACK_XRG_VIEW="prepared", XRACK_XRG_CULL=mode)
    if "--profile" in options:
        env["XRACK_XRG_DUMP"] = "1"
    with (
        dest.with_suffix(".csv").open("w") as out,
        dest.with_suffix(".log").open("w") as err,
    ):
        subprocess.run(
            [str(binary.resolve()), *options],
            stdout=out,
            stderr=err,
            env=env,
            check=True,
            timeout=180,
        )
    print(dest.name, flush=True)


def replay(
    binary: Path,
    mode: str,
    dest: Path,
    height: int,
    frames: int,
    capture: Path | None = None,
) -> None:
    args = ["--skip", "110", "--warmup", "16", "--frames", str(frames)]
    if height == 2160:
        args.append("--uhd")
    if capture:
        args.extend(["--profile", "--capture", str(capture)])
    run(binary, mode, dest, *args)


def verify(binary: Path, out: Path, height: int, n: int) -> None:
    expected: dict[int, str] = {}
    with (out / f"pixels-{height}.csv").open("w", newline="") as result:
        writer = csv.writer(result)
        writer.writerow(["mode", "tick", "sha256", "bytes"])
        for mode in MODES:
            dest = out / f"iron-{height}-check-{mode}"
            with TemporaryDirectory() as tmp:
                replay(binary, mode, dest, height, n, Path(tmp))
                for tick in range(127, 127 + n):
                    data = (Path(tmp) / f"{tick}.rgba").read_bytes()
                    digest = sha256(data).hexdigest()
                    if (
                        len(data) != height * (height * 16 // 9) * 4
                        or expected.setdefault(tick, digest) != digest
                    ):
                        raise ValueError(
                            f"unexpected RGBA output {height}, {tick}, {mode}"
                        )
                    writer.writerow([mode, tick, digest, len(data)])
                if mode == "hybrid":
                    shutil.copyfile(
                        Path(tmp) / f"{126 + n}.png", dest.with_suffix(".png")
                    )
            trace = dest.with_suffix(".log").read_text()
            stats = [
                list(map(int, line.split(",")[1:]))
                for line in trace.splitlines()
                if line.startswith("cull,")
            ]
            if len(stats) != 16 + n or (mode == "hybrid") != any(x[3] for x in stats):
                raise ValueError(f"unexpected indirect route in {dest.name}")
            if mode == "hybrid" and (
                "instances.draw_indirect" not in trace or not any(x[6] for x in stats)
            ):
                raise ValueError("missing graph schedule or descriptor reuse")


def summary(out: Path, frames: int) -> None:
    with (out / "summary.csv").open("w", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(
            [
                "case",
                "mode",
                "samples",
                "p50_ms",
                "p95_ms",
                "median_run_ms",
                "saving_pct",
                "wins",
                "focus_ms",
            ]
        )
        for case in [
            "iron-720",
            "iron-2160",
            "dense-512",
            "dense-2048",
            "dense-8192",
            "dense-lights",
        ]:
            baseline: list[float] = []
            state: list[tuple[int, ...]] = []
            for mode in MODES:
                totals: list[float] = []
                all_ms: list[float] = []
                focus: list[float] = []
                for i in range(6):
                    if case.startswith("iron"):
                        run_rows = [
                            r
                            for r in rows(out / f"{case}-r{i}-{mode}")
                            if not r["warm"]
                        ]
                        identity = [
                            tuple(
                                r[k]
                                for k in (
                                    "tick",
                                    "units",
                                    "enemies",
                                    "shadow",
                                    "ao",
                                    "soft",
                                )
                            )
                            for r in run_rows
                        ]
                        if len(identity) != frames or (state and state != identity):
                            raise ValueError(
                                f"different simulation in {case}, {mode}, run {i}"
                            )
                        state = identity
                        ms = [r["total_ns"] / 1e6 for r in run_rows]
                        focus.append(ms[7])
                    else:
                        records = (
                            (out / f"dense-r{i}-{mode}.csv").read_text().splitlines()
                        )
                        ms = [
                            int(r.split(",")[4]) / 1e6
                            for r in records
                            if r.startswith("batch," + case.split("-")[1] + ",")
                        ]
                        if len(ms) != 64:
                            raise ValueError(f"incomplete dense run {mode} {i}")
                    all_ms.extend(ms)
                    totals.append(sum(ms))
                if mode == "off":
                    baseline = totals
                writer.writerow(
                    [
                        case,
                        mode,
                        len(all_ms),
                        median(all_ms),
                        sorted(all_ms)[ceil(0.95 * len(all_ms)) - 1],
                        median(totals),
                        100 * (1 - median(totals) / median(baseline)),
                        sum(a < b for a, b in zip(totals, baseline, strict=True)),
                        median(focus) if focus else "",
                    ]
                )


def windows_busy(tools: set[str]) -> bool:
    # Sampling tasklist can take longer than an entire replay. A Toolhelp
    # snapshot reads executable names without starting a process per sample.
    import ctypes as c
    from ctypes import wintypes as w

    class ProcessEntry(c.Structure):
        _fields_ = [
            ("size", w.DWORD),
            ("usage", w.DWORD),
            ("pid", w.DWORD),
            ("heap", c.c_size_t),
            ("module", w.DWORD),
            ("threads", w.DWORD),
            ("parent", w.DWORD),
            ("priority", w.LONG),
            ("flags", w.DWORD),
            ("name", w.WCHAR * w.MAX_PATH),
        ]

    kernel = c.WinDLL("kernel32", use_last_error=True)
    snapshot = kernel.CreateToolhelp32Snapshot
    snapshot.argtypes = [w.DWORD, w.DWORD]
    snapshot.restype = w.HANDLE
    first = kernel.Process32FirstW
    advance = kernel.Process32NextW
    for call in (first, advance):
        call.argtypes = [w.HANDLE, c.POINTER(ProcessEntry)]
        call.restype = w.BOOL
    kernel.CloseHandle.argtypes = [w.HANDLE]
    kernel.CloseHandle.restype = w.BOOL
    processes = snapshot(2, 0)  # TH32CS_SNAPPROCESS
    if processes == w.HANDLE(-1).value:
        raise c.WinError(c.get_last_error())
    try:
        entry = ProcessEntry(size=c.sizeof(ProcessEntry))
        valid = first(processes, c.byref(entry))
        while valid:
            name = entry.name.lower().removesuffix(".exe")
            if name in tools or name.endswith("_test"):
                return True
            valid = advance(processes, c.byref(entry))
        if c.get_last_error() != 18:  # ERROR_NO_MORE_FILES
            raise c.WinError(c.get_last_error())
        return False
    finally:
        kernel.CloseHandle(processes)


def compiling() -> bool:
    """Check compiler and test names without recording process arguments."""
    tools = {
        "rustc",
        "rustc_driver",
        "rust-lld",
        "clippy-driver",
        "clang",
        "clang++",
        "clang-cl",
        "cl",
        "ld",
        "ld64.lld",
        "ld.lld",
        "lld-link",
        "link",
        "xrack_codegen_driver",
    }
    if os.name == "nt":
        return windows_busy(tools)
    procs = subprocess.check_output(["ps", "-A", "-o", "pcpu=,comm="], text=True)
    for line in procs.splitlines():
        cpu, command = line.strip().split(None, 1)
        name = Path(command).name
        if name in tools or name.endswith("_test"):
            return True
        if (name == "rg" or name.startswith("bazel(")) and float(
            cpu.replace(",", ".")
        ) >= 75:
            return True
    return False


def monitor(stop: Event, busy: Event) -> None:
    try:
        while not stop.wait(0.4):
            if compiling():
                busy.set()
                return
    except (OSError, subprocess.SubprocessError):
        # A missed observation cannot certify a quiet run.
        busy.set()


def quiet_group(
    out: Path, label: str, enabled: bool, measure: Callable[[], None]
) -> None:
    if not enabled:
        measure()
        return
    deadline = monotonic() + 600
    with (out / "load-checks.log").open("a") as record:
        for attempt in range(1, 9):
            while compiling():
                if monotonic() > deadline:
                    raise TimeoutError(f"background work still running before {label}")
                sleep(1)
            busy = Event()
            stop = Event()

            worker = Thread(target=monitor, args=(stop, busy))
            worker.start()
            try:
                measure()
            finally:
                stop.set()
                worker.join()
            if not busy.is_set() and not compiling():
                print(label, attempt, "accepted", file=record, flush=True)
                return
            # Reject a complete permutation, never one method or a slow frame.
            print(label, attempt, "background work detected", file=record, flush=True)
            discard = out / "overlaps" / f"{label}-{attempt}"
            discard.mkdir(parents=True)
            for p in out.glob(label + "-*"):
                p.rename(discard / p.name)
        raise RuntimeError(f"could not get a quiet run of {label}")


def measure_group(
    args: argparse.Namespace, label: str, order: tuple[str, ...], height: int | None
) -> None:
    for mode in order:
        dest = args.output / f"{label}-{mode}"
        if height is None:
            run(
                args.tests,
                mode,
                dest,
                "--ignored",
                "--nocapture",
                "benchmark_native_batches",
            )
        else:
            replay(args.game, mode, dest, height, args.frames)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--game", type=Path, required=True)
    p.add_argument("--tests", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--frames", type=int, default=48)
    p.add_argument("--check", type=int, default=16)
    p.add_argument(
        "--quiet",
        action="store_true",
        help="Retry complete groups that overlap compiler or test processes.",
    )
    args = p.parse_args()
    if args.frames < 16 or args.check < 8:
        p.error("replay must include the camera switch")
    out = args.output
    out.mkdir(parents=True, exist_ok=False)
    for height in HEIGHTS:
        verify(args.game, out, height, args.check)
    for i, order in enumerate(permutations(MODES)):
        for h in (None, *HEIGHTS[:: 1 if i % 2 == 0 else -1]):
            label = f"dense-r{i}" if h is None else f"iron-{h}-r{i}"
            quiet_group(
                out, label, args.quiet, partial(measure_group, args, label, order, h)
            )
    summary(out, args.frames)


if __name__ == "__main__":
    main()
