#!/usr/bin/env python3
"""Assemble the Android and Swift SDK distributions from Bazel products."""

from __future__ import annotations

import argparse
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import plistlib
import re
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ANDROID = "http://schemas.android.com/apk/res/android"
ABI_BY_MACHINE = {183: "arm64-v8a", 62: "x86_64"}
NATIVE_LIBRARY = "libxrack_mobile_runtime.so"
SWIFT_MODULE = "XRackMobileCore"
MAVEN_GROUP = "io.github.smallsunsun1"
PROJECT_URL = "https://github.com/smallsunsun1/xrack"
# Keep the Bazel runfiles path when the script is a symlink.
INPUTS: Path = Path(__file__).absolute().parent
ROOT: Path = INPUTS.parents[1]
UI_MODULES = ROOT / "crates/xrack/ui"
APPLE_TOOL_BUNDLE = "xrackc.artifactbundle"
DEP_VERSIONS = (
    ("androidx.core", "core", "1.16.0"),
    ("com.google.zxing", "core", "3.5.4"),
    ("org.jetbrains.kotlin", "kotlin-stdlib", "2.4.21"),
    ("org.jetbrains.kotlinx", "kotlinx-coroutines-android", "1.10.2"),
    ("androidx.lifecycle", "lifecycle-runtime-android", "2.10.0"),
)
FRAMEWORKS = (
    "AudioToolbox",
    "AVFoundation",
    "BackgroundTasks",
    "Contacts",
    "ContactsUI",
    "CoreAudio",
    "CoreBluetooth",
    "CoreFoundation",
    "CoreGraphics",
    "CoreLocation",
    "CoreML",
    "CoreMotion",
    "CoreText",
    "EventKit",
    "EventKitUI",
    "Foundation",
    "ImageIO",
    "LocalAuthentication",
    "MapKit",
    "Metal",
    "Network",
    "Photos",
    "PhotosUI",
    "QuartzCore",
    "QuickLook",
    "Security",
    "StoreKit",
    "UIKit",
    "UniformTypeIdentifiers",
    "UserNotifications",
    "Vision",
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


def elf_abi(header: bytes) -> str:
    if (
        len(header) < 64
        or header[:6] != b"\x7fELF\x02\x01"
        or header[16:18] != b"\x03\x00"
    ):
        raise ValueError("expected a little-endian ELF64 shared library")
    machine = int.from_bytes(header[18:20], "little")
    abi = ABI_BY_MACHINE.get(machine)
    if abi is None:
        raise ValueError(f"unsupported Android ELF machine: {machine}")
    return abi


def check_aar(path: Path) -> None:
    with ZipFile(path) as archive:
        abis: set[str] = set()
        for entry in archive.infolist():
            if not entry.filename.startswith("jni/") or not entry.filename.endswith(
                f"/{NATIVE_LIBRARY}"
            ):
                continue
            with archive.open(entry) as source:
                abi = elf_abi(source.read(64))
            if entry.filename != f"jni/{abi}/{NATIVE_LIBRARY}" or abi in abis:
                raise ValueError(
                    f"invalid or repeated AAR runtime entry: {entry.filename}"
                )
            abis.add(abi)
        if not abis:
            raise ValueError("the AAR has no XRack Android runtime")
        with ZipFile(io.BytesIO(archive.read("classes.jar"))) as classes:
            for name in (
                "XRackAppLinks",
                "XRackAppShortcuts",
                "XRackBrowserAuthorization",
                "XRackBrowserAuthorizationNative",
                "XRackCalendar",
                "XRackBarcodeReader",
                "XRackSpeechSynthesizer",
                "XRackApplicationLifecycle",
                "XRackActivity",
                "XRackAnchoredWebView",
                "XRackAuthenticationActivity",
                "XRackCamera",
                "XRackCameraProvider",
                "XRackCapturedPhoto",
                "XRackContactPicker",
                "XRackCredentialStore",
                "XRackDateTimePicker",
                "XRackDeviceAuthentication",
                "XRackDocumentDirectory",
                "XRackDocumentPicker",
                "XRackDocumentPreview",
                "XRackDownloads",
                "XRackShareInbox",
                "XRackOpenDocument",
                "XRackImageClipboard",
                "XRackLocalNotifications",
                "XRackLocationClient",
                "XRackMediaPermissions",
                "XRackMotionSensors",
                "XRackPowerMonitor",
                "XRackNotifications",
                "XRackPhotoLibrary",
                "XRackPdfPrinting",
                "XRackPhotoPicker",
                "XRackScreenAwakeRequest",
                "XRackPickerActivity",
                "XRackSdk",
                "XRackShareSheet",
                "XRackShareSheetReceiver",
                "XRackStateStore",
                "XRackStateWriter",
                "XRackStateWriter$Completion",
                "XRackStateWriteOutcome",
                "XRackSurfaceView",
                "XRackSurfaceView$Global",
                "XRackProperty",
                "XRackMutableProperty",
                "XRackRowKey",
                "XRackReadOnlyRecordModel",
                "XRackMutableRecordModel",
                "XRackVoiceCapture",
                "XRackVoicePlayback",
                "XRackVoiceRecorder",
                "XRackVoiceNative",
                "XRackServices",
                "XRackFrameProfiler",
                "XRackDeliveryInbox",
                "XRackVoiceJitterBuffer",
                "XRackAudioFocus",
                "XRackColor",
                "XRackLength",
                "XRackNativeColor",
                "XRackColorScheme",
                "XRackNativeColorScheme",
                "XRackNativeLength",
                "XRackNativeDate",
                "XRackNativeTime",
            ):
                classes.getinfo(f"dev/xrack/platform/{name}.class")
        manifest = ET.fromstring(archive.read("AndroidManifest.xml"))
        activity = manifest.find(
            f"./application/activity[@{{{ANDROID}}}name='dev.xrack.platform.XRackActivity']"
        )
        if (
            activity is None
            or activity.get(f"{{{ANDROID}}}exported") != "false"
            or activity.find(f"./meta-data[@{{{ANDROID}}}name='android.app.lib_name']")
            is None
        ):
            raise ValueError("expected the private XRack SDK Activity")
        authentication = manifest.find(
            f"./application/activity[@{{{ANDROID}}}name='dev.xrack.platform.XRackAuthenticationActivity']"
        )
        if (
            authentication is None
            or authentication.get(f"{{{ANDROID}}}exported") != "false"
        ):
            raise ValueError("expected the private XRack authentication Activity")
        picker = manifest.find(
            f"./application/activity[@{{{ANDROID}}}name='dev.xrack.platform.XRackPickerActivity']"
        )
        if picker is None or picker.get(f"{{{ANDROID}}}exported") != "false":
            raise ValueError("expected the private XRack picker Activity")
        camera = manifest.find(
            f"./application/provider[@{{{ANDROID}}}name='dev.xrack.platform.XRackCameraProvider']"
        )
        if (
            camera is None
            or camera.get(f"{{{ANDROID}}}exported") != "false"
            or camera.get(f"{{{ANDROID}}}grantUriPermissions") != "true"
        ):
            raise ValueError(
                "expected a private XRack camera provider with temporary URI grants"
            )
        share = manifest.find(
            f"./application/receiver[@{{{ANDROID}}}name='dev.xrack.platform.XRackShareSheetReceiver']"
        )
        if share is None or share.get(f"{{{ANDROID}}}exported") != "false":
            raise ValueError("expected the private XRack share result receiver")
        reminders = manifest.find(
            f"./application/receiver[@{{{ANDROID}}}name='dev.xrack.platform.XRackNotifications']"
        )
        if reminders is None or reminders.get(f"{{{ANDROID}}}exported") != "false":
            raise ValueError("expected the private XRack local notification receiver")


def assemble_aar(host: Path, libraries: list[Path], out: Path) -> None:
    native: dict[str, Path] = {}
    for library in libraries:
        with library.open("rb") as source:
            abi = elf_abi(source.read(64))
        member = f"jni/{abi}/{NATIVE_LIBRARY}"
        if member in native:
            raise ValueError(f"multiple XRack Android runtime inputs for {abi}")
        native[member] = library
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
                if (
                    entry.filename != "AndroidManifest.xml"
                    and entry.filename not in native
                ):
                    target.writestr(
                        zip_entry(entry.filename, entry.external_attr),
                        source.read(entry),
                    )
            target.writestr(
                zip_entry("AndroidManifest.xml"),
                ET.tostring(manifest, encoding="utf-8"),
            )
            for member, library in sorted(native.items()):
                include_file(target, library, member)
    check_aar(out)


def dependency_pom(version: str) -> str:
    project = ET.Element("project", {"xmlns": "http://maven.apache.org/POM/4.0.0"})
    for key, value in (
        ("modelVersion", "4.0.0"),
        ("groupId", MAVEN_GROUP),
        ("artifactId", "xrack-mobile"),
        ("version", version),
        ("packaging", "aar"),
        ("name", "XRack Android SDK"),
        ("description", "Android runtime for XRack declarative user interfaces."),
        ("url", PROJECT_URL),
    ):
        ET.SubElement(project, key).text = value
    licenses = ET.SubElement(project, "licenses")
    for name, url in (
        ("MIT License", "https://opensource.org/license/mit"),
        ("Apache License, Version 2.0", "https://www.apache.org/licenses/LICENSE-2.0"),
    ):
        license = ET.SubElement(licenses, "license")
        ET.SubElement(license, "name").text = name
        ET.SubElement(license, "url").text = url
    developer = ET.SubElement(ET.SubElement(project, "developers"), "developer")
    ET.SubElement(developer, "id").text = "smallsunsun1"
    ET.SubElement(developer, "name").text = "XRack contributors"
    scm = ET.SubElement(project, "scm")
    ET.SubElement(scm, "url").text = PROJECT_URL
    ET.SubElement(scm, "connection").text = f"scm:git:{PROJECT_URL}.git"
    ET.SubElement(
        scm, "developerConnection"
    ).text = "scm:git:ssh://git@github.com/smallsunsun1/xrack.git"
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
    android_sources: Path | None,
) -> None:
    check_aar(aar)
    group = MAVEN_GROUP.replace(".", "/")
    module = f"maven/{group}/xrack-mobile/{version}/xrack-mobile-{version}"
    with ZipFile(destination, "w", ZIP_DEFLATED) as archive:
        include_file(archive, aar, module + ".aar")
        archive.writestr(zip_entry(module + ".pom"), dependency_pom(version))
        include_file(
            archive, INPUTS / "android/xrack.gradle", module + "-gradle.gradle"
        )
        if android_sources is not None:
            sources = io.BytesIO()
            with ZipFile(sources, "w", ZIP_DEFLATED) as jar:
                include_android_sources(jar, android_sources)
            archive.writestr(zip_entry(module + "-sources.jar"), sources.getvalue())
            javadoc = io.BytesIO()
            with ZipFile(javadoc, "w", ZIP_DEFLATED) as jar:
                jar.writestr(
                    zip_entry("README.md"),
                    f"[XRack SDK Android documentation]({PROJECT_URL}/blob/v{version}/docs/mobile-sdk.md)\n",
                )
            archive.writestr(zip_entry(module + "-javadoc.jar"), javadoc.getvalue())
        add_notices(archive, license_paths, notices)


