"""Assemble the VSIX from declared Bazel inputs."""

import argparse
from collections import defaultdict
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib

from cargo_notices import crate_notices
from media_bundles import library_name, source_notice
from package_vscode import RUNTIME_CRATES, TARGETS, verify_vsix, vsix_name


def finish_sdk(
    destination: Path, manifest: Path, toolchain: Path, licenses: dict[str, Path]
) -> str:
    members = [f"crates/{crate}" for crate in RUNTIME_CRATES]
    source = manifest.read_text(encoding="utf-8")
    text = re.sub(
        r"(?m)^members\s*=\s*\[[^\]]*\]",
        f"members = {json.dumps(members)}",
        source,
        count=1,
    )
    metadata = tomllib.loads(text)["workspace"]
    if metadata["members"] != members:
        raise ValueError("could not set the preview SDK workspace members")
    (destination / "Cargo.toml").write_text(text, encoding="utf-8")
    shutil.copyfile(toolchain, destination / "rust-toolchain.toml")
    for member in members:
        crate = destination / member
        for name, license_file in licenses.items():
            if not (crate / name).is_file():
                shutil.copyfile(license_file, crate / name)
    return metadata["package"]["version"]


def stage_cargo_notices(destination: Path, entries: list[list[str]]) -> None:
    crates: dict[str, dict[str, Path]] = defaultdict(dict)
    for name, source in entries:
        repository, relative = name.split("/", 1)
        crates[repository][relative] = Path(source)

    for files in crates.values():
        manifest = files["Cargo.toml"]
        package = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]
        name = package["name"]
        version = package["version"]
        notices = crate_notices(
            name,
            version,
            package.get("repository"),
            package.get("license"),
            package.get("license-file"),
            manifest.parent,
            files.values(),
            Path("."),
        )
        directory = destination / f"{name}-{version}"
        directory.mkdir(parents=True, exist_ok=True)
        for notice in notices:
            shutil.copyfile(notice, directory / notice.name)


def stage_npm_dependencies(
    stage: Path, extension: dict[str, object], directories: list[str]
) -> None:
    # rules_js stores packages in a pnpm layout. Restore npm's locked install
    # paths in the temporary extension so vsce can enumerate production files.
    packages: dict[tuple[str, str], Path] = {}
    for directory in directories:
        source = Path(directory)
        manifest = source / "package.json"
        if manifest.is_file():
            package = json.loads(manifest.read_text(encoding="utf-8"))
            packages[package["name"], package["version"]] = source

    lock = json.loads((stage / "package-lock.json").read_text(encoding="utf-8"))[
        "packages"
    ]
    if lock[""]["version"] != extension["version"] or lock[""].get(
        "dependencies", {}
    ) != extension.get("dependencies", {}):
        raise ValueError("VS Code package.json and package-lock.json are out of sync")
    for location, entry in sorted(lock.items()):
        if not location or entry.get("dev"):
            continue
        path = Path(location)
        if (
            not location.startswith("node_modules/")
            or ".." in path.parts
            or "\\" in location
        ):
            raise ValueError(f"Invalid npm package location {location}")
        name = entry.get("name", location.rsplit("node_modules/", 1)[-1])
        source = packages.get((name, entry["version"]))
        if source is None:
            if entry.get("optional"):
                continue
            raise ValueError(
                f"Missing {name}@{entry['version']} in the Bazel npm store"
            )
        shutil.copytree(source, stage / path, dirs_exist_ok=True)


