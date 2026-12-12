"""Exercise the standalone project generator with the real template files."""

from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main

from new_mobile_app import App, initialize


class MobileProjectTest(TestCase):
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
            self.assertEqual(build.count('"org.example.notes2"'), 2)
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
