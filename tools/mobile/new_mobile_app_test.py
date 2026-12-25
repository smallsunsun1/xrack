"""Exercise the standalone project generator with the real template files."""

import json
import os
import re
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main

from new_mobile_app import SOURCE, App, initialize


class MobileProjectTest(TestCase):
    def test_generated_launchers_and_editor_tasks_use_the_app_workspace(self) -> None:
        with TemporaryDirectory() as directory:
            app = Path(directory) / "my app"
            initialize(app, template="profile")
            build = (app / "BUILD.bazel").read_text()
            editor = json.loads((app / ".vscode/tasks.json").read_text())
            for task in editor["tasks"]:
                if not {"--watch", "--live"}.intersection(task["args"]):
                    continue
                self.assertTrue(task["isBackground"])
                matcher = task["problemMatcher"][0]
                error = re.match(
                    matcher["pattern"]["regexp"], "./main.xr:52:33: unknown property"
                )
                self.assertIsNotNone(error)
                self.assertEqual(
                    error.groups(), ("./main.xr", "52", "33", "unknown property")
                )
                self.assertRegex(
                    "Building //:ios_app with --config=ios-sim",
                    matcher["background"]["beginsPattern"],
                )
                self.assertRegex(
                    "Watching for changes. Ctrl+C stops the watcher.",
                    matcher["background"]["endsPattern"],
                )
            for platform in ("android", "ios"):
                self.assertIn(f'actual = "@xrack//bazel:run_{platform}"', build)
                device = "--device=${input:" + platform + "Device}"
                commands = [
                    task["args"][3:]
                    for task in editor["tasks"]
                    if task["command"] == "bazel"
                    and task["type"] == "process"
                    and task["args"][:3] == ["run", "//:" + platform, "--"]
                    and task["options"]["cwd"] == "${workspaceFolder}"
                ]
                self.assertEqual(
                    commands,
                    [["--list"], [device], [device, "--watch"], [device, "--live"]],
                )
                self.assertIn(
                    platform + "Device", [item["id"] for item in editor["inputs"]]
                )

    def test_audio_cache_pairs_the_generated_declarations_with_the_header(self) -> None:
        with TemporaryDirectory() as root:
            bindings = Path(root) / "audio_bindings.rs"
            destination = Path(root) / "cached"
            with self.assertRaises(ValueError):
                initialize(destination, audio_bindings=bindings)
            self.assertFalse(destination.exists())
            bindings.write_text("// generated bindings\n")
            initialize(destination, audio_bindings=bindings)
            cache = destination / ".xrack-tools"
            self.assertEqual(
                (cache / bindings.name).read_bytes(), bindings.read_bytes()
            )
            self.assertEqual(
                (cache / "audio_device.h").read_bytes(),
                (SOURCE / "crates/xrack-media/audio_device.h").read_bytes(),
            )
            self.assertIn(
                "mobile_audio.bzl", (destination / "MODULE.bazel").read_text()
            )
            settings = (destination / ".bazelrc").read_text()
            for config in ("android-tools", "ios-sim", "ios-device"):
                self.assertIn(
                    f"build:{config} --@xrack//crates/xrack-media:mobile_audio_source=@xrack_mobile_audio//:audio_bindings.rs",
                    settings,
                )

    def test_live_modules_reuse_only_the_declarations_from_the_matching_toolchain(
        self,
    ) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            bindings = root / "c_bindings.rs"
            app = root / "external"
            with self.assertRaises(ValueError):
                initialize(app, mlir_bindings=bindings)
            self.assertFalse(app.exists())
            bindings.write_text("// fixture")
            initialize(app, mlir_bindings=bindings)
            tools = app / ".xrack-tools"
            self.assertEqual((tools / "c_bindings.rs").read_text(), "// fixture")
            self.assertEqual(
                (tools / "c_api.h").read_bytes(),
                (SOURCE / "mlir/include/xrack-c/Xrack.h").read_bytes(),
            )
            self.assertEqual(
                (tools / "mlir-build.txt").read_bytes(),
                (SOURCE / "mlir/BUILD.bazel").read_bytes(),
            )
            self.assertTrue(
                (tools / "llvm-version.txt").read_text().startswith("llvm.version(")
            )
            build = (app / "BUILD.bazel").read_text()
            self.assertEqual(build.count("assets = _UI_ASSETS"), 3)
            self.assertIn('name = "app_live"', build)
            self.assertIn(
                'feature = "xrack-mobile-live"', (app / "main.rs").read_text()
            )

    def test_local_compiler_is_copied_and_shared_without_a_path_lookup(self) -> None:
        with TemporaryDirectory() as root:
            compiler = Path(root) / "compiler"
            destination = Path(root) / "app"
            with self.assertRaises(ValueError):
                initialize(destination, compiler=compiler)
            self.assertFalse(destination.exists())
            compiler.write_bytes(b"test tool")
            compiler.chmod(0o755)
            initialize(destination, compiler=compiler)
            compiler.unlink()
            local = destination / ".xrack-tools/xrackc"
            self.assertEqual(local.read_bytes(), b"test tool")
            self.assertTrue(local.stat().st_mode & 0o100)
            self.assertIn("/.xrack-tools/", (destination / ".gitignore").read_text())
            build = (destination / "BUILD.bazel").read_text()
            self.assertEqual(build.count("compiler = _COMPILER"), 3)
            self.assertIn("@xrack//crates/xrack-compiler:xrackc", build)

    def test_game_exports_only_used_dependencies_and_relocates(self) -> None:
        compiler = Path(os.environ["XRACK_GAME_COMPILER"]).resolve()
        with TemporaryDirectory() as folder:
            root = Path(folder)
            out = root / "game project"
            initialize(
                out, template="game", compiler=compiler, app=App(name='Orbit "Play"')
            )
            manifest = json.loads((out / "game-inputs.json").read_text())
            self.assertEqual(manifest["checks"]["backend"], "interpreter")
            self.assertGreaterEqual(manifest["checks"]["completed_steps"], 89)
            self.assertEqual(
                manifest["assets"], ["game/ui/dock.xrstage", "game/ui/ridge.xrstage"]
            )
            self.assertIn("game/ui/xrack/ui/tile_stage.xr", manifest["sources"])
            self.assertNotIn("Cargo.toml", manifest["files"])
            self.assertIn("Switchyard as App", (out / "main.rs").read_text())
            self.assertIn(r"Orbit \"Play\"", (out / manifest["entry"]).read_text())
            self.assertIn(
                json.dumps(manifest["entry"]), (out / "BUILD.bazel").read_text()
            )
            self.assertEqual(
                json.loads((out / "main.xrtest").read_text())["source"],
                manifest["entry"],
            )
            for name in manifest["files"]:
                self.assertTrue((out / name).is_file())
            again = root / "standalone"
            initialize(again, game=out / "main.xrtest", compiler=compiler)
            self.assertEqual(
                json.loads((again / "game-inputs.json").read_text())["checks"],
                manifest["checks"],
            )

    def test_game_catalog_is_a_source_in_the_standalone_build(self) -> None:
        compiler = Path(os.environ["XRACK_GAME_COMPILER"]).resolve()
        with TemporaryDirectory() as folder:
            root = Path(folder)
            game = root / "input"
            game.mkdir()
            (game / "kit.json").write_text(
                '{"resources":{"cut":{"kind":"ability","damage":19,"cooldown":"550ms"}}}'
            )
            (game / "game.xr").write_text(
                'import { GameData } from "kit.json";'
                "export component Trial inherits Window {"
                "width: 320px; height: 480px; out property <int> hit <- GameData.cut.damage; }"
            )
            scenario = game / "trial.xrtest"
            scenario.write_text(
                '{"version":1,"source":"game.xr","component":"Trial","viewport":[320,480],'
                '"steps":[{"type":"expect_property","name":"hit","value":19}]}'
            )
            out = root / "staged"
            initialize(out, game=scenario, compiler=compiler)
            manifest = json.loads((out / "game-inputs.json").read_text())
            self.assertEqual(manifest["sources"], ["game/kit.json"])
            self.assertEqual(manifest["assets"], [])
            self.assertEqual(manifest["checks"]["completed_steps"], 1)

    def test_game_errors_leave_no_published_project(self) -> None:
        compiler = Path(os.environ["XRACK_GAME_COMPILER"]).resolve()
        with TemporaryDirectory() as folder:
            root = Path(folder)
            game = root / "input"
            game.mkdir()
            scenario = game / "control.xrtest"
            doc = json.loads((SOURCE / "templates/mobile/main.xrtest.in").read_text())
            (game / "main.xr").write_text(
                "export component App inherits Window { width: 320px; height: 480px; }"
            )
            for key, value in [
                ("source", "../main.xr"),
                ("component", "App; break"),
                ("component", "Missing"),
                ("component", "App"),
            ]:
                scenario.write_text(json.dumps(dict(doc, **{key: value})))
                with self.assertRaises((ValueError, OSError)):
                    initialize(root / "result", game=scenario, compiler=compiler)
                self.assertFalse((root / "result").exists())
            existing = root / "existing"
            existing.mkdir()
            (existing / "keep").write_text("unchanged")
            with self.assertRaises(FileExistsError):
                initialize(existing, game=scenario, compiler=compiler)
            self.assertEqual((existing / "keep").read_text(), "unchanged")

    def test_templates_include_an_executable_ui_scenario(self) -> None:
        with TemporaryDirectory() as root:
            for template in ("counter", "profile", "media", "permissions"):
                destination = Path(root) / template
                initialize(destination, template=template, app=App(name='云 "Notes"'))
                test = json.loads((destination / "main.xrtest").read_text())
                source = (destination / test["source"]).read_text()
                self.assertIn(
                    f"export component {test['component']} inherits Window", source
                )
                self.assertIn(r"云 \"Notes\"", source)
                build = (destination / "BUILD.bazel").read_text()
                self.assertIn('name = "app_test"', build)
                self.assertIn('src = "main.xrtest"', build)
                self.assertEqual(build.count("capabilities = CAPABILITIES"), 2)
                capabilities = (destination / "capabilities.bzl").read_text()
                if template == "permissions":
                    self.assertIn(
                        "observe_permission", (destination / "main.rs").read_text()
                    )
                    self.assertIn('"camera"', capabilities)
                    self.assertIn('"microphone"', capabilities)
                    self.assertIn('"zh-Hans"', capabilities)
                elif template == "media":
                    self.assertIn('"internet": True', capabilities)
                else:
                    self.assertIn("CAPABILITIES = {}", capabilities)
                if template == "profile":
                    self.assertIn("load_async", (destination / "main.rs").read_text())
                    self.assertIn(
                        "compare_exchange_async", (destination / "main.rs").read_text()
                    )
                    self.assertIn("Keep mine", (destination / "main.xr").read_text())
                    self.assertNotIn("android.permission.INTERNET", build)
                    self.assertIn("system_back", [s["type"] for s in test["steps"]])
            invalid = Path(root) / "unknown"
            with self.assertRaises(ValueError):
                initialize(invalid, template="missing")
            self.assertFalse(invalid.exists())

    def test_default_project_owns_its_icon_and_sources(self) -> None:
        with TemporaryDirectory() as root:
            app = Path(root) / "starter"
            initialize(app)
            self.assertEqual((app / "app-icon.svg").read_bytes(), App.icon.read_bytes())
            self.assertFalse((app / "app-icon.svg").is_symlink())
            self.assertIn(
                'app_icon = "app-icon.svg"', (app / "BUILD.bazel").read_text()
            )
            self.assertIn('title <- "XRack Starter"', (app / "main.xr").read_text())
            self.assertNotIn("@APP_", (app / "BUILD.bazel").read_text())
            self.assertTrue((app / ".bazelversion").is_file())
            self.assertTrue((app / "patches/rules_android_ndk_16k.patch").is_file())
            with self.assertRaises(FileExistsError):
                initialize(app)

    def test_generated_project_has_standalone_release_configurations(self) -> None:
        with TemporaryDirectory() as root:
            app = Path(root) / "release"
            initialize(app)
            settings = (app / ".bazelrc").read_text().splitlines()
            build = (app / "BUILD.bazel").read_text()
            self.assertIn('":ios_device_package": ":provisioning_profile"', build)
            self.assertIn('"//conditions:default": None', build)
            ignored = (app / ".gitignore").read_text().splitlines()
            for pattern in ("*.mobileprovision", "*.p12", "*.jks", "*.keystore"):
                self.assertIn(pattern, ignored)
            self.assertIn(
                "build:android-universal --android_platforms=@@//:arm64-v8a,@@//:x86_64",
                settings,
            )
            self.assertIn(
                "build:ios-device-check --platforms=@apple_support//platforms:ios_arm64",
                settings,
            )
            self.assertIn(
                'bazel_dep(name = "apple_support"', (app / "MODULE.bazel").read_text()
            )

    def test_shared_identity_and_escaped_template_values(self) -> None:
        with TemporaryDirectory() as root:
            app = Path(root) / "custom"
            asset = Path(root) / "my mark.SVG"
            asset.write_bytes(App.icon.read_bytes())
            initialize(
                app,
                app=App(
                    name='云端 "Notes" & @BUILD_NUMBER@',
                    app_id="org.example.notes2",
                    version="1.4.2",
                    build_number=83,
                    icon=asset,
                    icon_background="#fFdD00",
                ),
            )
            asset.unlink()
            build = (app / "BUILD.bazel").read_text()
            self.assertEqual(build.count('"org.example.notes2"'), 4)
            self.assertIn("build_number = 83,", build)
            self.assertIn('version = "1.4.2"', build)
            self.assertIn('app_icon_background = "#fFdD00"', build)
            self.assertIn(r"云端 \"Notes\" & @BUILD_NUMBER@", build)
            self.assertIn(
                r"云端 \"Notes\" & @BUILD_NUMBER@", (app / "main.xr").read_text()
            )
            self.assertTrue((app / "app-icon.svg").is_file())

    def test_media_template_keeps_the_resource_and_custom_title(self) -> None:
        with TemporaryDirectory() as root:
            app = Path(root) / "player"
            initialize(app, media=True, app=App(name="Reel"))
            self.assertIn('title <- "Reel"', (app / "main.xr").read_text())
            self.assertIn(
                'compile_data = ["sample.mp4"]', (app / "BUILD.bazel").read_text()
            )
            self.assertGreater((app / "sample.mp4").stat().st_size, 0)
            self.assertIn("build --config=mobile-media", (app / ".bazelrc").read_text())

    def test_invalid_inputs_leave_no_partial_project(self) -> None:
        with TemporaryDirectory() as root:
            destination = Path(root) / "invalid"
            for app in (
                App(name="   "),
                App(name="bad/name"),
                App(app_id="org.1demo"),
                App(app_id="missingdomain"),
                App(version="v1.0"),
                App(build_number=0),
                App(build_number=2_100_000_001),
                App(icon=Path(root) / "missing.png"),
                App(icon_background="transparent"),
            ):
                with self.subTest(app=app), self.assertRaises(ValueError):
                    initialize(destination, app=app)
                self.assertFalse(destination.exists())


if __name__ == "__main__":
    main()
