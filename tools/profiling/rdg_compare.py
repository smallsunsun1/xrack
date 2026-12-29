"""Collect paired XRack mixed-scene benchmark results from test logs."""

import argparse
import json
import re
import statistics
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

METRICS = ("submit", "completion", "gpu")


@dataclass
class Run:
    name: str
    device: str
    backend: str
    size: str
    mode: str
    decision: int
    pairs: list


def parse(name: str, log: str) -> Run:
    """Accept one completed measurement, keeping the original paired order."""
    headers = re.findall(
        r"device=([^\n]+?) backend=(\w+) size=(\d+x\d+)$", log, re.MULTILINE
    )
    if len(headers) != 1 or not re.search(
        r"^test result: ok\. 1 passed; 0 failed;", log, re.MULTILINE
    ):
        raise ValueError("expected one successful mixed-scene test with --nocapture")
    checks = re.findall(r"^view-check (\d+) max_delta=(\d+)$", log, re.MULTILINE)
    if checks != [(str(i), "0") for i in range(6)]:
        raise ValueError("missing or mismatched RGBA8 readbacks")
    choices = re.findall(r"^(settled|restored)=(\d+) choice=.+$", log, re.MULTILINE)
    if len(choices) != 1 or "view-coverage shadow=[true, true]" not in log:
        raise ValueError("missing controller decision or shadow coverage")
    mode, decision = choices[0]
    pairs = []
    first = None
    for line in log.splitlines():
        if not line.startswith("view,"):
            continue
        frame, arm, submit, completion, gpu, bloom, ao, passes = map(
            int, line.split(",")[1:]
        )
        if arm not in (0, 1) or frame != len(pairs):
            raise ValueError("invalid frame number or arm")
        if not (0 < submit <= completion and gpu > 0 and min(bloom, ao, passes) > 0):
            raise ValueError(f"invalid measurement at frame {frame + 1}")
        if arm == 0 and (bloom, ao) != (13, 2):
            raise ValueError("unexpected reference schedule")
        row = (submit, completion, gpu)
        if first is None:
            if pairs and arm == pairs[-1][2]:
                raise ValueError("the first arm must alternate between frames")
            first = (arm, row)
        else:
            if arm == first[0]:
                raise ValueError("duplicate arm")
            reference, automatic = (row, first[1]) if arm == 0 else (first[1], row)
            pairs.append((reference, automatic, first[0]))
            first = None
    if first is not None or int(decision) >= len(pairs):
        raise ValueError("incomplete pairs or decision outside the capture")
    return Run(name, *headers[0], mode, int(decision) + 1, pairs)


def statistics_for(pairs: list, column: int) -> dict:
    a = [before[column] for before, _, _ in pairs]
    b = [after[column] for _, after, _ in pairs]

    def quantiles(values: list[int]) -> dict:
        ordered = sorted(values)
        tail = {
            f"p{p}": ordered[(p * len(values) - 1) // 100] / 1000 for p in (90, 95, 99)
        }
        return {"p50": statistics.median(ordered) / 1000, **tail}

    return {
        "reference_us": quantiles(a),
        "automatic_us": quantiles(b),
        "faster_pairs": sum(y < x for x, y in zip(a, b, strict=True)),
        "median_reduction_pct": 100 * (1 - statistics.median(b) / statistics.median(a)),
        "paired_median_reduction_pct": statistics.median(
            100 * (x - y) / x for x, y in zip(a, b, strict=True)
        ),
    }


def summarize(runs: list[Run], start: int = 1, count: int | None = None) -> dict:
    if not runs or start < 1 or (count is not None and count < 1):
        raise ValueError("specify a positive frame window and at least one capture")
    groups = defaultdict(list)
    for run in runs:
        groups[(run.device, run.backend, run.size, run.mode, len(run.pairs))].append(
            run
        )
    results = []
    for (device, backend, size, mode, total), batch in sorted(groups.items()):
        end = total if count is None else start + count - 1
        if start > total or end > total:
            raise ValueError(
                f"window exceeds the {total} captured frame pairs in {batch[0].name}"
            )
        pooled = []
        processes = []
        for run in batch:
            sample = run.pairs[start - 1 : end]
            pooled.extend(sample)
            processes.append(
                {
                    "source": run.name,
                    "decision_frame": run.decision,
                    "automatic_first": sum(pair[2] for pair in sample),
                    "metrics": {
                        m: statistics_for(sample, i) for i, m in enumerate(METRICS)
                    },
                }
            )
        results.append(
            {
                "device": device,
                "backend": backend,
                "size": size,
                "mode": mode,
                "captured_pairs_per_process": total,
                "first_frame": start,
                "last_frame": end,
                "pairs": len(pooled),
                "processes": processes,
                "metrics": {
                    m: statistics_for(pooled, i) for i, m in enumerate(METRICS)
                },
            }
        )
    return {"format": "xrack.rdg.pairs.v1", "groups": results}


def main(argv=None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument(
        "--start", type=int, default=1, help="first included frame, starting at 1"
    )
    parser.add_argument(
        "--count", type=int, help="pairs per process, defaults to all remaining"
    )
    parser.add_argument("-o", "--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        runs = []
        seen = set()
        for path in args.logs:
            if args.output.exists() and path.samefile(args.output):
                raise ValueError("output would overwrite an input log")
            info = path.stat()
            key = info.st_dev, info.st_ino
            if key in seen:
                raise ValueError(f"duplicate log {path}")
            seen.add(key)
            try:
                runs.append(parse(path.name, path.read_text(encoding="utf-8-sig")))
            except ValueError as error:
                raise ValueError(f"{path} ({error})") from error
        report = summarize(runs, args.start, args.count)
        args.output.write_text(
            json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
            encoding="utf-8",
        )
    except (OSError, ValueError) as error:
        parser.error(f"cannot summarize logs ({error})")


if __name__ == "__main__":
    main()
