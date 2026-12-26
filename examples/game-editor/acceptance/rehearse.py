"""Assemble and exercise a playable Field Kit with an Emberwatch encounter."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import io
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import wave

HERE = Path(__file__).absolute().parent


def check_audio(dry: bytes, routed: bytes, background: bytes) -> None:
    """Half gain applies only to the routed source, leaving other sounds unchanged."""

    def samples(data: bytes) -> tuple[int, ...]:
        with wave.open(io.BytesIO(data), "rb") as stream:
            shape = (
                stream.getnchannels(),
                stream.getsampwidth(),
                stream.getframerate(),
                stream.getnframes(),
            )
            if shape != (2, 2, 48000, 40 * 960):
                raise ValueError(f"Unexpected board soundtrack {shape}")
            return struct.unpack(
                f"<{shape[0] * shape[3]}h", stream.readframes(shape[3])
            )

    before, after, isolated = map(samples, (dry, routed, background))
    if not any(isolated) or before == isolated or after == isolated or after == before:
        raise ValueError("Expected distinct, audible routed and background sources")
    for index, (a, b, c) in enumerate(zip(before, after, isolated)):
        # dry = source + background, wet = source/2 + background.
        # Three independently rounded PCM values can differ by two quantization steps.
        if abs(a + c - 2 * b) > 2:
            raise ValueError(
                f"Half-gain insert at frame {index // 2}, channel {index % 2}: dry {a}, wet {b}, background {c}"
            )


def check_trial(level: str, tape: dict) -> None:
    """Independent design expectations. Replaying a newly recorded bug can pass."""
    ticks = {"board": 3, "platform": 20, "arena": 175}[level]
    diag = tape["diagnostics"]
    if (
        tape["scene"],
        tape["mode"],
        tape["ticks"],
        len(tape["checks"]),
        diag["through"],
    ) != (level, "gameplay", ticks, ticks, ticks):
        raise ValueError(f"{level}: incomplete gameplay trial or field trace")
    changes = diag["changes"]

    def field(actor: int, name: str, at: int):
        for tick, owner, key, value in reversed(changes):
            if tick <= at and (owner, key) == (actor, name):
                return value
        return None

    if level == "board":
        # The trial itself also asserts the wallet balance via the game API.
        if tape["orders"] != [
            {"tick": 0, "order": {"kind": "buy", "actor": 1, "item": 42}},
            {
                "tick": 1,
                "order": {"kind": "equip", "actor": 1, "item": 42, "enabled": True},
            },
        ]:
            raise ValueError(
                f"Expected the player to buy and equip blade 42: {tape['orders']}"
            )
    elif level == "platform":
        actions = next(c["input"] for c in tape["channels"] if c["actor"] == 1)
        right = 1 << actions["names"].index("right")
        edges = [
            (
                bool(run["held"] & right),
                bool(run["pressed"] & right),
                bool(run["released"] & right),
            )
            for run in actions["runs"]
            for _ in range(min(run["ticks"], ticks + 1))
        ]
        if edges != [(i <= 12, i == 1, i == 13) for i in range(1, ticks + 1)]:
            raise ValueError(
                f"Expected right on ticks 1–12 and release on 13: {edges[: ticks + 1]}"
            )
        origin = -11.25
        for tick in range(1, ticks + 1):
            bits = field(1, "X", tick)
            if bits is None:
                raise ValueError(f"Missing player X at tick {tick}")
            actual = struct.unpack("<d", struct.pack("<Q", bits))[0]
            expected = origin + 4.8 * min(tick, 12) / 50
            if not math.isclose(actual, expected, abs_tol=1e-6, rel_tol=0):
                raise ValueError(
                    f"Platform tick {tick}: expected X {expected}, got {actual}"
                )
    else:
        for tick, actor, key, expected in [
            (1, 4, "Health", 96),
            (1, 4, "Target", 2),
            (1, 1, "Shield", 16),
            (120, 1, "Shield", 16),
            (121, 1, "Shield", 0),
            (161, 1, "Shield", 16),
            (175, 4, "Shield", 6),
        ]:
            actual = field(actor, key, tick)
            if actual != expected:
                raise ValueError(
                    f"Arena tick {tick}, actor #{actor} {key}: expected {expected}, got {actual}"
                )


def compare_tapes(level: str, source: dict, installed: dict) -> None:
    for tick, (a, b) in enumerate(zip(source["checks"], installed["checks"]), 1):
        if a != b:
            raise ValueError(
                f"{level}: first different installed check at tick {tick}: {a} vs {b}"
            )
    if source != installed:
        keys = sorted(
            key
            for key in source.keys() | installed.keys()
            if key not in source
            or key not in installed
            or source[key] != installed[key]
        )
        raise ValueError(f"{level}: installed recording differs in {keys}")


@contextmanager
def retain_failure(root: Path, output: Path):
    """Keep only reproducible test artifacts when Bazel removes its sandbox."""
    try:
        yield
    except Exception as error:
        folder = os.environ.get("TEST_UNDECLARED_OUTPUTS_DIR")
        if folder:
            try:
                dest = Path(folder) / "watchtower"
                dest.mkdir(exist_ok=True, parents=True)
                (dest / "failure.txt").write_text(str(error)[:8192], encoding="utf-8")
                for path in [
                    *output.glob("*.xrreplay"),
                    *root.glob("*.xrreplay"),
                    *root.glob("*.wav"),
                    root / "input.json",
                    root / "trace.jsonl",
                ]:
                    if path.is_file() and path.stat().st_size <= 2 << 20:
                        shutil.copyfile(path, dest / path.name)
            except OSError as e:
                print(f"Could not retain Watchtower evidence: {e}")
        raise


def rehearse(studio: Path, output: Path, kit: Path) -> None:
    output.mkdir(parents=True, exist_ok=False)
    with (
        tempfile.TemporaryDirectory(dir=output) as temp,
        retain_failure(Path(temp), output),
    ):
        root = Path(temp)

        def run(*args: str | Path, reject: bool = False) -> str:
            result = subprocess.run(
                [studio, *args],
                cwd=root,
                env={**os.environ, "HOME": temp, "USERPROFILE": temp},
                capture_output=True,
                text=True,
                timeout=120,
            )
            if (result.returncode != 0) != reject:
                raise RuntimeError(
                    f"{args} returned {result.returncode} {result.stdout} {result.stderr}"
                )
            return result.stdout + result.stderr

        source = root / "source"
        source.mkdir()
        for name in ["kit.json", "Rules.xr", "Warden.xr"]:
            shutil.copyfile(kit / name, source / name)
        run("new", "base", "--template", "field-kit")
        run("build-kit", "--source", source, "--output", "wardens")
        run("install-kit", "--project", "base", "--kit", "wardens", "--output", "kit")
        run(
            "bind-kit",
            "--project",
            "kit",
            "--name",
            "emberwatch",
            "--level",
            "arena",
            "--actor",
            "Warden",
            "--placement",
            "4",
            "--output",
            "game",
        )
        scene_path = root / "game/arena.xrscene"
        scene = json.loads(scene_path.read_bytes())
        scene["settings"]["cinematic"] = json.loads(
            (HERE / "opening.json").read_bytes()
        )
        scene_path.write_text(json.dumps(scene), encoding="utf-8")

        # Route the starter's real sound through a named bus and an insert.
        # Verify a signal change as well as byte equality after installation.
        def render(project, name):
            target = root / name
            run(
                "soundtrack",
                "--project",
                project,
                "--scene",
                "2",
                "--ticks",
                "40",
                "--output",
                target,
            )
            return target.read_bytes()

        dry = render("game", "dry.wav")
        board = root / "game/board.xrscene"
        data = json.loads(board.read_bytes())
        source = next(o["components"] for o in data["objects"] if o["id"] == 1)
        source["SoundSource"]["route"] = "beacon"
        source["AudioMix"] = {
            "extra.len": "1",
            "extra[0].name": "beacon",
            "sends.len": "1",
            "sends[0].from": "beacon",
            "sends[0].to": "effects",
            "sends[0].percent": "100",
            "inserts.len": "1",
            "inserts[0].bus": "beacon",
        }

        def insert(gain):
            source["AudioMix"]["inserts[0].settings.gain"] = str(gain)
            board.write_text(json.dumps(data), encoding="utf-8")
            return render("game", f"gain-{gain}.wav")

        background = insert(0)
        routed = insert(50)
        check_audio(dry, routed, background)

        destination = output / "Watchtower.xrgame"
        run("--project", "game", "--cook", "bundle")
        run("--install", "bundle", "--export", destination)

        if render(destination, "installed.wav") != routed:
            raise RuntimeError("Installed bus routing changed the soundtrack")
        trials = json.loads((HERE / "trials.json").read_bytes())
        if set(trials) != {"arena", "board", "platform"}:
            raise ValueError(
                f"Expected all three Watchtower trials, got {list(trials)}"
            )
        for level, batches in trials.items():
            ticks = sum(batch["steps"] for batch in batches)
            tape = output / f"{level}.xrreplay"
            (root / "input.json").write_text(json.dumps(batches), encoding="utf-8")

            def record(project, target, level=level, ticks=ticks):
                run(
                    "--project",
                    project,
                    "--trial-scene",
                    level,
                    "--trial-input",
                    "input.json",
                    "--check",
                    str(ticks),
                    "--replay-mode",
                    "gameplay",
                    "--record-replay",
                    target,
                )
                return json.loads(target.read_bytes())

            source_tape = record("game", tape)
            check_trial(level, source_tape)
            installed = record(destination, root / f"installed-{level}.xrreplay")
            compare_tapes(level, source_tape, installed)
            for project in ["game", destination]:
                report = run("--project", project, "--verify-replay", tape)
                if f"verified through tick {ticks}" not in report:
                    raise RuntimeError(report)

        # Require verification through the last tick even without optional
        # sparse diagnostics. A verifier that stops early must fail the test.
        late = json.loads((output / "arena.xrreplay").read_bytes())
        late.pop("diagnostics")
        late["checks"][-1] ^= 1
        (root / "late.xrreplay").write_text(json.dumps(late), encoding="utf-8")
        failure = run(
            "--project", destination, "--verify-replay", "late.xrreplay", reject=True
        )
        if (
            "difference at frame 175 " not in failure
            or "expected digest" not in failure
        ):
            raise RuntimeError(f"Expected the last check to fail: {failure}")

        # A matching empty fight is not a useful baseline. Require the installed
        # actor to perform an actual attack before testing a balance change.
        run(
            "debug-actor",
            "--project",
            destination,
            "--scene",
            "1",
            "--actor",
            "4",
            "--ticks",
            "175",
            "--output",
            "trace.jsonl",
        )
        events = [
            json.loads(line)
            for line in (root / "trace.jsonl").read_bytes().splitlines()
        ]
        if not any(e.get("event") == "ability-cast" for e in events):
            raise RuntimeError("Warden did not attack")
        path = root / "game/play.json"
        config = json.loads(path.read_bytes())
        config["resources"]["emberwatch::warden"]["health"] += 1
        path.write_text(json.dumps(config), encoding="utf-8")
        result = run(
            "--project",
            "game",
            "--verify-replay",
            output / "arena.xrreplay",
            reject=True,
        )
        if not all(
            text in result
            for text in (
                "difference at frame 1 ",
                "actor #4",
                "Vitals.health",
                "expected 96",
                "actual 97",
            )
        ):
            raise RuntimeError(result)

    print(f"Verified board, platform and combat. Open {destination} in Studio.")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--kit", type=Path, default=HERE.parents[1] / "emberwatch")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.output is None and "TEST_TMPDIR" not in os.environ:
        parser.error("Pass --output with a new directory name")
    output = args.output or Path(os.environ["TEST_TMPDIR"]) / "watchtower"
    rehearse(args.studio.resolve(), output.resolve(), args.kit.resolve())


if __name__ == "__main__":
    main()
