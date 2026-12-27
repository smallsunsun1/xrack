"""Check release selection on a disposable set of real manifests."""

import importlib
import json
from pathlib import Path
import shutil
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/release"))
release = importlib.import_module("version")


class ReleaseVersionTest(unittest.TestCase):
    def test_platform_dependencies_are_pinned_for_bazel(self) -> None:
        # An existing transitive crate can mask a missing direct dependency on
        # the developer's host. Check all targets, including cross builds.
        lock = json.loads((ROOT / "Cargo.Bazel.lock").read_text(encoding="utf-8"))
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        shared = workspace["workspace"]["dependencies"]
        for member, folder in lock["workspace_members"].items():
            manifest = ROOT / folder / "Cargo.toml"
            cargo = tomllib.loads(manifest.read_text(encoding="utf-8"))
            deps = lock["crates"][member]["common_attrs"].get("deps", [])
            if isinstance(deps, list):
                deps = {"common": deps}
            for cfg, target in cargo.get("target", {}).items():
                common = deps.get("common", [])
                selected = deps.get("selects", {}).get(cfg, [])
                pinned = {entry["id"].split()[0] for entry in common + selected}
                for alias, value in target.get("dependencies", {}).items():
                    spec = value if isinstance(value, dict) else {}
                    if spec.get("workspace") and isinstance(shared[alias], dict):
                        spec = {**shared[alias], **spec}
                    if "path" in spec or spec.get("optional"):
                        continue
                    with self.subTest(member=member, cfg=cfg, dependency=alias):
                        self.assertIn(
                            spec.get("package", alias),
                            pinned,
                            "Refresh Cargo.Bazel.lock with CARGO_BAZEL_REPIN=workspace",
                        )

    def test_compiler_payloads_have_matching_tail_crates(self) -> None:
        import compiler_bundles as bundles

        hosts = bundles.hosts()
        self.assertEqual(len(hosts), 5)
        for host in hosts:
            with self.subTest(host=host):
                tail = bundles.compiler_tail_package(ROOT, host)
                self.assertIsNotNone(tail)
                name = bundles.compiler_tail_crate_name(host)
                main = ROOT / "bundles/compiler" / host / "Cargo.toml"
                dependency = tomllib.loads(main.read_text(encoding="utf-8"))[
                    "dependencies"
                ][name]
                self.assertEqual((main.parent / dependency["path"]).resolve(), tail)
                self.assertEqual(
                    dependency["version"], f"={release.workspace_version(ROOT)}"
                )
                manifest = tomllib.loads(
                    (tail / "Cargo.toml").read_text(encoding="utf-8")
                )
                self.assertEqual(manifest["package"]["name"], name)

    def test_version_sync_and_stale_inputs(self) -> None:
        current = release.workspace_version(ROOT)
        self.assertEqual(release.updates(ROOT, current), {})
        self.assertEqual(release.lock_errors(ROOT, current), [])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for source in [
                *release.patterns(ROOT),
                *(ROOT / lock for lock in release.CARGO_LOCKS),
                ROOT / "Cargo.Bazel.lock",
            ]:
                path = root / source.relative_to(ROOT)
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, path)
            future = "99.88.77"
            changes = release.updates(root, future)
            expected = (
                "Cargo.toml",
                "MODULE.bazel",
                "crates/xrack/BUILD.bazel",
                "crates/xrack-game-editor/app/package_macos.sh",
                "examples/game-editor/BUILD.bazel",
                "examples/ironwood/BUILD.bazel",
                "examples/game-plugin/Cargo.toml",
                "examples/game-plugin/meter/Cargo.toml",
                "examples/game-plugin/consumer/Cargo.toml",
                "bindings/python/BUILD.bazel",
                "templates/native/Cargo.toml",
                "templates/python/requirements.txt",
                "templates/rust/Cargo.toml",
                "crates/xrack-lsp/vscode/package-lock.json",
                "templates/switchyard/Cargo.toml",
            )
            for relative in expected:
                self.assertIn(root / relative, changes)
            for path, contents in changes.items():
                path.write_text(contents, encoding="utf-8")
            self.assertIn(
                'version = "0.1.0"',
                (root / "templates/native/Cargo.toml").read_text(),
            )
            lock = json.loads(
                (root / "crates/xrack-lsp/vscode/package-lock.json").read_text()
            )
            self.assertEqual(
                (lock["version"], lock["packages"][""]["version"]), (future, future)
            )
            self.assertFalse(release.updates(root, future))
            notes = (root / "docs/release.md").read_text(encoding="utf-8")
            studio = (root / "crates/xrack-game-editor/app/package_macos.sh").read_text(
                encoding="utf-8"
            )
            self.assertIn(
                f"<key>CFBundleShortVersionString</key><string>{future}</string>",
                studio,
            )
            self.assertIn(f"## XRack {future}", notes)
            self.assertIn(f"## Try XRack {future}", (root / "README.md").read_text())
            self.assertIn(
                f'xrack-testing = "={future}"',
                (root / "docs/testing/README.md").read_text(),
            )
            self.assertIn("## 0.13.0 release notes", notes)
            plugin = (root / "examples/game-plugin/Cargo.toml").read_text()
            self.assertIn(f'version = "={future}"', plugin)
            self.assertIn('version = "0.1.0"', plugin)
            for lock in release.CARGO_LOCKS:
                package = {
                    "game-plugin": "xrack-game",
                    "bevy": "xrack-ecs",
                }.get(lock.parent.name, "xrack")
                self.assertTrue(
                    any(
                        s.startswith(f"{lock.as_posix()}: {package} ")
                        for s in release.lock_errors(root, future)
                    )
                )
            self.assertIn(f"version.py check --tag v{future}", notes)
            self.assertTrue(
                any(
                    s.startswith("Cargo.Bazel.lock")
                    for s in release.lock_errors(root, future)
                )
            )
            stale = root / "bindings/python/BUILD.bazel"
            shutil.copyfile(ROOT / "bindings/python/BUILD.bazel", stale)
            self.assertEqual(list(release.updates(root, future)), [stale])


if __name__ == "__main__":
    unittest.main()
