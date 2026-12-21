"""Measure real Studio AOT builds against a temporary editor package."""

import argparse
from collections.abc import Callable
import gzip
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
EDITOR = Path("crates/xrack-game-editor")
TARGET = "//:studio-quick"
HOSTS = {
    "studio_ui_local",
    "studio_ui_local_shared",
    "desktop_local",
    "studio_app_local",
    "quick_host_dylib",
    "quick_host_static",
}


def build(flags: list[str]) -> tuple[float, float, str]:
    """Let other Bazel clients finish without charging lock wait to compilation."""
    start = time.monotonic()
    while True:
        ready = time.monotonic()
        run = subprocess.run(
            ["bazel", "--noblock_for_lock", "build", *flags, TARGET],
            cwd=ROOT,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        if run.returncode != 9:
            break
        time.sleep(1)
    if run.returncode:
        raise RuntimeError(run.stdout)
    return time.monotonic() - ready, ready - start, run.stdout


def worker_stats(log: str) -> dict[str, object] | None:
    stats = re.search(r"XRACK_AOT (\{[^\n]+\})", log)
    return json.loads(stats[1]) if stats else None


def measure(path: Path, label: str, flags: list[str]) -> dict[str, object]:
    profile = path / f"{label}.json.gz"
    seconds, wait, log = build(
        [*flags, f"--package_path={path}:%workspace%", f"--profile={profile}"]
    )
    with gzip.open(profile, "rt") as src:
        events = json.load(src)["traceEvents"]
    actions: dict[str, float] = {}
    for event in events:
        if event.get("cat") != "action processing":
            continue
        name = event["name"]
        match = re.match(r"Compiling Rust (?:rlib|dylib|bin) (\S+)", name)
        if match:
            key = match[1]
        elif name.endswith(":studio_ui_local_codegen"):
            key = "codegen"
        else:
            continue
        actions[key] = round(event["dur"] / 1e6, 4)
    print(f"{label:12} {seconds:.3f}s ({wait:.1f}s waiting) {actions}", flush=True)
    return {
        "edit": label,
        "worker": worker_stats(log),
        "seconds": round(seconds, 3),
        "wait_seconds": round(wait, 3),
        "action_seconds": actions,
        "host_actions": sorted(HOSTS.intersection(actions)),
        "cache": [line for line in log.splitlines() if " processes:" in line],
    }


def replace(file: Path, before: str, after: str) -> None:
    text = file.read_text(encoding="utf-8")
    if text.count(before) != 1:
        raise ValueError(f"Expected exactly one occurrence of {before!r} in {file}")
    file.write_text(text.replace(before, after), encoding="utf-8")


def compiler_action(flags: list[str]) -> tuple[Path, list[str]]:
    """Use the same driver, source allowlist and partition as the Bazel action."""
    target = f"//{EDITOR}:studio_ui_local_codegen"
    subprocess.run(["bazel", "build", *flags, target], cwd=ROOT, check=True)
    execution_root = Path(
        subprocess.check_output(
            ["bazel", "info", "execution_root"], cwd=ROOT, text=True
        ).strip()
    )
    query = f'mnemonic("XrackCodegen", {target})'
    graph = json.loads(
        subprocess.check_output(
            [
                "bazel",
                "aquery",
                *flags,
                query,
                "--output=jsonproto",
                "--include_param_files",
            ],
            cwd=ROOT,
            text=True,
        )
    )
    (action,) = graph["actions"]
    params = {
        item["execPath"]: item["arguments"] for item in action.get("paramFiles", [])
    }
    driver, *arguments = action["arguments"]
    expanded = [
        arg
        for value in arguments
        for arg in (params[value[1:]] if value.startswith("@") else [value])
    ]
    return execution_root / driver, expanded


def verify(
    package: Path, flags: list[str], include_root: bool
) -> list[dict[str, object]]:
    """Compare complete output trees independently from timed builds."""
    driver, arguments = compiler_action(flags)
    output = arguments.index("-o") + 1
    previous: dict[str, bytes] = {}
    with subprocess.Popen(
        [driver, "--persistent_worker", "--worker-stats"],
        cwd=package,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as worker:

        def compare(workspace: Path, label: str, _: list[str]) -> dict[str, object]:
            nonlocal previous
            # Use new output directories on every request. A cache hit must
            # materialize all files without relying on the last action's tree.
            warm = workspace / f"{label}-worker"
            cold = workspace / f"{label}-standalone"
            for path in (warm, cold):
                path.mkdir()

            def args(path: Path) -> list[str]:
                result = arguments.copy()
                result[output] = str(path / Path(arguments[output]).name)
                return result

            assert worker.stdin is not None and worker.stdout is not None
            print(json.dumps({"arguments": args(warm)}), file=worker.stdin, flush=True)
            line = worker.stdout.readline()
            if not line:
                raise RuntimeError(f"Worker exited during {label}")
            response = json.loads(line)
            if response["exitCode"]:
                raise RuntimeError(response["output"])
            subprocess.run([driver, *args(cold)], cwd=workspace, check=True)
            actual = {f.name: f.read_bytes() for f in warm.iterdir()}
            if not actual or actual.keys() != {f.name for f in cold.iterdir()}:
                raise RuntimeError(f"{label}: generated file sets differ")
            for name, data in actual.items():
                if data != (cold / name).read_bytes():
                    raise RuntimeError(f"{label}: worker output differs in {name}")
            changed = (
                sorted(
                    name
                    for name in actual.keys() | previous.keys()
                    if actual.get(name) != previous.get(name)
                )
                if previous
                else []
            )
            previous = actual
            print(
                f"{label:12} {len(actual)} identical files, changed {changed}",
                flush=True,
            )
            return {
                "edit": label,
                "files": len(actual),
                "changed": changed,
                "worker": worker_stats(response["output"]),
            }

        samples = probes(package, flags, include_root=include_root, run=compare)
    if worker.returncode:
        raise RuntimeError(f"Worker exited with status {worker.returncode}")
    return samples


def probes(
    package: Path,
    flags: list[str],
    fresh: bool = False,
    include_root: bool = False,
    run: Callable[[Path, str, list[str]], dict[str, object]] = measure,
) -> list[dict[str, object]]:
    workspace = package / EDITOR
    shutil.copytree(ROOT / EDITOR, workspace)
    if fresh:
        # Vary action keys once per experiment, never between its edits.
        # The unused cfg has no effect on generated code or engine dependencies.
        tag = "studio_probe_" + uuid.uuid4().hex
        with (workspace / "ui/studio.xr").open("a", encoding="utf-8") as src:
            src.write(f"\n// {tag}\n")
        flags = flags + [
            f"--@rules_rust//rust/settings:per_crate_rustc_flag=//{EDITOR}:{target}@--cfg={tag}"
            for target in [
                "studio_ui_local_panel_",
                "xrack-studio-quick",
            ]
        ]
    folder = workspace / "ui/studio"
    toolbar = folder / "toolbar.xr"
    samples = [run(package, "baseline", flags), run(package, "warm", flags)]
    replace(
        folder / "workspace.xr",
        "root.selected ? #253f58",
        "root.selected && root.item.quad ? #253f58",
    )
    samples.append(run(package, "workspace", flags))
    replace(toolbar, "111px : 57px", "111px : 59px")
    samples.append(run(package, "literal", flags))
    replace(
        toolbar,
        "root.online ? 111px",
        "root.online || root.unsaved > 0 ? 111px",
    )
    samples.append(run(package, "binding", flags))
    save = 'root.command.emit("save");'
    replace(toolbar, save, "if !root.playing {" + save + "}")
    samples.append(run(package, "handler", flags))
    insert = "    project-tab := Tool {"
    replace(
        toolbar,
        insert,
        "    probe := Button { text <- root.scene-label; clicked => {"
        + save
        + "} }\n"
        + insert,
    )
    samples.append(run(package, "button", flags))
    replace(
        folder / "controls.xr",
        "root.quiet && !root.active ? 0px",
        "root.quiet && !root.active && !root.danger ? 0px",
    )
    samples.append(run(package, "shared_tool", flags))
    if include_root:
        replace(
            workspace / "ui/studio.xr",
            "width <- root.game-host ? 1456px",
            "width <- root.game-host && !root.player ? 1456px",
        )
        samples.append(run(package, "root_binding", flags))
    return samples


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument(
        "--fresh",
        action="store_true",
        help="Avoid replaying the same panel edits from the disk cache.",
    )
    parser.add_argument(
        "--static-host",
        action="store_true",
        help="Disable native host prelinking for a comparison run.",
    )
    parser.add_argument(
        "--cold-compiler",
        action="store_true",
        help="Run a fresh compiler in a sandbox for each code generation action.",
    )
    parser.add_argument(
        "--include-root",
        action="store_true",
        help="Also change the main window binding, which can invalidate the host.",
    )
    parser.add_argument(
        "--verify-generated",
        action="store_true",
        help="Compare worker and standalone compiler outputs instead of timing builds.",
    )
    args = parser.parse_args()
    if args.verify_generated and (args.fresh or args.cold_compiler or args.static_host):
        parser.error(
            "--verify-generated runs both compilers and accepts no timing switches"
        )
    flags = ["--config=studio-iterate", "--symlink_prefix=/", f"--jobs={args.jobs}"]
    if args.cold_compiler:
        flags.append("--strategy=XrackCodegen=sandboxed")
    else:
        flags.append("--worker_extra_flag=XrackCodegen=--worker-stats")
    if args.static_host:
        flags.append(f"--//{EDITOR}:prelink_host=false")
    with tempfile.TemporaryDirectory(prefix="studio-build-") as temp:
        if args.verify_generated:
            samples = verify(Path(temp).resolve(), flags, args.include_root)
        else:
            try:
                samples = probes(
                    Path(temp).resolve(), flags, args.fresh, args.include_root
                )
            finally:
                # The two package paths share a Bazel output tree. Restore the
                # normal executable and its matching runfiles even on failure.
                build(flags)
    if args.output:
        args.output.write_text(json.dumps(samples, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