def include_android_sources(archive: ZipFile, root: Path) -> None:
    """Keep Maven source paths aligned with JVM packages and Gradle's Compose opt-in."""
    for source in sorted(root.rglob("*.kt")):
        if "firebase" in source.relative_to(root).parts:
            continue
        package = re.search(
            r"(?m)^package ([\w.]+)\s*$", source.read_text(encoding="utf-8")
        )
        if not package or not package[1].startswith("dev.xrack.platform"):
            raise ValueError(f"Missing Android SDK package in {source}")
        member = f"{package[1].replace('.', '/')}/{source.name}"
        if member in archive.namelist():
            raise ValueError(f"Duplicate Kotlin SDK source {member}")
        include_file(archive, source, member)


def swift_manifest(framework: str | None = None, compiler: str | None = None) -> str:
    links = ",\n                ".join(
        [f'.linkedFramework("{framework}")' for framework in FRAMEWORKS]
        + [
            '.linkedLibrary("c++")',
            '.linkedLibrary("iconv")',
            '.linkedLibrary("objc")',
            '.linkedLibrary("resolv")',
        ]
    )
    framework = framework or f'path: "{SWIFT_MODULE}.xcframework"'
    products = (
        ', .plugin(name: "XRackCompile", targets: ["XRackCompile"])' if compiler else ""
    )
    tools = (
        f""",
        .binaryTarget(name: "xrackc", {compiler}),
        .plugin(name: "XRackCompile", capability: .buildTool(), dependencies: ["xrackc"])"""
        if compiler
        else ""
    )
    swift_tools = "6.1" if compiler else "5.9"
    return f'''// swift-tools-version: {swift_tools}
import PackageDescription

let package = Package(
    name: "XRackMobile",
    platforms: [.iOS("18.2")],
    products: [
        .library(name: "XRackMobile", targets: ["XRackMobile"]),
        .library(name: "XRackShareInbox", targets: ["XRackShareInbox"]){products}
    ],
    targets: [
        .binaryTarget(name: "{SWIFT_MODULE}", {framework}),
        .target(name: "XRackShareInbox"),
        .target(name: "XRackMobile", dependencies: ["{SWIFT_MODULE}"], linkerSettings: [
                {links}
        ]){tools}
    ]
)
'''


