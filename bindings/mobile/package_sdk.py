#!/usr/bin/env python3
"""Assemble the Android Maven repository and local Swift binary package."""

from __future__ import annotations

import argparse
import hashlib
import io
from pathlib import Path, PurePosixPath
import plistlib
import re
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ANDROID = "http://schemas.android.com/apk/res/android"
ANDROID_ABI = "arm64-v8a"
NATIVE = f"jni/{ANDROID_ABI}/libxrack_mobile_runtime.so"
SWIFT_MODULE = "XRackMobileCore"
DEP_VERSIONS = (
    ("org.jetbrains.kotlin", "kotlin-stdlib", "2.4.21"),
    ("org.jetbrains.kotlinx", "kotlinx-coroutines-android", "1.10.2"),
    ("androidx.lifecycle", "lifecycle-runtime-android", "2.10.0"),
)
FRAMEWORKS = (
    "AVFoundation",
    "CoreFoundation",
    "CoreGraphics",
    "CoreLocation",
    "CoreText",
    "Foundation",
    "ImageIO",
    "Metal",
    "PhotosUI",
    "QuartzCore",
    "Security",
    "UIKit",
    "UniformTypeIdentifiers",
    "UserNotifications",
    "WebKit",
)


def zip_entry(name: str, attributes: int = 0) -> ZipInfo:
    entry = ZipInfo(name)
    entry.compress_type = ZIP_DEFLATED
    entry.external_attr = attributes
    return entry


def include_file(archive: ZipFile, path: Path, name: str) -> None:
    with path.open("rb") as source, archive.open(zip_entry(name), "w") as target:
        shutil.copyfileobj(source, target)


def check_elf(library: bytes) -> None:
    # ELF64, little endian, shared object, AArch64.
    if library[:6] != b"\x7fELF\x02\x01" or library[16:20] != b"\x03\x00\xb7\x00":
        raise ValueError("expected an Android arm64 shared library")


def check_aar(path: Path) -> None:
    with ZipFile(path) as archive:
        check_elf(archive.read(NATIVE))
        with ZipFile(io.BytesIO(archive.read("classes.jar"))) as classes:
            for name in ("XRackActivity", "XRackSdk"):
                classes.getinfo(f"dev/xrack/platform/{name}.class")
        manifest = ET.fromstring(archive.read("AndroidManifest.xml"))
        activity = manifest.find("./application/activity")
        if (
            activity is None
            or activity.get(f"{{{ANDROID}}}exported") != "false"
            or activity.find(f"./meta-data[@{{{ANDROID}}}name='android.app.lib_name']")
            is None
        ):
            raise ValueError("expected the private XRack SDK Activity")


def assemble_aar(host: Path, library: Path, out: Path) -> None:
    native = library.read_bytes()
    check_elf(native)
    ET.register_namespace("android", ANDROID)
    with ZipFile(host) as source:
        manifest = ET.fromstring(source.read("AndroidManifest.xml"))
        application = manifest.find("application")
        if application is None:
            raise ValueError("the XRack Activity manifest has no application element")
        ET.SubElement(manifest, "uses-sdk", {f"{{{ANDROID}}}minSdkVersion": "26"})
        activity = ET.SubElement(
            application,
            "activity",
            {
                f"{{{ANDROID}}}name": "dev.xrack.platform.XRackActivity",
                f"{{{ANDROID}}}exported": "false",
                f"{{{ANDROID}}}launchMode": "singleTop",
                f"{{{ANDROID}}}configChanges": (
                    "orientation|keyboardHidden|screenSize|screenLayout|smallestScreenSize|density|uiMode"
                ),
            },
        )
        ET.SubElement(
            activity,
            "meta-data",
            {
                f"{{{ANDROID}}}name": "android.app.lib_name",
                f"{{{ANDROID}}}value": "xrack_mobile_runtime",
            },
        )
        with ZipFile(out, "w", ZIP_DEFLATED) as target:
            for entry in source.infolist():
                if entry.filename not in ("AndroidManifest.xml", NATIVE):
                    target.writestr(
                        zip_entry(entry.filename, entry.external_attr),
                        source.read(entry),
                    )
            target.writestr(
                zip_entry("AndroidManifest.xml"),
                ET.tostring(manifest, encoding="utf-8"),
            )
            target.writestr(zip_entry(NATIVE), native)
    check_aar(out)


