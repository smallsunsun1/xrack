"""Compare both native project generators outside their checkout."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def tree(path: Path) -> dict[str, bytes]:
    return {
        p.relative_to(path).as_posix(): p.read_bytes()
        for p in path.rglob("*")
        if p.is_file()
    }


def main() -> None:
    cli, studio, catalog = [Path(p).absolute() for p in sys.argv[1:]]
    bundle = json.loads(catalog.read_text(encoding="utf-8"))
    environment = os.environ.copy()
    environment.pop("BUILD_WORKING_DIRECTORY", None)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)

        def run(tool: Path, *args: str, success: bool = True) -> bytes:
            result = subprocess.run(
                [tool, *args],
                cwd=root,
                env=environment,
                capture_output=True,
                timeout=20,
            )
            if (result.returncode == 0) != success:
                raise AssertionError((tool, args, result.returncode, result.stderr))
            return result.stdout

        output = json.loads(run(cli, "templates", "--json"))
        assert output == json.loads(run(studio, "templates", "--json"))
        assert [t["id"] for t in output] == [t["id"] for t in bundle["templates"]]
        for item in bundle["templates"]:
            expected: dict[str, bytes] = {}
            for name, index in item["files"].items():
                data = bundle["payload"][index]
                expected[name] = (
                    data.encode("utf-8") if isinstance(data, str) else bytes(data)
                )
            for alias in [item["id"], *item.get("aliases", [])]:
                for tool in (cli, studio):
                    target = f"{tool.stem} projects/{alias}"
                    run(tool, "new", target, "--template", alias)
                    assert tree(root / target) == expected, (tool, alias)
        for tool in (cli, studio):
            destination = tool.stem + "-default"
            run(tool, "new", destination)
            entry = root / destination / "main.xr"
            assert entry.is_file()
            entry.write_bytes(b"local edits")
            run(tool, "new", destination, "-t", "arena", success=False)
            assert tree(root / destination) == {"main.xr": b"local edits"}
            run(tool, "new", "unknown", "-t", "../arena", success=False)
            assert not (root / "unknown").exists()
        run(studio, "--new", "legacy.xrgame")
        assert (root / "legacy.xrgame" / "scene.xrscene").is_file()


if __name__ == "__main__":
    main()
