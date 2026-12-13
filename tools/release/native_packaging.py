"""Build settings and license inventories shared by xrackc and the C++ SDK."""

from collections.abc import Iterator
import json
from pathlib import Path
import subprocess

from cargo_notices import crate_notices


ROOT: Path = Path(__file__).resolve().parents[2]
BAZEL_OPTIONS: tuple[str, ...] = (
    "--repo_env=CARGO_BAZEL_ISOLATED=false",
    "--lockfile_mode=error",
)


def output(*args: str | Path) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def cargo_licenses(
    host: str, roots: tuple[str, ...] = ("xrack-compiler",), *, root: Path = ROOT
) -> Iterator[tuple[Path, str]]:
    metadata = json.loads(
        subprocess.check_output(
            (
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                host,
            ),
            cwd=root,
        )
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    dependencies = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    pending = [key for key, package in packages.items() if package["name"] in roots]
    seen = set()
    while pending:
        key = pending.pop()
        if key in seen:
            continue
        seen.add(key)
        pending.extend(
            dep["pkg"]
            for dep in dependencies[key]
            if any(kind["kind"] is None for kind in dep["dep_kinds"])
        )
        package = packages[key]
        if package["source"] is None and package["name"] != "xrack-painter":
            continue
        directory = Path(package["manifest_path"]).parent
        license_file = package["license_file"]
        files = [path for path in directory.iterdir() if path.is_file()]
        if license_file:
            files.append(directory / license_file)
        for file in crate_notices(
            package["name"],
            package["version"],
            package["repository"],
            package["license"],
            license_file,
            directory,
            files,
            root,
        ):
            yield (
                file,
                f"licenses/cargo/{package['name']}-{package['version']}/{file.name}",
            )


def rust_library_licenses(workspace: Path) -> Iterator[tuple[Path, str]]:
    sysroot = subprocess.check_output(
        ("rustc", "--print", "sysroot"),
        cwd=workspace,
        text=True,
    ).strip()
    docs = Path(sysroot) / "share" / "doc" / "rust"
    yield docs / "COPYRIGHT-library.html", "licenses/rust-library.html"
    for path in sorted((docs / "licenses").iterdir()):
        yield path, f"licenses/rust/{path.name}"
