"""Stage a game from compiler-reported dependencies inside a fresh app."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from typing import Any


def compile_game(
    compiler: Path,
    cwd: Path,
    args: list[str],
    *,
    sdk: Path | None = None,
    source: str | None = None,
) -> dict[str, Any]:
    env = dict(os.environ)
    env.pop("XRACK_IMPORT_PATH", None)
    if sdk is not None:
        env["XRACK_IMPORT_PATH"] = str(sdk)
    result = subprocess.run(
        [str(compiler), *args],
        cwd=cwd,
        env=env,
        input=None if source is None else json.dumps({"text": source}),
        text=True,
        encoding="utf-8",
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        raise ValueError(
            result.stderr.strip() or result.stdout.strip() or "Game validation failed"
        )
    return json.loads(result.stdout) if result.stdout.strip() else {}


def portable_name(path: Path) -> str:
    # Bazel labels appear in generated rules. Keep them relative and free of
    # package boundaries, platform-specific separators and shell metacharacters.
    if not path.parts or any(
        not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.+-]*", part)
        or part.lower()
        in ("build", "build.bazel", "module.bazel", "workspace", "workspace.bazel")
        or part.endswith(".")
        for part in path.parts
    ):
        raise ValueError(f"Non-portable game input path: {path}")
    return path.as_posix()


def export_game(
    project: Path, scenario: Path, compiler: Path, checkout: Path, title: str | None
) -> None:
    scenario = scenario.resolve(strict=True)
    if scenario.suffix != ".xrtest":
        raise ValueError("Expected an .xrtest scenario")
    data = json.loads(scenario.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or data.get("version") != 1 or not data.get("steps"):
        raise ValueError("Expected a version 1 scenario with runnable steps")
    component = data.get("component")
    if (
        not isinstance(component, str)
        or not re.fullmatch(r"[A-Z][A-Za-z0-9_]*", component)
        or component == "Self"
    ):
        raise ValueError(
            "The game entry must be an exported Rust-compatible Window name"
        )
    source = data.get("source")
    if not isinstance(source, str) or not source.endswith(".xr"):
        raise ValueError("A game scenario must name an .xr source")
    root = scenario.parent
    entry = root / portable_name(Path(source))
    if not entry.is_file() or entry.resolve() != entry:
        raise ValueError(
            "Game source must be a regular file inside the scenario directory"
        )
    sdk = (checkout / "crates").resolve()
    stdlib = sdk / "xrack/ui"
    text = entry.read_text(encoding="utf-8")
    info = compile_game(
        compiler, root, ["--emit", "preview", str(entry)], sdk=sdk, source=text
    )
    if component not in info.get("components", []):
        raise ValueError(f"No exported component named {component}")
    paths: dict[str, Path] = {}
    names: set[str] = set()
    for value in sorted(set(info["inputs"]) | {str(entry)}):
        path = Path(value).resolve(strict=True)
        if path.is_relative_to(root):
            relative = path.relative_to(root)
        elif path.is_relative_to(stdlib) and path.suffix == ".xr":
            # Resolve standard imports beside the entry in the standalone project.
            relative = (
                entry.parent.relative_to(root) / "xrack/ui" / path.relative_to(stdlib)
            )
        else:
            raise ValueError(f"Game input is outside the scenario directory: {path}")
        name = "game/" + portable_name(relative)
        if not path.is_file() or name.casefold() in names:
            raise ValueError(f"Invalid or duplicate game input: {name}")
        names.add(name.casefold())
        paths[name] = path
    for name, path in paths.items():
        dest = project / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(path, dest)
    main = "game/" + entry.relative_to(root).as_posix()
    if title is not None:
        body = (project / main).read_text(encoding="utf-8")
        (project / main).write_text(
            body.replace(
                '"XRack · Switchyard"', json.dumps(title, ensure_ascii=False), 1
            ),
            encoding="utf-8",
        )
    sources = sorted(
        k
        for k in paths
        if k != main and (k.endswith(".xr") or Path(k).name == "kit.json")
    )
    assets = sorted(paths.keys() - {main} - set(sources))
    data["source"] = main
    (project / "main.xrtest").write_text(
        json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    # Only the disposable scaffold's placeholder is replaced.
    (project / "main.xr").unlink()
    build = project / "BUILD.bazel"
    rules = build.read_text(encoding="utf-8").replace('"main.xr"', json.dumps(main))
    rules = rules.replace("_UI_SOURCES = []", "_UI_SOURCES = " + json.dumps(sources))
    rules = rules.replace("_UI_ASSETS = []", "_UI_ASSETS = " + json.dumps(assets))
    build.write_text(rules, encoding="utf-8")
    launcher = project / "main.rs"
    launcher.write_text(
        launcher.read_text(encoding="utf-8").replace(
            "use app_ui::App;", f"use app_ui::{component} as App;"
        ),
        encoding="utf-8",
    )
    # Validate the staged copy without the original workspace's search paths.
    declared = [
        v
        for key, items in [("--source", sources), ("--asset", assets)]
        for name in items
        for v in (key, name)
    ]
    compile_game(
        compiler,
        project,
        ["--check", "--restrict-sources", "--restrict-assets", *declared, main],
    )
    check = compile_game(compiler, project, ["--emit", "ui-test", "main.xrtest"])
    if check.get("failure") is not None or check.get("completed_steps") != len(
        data["steps"]
    ):
        raise ValueError(f"Game scenario did not complete: {check.get('failure')}")
    manifest = dict(
        version=1,
        component=component,
        entry=main,
        sources=sources,
        assets=assets,
        checks=check,
        files={
            name: hashlib.sha256((project / name).read_bytes()).hexdigest()
            for name in sorted(paths)
        },
    )
    (project / "game-inputs.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