def dependency_pom(version: str) -> str:
    project = ET.Element("project", {"xmlns": "http://maven.apache.org/POM/4.0.0"})
    for key, value in (
        ("modelVersion", "4.0.0"),
        ("groupId", "dev.xrack"),
        ("artifactId", "xrack-mobile"),
        ("version", version),
        ("packaging", "aar"),
    ):
        ET.SubElement(project, key).text = value
    dependencies = ET.SubElement(project, "dependencies")
    for group, artifact, dependency_version in DEP_VERSIONS:
        dependency = ET.SubElement(dependencies, "dependency")
        for key, value in (
            ("groupId", group),
            ("artifactId", artifact),
            ("version", dependency_version),
        ):
            ET.SubElement(dependency, key).text = value
    ET.indent(project)
    return ET.tostring(project, encoding="unicode", xml_declaration=True) + "\n"


def add_notices(
    archive: ZipFile, license_paths: list[Path], notices: Path | None
) -> None:
    for license_path in license_paths:
        include_file(archive, license_path, license_path.name)
    if notices is not None:
        bundled = {license.name for license in license_paths}
        for path in sorted(notices.rglob("*")):
            relative = path.relative_to(notices).as_posix()
            if path.is_file() and relative not in bundled:
                include_file(archive, path, relative)


def package_android(
    aar: Path,
    destination: Path,
    version: str,
    license_paths: list[Path],
    notices: Path | None,
) -> None:
    check_aar(aar)
    module = f"maven/dev/xrack/xrack-mobile/{version}/xrack-mobile-{version}"
    with ZipFile(destination, "w", ZIP_DEFLATED) as archive:
        include_file(archive, aar, module + ".aar")
        archive.writestr(zip_entry(module + ".pom"), dependency_pom(version))
        add_notices(archive, license_paths, notices)


def swift_manifest() -> str:
    links = ",\n                ".join(
        [f'.linkedFramework("{framework}")' for framework in FRAMEWORKS]
        + ['.linkedLibrary("c++")', '.linkedLibrary("iconv")', '.linkedLibrary("objc")']
    )
    return f'''// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "XRackMobile",
    platforms: [.iOS("18.2")],
    products: [.library(name: "XRackMobile", targets: ["XRackMobile"])],
    targets: [
        .binaryTarget(name: "{SWIFT_MODULE}", path: "{SWIFT_MODULE}.xcframework"),
        .target(name: "XRackMobile", dependencies: ["{SWIFT_MODULE}"], linkerSettings: [
                {links}
        ])
    ]
)
'''


def package_ios(
    framework: Path,
    destination: Path,
    license_paths: list[Path],
    notices: Path | None,
) -> None:
    with ZipFile(framework) as source:
        framework_root = PurePosixPath(SWIFT_MODULE + ".xcframework")
        manifest = plistlib.loads(source.read(str(framework_root / "Info.plist")))
        slices = set()
        for library in manifest["AvailableLibraries"]:
            if library["SupportedPlatform"] != "ios":
                raise ValueError("unexpected platform in iOS SDK")
            slices.add(
                (
                    library.get("SupportedPlatformVariant", "device"),
                    tuple(library["SupportedArchitectures"]),
                )
            )
            source.getinfo(
                str(
                    framework_root
                    / library["LibraryIdentifier"]
                    / library["LibraryPath"]
                    / "Modules/module.modulemap"
                )
            )
        if slices != {("device", ("arm64",)), ("simulator", ("arm64",))}:
            raise ValueError(f"unexpected iOS slices: {slices}")
        with ZipFile(destination, "w", ZIP_DEFLATED) as target:
            for entry in source.infolist():
                path = PurePosixPath(entry.filename)
                if path.parts[0] != str(framework_root) or ".." in path.parts:
                    raise ValueError(f"unexpected framework entry: {path}")
                original = source.open(entry)
                with (
                    original,
                    target.open(
                        zip_entry(entry.filename, entry.external_attr), "w"
                    ) as output,
                ):
                    shutil.copyfileobj(original, output)
            target.writestr(zip_entry("Package.swift"), swift_manifest())
            target.writestr(
                zip_entry("Sources/XRackMobile/XRackMobile.swift"),
                """import XRackMobileCore

/// The ABI version implemented by the bundled XRack host runtime.
public enum XRackMobile {
    public static var abiVersion: UInt32 { xrack_host_abi_version() }
}
""",
            )
            add_notices(target, license_paths, notices)


