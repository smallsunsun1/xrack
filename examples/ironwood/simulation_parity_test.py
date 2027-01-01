"""Check the two CLI hosts with the same gameplay inputs and recording."""

import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def main(core: Path, project: Path) -> None:
    def digest(host: Path, *args: str) -> str:
        output = subprocess.check_output([host, *args], text=True)
        found = re.search(r"\bdigest=([0-9a-f]{16})\b", output)
        if not found:
            raise ValueError(f"{host.name} did not report a digest: {output}")
        return found[1]

    for case in [
        ("--soak", "--ticks", "400", "--seed", "17"),
        ("--threaded-battle", "16", "--ticks", "10"),
    ]:
        if digest(core, *case) != digest(project, *case):
            raise ValueError(f"Simulation drift in {case}")

    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        catalog = {
            "version": 1,
            "game": "ironwood",
            "entry": "woods",
            "levels": ["river", "woods"],
        }
        path = root / "game.json"
        path.write_text(json.dumps(catalog), encoding="utf-8")
        for level, arena in [("woods", "forest"), ("river", "ford")]:
            source = root / f"{level}.tmj"
            subprocess.run(
                [project, "--map", arena, "--export-map", source], check=True
            )
        args = (
            "--seed",
            "12",
            "--ticks",
            "245",
            "--opening",
            "march",
            "--bot",
            "easy",
            "--house",
            "ember",
            "--opponent",
            "gale",
        )
        for level, choice in [("woods", ()), ("river", ("--level", "river"))]:
            selection = ("--project", str(root), *choice, *args)
            expected = digest(project, *selection)
            if digest(core, *selection) != expected:
                raise ValueError(f"Project simulation drift in {level}")
            if (
                digest(core, "--map-file", str(root / f"{level}.tmj"), *args)
                != expected
            ):
                raise ValueError(f"Map simulation drift in {level}")

        def reject(*extra: str) -> None:
            run = subprocess.run([core, "--project", root, *extra], capture_output=True)
            if run.returncode == 0 or b"digest=" in run.stdout:
                raise ValueError("Bad catalog started a partial match")

        reject("--level", "../river")
        for unsupported in [
            {"workspace": 1},
            {"game": "other"},
            {"requires": ["plugin"]},
        ]:
            path.write_text(json.dumps({**catalog, **unsupported}), encoding="utf-8")
            reject()
        path.write_text(json.dumps(catalog), encoding="utf-8")
        tape = root / "battle.iw"
        digest(
            project,
            "--seed",
            "9",
            "--ticks",
            "200",
            "--opening",
            "march",
            "--record",
            str(tape),
        )
        if digest(project, "--replay", str(tape)) != digest(
            core, "--replay", str(tape)
        ):
            raise ValueError("Input replay diverged")
        tape.write_bytes(b"IW14")
        result = subprocess.run(
            [core, "--replay", tape], capture_output=True, text=True
        )
        if not result.returncode or "project" not in result.stderr.lower():
            raise ValueError("The standalone runtime accepted a project snapshot")


if __name__ == "__main__":
    main(*(Path(arg).resolve() for arg in sys.argv[1:]))
