"""Assemble and exercise a playable Field Kit with an Emberwatch encounter."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).absolute().parent


def rehearse(studio: Path, output: Path, kit: Path) -> None:
    output.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(dir=output) as temp:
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
        destination = output / "Watchtower.xrgame"
        run("--project", "game", "--cook", "bundle")
        run("--install", "bundle", "--export", destination)

        trials = json.loads((HERE / "trials.json").read_bytes())
        for level, batches in trials.items():
            ticks = sum(batch["steps"] for batch in batches)
            tape = output / f"{level}.xrreplay"
            (root / "input.json").write_text(json.dumps(batches), encoding="utf-8")
            run(
                "--project",
                "game",
                "--trial-scene",
                level,
                "--trial-input",
                "input.json",
                "--check",
                str(ticks),
                "--record-replay",
                tape,
            )
            for project in ["game", destination]:
                report = run("--project", project, "--verify-replay", tape)
                if f"verified through tick {ticks}" not in report:
                    raise RuntimeError(report)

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
        if "difference at frame 1 " not in result:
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