def include_static_xcframework(framework: Path, target: ZipFile) -> None:
    """Expose Bazel's static archives as libraries so Xcode does not embed them."""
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
            identifier = library["LibraryIdentifier"]
            if (
                identifier not in ("ios-arm64", "ios-arm64-simulator")
                or library["LibraryPath"] != f"{SWIFT_MODULE}.framework"
            ):
                raise ValueError(f"unexpected iOS library: {library}")
            directory = framework_root / identifier
            original = directory / library["LibraryPath"]
            library["LibraryPath"] = f"lib{SWIFT_MODULE}.a"
            library["HeadersPath"] = "Headers"
            # The framework's umbrella header uses framework-style imports.
            # The static package exposes host.h and its sibling headers.
            headers = original / "Headers"
            source.getinfo(str(headers / "host.h"))
            for path in map(PurePosixPath, source.namelist()):
                if path.parent == headers and path.match("host*.h"):
                    target.writestr(
                        zip_entry(str(directory / "Headers" / path.name)),
                        source.read(str(path)),
                    )
            target.writestr(
                zip_entry(str(directory / "Headers/module.modulemap")),
                f'module {SWIFT_MODULE} {{ header "host.h" export * }}\n',
            )
            with (
                source.open(str(original / SWIFT_MODULE)) as binary,
                target.open(
                    zip_entry(str(directory / library["LibraryPath"])), "w"
                ) as output,
            ):
                magic = binary.read(8)
                if magic != b"!<arch>\n":
                    raise ValueError(f"expected a static archive for {identifier}")
                output.write(magic)
                shutil.copyfileobj(binary, output)
        if slices != {("device", ("arm64",)), ("simulator", ("arm64",))}:
            raise ValueError(f"unexpected iOS slices: {slices}")
        target.writestr(
            zip_entry(str(framework_root / "Info.plist")), plistlib.dumps(manifest)
        )