def package_environment(directory: Path, stage: Path) -> dict[str, str]:
    home = directory / "home"
    home.mkdir()
    config = home / ".npmrc"
    config.touch()
    global_config = home / "global.npmrc"
    global_config.touch()
    environment = {
        key: value
        for key, value in os.environ.items()
        if not key.lower().startswith("npm_config_")
        and key
        not in {
            "PATH",
            "NODE_OPTIONS",
            "NODE_PATH",
            "RUNFILES_DIR",
            "RUNFILES_MANIFEST_FILE",
        }
    }
    if os.name == "nt":
        import ctypes

        # vsce runs npm through cmd.exe. rules_js supplies npm.bat on PATH,
        # while the Bazel action deliberately starts without a host PATH.
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        system_directory = ctypes.create_unicode_buffer(32768)
        length = kernel32.GetSystemDirectoryW(system_directory, len(system_directory))
        if length == 0:
            raise ctypes.WinError(ctypes.get_last_error())
        system_path = Path(system_directory.value)
        environment["COMSPEC"] = str(system_path / "cmd.exe")
        environment["SYSTEMROOT"] = str(system_path.parent)
        environment["PATHEXT"] = ".COM;.EXE;.BAT;.CMD"
    return {
        **environment,
        "JS_BINARY__CHDIR": str(stage),
        "JS_BINARY__NO_CD_BINDIR": "1",
        "HOME": str(home),
        "USERPROFILE": str(home),
        "XDG_CONFIG_HOME": str(home),
        "XDG_CACHE_HOME": str(home),
        "TMPDIR": str(directory),
        "TEMP": str(directory),
        "TMP": str(directory),
        "npm_config_userconfig": str(config),
        "npm_config_globalconfig": str(global_config),
        "npm_config_cache": str(home / "npm-cache"),
        "npm_config_offline": "true",
        "npm_config_update_notifier": "false",
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for option in (
        "input",
        "output",
        "compiler",
        "lsp",
        "preview",
        "media",
        "workspace-manifest",
        "rust-toolchain",
        "license-mit",
        "license-apache",
        "vsce",
    ):
        parser.add_argument("--" + option, required=True, type=Path)
    parser.add_argument("--platform", required=True, choices=TARGETS.values())
    parser.add_argument("--strip", type=Path)
    args = parser.parse_args()

    platform = args.platform
    host = next(host for host, target in TARGETS.items() if target == platform)
    suffix = ".exe" if platform.startswith("win32-") else ""
    licenses = {"LICENSE-MIT": args.license_mit, "LICENSE-APACHE": args.license_apache}
    output = args.output.absolute()
    inventory = json.loads(args.input.read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="xrack-vsix-") as temp:
        directory = Path(temp).absolute()
        stage = directory / "extension"
        for name, source in inventory["sources"]:
            if name == "templates/packed.json":
                catalog = json.loads(Path(source).read_text(encoding="utf-8"))
                payload = catalog.pop("payload")
                for template in catalog["templates"]:
                    for relative, index in template["files"].items():
                        target = stage / "templates" / template["id"] / relative
                        target.parent.mkdir(parents=True, exist_ok=True)
                        content = payload[index]
                        target.write_bytes(
                            content.encode("utf-8")
                            if isinstance(content, str)
                            else bytes(content)
                        )
                (stage / "templates/catalog.json").write_text(
                    json.dumps(catalog, ensure_ascii=False, indent=2) + "\n",
                    encoding="utf-8",
                )
                continue
            destination = stage / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, destination)
        extension = json.loads((stage / "package.json").read_text(encoding="utf-8"))
        stage_npm_dependencies(stage, extension, inventory["npm_directories"])
        version = finish_sdk(
            stage / "preview-sdk",
            args.workspace_manifest,
            args.rust_toolchain,
            licenses,
        )
        if extension["version"] != version:
            raise ValueError(
                f"VS Code extension version differs from Cargo version {version}"
            )
        if output.name != vsix_name(extension, platform):
            raise ValueError(
                f"VSIX output name {output.name} does not match the manifest"
            )
        shutil.copyfile(licenses["LICENSE-MIT"], stage / "LICENSE")
        shutil.copyfile(licenses["LICENSE-APACHE"], stage / "LICENSE-APACHE")

        server = stage / "server"
        compiler = server / ("xrackc" + suffix)
        if args.strip:
            subprocess.run(
                (
                    args.strip.absolute(),
                    "--strip-unneeded",
                    "-o",
                    compiler,
                    args.compiler,
                ),
                check=True,
            )
        else:
            shutil.copyfile(args.compiler, compiler)
        shutil.copyfile(args.lsp, server / ("xrack-lsp" + suffix))
        shutil.copyfile(args.preview, server / ("xrack-preview" + suffix))
        shutil.copyfile(args.media, server / library_name(host))
        for binary in (
            compiler,
            server / ("xrack-lsp" + suffix),
            server / ("xrack-preview" + suffix),
        ):
            binary.chmod(0o755)
        (server / "licenses/media/sources.txt").write_text(
            source_notice(version, TARGETS), encoding="utf-8"
        )
        cargo_dir = server / "licenses/cargo"
        stage_cargo_notices(cargo_dir, inventory["cargo"])
        painter = cargo_dir / f"xrack-painter-{version}"
        painter.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(
            stage / "preview-sdk/crates/xrack-painter/LICENSE-MIT",
            painter / "LICENSE-MIT",
        )

        subprocess.run(
            (
                args.vsce.absolute(),
                "package",
                "--no-yarn",
                "--target",
                platform,
                "--out",
                output,
            ),
            cwd=stage,
            env=package_environment(directory, stage),
            check=True,
        )
        verify_vsix(output, extension, platform)


if __name__ == "__main__":
    main()
