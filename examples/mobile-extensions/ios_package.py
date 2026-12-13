"""Link the Swift SDK and Order Desk against Bazel's arm64 simulator XCFramework."""

import argparse
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from bindings.mobile.package_sdk import FRAMEWORKS

ROOT = Path(__file__).parent


def package(
    compiler: Path,
    framework: Path,
    out: Path,
    staging: Path,
    check_services: str | None = None,
) -> None:
    with ZipFile(framework) as archive:
        for entry in archive.namelist():
            if entry.startswith("XRackMobileCore.xcframework/ios-arm64-simulator/"):
                archive.extract(entry, staging)
    frameworks = staging / "XRackMobileCore.xcframework/ios-arm64-simulator"
    sdk: str = subprocess.check_output(
        ["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"], text=True
    ).strip()
    swift = [
        "xcrun",
        "--sdk",
        "iphonesimulator",
        "swiftc",
        "-parse-as-library",
        "-j",
        "2",
        "-sdk",
        sdk,
        "-target",
        "arm64-apple-ios18.2-simulator",
        "-swift-version",
        "6",
        "-F",
        str(frameworks),
        "-I",
        str(staging),
        "-module-cache-path",
        str(staging / "cache"),
    ]
    sources = ROOT.parents[1] / "platforms/ios"
    library = staging / "libXRackMobile.a"
    subprocess.run(
        [
            *swift,
            "-module-name",
            "XRackMobile",
            "-emit-module",
            "-emit-module-path",
            staging / "XRackMobile.swiftmodule",
            "-emit-library",
            "-static",
            *sorted(
                file
                for file in sources.glob("*/*.swift")
                if file.parent.name != "share"
            ),
            "-o",
            library,
        ],
        check=True,
    )
    app = staging / "Payload/Orders.app"
    # The compiler bundles all assets under the source root. Keep app sources,
    # scripts and build files outside the UI resource tree.
    entry = staging / "ui/orders.xr"
    entry.parent.mkdir()
    entry.write_bytes((ROOT / "orders.xr").read_bytes())
    subprocess.run(
        [
            compiler,
            entry,
            "--emit",
            "runtime-bundle",
            "--bundle-root",
            entry.parent,
            "-o",
            app,
        ],
        check=True,
    )
    options: list[str] = [flag for name in FRAMEWORKS for flag in ("-framework", name)]
    linker: list[str | Path] = [
        library,
        "-framework",
        "XRackMobileCore",
        "-lc++",
        "-liconv",
        "-lresolv",
        "-Xlinker",
        "-dead_strip",
        *options,
    ]
    if check_services:
        probe = staging / "ServiceChecks"
        subprocess.run(
            [*swift, ROOT / "ServiceChecks.swift", *linker, "-o", probe], check=True
        )
        subprocess.run(["codesign", "--force", "-s", "-", probe], check=True)
        subprocess.run(
            ["xcrun", "simctl", "spawn", check_services, probe], check=True, timeout=30
        )
    subprocess.run(
        [*swift, ROOT / "OrdersApp.swift", *linker, "-o", app / "Orders"], check=True
    )
    (app / "Info.plist").write_bytes(
        plistlib.dumps(
            {
                "CFBundleIdentifier": "dev.xrack.extensions",
                "CFBundleExecutable": "Orders",
                "CFBundleName": "Order Desk",
                "CFBundlePackageType": "APPL",
                "CFBundleVersion": "1",
                "CFBundleShortVersionString": "1.0",
                "CFBundleSupportedPlatforms": ["iPhoneSimulator"],
                "DTPlatformName": "iphonesimulator",
                "MinimumOSVersion": "18.2",
                "UIDeviceFamily": [1, 2],
                "UILaunchScreen": {},
                "UIBackgroundModes": ["fetch", "remote-notification"],
                "BGTaskSchedulerPermittedIdentifiers": ["dev.xrack.extensions.refresh"],
                "UIApplicationSceneManifest": {
                    "UIApplicationSupportsMultipleScenes": False
                },
            }
        )
    )
    subprocess.run(["codesign", "--force", "-s", "-", app], check=True)
    with ZipFile(staging / "orders.ipa", "w", ZIP_DEFLATED) as archive:
        for item in sorted(app.rglob("*")):
            archive.write(item, item.relative_to(staging))
    (staging / "orders.ipa").replace(out)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, required=True)
    parser.add_argument("--framework", type=Path, required=True)
    parser.add_argument("--check-services", metavar="BOOTED_SIMULATOR_UDID")
    parser.add_argument("ipa", type=Path)
    args = parser.parse_args()
    out = Path(os.environ.get("BUILD_WORKING_DIRECTORY", ".")) / args.ipa
    if out.suffix != ".ipa":
        parser.error("Choose an .ipa output file")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as directory:
        package(
            args.compiler,
            args.framework,
            out.absolute(),
            Path(directory),
            args.check_services,
        )
    print(out)


if __name__ == "__main__":
    main()
