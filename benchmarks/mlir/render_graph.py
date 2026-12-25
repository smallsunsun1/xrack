"""Compare the manual XRG targets using a fresh output directory per run."""

import argparse
import csv
from hashlib import sha256
import os
from pathlib import Path
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns


COMMON = ("baseline", "rust-both", "mlir-both")
VARIANTS = COMMON + ("mlir-raw", "mlir-copy", "mlir-merge")
FULL = "--actors 10000 --relight --levels 4 --cover --meshlets --hiz --voxelize --particles 4096 --lod"
GI = "--actors 1000 --relight --levels 4"
CASES = (
    ("gi", GI, VARIANTS),
    ("gi-unprofiled", GI + " --no-timing", ("production", *VARIANTS)),
    ("world", FULL, COMMON),
    ("world-unprofiled", FULL + " --no-timing", ("production", *COMMON)),
)


# Compare against the previous best schedule, not the unoptimized renderer.
FUSION = ("mlir-both", "mlir-finish", "mlir-albedo", "mlir-fused", "rust-fused")
FUSION_CASES = tuple(
    (name + suffix, command + flags, FUSION)
    for name, command in (
        ("gi", GI),
        ("dense", GI + " --solids 32"),
        ("world", FULL),
        ("dense-world", FULL + " --solids 32"),
        ("stress", GI + " --solids 128 --bounces 12"),
    )
    for suffix, flags in (("", ""), ("-unprofiled", " --no-timing"))
)
Cases = tuple[tuple[str, str, tuple[str, ...]], ...]

LIVE = ("live-rust", "live-mlir", "mlir-auto")
IR = ("mlir-fused", "mlir-ir", "mlir-smart", "mlir-auto")
STEADY = "--actors 1000 --levels 4 --steady --solids 32"
IR_CASES = tuple(
    (name + suffix, command + flags, variants)
    for name, command in (
        ("simple", GI),
        ("dense", GI + " --solids 32"),
        ("stable", STEADY),
        ("pulse", STEADY.replace("--steady", "--pulse")),
        ("world", FULL + " --solids 32"),
    )
    for suffix, flags, variants in (
        ("", "", IR),
        ("-unprofiled", " --no-timing", ("production", *IR)),
    )
)


