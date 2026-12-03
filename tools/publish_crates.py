#!/usr/bin/env python3
"""Verify XRack's Cargo release or upload a release verified by the workflow."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
from urllib.error import HTTPError
from urllib.request import urlopen

import compiler_bundles as bundles
import femtovg_bundle
import mlir_bundles
import media_bundles

ROOT = bundles.ROOT
CRATES = (
    "xrack-syntax",
    "xrack-runtime",
    "xrack-assets",
    "xrack-layout",
    "xrack-testing",
    "xrack-pdf",
    "xrack-painter",
    "xrack-renderer-wgpu",
    "xrack-media",
    "xrack-platform-winit",
    "xrack-scene-import",
    "xrack-ir",
    "xrack-mlir",
    "xrack-resources",
    "xrack-interpreter",
    "xrack",
    "xrack-build",
)
BOOTSTRAP_CRATES = (
    "xrack-syntax", "xrack-runtime", "xrack-assets", "xrack-layout",
    "xrack-testing", "xrack-pdf", "xrack-painter", "xrack-renderer-wgpu", "xrack-scene-import",
    femtovg_bundle.RENDERER,
)

LEGACY_CRATES = tuple(
    femtovg_bundle.RENDERER if name == "xrack-renderer-wgpu" else name
    for name in CRATES if name not in ("xrack-painter", "xrack-pdf")
)


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def published_version(name, version):
    try:
        with urlopen(f"https://index.crates.io/xr/ac/{name}", timeout=30) as index:
            for line in index:
                entry = json.loads(line)
                if entry["vers"] == version:
                    return entry
    except HTTPError as error:
        if error.code != 404:
            raise
    return None


def published_metadata(name, version, checksum, member):
    package = f"{name}-{version}"
    with urlopen(f"https://static.crates.io/crates/{name}/{package}.crate", timeout=30) as response:
        archive = response.read()
    if hashlib.sha256(archive).hexdigest() != checksum:
        raise RuntimeError(f"{package}: downloaded archive differs from the registry checksum")
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as bundle:
        try:
            with bundle.extractfile(f"{package}/{member}") as record:
                return json.load(record)
        except KeyError:
            return None


def matches_commit(name, version, checksum, commit):
    metadata = published_metadata(name, version, checksum, ".cargo_vcs_info.json")
    recorded = (metadata or {}).get("git", {})
    return recorded.get("sha1") == commit and not recorded.get("dirty", False)


def pending_staged_package(name: str, version: str, identity: dict[str, object]) -> bool:
    published = published_version(name, version)
    if published is None:
        return True
    recorded = published_metadata(name, version, published["cksum"], "release.json")
    if (
        published["yanked"]
        or not isinstance(recorded, dict)
        or any(recorded.get(key) != value for key, value in identity.items())
    ):
        raise RuntimeError(f"{name} {version} already exists with a different release state")
    print(f"{name} {version} already published from {str(identity['source_commit'])[:7]}", flush=True)
    return False


def pending_crates(
    version: str, commit: str, renderer_identity: dict[str, object] | None = None
) -> list[str]:
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"))
    versions = {package["name"]: package["version"] for package in metadata["packages"]
                if package["publish"] != []}
    crates: tuple[str, ...] = CRATES if "xrack-renderer-wgpu" in versions else LEGACY_CRATES
    for name in crates:
        if versions.get(name) != version:
            raise RuntimeError(f"{name}: release version {version} does not match the manifest")
    pending = []
    for name in crates:
        if name == femtovg_bundle.RENDERER and renderer_identity is not None:
            if pending_staged_package(name, version, renderer_identity):
                pending.append(name)
            continue
        published = published_version(name, version)
        if published is None:
            pending.append(name)
        elif published["yanked"] or not matches_commit(name, version, published["cksum"], commit):
            raise RuntimeError(f"{name} {version} already exists with a different release state")
        else:
            print(f"{name} {version} already published from {commit[:7]}", flush=True)
    return pending


def pending_bundles(workspace, archives, version, commit):
    pending = []

    def add(name, identity):
        if pending_staged_package(name, version, identity):
            pending.append(name)

    for host in bundles.hosts():
        provenance = bundles.install_bundle(workspace, archives, version, host, commit)
        compiler_identity = {
            key: provenance[key] for key in (
                "version", "host", "source_commit", "compiler_sha256", "mlir_tail_sha256"
            )
        }
        if "compiler_tail_sha256" in provenance:
            compiler_identity["compiler_tail_sha256"] = provenance["compiler_tail_sha256"]
            add(bundles.compiler_tail_crate_name(host), compiler_identity)
        add(bundles.crate_name(host), compiler_identity)
        archive, _ = bundles.verified_archive(archives, version, host)
        native = {
            "version": version, "host": host, "source_commit": commit,
            "artifacts": mlir_bundles.stage_bundle(workspace, archive, host),
        }
        (workspace / "bundles/mlir" / host / "release.json").write_text(
            json.dumps(native, sort_keys=True) + "\n"
        )
        add(f"xrack-mlir-bin-{host}", native)

    parser = workspace / "crates/xrack-parser"
    identity = {
        "version": version, "source_commit": commit,
        "generated": {
            file.name: hashlib.sha256(file.read_bytes()).hexdigest()
            for file in sorted((parser / "generated").iterdir())
        },
    }
    (parser / "release.json").write_text(json.dumps(identity, sort_keys=True) + "\n")
    add("xrack-parser", identity)
    for host in bundles.hosts():
        archive = bundles.verified_archive(archives, version, host)[0]
        media = {
            "version": version, "host": host, "source_commit": commit,
            "artifacts": media_bundles.stage_bundle(workspace, archive, host),
        }
        (workspace / "bundles/media" / host / "release.json").write_text(
            json.dumps(media, sort_keys=True) + "\n"
        )
        add(f"xrack-media-bin-{host}", media)
    return pending


def cargo(workspace, target_dir, mode, packages):
    if packages:
        command = ["cargo", *mode, "--registry", "crates-io", "--locked", "--target-dir", str(target_dir)]
        for name in packages:
            command.extend(("-p", name))
        subprocess.run(command, cwd=workspace, check=True)


def verify_media_sources(archives, version):
    for host in bundles.hosts():
        name = media_bundles.source_asset(version, host)
        with tarfile.open(archives / name, "r:gz") as source:
            for required in ("ffmpeg/COPYING.LGPLv2.1", "miniaudio/miniaudio.h",
                             "xrack-media/native_api.h", "xrack-build/.bazelrc"):
                if not source.getmember(required).isfile():
                    raise RuntimeError(f"{name}: missing {required}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("--publish", action="store_true", help="upload after the workflow verification job")
    parser.add_argument("--archives", type=Path, help="directory with all Bazel compiler archives and checksums")
    args = parser.parse_args()
    if output("git", "status", "--porcelain"):
        parser.error("the release checkout must be clean")
    if args.publish and args.archives is None:
        parser.error("--publish requires --archives")
    commit = output("git", "rev-parse", "HEAD")
    # Manual retries can publish the renderer used by the tagged source.
    optimized_renderer = femtovg_bundle.has_patches(ROOT)
    # Cargo's temporary package registry caches by crate version and target directory.
    # A fresh directory keeps a previous dry-run of the same version out of this release.
    with tempfile.TemporaryDirectory(prefix="xrack-release-") as directory:
        stage = Path(directory)
        workspace = stage / "workspace"
        if optimized_renderer or args.archives is not None:
            bundles.stage_workspace(workspace)

        renderer_identity: dict[str, object] | None = None
        companion = []
        if optimized_renderer:
            package = femtovg_bundle.stage_renderer(workspace, source_commit=commit)
            renderer_identity = json.loads((package / "release.json").read_text(encoding="utf-8"))
            if pending_staged_package(femtovg_bundle.PACKAGE, args.version, renderer_identity):
                companion.append(femtovg_bundle.PACKAGE)
            femtovg_bundle.update_lock(workspace)

        pending = pending_crates(args.version, commit, renderer_identity)
        renderer = [
            name for name in pending if optimized_renderer and name == femtovg_bundle.RENDERER
        ]
        bootstrap = [name for name in pending if name in BOOTSTRAP_CRATES and name not in renderer]
        sources = [name for name in pending if name not in bootstrap and name not in renderer]

        if args.archives is None:
            # Before the compiler build, verify the packages that have no host payload dependency.
            verification = ["publish", "--dry-run"]
            if optimized_renderer:
                verification.append("--allow-dirty")
            cargo(
                workspace if optimized_renderer else ROOT,
                stage / "build",
                verification,
                [*bootstrap, *companion, *renderer],
            )
            return
        archives = args.archives.resolve()
        verify_media_sources(archives, args.version)
        payloads = pending_bundles(workspace, archives, args.version, commit)
        if not args.publish:
            # The platform matrix has already built and run the Cargo consumer.
            # Verify the normalized package graph before providing the registry token.
            packages = [*payloads, *companion, *pending]
            cargo(workspace, stage / "build", ["package", "--no-verify", "--allow-dirty"], packages)
            for name in packages:
                artifact = stage / "build" / "package" / f"{name}-{args.version}.crate"
                if artifact.stat().st_size > 10_000_000:
                    raise RuntimeError(f"{artifact.name} exceeds the crates.io package size limit")
            return
        if (payloads or companion or pending) and not os.environ.get("CARGO_REGISTRY_TOKEN"):
            parser.error("configure CARGO_REGISTRY_TOKEN in the crates-io environment")
        cargo(ROOT, stage / "bootstrap", ["publish", "--no-verify"], bootstrap)
        cargo(
            workspace,
            stage / "renderer",
            ["publish", "--no-verify", "--allow-dirty"],
            [*companion, *renderer],
        )
        cargo(workspace, stage / "bundles", ["publish", "--no-verify", "--allow-dirty"], payloads)
        # Source crates are packaged from the clean tag and resolve published payloads.
        cargo(ROOT, stage / "source", ["publish", "--no-verify"], sources)


if __name__ == "__main__":
    main()