def package_ios(
    framework: Path,
    destination: Path,
    license_paths: list[Path],
    notices: Path | None,
    compiler: Path | None,
    version: str,
) -> None:
    with ZipFile(destination, "w", ZIP_DEFLATED) as target:
        include_static_xcframework(framework, target)
        if compiler is not None:
            include_apple_compiler(target, compiler, version)
        local_compiler = (
            f'path: "{APPLE_TOOL_BUNDLE}"' if compiler is not None else None
        )
        include_swift_package(
            target, swift_manifest(compiler=local_compiler), compiler is not None
        )
        add_notices(target, license_paths, notices)


def include_swift_package(archive: ZipFile, manifest: str, plugin: bool) -> None:
    archive.writestr(zip_entry("Package.swift"), manifest)
    root = ROOT / "platforms/ios"
    for source in sorted(root.glob("*/*.swift")):
        module = "XRackShareInbox" if source.parent.name == "share" else "XRackMobile"
        member = f"Sources/{module}/{source.name}"
        if member in archive.namelist():
            raise ValueError(f"Duplicate Swift SDK source {member}")
        include_file(archive, source, member)
    if "Sources/XRackMobile/XRackMobile.swift" not in archive.namelist():
        raise ValueError(f"Missing Swift SDK in {root}")
    if plugin:
        relative = "Plugins/XRackCompile/XRackCompile.swift"
        include_file(archive, INPUTS / "swift" / relative, relative)


def sha256(path: Path) -> str:
    with path.open("rb") as artifact:
        return hashlib.file_digest(artifact, "sha256").hexdigest()


def checksum(path: Path) -> None:
    path.with_suffix(path.suffix + ".sha256").write_text(
        f"{sha256(path)}  {path.name}\n", encoding="ascii"
    )