def quantile(values: list[int], percent: int) -> int:
    return sorted(values)[(len(values) - 1) * percent // 100]


def baseline_binary(bin_dir: Path, name: str) -> Path:
    """Baselines built before 0.16 use the previous Bazel output directories."""
    current = bin_dir / "benchmarks" / name
    if current.is_file():
        return current
    folder = "mlir/xrg" if name == "plan_bench" else "tests"
    return bin_dir / folder / name


def run(
    bin_dir: Path,
    variant: str,
    args: list[str],
    trace: bool = False,
    probes: Path | None = None,
    previous: Path | None = None,
) -> str:
    if variant == "previous-mlir":
        if previous is None:
            raise ValueError("missing baseline binaries")
        variant = "live-mlir"
        binary = baseline_binary(previous, "xrg_world_gpu_bench")
    else:
        bench = "world_gpu_bench" if variant == "production" else "xrg_world_gpu_bench"
        binary = bin_dir / "benchmarks" / bench
    env = {**os.environ, "XRACK_XRG": variant}
    env.pop("XRACK_XRG_TRACE", None)
    env.pop("XRACK_XRG_DUMP", None)
    env.pop("XRACK_XRG_PROBES", None)
    env.pop("XRACK_XRG_CACHE_BYTES", None)
    if variant == "no-cache":
        env["XRACK_XRG"] = "mlir-auto"
        env["XRACK_XRG_CACHE_BYTES"] = "0"
    if probes is not None:
        env["XRACK_XRG_PROBES"] = str(probes)
    if trace:
        env["XRACK_XRG_TRACE"] = "1"
    result = subprocess.run(
        [binary, *args],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    if result.returncode:
        raise RuntimeError(result.stdout)
    return result.stdout


def pixels(
    bin_dir: Path,
    out: Path,
    fusion: bool,
    ir: bool = False,
    layout: bool = False,
    live: bool = False,
    previous: Path | None = None,
) -> None:
    # Compare all measured frames byte-for-byte, separately from timed runs.
    with TemporaryDirectory() as temp, (out / "pixels.csv").open("x") as f:
        table = csv.writer(f)
        table.writerow(["case", "variant", "frames", "sha256", "probes_sha256"])
        workloads = (
            "--actors 256 --levels 1 --bounces 1 --relight",
            "--actors 256 --levels 3 --bounces 12 --relight --particles 512",
            "--actors 256 --levels 4 --bounces 2",
            FULL,
        )
        variants = ("production", *VARIANTS, "mlir-reverse", "mlir-repeat")
        if fusion or ir:
            workloads += (
                GI + " --solids 128 --bounces 2",
                GI + " --solids 32 --bounces 11 --odd-grid",
                FULL + " --solids 32 --bounces 6",
            )
            variants = (
                "production",
                *FUSION,
                "mlir-fused-reverse",
                "mlir-fused-repeat",
            )
        if ir:
            workloads += (
                STEADY,
                STEADY + " --odd-grid --bounces 2",
                STEADY.replace("--steady", "--pulse"),
                "--actors 256 --levels 3 --odd-grid --local-light --bounces 2",
                FULL.replace("--relight", "--steady") + " --solids 32",
                "--actors 256 --levels 2 --steady --bounces 1",
            )
            variants = ("production", *IR, "no-cache")
            if live:
                variants = ("production", *LIVE)
                if previous:
                    variants += ("previous-mlir",)
            elif layout:
                variants = ("production", "mlir-fused", "mlir-auto", "mlir-aligned")
        for i, workload in enumerate(workloads):
            reference = b""
            expected_probes = b""
            for variant in variants:
                path = Path(temp) / f"{i}-{variant}"
                args = [
                    *workload.split(),
                    "--scale",
                    "4",
                    "--frames",
                    "12",
                    "--rgba",
                    str(path),
                ]
                probes = (
                    path.with_suffix(".probes")
                    if (fusion or ir) and variant != "production"
                    else None
                )
                log = run(
                    bin_dir, variant, args, trace=ir, probes=probes, previous=previous
                )
                if ir and variant in (
                    *IR[1:],
                    "no-cache",
                    "mlir-aligned",
                    "live-mlir",
                    "live-rust",
                ):
                    check_cache(log, variant, args)
                probe_digest = ""
                if probes is not None:
                    volume = probes.read_bytes()
                    levels = int(args[args.index("--levels") + 1])
                    cells = 47 * 39 * 15 if "--odd-grid" in args else 48 * 40 * 16
                    if len(volume) != levels * cells * 16 or not any(volume):
                        raise RuntimeError("missing or empty GI volume")
                    if variant == (
                        "live-rust" if live else "mlir-fused" if ir else "mlir-both"
                    ):
                        expected_probes = volume
                    if volume != expected_probes:
                        offset = next(
                            j
                            for j, (a, b) in enumerate(zip(volume, expected_probes))
                            if a != b
                        )
                        raise RuntimeError(
                            f"probe mismatch: {i} {variant} at byte {offset}"
                        )
                    probe_digest = sha256(volume).hexdigest()
                    probes.unlink()
                data = path.read_bytes()
                path.unlink()
                if len(data) != 12 * 384 * 320 * 4:
                    raise RuntimeError("incomplete pixel stream")
                if variant == "production":
                    reference = data
                elif data != reference:
                    offset = next(
                        j for j, (a, b) in enumerate(zip(data, reference)) if a != b
                    )
                    raise RuntimeError(
                        f"pixel mismatch: {i} {variant} at byte {offset}"
                    )
                table.writerow([i, variant, 12, sha256(data).hexdigest(), probe_digest])
            print(f"pixels ok: {workload}", flush=True)


def check_cache(log: str, variant: str, args: list[str]) -> None:
    records = [
        tuple(map(int, s.split(",")[1:]))
        for s in log.splitlines()
        if s.startswith("xrs-plan,")
    ]
    if len(records) != 28:
        raise RuntimeError(f"incomplete XRS trace for {variant}, {args}")
    if (
        variant not in ("mlir-auto", "mlir-aligned", "live-rust", "live-mlir")
        or "--voxelize" in args
        or "--relight" in args
        or "--local-light" in args
    ):
        if any(r[3] or r[4] for r in records):
            raise RuntimeError(f"unexpected reuse for {variant}, {args}")
    elif "--steady" in args:
        layers = int(args[args.index("--levels") + 1])
        if records[1][3] != (1 << layers) - 1 or any(
            r[2] != layers or r[4] != (1 << layers) - 1 for r in records[2:]
        ):
            raise RuntimeError(f"expected solved-grid reuse: {records}")
    elif "--pulse" in args:
        # Light/material edits must invalidate, history-only edits may reuse.
        if any(records[i][4] for i in [0, 4, 8, 12, 24]) or not records[16][4]:
            raise RuntimeError(f"bad invalidation: {records}")
    if variant == "no-cache" and any(r[1] or r[5] for r in records):
        raise RuntimeError("zero budget exceeded")


def compile_bench(bin_dir: Path, out: Path) -> None:
    xrg = bin_dir / "mlir" / "xrg"
    for cmd, name in (
        ([xrg / "xrg-opt", "--bench"], "compile.csv"),
        ([bin_dir / "benchmarks/plan_bench"], "lookup.csv"),
        ([xrg / "xrg-opt", "--dump"], "graphs.mlir"),
        ([xrg / "xrg-opt", "--shader-ir-raw"], "shader-raw.mlir"),
        ([xrg / "xrg-opt", "--shader-ir"], "shader.mlir"),
    ):
        with (out / name).open("xb") as f:
            subprocess.run(cmd, stdout=f, check=True)
    with (out / "aot.csv").open("x") as f:
        table = csv.writer(f)
        table.writerow(["round", "emit_ns"])
        for i in range(7):
            start = perf_counter_ns()
            subprocess.run(
                [xrg / "xrg-opt", "--emit"], stdout=subprocess.DEVNULL, check=True
            )
            table.writerow([i, perf_counter_ns() - start])


def compare(
    bin_dir: Path,
    out: Path,
    frames: int,
    rounds: int,
    cases: Cases,
    previous: Path | None = None,
) -> None:
    with (out / "runs.csv").open("x") as f:
        table = csv.writer(f)
        table.writerow(["case", "run", "variant", "metric", "count", "p50", "p95"])
        for name, workload, variants in cases:
            timed = "--no-timing" not in workload
            for i in range(rounds):
                # Balanced positions across pairs, changing the first run each pair.
                start = (i // 2) % len(variants)
                order = variants[start:] + variants[:start]
                for variant in order if i % 2 == 0 else reversed(order):
                    stem = out / f"{name}-{i}-{variant}"
                    args = [
                        *workload.split(),
                        "--csv",
                        str(stem.with_suffix(".csv")),
                        "--frames",
                        str(frames),
                        "--png",
                        str(stem.with_suffix(".png")),
                    ]
                    log = run(bin_dir, variant, args, timed, previous=previous)
                    stem.with_suffix(".log").write_text(log)
                    digest = sha256(stem.with_suffix(".png").read_bytes()).digest()
                    if i == 0 and variant == variants[0]:
                        expected = digest
                    if digest != expected:
                        raise RuntimeError(f"final PNG differs: {stem}")
                    with stem.with_suffix(".csv").open() as stream:
                        rows = list(csv.DictReader(stream))
                    metrics = {
                        "host_snapshot_us": [int(r["host_snapshot_us"]) for r in rows]
                    }
                    if timed:
                        for field in ("lighting_ns", "all_tracked_ns"):
                            metrics[field] = [int(r[field]) for r in rows if r[field]]
                        metrics["world_encode_ns"] = [
                            int(line.split(",")[1])
                            for line in log.splitlines()
                            if line.startswith("xrg-encode,")
                        ][16:]
                    for field, values in metrics.items():
                        if len(values) < frames * 0.9 or not any(values):
                            raise RuntimeError(
                                f"insufficient samples for {field}: {stem}"
                            )
                        table.writerow(
                            [
                                name,
                                i,
                                variant,
                                field,
                                len(values),
                                quantile(values, 50),
                                quantile(values, 95),
                            ]
                        )
                f.flush()
                print(f"{name}: {i + 1}/{rounds}", flush=True)


def summarize(out: Path, cases: Cases, reference: str) -> None:
    with (out / "runs.csv").open() as f:
        rows = list(csv.DictReader(f))
    with (out / "summary.csv").open("x") as f:
        table = csv.writer(f)
        table.writerow(
            [
                "case",
                "metric",
                "variant",
                "median_p50",
                "median_p95",
                f"vs_{reference}_pct",
            ]
        )
        for name, _, variants in cases:
            for metric in sorted({r["metric"] for r in rows if r["case"] == name}):

                def samples(variant: str, column: str) -> list[int]:
                    return [
                        int(r[column])
                        for r in rows
                        if r["case"] == name
                        and r["variant"] == variant
                        and r["metric"] == metric
                    ]

                base = samples(reference, "p50")
                for variant in variants:
                    times = samples(variant, "p50")
                    ratios = [
                        100 * (v / b - 1) for v, b in zip(times, base, strict=True)
                    ]
                    table.writerow(
                        [
                            name,
                            metric,
                            variant,
                            median(times),
                            median(samples(variant, "p95")),
                            round(median(ratios), 2),
                        ]
                    )


def resource_summary(out: Path, cases: Cases, rounds: int, frames: int) -> None:
    """Account for GI buffer payloads; these exclude driver heaps and frame history."""
    with (out / "buffers.csv").open("x") as f:
        table = csv.writer(f)
        table.writerow(
            [
                "case",
                "variant",
                "scratch_bytes",
                "memo_bytes",
                "dispatches_per_frame",
                "recorded_grids",
                "reused_grids",
                "material_frames",
            ]
        )
        for name, workload, variants in cases:
            if "--no-timing" in workload:
                continue
            for variant in variants:
                if variant not in (*IR[1:], "mlir-aligned", "live-rust", "live-mlir"):
                    continue
                samples = []
                for i in range(rounds):
                    text = (out / f"{name}-{i}-{variant}.log").read_text()
                    batch = [
                        tuple(map(int, line.split(",")[1:]))
                        for line in text.splitlines()
                        if line.startswith("xrs-plan,")
                    ][16:]
                    if len(batch) != frames:
                        raise RuntimeError("missing buffer accounting")
                    samples.extend(batch)
                results = list(zip(*samples, strict=True))
                table.writerow(
                    [
                        name,
                        variant,
                        max(results[0]),
                        max(results[1]),
                        round(sum(results[2]) / len(samples), 2),
                        sum(mask.bit_count() for mask in results[3]),
                        sum(mask.bit_count() for mask in results[4]),
                        sum(results[5]),
                    ]
                )


def live_timings(out: Path, cases: Cases, rounds: int, frames: int) -> None:
    """Separate each topology miss from lookup-only frames and shader startup."""
    with (
        (out / "graphs.csv").open("x") as gf,
        (out / "shader-start.csv").open("x") as sf,
        (out / "lookup-live.csv").open("x") as lf,
    ):
        graphs, shaders, lookups = csv.writer(gf), csv.writer(sf), csv.writer(lf)
        graphs.writerow(
            [
                "case",
                "run",
                "miss",
                "backend",
                "nodes",
                "kept",
                "build_ns",
                "setup_ns",
                "rust_ops_or_legacy_pack_ns",
                "verify_or_legacy_import_ns",
                "optimize_ns",
                "export_ns",
                "decode_ns",
                "total_ns",
            ]
        )
        shaders.writerow(
            [
                "case",
                "run",
                "variant",
                "rust_ir_ns",
                "verify_or_legacy_parse_ns",
                "optimize_ns",
                "target_lowering_ns",
                "total_ns",
            ]
        )
        lookups.writerow(
            [
                "case",
                "run",
                "variant",
                "lookups",
                "misses",
                "warm_misses",
                "hit_p50_ns",
                "hit_p95_ns",
            ]
        )
        for name, workload, variants in cases:
            if "--no-timing" in workload:
                continue
            for i in range(rounds):
                for variant in variants:
                    text = (out / f"{name}-{i}-{variant}.log").read_text()

                    def entries(prefix: str) -> list[list[str]]:
                        return [
                            line.split(",")[1:]
                            for line in text.splitlines()
                            if line.startswith(prefix + ",")
                        ]

                    events = entries("xrg-lookup")
                    plans = entries("xrg-compile")
                    programs = entries("xrg-shader")
                    misses = sum(int(row[1]) for row in events)
                    if len(events) != frames + 16 or not misses:
                        raise RuntimeError(f"incomplete lookup trace for {variant}")
                    is_mlir = variant in ("live-mlir", "previous-mlir")
                    if len(programs) != int(is_mlir) or len(plans) != (
                        misses if is_mlir or variant == "live-rust" else 0
                    ):
                        raise RuntimeError(f"unexpected compiler fallback in {variant}")
                    for j, plan in enumerate(plans):
                        if plan[0].lower() != variant.split("-")[-1]:
                            raise RuntimeError(f"wrong backend {plan[0]}")
                        graphs.writerow(
                            [
                                name,
                                i,
                                j,
                                "Previous" if variant == "previous-mlir" else plan[0],
                                *plan[1:],
                            ]
                        )
                    for program in programs:
                        shaders.writerow([name, i, variant, *program])
                    hits = [int(row[0]) for row in events[16:] if row[1] == "0"]
                    lookups.writerow(
                        [
                            name,
                            i,
                            variant,
                            len(events),
                            misses,
                            frames - len(hits),
                            quantile(hits, 50),
                            quantile(hits, 95),
                        ]
                    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin-dir", type=Path, default=Path("bazel-bin"))
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--frames", type=int, default=60)
    parser.add_argument(
        "--fusion",
        action="store_true",
        help="Compare shader passes against mlir-both on ordinary and dense workloads",
    )
    parser.add_argument(
        "--ir",
        action="store_true",
        help="Compare generated XRS schedules against mlir-fused",
    )
    parser.add_argument(
        "--layout",
        action="store_true",
        help="Compare 12- and 16-byte RGB storage with otherwise identical settings",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="Compare the same Rust graph via the Rust and in-process MLIR compilers",
    )
    parser.add_argument(
        "--previous-bin-dir",
        type=Path,
        help="With --live, pair against a preserved pre-Builder Bazel output directory",
    )
    args = parser.parse_args()
    if args.previous_bin_dir and not args.live:
        parser.error("--previous-bin-dir requires --live")
    if args.live:
        if args.layout or args.fusion:
            parser.error("select one comparison suite")
        args.ir = True
    if args.layout:
        args.ir = True
    if args.ir and args.fusion:
        parser.error("select one comparison suite")
    cases = IR_CASES if args.ir else FUSION_CASES if args.fusion else CASES
    if args.layout:
        cases = tuple(
            (name, workload, ("mlir-fused", "mlir-auto", "mlir-aligned"))
            for name, workload, _ in IR_CASES
            if not name.startswith("pulse")
        )
    if args.live:
        live_variants = (
            ("previous-mlir", "live-mlir", "live-rust")
            if args.previous_bin_dir
            else LIVE
        )
        cases = tuple(
            (
                name,
                workload,
                ("production", *live_variants)
                if "--no-timing" in workload
                else live_variants,
            )
            for name, workload, _ in IR_CASES
        )
    args.out.mkdir(parents=True, exist_ok=False)
    compile_bench(args.bin_dir, args.out)
    if args.live:
        with (args.out / "scaling.csv").open("xb") as f:
            subprocess.run(
                [args.bin_dir / "benchmarks/plan_bench", "--graphs"],
                stdout=f,
                check=True,
            )
    if args.previous_bin_dir:
        with (args.out / "previous-scaling.csv").open("xb") as f:
            subprocess.run(
                [baseline_binary(args.previous_bin_dir, "plan_bench"), "--graphs"],
                stdout=f,
                check=True,
            )
    pixels(
        args.bin_dir,
        args.out,
        args.fusion,
        args.ir,
        args.layout,
        args.live,
        args.previous_bin_dir,
    )
    compare(
        args.bin_dir, args.out, args.frames, args.rounds, cases, args.previous_bin_dir
    )
    if args.live:
        live_timings(args.out, cases, args.rounds, args.frames)
    if args.ir:
        resource_summary(args.out, cases, args.rounds, args.frames)
    summarize(
        args.out,
        cases,
        "previous-mlir"
        if args.previous_bin_dir
        else "live-rust"
        if args.live
        else "mlir-fused"
        if args.ir
        else "mlir-both"
        if args.fusion
        else "baseline",
    )


if __name__ == "__main__":
    main()