def checksum(path: Path) -> None:
    with path.open("rb") as artifact:
        digest = hashlib.file_digest(artifact, "sha256").hexdigest()
    path.with_suffix(path.suffix + ".sha256").write_text(
        f"{digest}  {path.name}\n", encoding="ascii"
    )


def link_swift_consumer(package: Path) -> None:
    framework = package / (SWIFT_MODULE + ".xcframework")
    manifest = plistlib.loads((framework / "Info.plist").read_bytes())
    (simulator,) = (
        item
        for item in manifest["AvailableLibraries"]
        if item.get("SupportedPlatformVariant") == "simulator"
    )
    sdk = subprocess.check_output(
        ["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"],
        text=True,
    ).strip()
    with tempfile.TemporaryDirectory(prefix="xrack-swift-consumer-") as staging:
        root = Path(staging)
        source = root / "main.swift"
        source.write_text(
            f"import {SWIFT_MODULE}\n"
            "print(xrack_host_abi_version())\n"
            "let view = xrack_view_new(nil, 32, 32, 1)\n"
            "xrack_view_drop(view)\n",
            encoding="utf-8",
        )
        command = [
            "xcrun",
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-sdk",
            sdk,
            "-target",
            "arm64-apple-ios18.2-simulator",
            "-F",
            str(framework / simulator["LibraryIdentifier"]),
            "-framework",
            SWIFT_MODULE,
            "-lc++",
            "-liconv",
            "-lobjc",
        ]
        for system_framework in FRAMEWORKS:
            command.extend(("-framework", system_framework))
        subprocess.run(
            [*command, str(source), "-o", str(root / "consumer")], check=True
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)
    aar = subcommands.add_parser("aar")
    for name in ("host", "library", "out"):
        aar.add_argument(f"--{name}", required=True, type=Path)
    release = subcommands.add_parser("release")
    release.add_argument("--android-aar", type=Path)
    release.add_argument("--ios-framework", type=Path)
    release.add_argument("--out", required=True, type=Path)
    release.add_argument("--license", required=True, action="append", type=Path)
    release.add_argument("--notices", type=Path)
    release.add_argument("--version", required=True)
    verify_ios = subcommands.add_parser("verify-ios")
    verify_ios.add_argument("--package", required=True, type=Path)
    args = parser.parse_args()
    if args.command == "aar":
        assemble_aar(args.host, args.library, args.out)
        return
    if args.command == "verify-ios":
        link_swift_consumer(args.package)
        return
    version = args.version.removeprefix("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", version):
        parser.error("expected a version such as 0.12.0")
    if args.android_aar is None and args.ios_framework is None:
        parser.error("provide at least one platform SDK artifact")
    args.out.mkdir(parents=True, exist_ok=True)
    if args.android_aar is not None:
        android = args.out / f"xrack-android-sdk-{version}.zip"
        package_android(args.android_aar, android, version, args.license, args.notices)
        checksum(android)
    if args.ios_framework is not None:
        ios = args.out / f"xrack-ios-sdk-{version}.zip"
        package_ios(args.ios_framework, ios, args.license, args.notices)
        checksum(ios)


if __name__ == "__main__":
    main()