def include_apple_compiler(archive: ZipFile, compiler: Path, version: str) -> None:
    executable = "macos-arm64/bin/xrackc"
    info = {
        "schemaVersion": "1.0",
        "artifacts": {
            "xrackc": {
                "type": "executable",
                "version": version,
                "variants": [
                    {"path": executable, "supportedTriples": ["arm64-apple-macosx"]}
                ],
            }
        },
    }
    archive.writestr(zip_entry(f"{APPLE_TOOL_BUNDLE}/info.json"), json.dumps(info))
    info_executable = zip_entry(f"{APPLE_TOOL_BUNDLE}/{executable}", 0o100755 << 16)
    info_executable.create_system = 3
    with compiler.open("rb") as source, archive.open(info_executable, "w") as target:
        shutil.copyfileobj(source, target)
    modules = sorted(UI_MODULES.rglob("*.xr"))
    if not modules:
        raise ValueError(f"no XRack standard modules found in {UI_MODULES}")
    for source in modules:
        relative = source.relative_to(UI_MODULES).as_posix()
        include_file(
            archive,
            source,
            f"{APPLE_TOOL_BUNDLE}/macos-arm64/share/xrack/ui/{relative}",
        )


def swift_release(
    framework: Path,
    compiler: Path,
    out: Path,
    version: str,
    base: str,
    license_paths: list[Path],
) -> None:
    if not base.startswith("https://") or any(char in base for char in '"\\\r\n'):
        raise ValueError("provide an HTTPS Swift artifact download URL")
    native = out / f"xrack-ios-core-{version}.xcframework.zip"
    with ZipFile(native, "w", ZIP_DEFLATED) as archive:
        include_static_xcframework(framework, archive)
    tool = out / f"xrackc-{version}-apple.artifactbundle.zip"
    with ZipFile(tool, "w", ZIP_DEFLATED) as archive:
        include_apple_compiler(archive, compiler, version)
        add_notices(archive, license_paths, None)

    def remote(artifact: Path) -> str:
        url = f"{base.rstrip('/')}/v{version}/{artifact.name}"
        return f'url: "{url}", checksum: "{sha256(artifact)}"'

    package = out / f"xrack-swift-package-{version}.zip"
    with ZipFile(package, "w", ZIP_DEFLATED) as archive:
        include_swift_package(
            archive, swift_manifest(remote(native), remote(tool)), True
        )
        add_notices(archive, license_paths, None)
    for artifact in (native, tool, package):
        checksum(artifact)


