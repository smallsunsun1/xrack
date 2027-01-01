#!/usr/bin/env python3
"""Run focused production-code mutants against the same passing game tests."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PACKAGE = Path("crates/xrack-game")
TARGET = "//crates/xrack-game:game_test"
GROUP = "play::reliability::"


@dataclass(frozen=True)
class Mutation:
    source: str
    before: str
    after: str
    witness: str


ROUTES = GROUP + "generated_routes_match_all_pairs_costs_after_passage_edits"
PULSES = GROUP + "generated_pulses_match_fractional_clock_model"
SAVES = GROUP + "generated_cold_restore_matches_continuous_play_after_every_step"
NETWORK = "play::sync::display_interpolation_never_leaks_or_mutates_state"
MIX = (
    "audio::routing::tests::named_graph_round_trips_and_renders_identical_split_blocks"
)
FAILED_STEP = (
    "worlds::failure_tests::failed_step_cannot_advance_or_publish_partial_work"
)
CASES = {
    "tick-clock": Mutation(
        "app.rs", "self.world.insert_resource(committed);", "", FAILED_STEP
    ),
    "tick-snapshot": Mutation(
        "app.rs", "self.world.insert_resource(FailedTick);", "", FAILED_STEP
    ),
    "tick-mailbox": Mutation(
        "worlds/mod.rs",
        "self.session.app_mut().validate_tick()?;",
        "",
        "worlds::failure_tests::rejected_preflight_keeps_mailbox_and_fraction_until_retry",
    ),
    "clock-boundary": Mutation("play/time.rs", "n >= 100", "n > 100", PULSES),
    "closed-link": Mutation(
        "navigation/traversal.rs",
        ".filter(|(_, l)| l.enabled)",
        ".filter(|(_, _)| true)",
        ROUTES,
    ),
    "ignore-wait": Mutation(
        "navigation/traversal.rs",
        "u64::from(l.wait_ticks + l.travel_ticks)",
        "u64::from(l.travel_ticks)",
        ROUTES,
    ),
    "lose-cues": Mutation(
        "play/checkpoint.rs",
        "self.time = save.scene_time.clone();",
        "self.time = SceneTime::default();",
        SAVES,
    ),
    "lose-ready": Mutation(
        "play/checkpoint.rs",
        "self.restore_pending(layer, save.pending_activation());",
        "self.restore_pending(layer, &[]);",
        SAVES,
    ),
    "input-release": Mutation(
        "activity/input.rs",
        "input.released = (self.held & !input.held) | both;",
        "input.released = self.held & !input.held;",
        "activity::input::tests::profiles_do_not_persist_holds_and_bad_edits_are_atomic",
    ),
    "cast-mana": Mutation(
        "gameplay.rs",
        "*mana -= self.cost;",
        "*mana -= self.cost / 2;",
        "gameplay::tests::cast_is_atomic",
    ),
    "clip-order": Mutation(
        "atlas/timing.rs",
        "self.queued.remove(0)",
        "self.queued.remove(self.queued.len() - 1)",
        "atlas::tests::queued_one_shots_match_small_steps_and_preserve_order_through_checkpoints",
    ),
    "clip-limit": Mutation(
        "atlas/sprite.rs",
        "self.queued.len() >= Self::MAX_QUEUED",
        "self.queued.len() > Self::MAX_QUEUED",
        "atlas::tests::queued_clip_boundaries_are_bounded_and_keep_original_finish_names",
    ),
    "film-scale": Mutation(
        "view/cinematic.rs",
        "get(Property::Scale).map(|v| v * 0.01)",
        "get(Property::Scale).map(|v| v * 0.1)",
        "view::cinematic::scalar_channels_sample_in_render_units_and_leave_simulation_untouched",
    ),
    "send-leak": Mutation(
        "audio/routing.rs",
        "direct[a] -= send.percent;",
        "direct[a] -= send.percent / 2;",
        MIX,
    ),
    "mix-cycle": Mutation(
        "audio/routing.rs", "if order.len() != size {", "if order.len() > size {", MIX
    ),
    "stream-reset": Mutation(
        "play/sync.rs",
        "frame.stream() == self.stream && self.interval[1] < frame.tick()",
        "self.interval[1] < frame.tick()",
        NETWORK,
    ),
    "hidden-actor": Mutation(
        "play/sync.rs", "self.poses = visible;", "self.poses.extend(visible);", NETWORK
    ),
    "health-trace": Mutation(
        "play/differences.rs",
        "(Health, v.health),",
        "(Health, v.mana),",
        "play::tests::sparse_trace_names_changed_actor_field_and_observed_hit",
    ),
}


def mutate(path: Path, case: Mutation) -> None:
    source = path.read_text(encoding="utf-8")
    if source.count(case.before) != 1 or case.before == case.after:
        raise ValueError(f"Expected one unique site in {path}: {case.before!r}")
    path.write_text(source.replace(case.before, case.after, 1), encoding="utf-8")


def failure_detail(log: str, witness: str) -> str:
    # Associate the assertion with this exact Rust test. Panic headers can
    # include the OS thread id. Another test's assertion is not evidence.
    header = re.search(
        r"^thread '" + re.escape(witness) + r"'(?: \(\d+\))? panicked at [^\n]+",
        log,
        re.MULTILINE,
    )
    if not header:
        return ""
    message = log[header.end() :].strip().splitlines()
    if not message:
        return ""
    detail = message[0]
    if witness.startswith(GROUP):
        return detail[:512] if "seed=" in detail else ""
    return detail[:512] if detail.startswith("assertion ") else ""


def classify(
    exit_code: int,
    statuses: list[str],
    log: str,
    witnesses: set[str],
    mutant: Mutation | None,
) -> str:
    # A failed build, an empty test filter, a process crash or a retry cannot kill a mutant.
    outcomes = re.findall(r"^test ([\w:]+) \.\.\. (ok|FAILED)$", log, re.MULTILINE)
    if len(outcomes) != len(witnesses) or {name for name, _ in outcomes} != witnesses:
        return "invalid"
    failed = {name for name, state in outcomes if state == "FAILED"}
    if exit_code == 0 and statuses == ["PASSED"] and not failed:
        return "survived" if mutant else "baseline"
    if (
        mutant
        and exit_code == 3
        and statuses == ["FAILED"]
        and mutant.witness in failed
        and failure_detail(log, mutant.witness)
    ):
        return "killed"
    return "invalid"


def execute(
    root: Path, out: Path, name: str, mutant: Mutation | None, witnesses: set[str]
) -> dict:
    package = root / PACKAGE
    if mutant:
        mutate(package / "src" / mutant.source, mutant)
    log = out / f"{name}.log"
    events = root / "events.jsonl"
    with log.open("w", encoding="utf-8") as f:
        result = subprocess.run(
            [
                "bazel",
                "test",
                "--config=fast-ui",
                # Each case recompiles the whole game test binary. Keep its
                # dependencies and the regular regression runs optimized.
                f"--@rules_rust//rust/settings:per_crate_rustc_flag={TARGET}@-Copt-level=0",
                "--jobs=4",
                "--lockfile_mode=error",
                f"--package_path={root}{os.pathsep}%workspace%",
                "--nocache_test_results",
                "--flaky_test_attempts=1",
                "--test_output=all",
                "--test_arg=--test-threads=1",
                "--test_arg=--exact",
                *(f"--test_arg={name}" for name in sorted(witnesses)),
                f"--build_event_json_file={events}",
                TARGET,
            ],
            cwd=ROOT,
            env={"CARGO_BAZEL_ISOLATED": "false", **os.environ},
            stdout=f,
            stderr=subprocess.STDOUT,
        )
    statuses = []
    if events.exists():
        with events.open(encoding="utf-8") as f:
            for line in f:
                event = json.loads(line)
                if (
                    "testResult" in event
                    and event["id"]["testResult"]["label"].lstrip("@") == TARGET
                ):
                    statuses.append(event["testResult"]["status"])
    text = log.read_text(encoding="utf-8", errors="replace")
    outcome = classify(result.returncode, statuses, text, witnesses, mutant)
    detail = failure_detail(text, mutant.witness) if mutant else ""
    return {
        "name": name,
        "outcome": outcome,
        "witness": mutant.witness if mutant else None,
        "detail": detail,
        "log": log.name,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--case", action="append", choices=CASES, help="Repeat to select a subset"
    )
    args = parser.parse_args()
    selected = list(dict.fromkeys(args.case or CASES))
    base = ROOT / ".tools/game-mutations"
    base.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="run-", dir=base))
    print(f"Mutation report: {out / 'report.json'}", flush=True)
    results = []
    witnesses = {CASES[name].witness for name in selected}
    # Use a separate package root for each case. Never edit the developer's
    # checkout and never combine two faulty implementations in the same run.
    with tempfile.TemporaryDirectory() as temp:
        original = Path(temp) / "unmodified"
        shutil.copytree(ROOT / PACKAGE, original)
        for name in ["baseline", *selected]:
            root = Path(temp) / name
            shutil.copytree(original, root / PACKAGE)
            try:
                row = execute(root, out, name, CASES.get(name), witnesses)
            except (KeyError, OSError, ValueError) as e:
                row = {"name": name, "outcome": "invalid", "detail": str(e)}
            results.append(row)
            print(f"{name}: {row['outcome']} {row['detail']}", flush=True)
            if name == "baseline" and row["outcome"] != "baseline":
                break
    killed = sum(r["outcome"] == "killed" for r in results)
    ok = killed == len(selected)
    report = {
        "passed": ok,
        "witnesses": sorted(witnesses),
        "target": TARGET,
        "test_opt_level": 0,
        "killed": killed,
        "requested": len(selected),
        "results": results,
    }
    (out / "report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    print(f"{killed}/{len(selected)} mutations detected")
    return int(not ok)


if __name__ == "__main__":
    raise SystemExit(main())
