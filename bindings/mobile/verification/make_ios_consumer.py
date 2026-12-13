#!/usr/bin/env python3
"""Create a standalone Xcode app consuming a versioned or staged Swift package."""

from __future__ import annotations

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
    credentials: bool = False,
    document_picker: bool = False,
    local_notifications: bool = False,
    location: bool = False,
    app_links: bool = False,
    app_shortcuts: bool = False,
    restoration_links: bool = False,
    camera: bool = False,
    permission_observation: bool = False,
    photo_library: bool = False,
    packaged_sdk: bool = False,
    screen_awake: bool = False,
    directory_access: bool = False,
    image_clipboard: bool = False,
    voice_capture: bool = False,
    application_lifecycle: bool = False,
    web_view: bool = False,
    composition_host: bool = False,
    swiftui_bindings: bool = False,
    visual_values: bool = False,
    record_models: bool = False,
    live_status: bool = False,
    share_package: dict[str, Any] | None = None,
    contact_picker: bool = False,
    barcode_reader: bool = False,
    video_picker: bool = False,
    native_schedule: bool = False,
    open_document: bool = False,
    downloads: bool = False,
    browser_authorization: bool = False,
    pdf_printing: bool = False,
    document_preview: bool = False,
    calendar_editor: bool = False,
) -> None:
    bundle_identifier = "dev.xrack.swift-consumer"
    if location:
        bundle_identifier += ".location"
    elif local_notifications:
        bundle_identifier += ".notifications"
    elif app_links:
        bundle_identifier += ".links"
    elif app_shortcuts:
        bundle_identifier += ".shortcuts"
    elif restoration_links:
        bundle_identifier += ".restoration-links"
    elif camera:
        bundle_identifier += ".camera"
    elif permission_observation:
        bundle_identifier += ".permission-observation"
    elif photo_library:
        bundle_identifier += ".photo-library"
    elif packaged_sdk:
        bundle_identifier += ".packaged"
    elif screen_awake:
        bundle_identifier += ".screen-awake"
    elif directory_access:
        bundle_identifier += ".directory"
    elif image_clipboard:
        bundle_identifier += ".image-clipboard"
    elif voice_capture:
        bundle_identifier += ".voice-capture"
    elif application_lifecycle:
        bundle_identifier += ".application-lifecycle"
    elif web_view:
        bundle_identifier += ".web-view"
    elif composition_host:
        bundle_identifier += ".composition-host"
    elif swiftui_bindings:
        bundle_identifier += ".swiftui-bindings"
    elif visual_values:
        bundle_identifier += ".visual-values"
    elif record_models:
        bundle_identifier += ".record-models"
    elif live_status:
        bundle_identifier += ".live-status"
    elif share_package is not None:
        bundle_identifier += ".share-inbox"
    elif contact_picker:
        bundle_identifier += ".contact-picker"
    elif barcode_reader:
        bundle_identifier += ".barcode-reader"
    elif native_schedule:
        bundle_identifier += ".native-schedule"
    elif open_document:
        bundle_identifier += ".open-document"
    elif downloads:
        bundle_identifier += ".downloads"
    elif browser_authorization:
        bundle_identifier += ".browser-authorization"
    elif pdf_printing:
        bundle_identifier += ".pdf-printing"
    elif document_preview:
        bundle_identifier += ".document-preview"
    elif calendar_editor:
        bundle_identifier += ".calendar-editor"
    elif video_picker:
        bundle_identifier += ".video-picker"
    signing: dict[str, str] = {}
    app_group = f"group.{bundle_identifier}"
    if share_package is not None:
        entitlement = "ShareInbox.entitlements"
        (output / entitlement).write_bytes(
            plistlib.dumps({"com.apple.security.application-groups": [app_group]})
        )
        signing["CODE_SIGN_ENTITLEMENTS"] = entitlement
    if credentials or downloads:
        entitlement = "SimulatorKeychain.entitlements" if credentials else "SimulatorDownloads.entitlements"
        (output / entitlement).write_bytes(
            plistlib.dumps(
                {"application-identifier": "XRACKSIM00.$(PRODUCT_BUNDLE_IDENTIFIER)"}
            )
        )
        signing["CODE_SIGN_ENTITLEMENTS[sdk=iphonesimulator*]"] = entitlement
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
                "CFBundleVersion": "$(CURRENT_PROJECT_VERSION)",
                "CFBundleShortVersionString": "$(MARKETING_VERSION)",
                "NSMotionUsageDescription": "Read motion sensors when you start the XRack motion example.",
                **(
                    {
                        "CFBundleDisplayName": "XRack Share Inbox",
                        "XRackShareInboxGroup": app_group,
                        "UIFileSharingEnabled": True,
                        "LSSupportsOpeningDocumentsInPlace": True,
                    }
                    if share_package is not None
                    else {}
                ),
                **({"XRackPackagedSDKFixture": True} if packaged_sdk else {}),
                **({"CFBundleLocalizations": ["en", "fr"]} if localization else {}),
                **(
                    {"CFBundleDisplayName": "XRack Permission Observer"}
                    if permission_observation
                    else {}
                ),
                **face_id,
                **(
                    {
                        "NSCameraUsageDescription": "Scan a barcode with the camera or take its photo.",
                        "NSPhotoLibraryAddUsageDescription": "Save the sample barcode image.",
                    }
                    if barcode_reader
                    else {}
                ),
                **(
                    {
                        "NSPhotoLibraryAddUsageDescription": "Save a copy of a selected or recorded video to Photos.",
                        "NSCameraUsageDescription": "Record a video using the camera.",
                        "NSMicrophoneUsageDescription": "Record audio with the video.",
                    }
                    if video_picker
                    else {}
                ),
                **(
                    {"NSAppTransportSecurity": {"NSAllowsLocalNetworking": True}}
                    if web_view or downloads
                    else {}
                ),
                **(
                    {
                        "NSMicrophoneUsageDescription": "Read audio for the XRack microphone example."
                    }
                    if voice_capture or permission_observation
                    else {}
                ),
                **({"XRackDirectoryFixture": True} if directory_access else {}),
                **(
                    {
                        "XRackPhotoLibraryFixture": True,
                        "NSPhotoLibraryAddUsageDescription": "Save the generated artwork to your photo library.",
                    }
                    if photo_library
                    else {}
                ),
                **(
                    {
                        "XRackCameraFixture": True,
                        "NSCameraUsageDescription": "Take a photo for the sample capture screen.",
                        "NSMicrophoneUsageDescription": "Check microphone permission for the sample capture screen.",
                    }
                    if camera
                    else {}
                ),
                **(
                    {
                        "XRackAppLinksFixture": True,
                        "CFBundleURLTypes": [
                            {
                                "CFBundleTypeRole": "Viewer",
                                "CFBundleURLSchemes": ["xrack-sdk-links"],
                            }
                        ],
                    }
                    if app_links or app_shortcuts
                    else {}
                ),
                **(
                    {"CFBundleDisplayName": "XRack SDK Orders", "XRackAppShortcutsFixture": True}
                    if app_shortcuts
                    else {}
                ),
                **(
                    {
                        "CFBundleDisplayName": "XRack SDK Sign-in",
                        "CFBundleURLTypes": [
                            {"CFBundleTypeRole": "Viewer", "CFBundleURLSchemes": ["dev.xrack.oauth-sdk"]}
                        ],
                    }
                    if browser_authorization
                    else {}
                ),
                **(
                    {
                        "XRackRestorationLinksFixture": True,
                        "CFBundleURLTypes": [
                            {
                                "CFBundleTypeRole": "Viewer",
                                "CFBundleURLSchemes": ["xrack-sdk-restore"],
                            }
                        ],
                    }
                    if restoration_links
                    else {}
                ),
                **(
                    {
                        "XRackLocationFixture": True,
                        "NSLocationWhenInUseUsageDescription": "Show your coordinates in the sample location screen.",
                    }
                    if location
                    else {}
                ),
                **(
                    {"XRackLocalNotificationsFixture": True}
                    if local_notifications
                    else {}
                ),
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
        release = object_id(
            "XCBuildConfiguration",
            name="Release",
            buildSettings={
                **settings,
                "SWIFT_OPTIMIZATION_LEVEL": "-O",
                "SWIFT_COMPILATION_MODE": "wholemodule",
                "DEBUG_INFORMATION_FORMAT": "dwarf-with-dsym",
                "DEAD_CODE_STRIPPING": "YES",
            },
        )
        return object_id(
            "XCConfigurationList",
            buildConfigurations=[debug, release],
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
            PRODUCT_BUNDLE_IDENTIFIER=bundle_identifier,
            CURRENT_PROJECT_VERSION="1",
            MARKETING_VERSION="1.0",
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
            **signing,
        ),
        dependencies=[],
        packageProductDependencies=[product],
        buildPhases=[
            phase("PBXSourcesBuildPhase", source_build),
            phase("PBXFrameworksBuildPhase", package_build),
        ],
    )
    package_references = [package]
    extension_targets: list[str] = []
    if share_package is not None:
        pack = object_id(**share_package)
        package_references.append(pack)
        host_product = object_id(
            "XCSwiftPackageProductDependency", package=pack, productName="XRackShareInbox"
        )
        objects[target]["packageProductDependencies"].append(host_product)
        host_frameworks = objects[target]["buildPhases"][1]
        objects[host_frameworks]["files"].append(object_id("PBXBuildFile", productRef=host_product))
        extension = object_id(
            "PBXFileReference", path="ShareInboxExtension.swift",
            sourceTree="<group>", lastKnownFileType="sourcecode.swift",
        )
        extension_bundle = object_id(
            "PBXFileReference", path="XRackShareInboxExtension.appex",
            sourceTree="BUILT_PRODUCTS_DIR", explicitFileType="wrapper.app-extension",
        )
        objects[main]["children"].append(extension)
        objects[products]["children"].append(extension_bundle)
        (output / "ShareInboxExtension.plist").write_bytes(plistlib.dumps({
            "CFBundleDisplayName": "Save to XRack Inbox",
            "CFBundleVersion": "1",
            "CFBundleShortVersionString": "1.0",
            "XRackShareInboxGroup": app_group,
            "NSExtension": {
                "NSExtensionPointIdentifier": "com.apple.share-services",
                "NSExtensionPrincipalClass": "$(PRODUCT_MODULE_NAME).ShareInboxExtension",
                "NSExtensionAttributes": {
                    "NSExtensionActivationRule": {
                        "NSExtensionActivationSupportsText": True,
                        "NSExtensionActivationSupportsWebURLWithMaxCount": 32,
                        "NSExtensionActivationSupportsImageWithMaxCount": 32,
                        "NSExtensionActivationSupportsFileWithMaxCount": 32,
                    }
                },
            },
        }))
        extension_product = object_id(
            "XCSwiftPackageProductDependency", package=pack, productName="XRackShareInbox"
        )
        extension_target = object_id(
            "PBXNativeTarget",
            name="XRackShareInboxExtension",
            productName="XRackShareInboxExtension",
            productType="com.apple.product-type.app-extension",
            productReference=extension_bundle,
            buildConfigurationList=configuration(
                PRODUCT_NAME="XRackShareInboxExtension",
                PRODUCT_BUNDLE_IDENTIFIER=f"{bundle_identifier}.extension",
                GENERATE_INFOPLIST_FILE="YES",
                INFOPLIST_FILE="ShareInboxExtension.plist",
                APPLICATION_EXTENSION_API_ONLY="YES",
                SKIP_INSTALL="YES",
                SWIFT_VERSION="5.0",
                TARGETED_DEVICE_FAMILY="1,2",
                ARCHS="arm64",
                **signing,
            ),
            dependencies=[],
            packageProductDependencies=[extension_product],
            buildPhases=[
                phase("PBXSourcesBuildPhase", object_id("PBXBuildFile", fileRef=extension)),
                phase("PBXFrameworksBuildPhase", object_id("PBXBuildFile", productRef=extension_product)),
            ],
        )
        extension_targets.append(extension_target)
        objects[target]["dependencies"].append(object_id("PBXTargetDependency", target=extension_target))
        embedded_extension = object_id(
            "PBXBuildFile", fileRef=extension_bundle, settings={"ATTRIBUTES": ["RemoveHeadersOnCopy"]}
        )
        copy_phase = phase("PBXCopyFilesBuildPhase", embedded_extension)
        objects[copy_phase].update(dstSubfolderSpec=13, dstPath="")
        objects[target]["buildPhases"].append(copy_phase)

    ui_source = object_id(
        "PBXFileReference",
        path="ConsumerUITests.m" if location else "ConsumerUITests.swift",
        sourceTree="<group>",
        lastKnownFileType="sourcecode.c.objc" if location else "sourcecode.swift",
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
            PRODUCT_BUNDLE_IDENTIFIER=f"{bundle_identifier}.ui-tests",
            GENERATE_INFOPLIST_FILE="YES",
            SWIFT_VERSION="5.0",
            ARCHS="arm64",
            TEST_TARGET_NAME="XRackConsumer",
            **(
                {"OTHER_LDFLAGS": "-framework XCTest -framework CoreLocation"}
                if location
                else {}
            ),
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
        packageReferences=package_references,
        targets=[target, ui_target, *extension_targets],
        compatibilityVersion="Xcode 15.0",
        buildConfigurationList=configuration(
            SDKROOT="iphoneos", IPHONEOS_DEPLOYMENT_TARGET="18.2", ALWAYS_SEARCH_USER_PATHS="NO"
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
  <ArchiveAction buildConfiguration="Release" revealArchiveInOrganizer="YES"/>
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
        "--restoration-links",
        action="store_true",
        help="Generate the SwiftPM host fixture for opening a link after scene restoration.",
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
        "--credentials",
        action="store_true",
        help="Generate the credential storage fixture and its UI test.",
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
    source.add_argument(
        "--location",
        action="store_true",
        help="Generate the foreground location fixture and its UI tests.",
    )
    source.add_argument(
        "--app-links",
        action="store_true",
        help="Generate the external navigation and deep link fixture and its UI test.",
    )
    source.add_argument(
        "--app-shortcuts",
        action="store_true",
        help="Generate the Home Screen quick actions fixture and UI tests.",
    )
    source.add_argument(
        "--camera",
        action="store_true",
        help="Generate the camera and microphone authorization fixture.",
    )
    source.add_argument(
        "--permission-observation",
        action="store_true",
        help="Declare microphone usage for the permission observation UI test.",
    )
    source.add_argument(
        "--photo-library",
        action="store_true",
        help="Generate the add-only Photos export fixture and its UI tests.",
    )
    source.add_argument(
        "--packaged-sdk",
        action="store_true",
        help="Use the shared release fixture and run its packaged SDK smoke test.",
    )
    source.add_argument(
        "--screen-awake",
        action="store_true",
        help="Generate the UIKit and SwiftUI screen awake fixture.",
    )
    source.add_argument(
        "--directory-access",
        action="store_true",
        help="Generate the persistent Files directory fixture.",
    )
    source.add_argument(
        "--image-clipboard",
        action="store_true",
        help="Generate the system image-paste control fixture and its tests.",
    )
    source.add_argument(
        "--application-lifecycle",
        action="store_true",
        help="Generate the window scene lifecycle fixture and its tests.",
    )
    source.add_argument(
        "--voice-capture",
        action="store_true",
        help="Generate the microphone capture fixture.",
    )
    source.add_argument(
        "--web-view",
        action="store_true",
        help="Generate the anchored WebView fixture and its tests.",
    )
    source.add_argument(
        "--composition-host",
        action="store_true",
        help="Generate the SwiftUI lifecycle fixture and its tests.",
    )
    source.add_argument(
        "--swiftui-bindings",
        action="store_true",
        help="Generate the typed SwiftUI binding fixture shared with Compose.",
    )
    source.add_argument(
        "--visual-values",
        action="store_true",
        help="Generate the typed color and length fixture.",
    )
    source.add_argument(
        "--record-models",
        action="store_true",
        help="Generate the typed record model and row identity fixture.",
    )
    source.add_argument(
        "--live-status",
        action="store_true",
        help="Generate the mobile accessibility live region fixture.",
    )
    source.add_argument(
        "--share-inbox", action="store_true",
        help="Generate the App Group Share Extension and Files round-trip UI test.",
    )
    source.add_argument(
        "--contact-picker", action="store_true",
        help="Generate the system contact picker fixture.",
    )
    source.add_argument(
        "--barcode-reader", action="store_true",
        help="Generate the mobile image barcode fixture.",
    )
    source.add_argument(
        "--video-picker", action="store_true",
        help="Generate the media-library video selection and playback fixture.",
    )
    source.add_argument("--native-schedule", action="store_true", help="Generate the native date and time picker fixture.")
    source.add_argument("--open-document", action="store_true", help="Generate the in-place document editor fixture.")
    source.add_argument("--downloads", action="store_true", help="Generate the background download fixture.")
    source.add_argument("--browser-authorization", action="store_true", help="Generate the browser sign-in fixture.")
    source.add_argument("--pdf-printing", action="store_true", help="Generate the PDF print panel fixture.")
    source.add_argument("--document-preview", action="store_true", help="Generate the Quick Look preview fixture.")
    source.add_argument("--calendar-editor", action="store_true", help="Generate the calendar editor fixture.")
    args = parser.parse_args()
    if args.local_package is not None:
        path = args.local_package.resolve()
        reference = f"path: {json.dumps(str(path))}"
        package_name = path.name.lower()
        sdk_reference: dict[str, Any] = {"isa": "XCLocalSwiftPackageReference", "relativePath": str(path)}
    else:
        reference = (
            f"url: {json.dumps(args.package_url)}, exact: {json.dumps(args.version)}"
        )
        package_name = args.package_url.removesuffix(".git").split("/")[-1].lower()
        sdk_reference = {
            "isa": "XCRemoteSwiftPackageReference", "repositoryURL": args.package_url,
            "requirement": {"kind": "exactVersion", "version": args.version},
        }
    root = args.out / "ConsumerUI"
    target = root / "Sources/ConsumerUI"
    (target / "UI").mkdir(parents=True)
    app_source = "ConsumerApp.swift"
    if args.swiftui_bindings:
        app_source = "SwiftUIBindingsApp.swift"
    elif args.visual_values:
        app_source = "VisualValuesApp.swift"
    elif args.record_models:
        app_source = "RecordModelsApp.swift"
    elif args.contact_picker:
        app_source = "ContactPickerApp.swift"
    elif args.barcode_reader:
        app_source = "BarcodeReaderApp.swift"
    elif args.video_picker:
        app_source = "VideoPickerApp.swift"
    elif args.native_schedule:
        app_source = "NativeScheduleApp.swift"
    elif args.open_document:
        app_source = "OpenDocumentApp.swift"
    elif args.downloads:
        app_source = "DownloadsApp.swift"
    elif args.browser_authorization:
        app_source = "BrowserAuthorizationApp.swift"
    elif args.pdf_printing:
        app_source = "PdfPrintingApp.swift"
    elif args.document_preview:
        app_source = "DocumentPreviewApp.swift"
    elif args.calendar_editor:
        app_source = "CalendarEditorApp.swift"
    elif args.share_inbox:
        app_source = "ShareInboxApp.swift"
        shutil.copy2(HERE / "ios/ShareInboxExtension.swift", args.out / "ShareInboxExtension.swift")
    shutil.copy2(HERE / "ios" / app_source, args.out / "ConsumerApp.swift")
    tests: str = "ConsumerUITests.swift"
    if args.localization:
        tests = "LocalizationUITests.swift"
    elif args.document_handoff:
        tests = "DocumentHandoffUITests.swift"
    elif args.session_restoration:
        tests = "SessionRestorationUITests.swift"
    elif args.restoration_links:
        tests = "RestorationLinksUITests.swift"
    elif args.sound_effect:
        tests = "SoundEffectUITests.swift"
    elif args.media_player:
        tests = "MediaPlayerUITests.swift"
    elif args.device_authentication:
        tests = "DeviceAuthenticationUITests.swift"
    elif args.credentials:
        tests = "CredentialStoreUITests.swift"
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
    elif args.app_links:
        tests = "AppLinksUITests.swift"
    elif args.app_shortcuts:
        tests = "AppShortcutsUITests.swift"
    elif args.camera:
        tests = "CameraUITests.swift"
    elif args.photo_library:
        tests = "PhotoLibraryUITests.swift"
    elif args.packaged_sdk:
        tests = "PackagedSDKUITests.swift"
    elif args.screen_awake:
        tests = "ScreenAwakeUITests.swift"
    elif args.directory_access:
        tests = "DirectoryAccessUITests.swift"
    elif args.image_clipboard:
        tests = "ImageClipboardUITests.swift"
    elif args.voice_capture:
        tests = "VoiceCaptureUITests.swift"
    elif args.application_lifecycle:
        tests = "ApplicationLifecycleUITests.swift"
    elif args.web_view:
        tests = "WebViewUITests.swift"
    elif args.composition_host:
        tests = "CompositionHostUITests.swift"
    elif args.swiftui_bindings:
        tests = "SwiftUIBindingsUITests.swift"
    elif args.visual_values:
        tests = "VisualValuesUITests.swift"
    elif args.record_models:
        tests = "RecordModelsUITests.swift"
    elif args.live_status:
        tests = "LiveStatusUITests.swift"
    elif args.contact_picker:
        tests = "ContactPickerUITests.swift"
    elif args.barcode_reader:
        tests = "BarcodeReaderUITests.swift"
    elif args.video_picker:
        tests = "VideoPickerUITests.swift"
    elif args.native_schedule:
        tests = "NativeScheduleUITests.swift"
    elif args.open_document:
        tests = "OpenDocumentUITests.swift"
    elif args.downloads:
        tests = "DownloadsUITests.swift"
    elif args.browser_authorization:
        tests = "BrowserAuthorizationUITests.swift"
    elif args.pdf_printing:
        tests = "PdfPrintingUITests.swift"
    elif args.document_preview:
        tests = "DocumentPreviewUITests.swift"
    elif args.calendar_editor:
        tests = "CalendarEditorUITests.swift"
    elif args.share_inbox:
        tests = "ShareInboxUITests.swift"
    if args.location:
        location_test = (
            HERE.parents[2] / "examples/mobile-location/ios_location_ui_test.m"
        )
        shutil.copy2(location_test, args.out / "ConsumerUITests.m")
    else:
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
    elif args.credentials:
        example = HERE.parents[2] / "examples/mobile-credentials/credentials.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.file_drop:
        shutil.copy2(HERE.parent / "consumer/file_drop.xr", target / "UI/main.xr")
    elif args.photo_picker:
        shutil.copy2(HERE.parent / "consumer/photo_picker.xr", target / "UI/main.xr")
    elif args.share_sheet:
        shutil.copy2(HERE.parent / "consumer/share_sheet.xr", target / "UI/main.xr")
    elif args.document_picker:
        shutil.copy2(HERE.parent / "consumer/document_picker.xr", target / "UI/main.xr")
    elif args.open_document:
        example = HERE.parents[2] / "examples/mobile-document-editor/document.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.downloads:
        shutil.copy2(HERE.parents[2] / "examples/mobile-downloads/transfer.xr", target / "UI/main.xr")
    elif args.browser_authorization:
        shutil.copy2(HERE.parents[2] / "examples/mobile-browser-auth/signin.xr", target / "UI/main.xr")
    elif args.pdf_printing:
        shutil.copy2(HERE.parents[2] / "examples/mobile-print-pdf/print.xr", target / "UI/main.xr")
        shutil.copy2(HERE.parents[2] / "examples/pdf_viewer/sample.pdf", target / "sample.pdf")
    elif args.document_preview:
        shutil.copy2(HERE.parents[2] / "examples/mobile-document-preview/preview.xr", target / "UI/main.xr")
        shutil.copy2(HERE.parents[2] / "examples/pdf_viewer/sample.pdf", target / "xrack-preview-sample.pdf")
        shutil.copy2(HERE.parents[2] / "examples/mobile-document-preview/sample.txt", target / "xrack-preview-note.txt")
    elif args.calendar_editor:
        shutil.copy2(HERE.parents[2] / "examples/mobile-calendar/calendar.xr", target / "UI/main.xr")
    elif args.local_notifications:
        shutil.copy2(
            HERE.parent / "consumer/local_notifications.xr", target / "UI/main.xr"
        )
    elif args.location:
        example = HERE.parents[2] / "examples/mobile-location/location.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.app_links or args.app_shortcuts:
        shutil.copy2(HERE.parent / "consumer/app_links.xr", target / "UI/main.xr")
    elif args.camera:
        shutil.copy2(HERE.parent / "consumer/camera.xr", target / "UI/main.xr")
    elif args.photo_library:
        shutil.copy2(HERE.parent / "consumer/photo_library.xr", target / "UI/main.xr")
    elif args.directory_access:
        shutil.copy2(HERE.parent / "consumer/directory.xr", target / "UI/main.xr")
    elif args.image_clipboard:
        shutil.copy2(HERE.parent / "consumer/image_clipboard.xr", target / "UI/main.xr")
    elif args.voice_capture:
        fixture = HERE.parents[2] / "examples/mobile-voice/voice.xr"
        shutil.copy2(fixture, target / "UI/main.xr")
    elif args.application_lifecycle:
        shutil.copy2(
            HERE.parent / "consumer/application_lifecycle.xr", target / "UI/main.xr"
        )
    elif args.web_view:
        shutil.copy2(HERE.parent / "consumer/web_view.xr", target / "UI/main.xr")
    elif args.composition_host:
        shutil.copy2(
            HERE.parent / "consumer/composition_host.xr", target / "UI/main.xr"
        )
    elif args.swiftui_bindings:
        shutil.copy2(HERE / "android-compose/src/main/xr/main.xr", target / "UI/main.xr")
        (target / "UI/.xrack-swift-bindings").touch()
    elif args.visual_values:
        shutil.copy2(HERE.parent / "consumer/visual_values.xr", target / "UI/main.xr")
        (target / "UI/.xrack-swift-bindings").touch()
    elif args.record_models:
        shutil.copy2(HERE.parent / "consumer/record_models.xr", target / "UI/main.xr")
        (target / "UI/.xrack-swift-bindings").touch()
    elif args.live_status:
        shutil.copy2(HERE.parent / "consumer/live_status.xr", target / "UI/main.xr")
    elif args.contact_picker:
        example = HERE.parents[2] / "examples/mobile-contacts/contacts.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.barcode_reader:
        example = HERE.parents[2] / "examples/mobile-barcodes"
        shutil.copy2(example / "reader.xr", target / "UI/main.xr")
        shutil.copytree(example / "assets", target / "BarcodeFixtures")
    elif args.video_picker:
        example = HERE.parents[2] / "examples/mobile-video-picker"
        shutil.copy2(example / "player.xr", target / "UI/main.xr")
    elif args.native_schedule:
        example = HERE.parents[2] / "examples/mobile-schedule/schedule.xr"
        shutil.copy2(example, target / "UI/main.xr")
    elif args.packaged_sdk:
        shutil.copytree(HERE / "sdk_ui", target / "UI", dirs_exist_ok=True)
    elif ui_source.is_dir():
        shutil.copytree(ui_source, target / "UI", dirs_exist_ok=True)
    else:
        shutil.copy2(ui_source, target / "UI/main.xr")
    resources = ""
    if args.barcode_reader:
        resources = 'resources: [.copy("BarcodeFixtures")],'
    elif args.pdf_printing:
        resources = 'resources: [.copy("sample.pdf")],'
    elif args.document_preview:
        resources = 'resources: [.copy("xrack-preview-sample.pdf"), .copy("xrack-preview-note.txt")],'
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
        {resources}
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
    public static var printPdf: URL? { Bundle.module.url(forResource: "sample", withExtension: "pdf") }
    public static var previewPdf: URL? { Bundle.module.url(forResource: "xrack-preview-sample", withExtension: "pdf") }
    public static var previewNote: URL? { Bundle.module.url(forResource: "xrack-preview-note", withExtension: "txt") }
    public static func barcodeFixture(_ name: String) -> URL? {
        Bundle.module.url(forResource: name, withExtension: "png", subdirectory: "BarcodeFixtures")
    }
}
""",
        encoding="utf-8",
    )
    make_project(
        args.out,
        localization=args.localization,
        device_authentication=args.device_authentication,
        credentials=args.credentials,
        document_picker=args.document_picker,
        local_notifications=args.local_notifications,
        location=args.location,
        app_links=args.app_links,
        app_shortcuts=args.app_shortcuts,
        restoration_links=args.restoration_links,
        camera=args.camera,
        permission_observation=args.permission_observation,
        photo_library=args.photo_library,
        packaged_sdk=args.packaged_sdk,
        screen_awake=args.screen_awake,
        directory_access=args.directory_access,
        image_clipboard=args.image_clipboard,
        voice_capture=args.voice_capture,
        application_lifecycle=args.application_lifecycle,
        web_view=args.web_view,
        composition_host=args.composition_host,
        swiftui_bindings=args.swiftui_bindings,
        visual_values=args.visual_values,
        record_models=args.record_models,
        live_status=args.live_status,
        share_package=sdk_reference if args.share_inbox else None,
        contact_picker=args.contact_picker,
        barcode_reader=args.barcode_reader,
        video_picker=args.video_picker,
        native_schedule=args.native_schedule,
        open_document=args.open_document,
        downloads=args.downloads,
        browser_authorization=args.browser_authorization,
        pdf_printing=args.pdf_printing,
        document_preview=args.document_preview,
        calendar_editor=args.calendar_editor,
    )


if __name__ == "__main__":
    main()