def check_gradle_consumer_dex(xml: bytes) -> None:
    """Check the JVM lookups exercised by the release sample after R8 runs."""
    root = ET.fromstring(xml)
    classes = root.findall("./package[@name='dev.xrack.platform']/class")

    def require(
        owner: str,
        name: str,
        result: str,
        *parameters: str,
        static: bool = True,
        native: bool = False,
    ) -> None:
        for cls in classes:
            if cls.get("name") != owner:
                continue
            for method in cls.findall("method"):
                if (
                    method.get("name") == name
                    and method.get("return") == result
                    and method.get("static") == str(static).lower()
                    and method.get("native") == str(native).lower()
                    and tuple(p.get("type") for p in method.findall("parameter"))
                    == parameters
                ):
                    return
        raise ValueError(
            f"Release DEX missing {owner}.{name}({', '.join(parameters)}) -> {result}"
        )

    context = "android.content.Context"
    require("XRackAudioFocus", "audioInterrupted", "void", native=True)
    require("XRackNativeColorScheme", "getCode", "int", static=False)
    require("XRackAudioFocus", "acquireVoice", "long", context)
    require("XRackAudioFocus", "release", "void", "long")
    require("XRackVoiceNative", "openPlayback", "long", context, native=True)
    require(
        "XRackVoiceNative",
        "pushPlayback",
        "int",
        "long",
        "long",
        "float[]",
        native=True,
    )
    require("XRackVoiceNative", "playedSamples", "long", "long", native=True)
    require("XRackVoiceNative", "closePlayback", "void", "long", native=True)
    for name, result, args in (
        ("nativeOpen", "long", ("java.lang.String", "java.lang.String", "long")),
        (
            "nativeStage",
            "void",
            ("long", "byte[]", "dev.xrack.platform.XRackStateWriter$Completion"),
        ),
        ("nativeFlush", "void", ("long",)),
        ("nativeClose", "void", ("long",)),
    ):
        require("XRackStateWriter", name, result, *args, static=False, native=True)
    require(
        "XRackStateWriter$Completion",
        "finish",
        "void",
        "int",
        "java.lang.String",
        static=False,
    )
    require(
        "XRackSurfaceView",
        "nativeObserve",
        "void",
        "long",
        "java.lang.String",
        "long",
        "java.lang.Runnable",
        static=False,
        native=True,
    )
    require(
        "XRackSurfaceView",
        "nativeReadObservation",
        "java.lang.Object",
        "long",
        "long",
        static=False,
        native=True,
    )
    require(
        "XRackSurfaceView",
        "nativeContact",
        "int",
        "long",
        "int",
        "int",
        "float",
        "float",
        "boolean",
        "float[]",
        "long",
        static=False,
        native=True,
    )
    require(
        "XRackSurfaceView",
        "updateAccessibility",
        "void",
        "long",
        "int",
        "int[]",
        "float[]",
        "java.lang.String[]",
        static=False,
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
        slice_directory = framework / simulator["LibraryIdentifier"]
        link = [
            "-I",
            str(slice_directory / simulator["HeadersPath"]),
            str(slice_directory / simulator["LibraryPath"]),
        ]
        command = [
            "xcrun",
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-sdk",
            sdk,
            "-target",
            "arm64-apple-ios18.2-simulator",
            *link,
            "-lc++",
            "-liconv",
            "-lobjc",
            "-lresolv",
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
    for name in ("host", "out"):
        aar.add_argument(f"--{name}", required=True, type=Path)
    aar.add_argument("--library", required=True, action="append", type=Path)
    release = subcommands.add_parser("release")
    release.add_argument("--android-aar", type=Path)
    release.add_argument("--android-sources", type=Path)
    release.add_argument("--ios-framework", type=Path)
    release.add_argument("--apple-compiler", type=Path)
    release.add_argument("--release-base", default=f"{PROJECT_URL}/releases/download")
    release.add_argument("--out", required=True, type=Path)
    release.add_argument("--license", required=True, action="append", type=Path)
    release.add_argument("--notices", type=Path)
    release.add_argument("--version", required=True)
    verify_ios = subcommands.add_parser("verify-ios")
    verify_ios.add_argument("--package", required=True, type=Path)
    verify_android = subcommands.add_parser("verify-android")
    verify_android.add_argument("--dexdump", required=True, type=Path)
    verify_android.add_argument("--apk", required=True, type=Path)
    args = parser.parse_args()
    if args.command == "aar":
        assemble_aar(args.host, args.library, args.out)
        return
    if args.command == "verify-ios":
        link_swift_consumer(args.package)
        return
    if args.command == "verify-android":
        check_gradle_consumer_dex(
            subprocess.check_output([args.dexdump, "-l", "xml", args.apk])
        )
        return
    version = args.version.removeprefix("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", version):
        parser.error("expected a version such as 0.12.0")
    if args.android_aar is None and args.ios_framework is None:
        parser.error("provide at least one platform SDK artifact")
    if args.apple_compiler is not None:
        if args.ios_framework is None:
            parser.error("--apple-compiler requires --ios-framework")
        actual = subprocess.check_output(
            [args.apple_compiler, "--version"], text=True
        ).split()
        if actual != ["xrackc", version]:
            parser.error(f"expected xrackc {version}, got {' '.join(actual)}")
    args.out.mkdir(parents=True, exist_ok=True)
    if args.android_aar is not None:
        android = args.out / f"xrack-android-sdk-{version}.zip"
        package_android(
            args.android_aar,
            android,
            version,
            args.license,
            args.notices,
            args.android_sources,
        )
        checksum(android)
    if args.ios_framework is not None:
        ios = args.out / f"xrack-ios-sdk-{version}.zip"
        package_ios(
            args.ios_framework,
            ios,
            args.license,
            args.notices,
            args.apple_compiler,
            version,
        )
        checksum(ios)
        if args.apple_compiler is not None:
            swift_release(
                args.ios_framework,
                args.apple_compiler,
                args.out,
                version,
                args.release_base,
                args.license,
            )


if __name__ == "__main__":
    main()
