"""Regression checks for staging and retrying the Cargo release."""

import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import publish_crates as release


VERSION = "0.13.0"
COMMIT = "0123456789abcdef0123456789abcdef01234567"
IDENTITY = {
    "version": VERSION,
    "source_commit": COMMIT,
    "compiler_sha256": "compiler",
}


class RendererReleaseTests(unittest.TestCase):
    def test_compiler_archive_limit_uses_compressed_package_bytes(self) -> None:
        compiler = "xrackc-bin-x86_64-pc-windows-msvc"
        tail = f"{compiler}-tail"
        with tempfile.TemporaryDirectory(prefix="xrack-package-size-") as directory:
            packages = Path(directory)
            head_archive = packages / f"{compiler}-{VERSION}.crate"
            tail_archive = packages / f"{tail}-{VERSION}.crate"
            with head_archive.open("wb") as head:
                head.truncate(release.bundles.CRATES_IO_SIZE_LIMIT)
            tail_archive.write_bytes(b"tail")
            release.bundles.verify_package_sizes(packages, VERSION, [compiler, tail])
            with tail_archive.open("r+b") as payload:
                payload.truncate(release.bundles.CRATES_IO_SIZE_LIMIT + 1)
            with self.assertRaisesRegex(ValueError, rf"{tail}.*by 1 bytes"):
                release.bundles.verify_package_sizes(packages, VERSION, [compiler, tail])

    def test_retry_checks_payload_digest_and_yank_state(self) -> None:
        name = "xrackc-bin-macos-aarch64"
        with (
            patch.object(release, "published_version", return_value=None) as index,
            patch.object(release, "published_metadata", return_value=IDENTITY) as metadata,
        ):
            self.assertTrue(release.pending_staged_package(name, VERSION, IDENTITY))
            index.return_value = {"cksum": "archive", "yanked": False}
            self.assertFalse(release.pending_staged_package(name, VERSION, IDENTITY))
            metadata.assert_called_with(name, VERSION, "archive", "release.json")
            metadata.return_value = {**IDENTITY, "compiler_sha256": "other"}
            with self.assertRaisesRegex(RuntimeError, "different release state"):
                release.pending_staged_package(name, VERSION, IDENTITY)
            metadata.return_value = IDENTITY
            index.return_value = {"cksum": "archive", "yanked": True}
            with self.assertRaisesRegex(RuntimeError, "different release state"):
                release.pending_staged_package(name, VERSION, IDENTITY)

    def publish_plan(self, existing: set[str]) -> list[list[str]]:
        def output(*args: str) -> str:
            if args[0] == "cargo":
                return json.dumps(
                    {
                        "packages": [
                            {"name": name, "version": VERSION, "publish": None}
                            for name in release.CRATES
                        ]
                    }
                )
            return "" if args[1] == "status" else COMMIT

        def published_version(name: str, version: str) -> dict[str, object] | None:
            self.assertEqual(version, VERSION)
            return {"cksum": "archive", "yanked": False} if name in existing else None

        with (
            tempfile.TemporaryDirectory(prefix="xrack-release-test-") as directory,
            patch.object(release, "output", side_effect=output),
            patch.object(release, "published_version", side_effect=published_version),
            patch.object(release, "matches_commit", return_value=True),
            patch.object(release.bundles, "stage_workspace"),
            patch.object(release, "pending_bundles", return_value=["compiler-payload"]),
            patch.object(release, "verify_media_sources"),
            patch.object(release, "cargo") as cargo,
            patch.dict(release.os.environ, {"CARGO_REGISTRY_TOKEN": "test-only"}),
            patch("sys.argv", ["publish_crates.py", VERSION, "--publish", "--archives", str(Path(directory))]),
        ):
            release.main()
            return [call.args[3] for call in cargo.call_args_list]

    def test_owned_painter_publishes_before_renderer_and_consumers(self) -> None:
        bootstrap, bundles, sources = self.publish_plan(existing=set())
        self.assertLess(bootstrap.index("xrack-painter"), bootstrap.index("xrack-renderer-wgpu"))
        self.assertEqual(bundles, ["compiler-payload"])
        self.assertIn("xrack", sources)

    def test_early_packages_cover_facade_and_game_dependencies(self) -> None:
        early, _, later = self.publish_plan(existing=set())
        self.assertEqual(set(early), set(release.BOOTSTRAP_CRATES))
        self.assertEqual(len(set(release.CRATES)), len(release.CRATES))
        for dep, consumer in [
            ("xrack-core", "xrack-syntax"), ("xrack-syntax", "xrack-runtime"),
            ("xrack-macros", "xrack-ecs"), ("xrack-ecs", "xrack-game"),
            ("xrack-runtime", "xrack-game"),
        ]:
            self.assertLess(early.index(dep), early.index(consumer))
        self.assertIn("xrack", later)
        self.assertIn("xrack-build", later)

    def test_retry_skips_the_uploaded_painter(self) -> None:
        bootstrap, _, _ = self.publish_plan(existing={"xrack-painter"})
        self.assertNotIn("xrack-painter", bootstrap)
        self.assertIn("xrack-renderer-wgpu", bootstrap)


if __name__ == "__main__":
    unittest.main()
