#!/usr/bin/env python3
"""Create a standalone Xcode app consuming a versioned or staged Swift package."""

import argparse
import json
from pathlib import Path
import plistlib
import shutil
from typing import Any

HERE = Path(__file__).resolve().parent


def make_project(
    output: Path,
    *,
    localization: bool = False,
    device_authentication: bool = False,
    document_picker: bool = False,
    local_notifications: bool = False,
) -> None:
    face_id = (
        {
            "NSFaceIDUsageDescription": "Verify your identity to open the sample private note."
        }
        if device_authentication
        else {}
    )
    (output / "Info.plist").write_bytes(
        plistlib.dumps(
            {
                **({"CFBundleLocalizations": ["en", "fr"]} if localization else {}),
                **face_id,
                **({"XRackLocalNotificationsFixture": True} if local_notifications else {}),
                **(
                    {
                        "UIFileSharingEnabled": True,
                        "LSSupportsOpeningDocumentsInPlace": True,
                    }
                    if document_picker
                    else {}
                ),
                "NSUserActivityTypes": [
                    "dev.xrack.consumer.restoration",
                    "dev.xrack.consumer.workspace",
                ],
                "UISupportedInterfaceOrientations~ipad": [
                    "UIInterfaceOrientationPortrait",
                    "UIInterfaceOrientationPortraitUpsideDown",
                    "UIInterfaceOrientationLandscapeLeft",
                    "UIInterfaceOrientationLandscapeRight",
                ],
                "UIApplicationSceneManifest": {
                    "UIApplicationSupportsMultipleScenes": True,
                    "UISceneConfigurations": {
                        "UIWindowSceneSessionRoleApplication": [
                            {
                                "UISceneConfigurationName": "dev.xrack.consumer.restoration",
                                "UISceneDelegateClassName": "$(PRODUCT_MODULE_NAME).ConsumerSceneDelegate",
                            }
                        ]
                    },
                },
            }
        )
    )
    objects: dict[str, dict[str, Any]] = {}

    def object_id(isa: str, **fields: Any) -> str:
        key = f"{len(objects) + 1:024X}"
        objects[key] = {"isa": isa, **fields}
        return key

    def phase(isa: str, *files: str) -> str:
        return object_id(
            isa,
            buildActionMask="2147483647",
            files=list(files),
            runOnlyForDeploymentPostprocessing="0",
        )

    def configuration(**settings: str) -> str:
        debug = object_id("XCBuildConfiguration", name="Debug", buildSettings=settings)
        return object_id(
            "XCConfigurationList",
            buildConfigurations=[debug],
            defaultConfigurationName="Debug",
        )

    source = object_id(
        "PBXFileReference",
        path="ConsumerApp.swift",
        sourceTree="<group>",
        lastKnownFileType="sourcecode.swift",
    )
    app = object_id(
        "PBXFileReference",
        path="XRackConsumer.app",
        sourceTree="BUILT_PRODUCTS_DIR",
        explicitFileType="wrapper.application",
    )
    products = object_id(
        "PBXGroup", name="Products", children=[app], sourceTree="<group>"
    )
    main = object_id("PBXGroup", children=[source, products], sourceTree="<group>")
    package = object_id("XCLocalSwiftPackageReference", relativePath="ConsumerUI")
    product = object_id(
        "XCSwiftPackageProductDependency", package=package, productName="ConsumerUI"
    )
    source_build = object_id("PBXBuildFile", fileRef=source)
    package_build = object_id("PBXBuildFile", productRef=product)
    target = object_id(
        "PBXNativeTarget",
        name="XRackConsumer",
        productName="XRackConsumer",
        productType="com.apple.product-type.application",
        productReference=app,
        buildConfigurationList=configuration(
            PRODUCT_NAME="XRackConsumer",
            PRODUCT_BUNDLE_IDENTIFIER="dev.xrack.swift-consumer",
            GENERATE_INFOPLIST_FILE="YES",
            INFOPLIST_FILE="Info.plist",
            INFOPLIST_KEY_UILaunchScreen_Generation="YES",
            INFOPLIST_KEY_UISupportedInterfaceOrientations=(
                "UIInterfaceOrientationPortrait UIInterfaceOrientationLandscapeLeft "
                "UIInterfaceOrientationLandscapeRight"
            ),
            SWIFT_VERSION="5.0",
            TARGETED_DEVICE_FAMILY="1,2",
            ARCHS="arm64",
            ALWAYS_SEARCH_USER_PATHS="NO",
        ),
        dependencies=[],
        packageProductDependencies=[product],
        buildPhases=[
            phase("PBXSourcesBuildPhase", source_build),
            phase("PBXFrameworksBuildPhase", package_build),
        ],
    )
    ui_source = object_id(
        "PBXFileReference",
        path="ConsumerUITests.swift",
        sourceTree="<group>",
        lastKnownFileType="sourcecode.swift",
    )
    ui_bundle = object_id(
        "PBXFileReference",
        path="XRackConsumerUITests.xctest",
        sourceTree="BUILT_PRODUCTS_DIR",
        explicitFileType="wrapper.cfbundle",
    )
    objects[main]["children"].append(ui_source)
    objects[products]["children"].append(ui_bundle)
    ui_target = object_id(
        "PBXNativeTarget",
        name="XRackConsumerUITests",
        productName="XRackConsumerUITests",
        productType="com.apple.product-type.bundle.ui-testing",
        productReference=ui_bundle,
        buildConfigurationList=configuration(
            PRODUCT_NAME="XRackConsumerUITests",
            PRODUCT_BUNDLE_IDENTIFIER="dev.xrack.swift-consumer.ui-tests",
            GENERATE_INFOPLIST_FILE="YES",
            SWIFT_VERSION="5.0",
            ARCHS="arm64",
            TEST_TARGET_NAME="XRackConsumer",
            TARGETED_DEVICE_FAMILY="1,2",
        ),
        dependencies=[object_id("PBXTargetDependency", target=target)],
        buildPhases=[
            phase("PBXSourcesBuildPhase", object_id("PBXBuildFile", fileRef=ui_source))
        ],
    )
    project = object_id(
        "PBXProject",
        mainGroup=main,
        productRefGroup=products,
        projectDirPath="",
        packageReferences=[package],
        targets=[target, ui_target],
        compatibilityVersion="Xcode 15.0",
        buildConfigurationList=configuration(
            SDKROOT="iphoneos", IPHONEOS_DEPLOYMENT_TARGET="18.2"
        ),
    )
    project_path = output / "XRackConsumer.xcodeproj"
    project_path.mkdir()
    with (project_path / "project.pbxproj").open("wb") as stream:
        plistlib.dump(
            {
                "archiveVersion": "1",
                "objectVersion": "60",
                "objects": objects,
                "rootObject": project,
            },
            stream,
        )

    def reference(identifier: str, product: str, name: str) -> str:
        return f'<BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{identifier}" BuildableName="{product}" BlueprintName="{name}" ReferencedContainer="container:XRackConsumer.xcodeproj"/>'

    app_reference = reference(target, "XRackConsumer.app", "XRackConsumer")
    test_reference = reference(
        ui_target, "XRackConsumerUITests.xctest", "XRackConsumerUITests"
    )
    schemes = project_path / "xcshareddata/xcschemes"
    schemes.mkdir(parents=True)
    (schemes / "XRackConsumer.xcscheme").write_text(
        f"""<?xml version="1.0" encoding="UTF-8"?>
<Scheme LastUpgradeVersion="2700" version="1.7">
  <BuildAction parallelizeBuildables="YES" buildImplicitDependencies="YES">
    <BuildActionEntries>
      <BuildActionEntry buildForTesting="YES" buildForRunning="YES" buildForProfiling="YES" buildForArchiving="YES" buildForAnalyzing="YES">
        {app_reference}
      </BuildActionEntry>
      <BuildActionEntry buildForTesting="YES" buildForRunning="NO" buildForProfiling="NO" buildForArchiving="NO" buildForAnalyzing="NO">
        {test_reference}
      </BuildActionEntry>
    </BuildActionEntries>
  </BuildAction>
  <TestAction buildConfiguration="Debug" selectedDebuggerIdentifier="Xcode.DebuggerFoundation.Debugger.LLDB" selectedLauncherIdentifier="Xcode.DebuggerFoundation.Launcher.LLDB">
    <Testables><TestableReference skipped="NO">{test_reference}</TestableReference></Testables>
  </TestAction>
  <LaunchAction buildConfiguration="Debug" selectedDebuggerIdentifier="Xcode.DebuggerFoundation.Debugger.LLDB" selectedLauncherIdentifier="Xcode.DebuggerFoundation.Launcher.LLDB">
    <BuildableProductRunnable runnableDebuggingMode="0">{app_reference}</BuildableProductRunnable>
  </LaunchAction>
</Scheme>
""",
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    dependency = parser.add_mutually_exclusive_group(required=True)
    dependency.add_argument("--local-package", type=Path)
    dependency.add_argument("--package-url")
    parser.add_argument("--version", required=True)
    source = parser.add_mutually_exclusive_group()
    source.add_argument(
        "--source",
        type=Path,
        help="Use an .xr entry file or a complete directory containing main.xr",
    )
    source.add_argument(
        "--localization",
        action="store_true",
        help="Generate the app language fixture and its XCUITest",
    )
    source.add_argument(
        "--document-handoff",
        action="store_true",
        help="Generate the test sender. Install the standalone Documents IPA before testing.",
    )
    source.add_argument(
        "--session-restoration",
        action="store_true",
        help="Generate the restoration test. Install the standalone Session IPA before testing.",
    )
    source.add_argument(
        "--sound-effect",
        action="store_true",
        help="Generate the SoundEffect fixture and its playback test.",
    )
    source.add_argument(
        "--media-player",
        action="store_true",
        help="Generate the mobile MediaPlayer fixture and its playback test.",
    )
    source.add_argument(
        "--device-authentication",
        action="store_true",
        help="Generate the device authentication fixture and its UI tests.",
    )
    source.add_argument(
        "--file-drop",
        action="store_true",
        help="Generate the embedded UIKit file-drop fixture and its UI test.",
    )
    source.add_argument(
        "--photo-picker",
        action="store_true",
        help="Generate the embedded photo-picker fixture and its UI test.",
    )
    source.add_argument(
        "--share-sheet",
        action="store_true",
        help="Generate the system share sheet fixture and its UI tests.",
    )
    source.add_argument(
        "--document-picker",
        action="store_true",
        help="Generate the document picker fixture and its import and export UI test.",
    )
    source.add_argument(
        "--local-notifications",
        action="store_true",
        help="Generate the local notification fixture and its UI test.",
    )
    args = parser.parse_args()
    if args.local_package is not None:
        path = args.local_package.resolve()
        reference = f"path: {json.dumps(str(path))}"
        package_name = path.name.lower()
    else:
        reference = (
            f"url: {json.dumps(args.package_url)}, exact: {json.dumps(args.version)}"
        )
        package_name = args.package_url.removesuffix(".git").split("/")[-1].lower()
    root = args.out / "ConsumerUI"
    target = root / "Sources/ConsumerUI"
    (target / "UI").mkdir(parents=True)
    shutil.copy2(HERE / "ios/ConsumerApp.swift", args.out)
    tests: str = "ConsumerUITests.swift"
    if args.localization:
        tests = "LocalizationUITests.swift"
    elif args.document_handoff:
        tests = "DocumentHandoffUITests.swift"
    elif args.session_restoration:
        tests = "SessionRestorationUITests.swift"
    elif args.sound_effect:
        tests = "SoundEffectUITests.swift"
    elif args.media_player:
        tests = "MediaPlayerUITests.swift"
    elif args.device_authentication:
        tests = "DeviceAuthenticationUITests.swift"
    elif args.file_drop:
        tests = "FileDropUITests.swift"
    elif args.photo_picker:
        tests = "PhotoPickerUITests.swift"
    elif args.share_sheet:
        tests = "ShareSheetUITests.swift"
    elif args.document_picker:
        tests = "DocumentPickerUITests.swift"
    elif args.local_notifications:
        tests = "LocalNotificationsUITests.swift"
    shutil.copy2(HERE / "ios" / tests, args.out / "ConsumerUITests.swift")
    ui_source: Path = args.source or HERE.parent / "consumer" / (
        "localized_ui" if args.localization else "consumer.xr"
    )
    if args.sound_effect:
        example = HERE.parents[2] / "examples/sound_effect"
        shutil.copy2(example / "sound_effect.xr", target / "UI/main.xr")
        shutil.copy2(example / "click.wav", target / "UI/click.wav")
    elif args.media_player:
        repository = HERE.parents[2]
        shutil.copy2(repository / "examples/video/mobile.xr", target / "UI/main.xr")
        shutil.copy2(
            repository / "crates/xrack-media/tests/sync.mp4", target / "UI/sync.mp4"
        )
    elif args.device_authentication:
        example = HERE.parents[2] / "examples/mobile-authentication/authentication.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.file_drop:
        shutil.copy2(HERE.parent / "consumer/file_drop.xr", target / "UI/main.xr")
    elif args.photo_picker:
        shutil.copy2(HERE.parent / "consumer/photo_picker.xr", target / "UI/main.xr")
    elif args.share_sheet:
        shutil.copy2(HERE.parent / "consumer/share_sheet.xr", target / "UI/main.xr")
    elif args.document_picker:
        shutil.copy2(HERE.parent / "consumer/document_picker.xr", target / "UI/main.xr")
    elif args.local_notifications:
        shutil.copy2(HERE.parent / "consumer/local_notifications.xr", target / "UI/main.xr")
    elif ui_source.is_dir():
        shutil.copytree(ui_source, target / "UI", dirs_exist_ok=True)
    else:
        shutil.copy2(ui_source, target / "UI/main.xr")
    (root / "Package.swift").write_text(
        f'''// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ConsumerUI",
    platforms: [.iOS("18.2")],
    products: [.library(name: "ConsumerUI", targets: ["ConsumerUI"])],
    dependencies: [.package({reference})],
    targets: [.target(
        name: "ConsumerUI",
        dependencies: [.product(name: "XRackMobile", package: "{package_name}")],
        exclude: ["UI"],
        plugins: [.plugin(name: "XRackCompile", package: "{package_name}")]
    )]
)
''',
        encoding="utf-8",
    )
    (target / "UIResources.swift").write_text(
        """import Foundation

public enum UIResources {
    public static var module: URL? { Bundle.module.url(forResource: "ui", withExtension: "mlir") }
    public static var interface: URL? { Bundle.module.url(forResource: "ui", withExtension: "json") }
}
""",
        encoding="utf-8",
    )
    make_project(
        args.out,
        localization=args.localization,
        device_authentication=args.device_authentication,
        document_picker=args.document_picker,
        local_notifications=args.local_notifications,
    )


if __name__ == "__main__":
    main()
