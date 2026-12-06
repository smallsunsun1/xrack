#!/usr/bin/env python3
"""Create a standalone Xcode app consuming a versioned or staged Swift package."""

import argparse
import json
from pathlib import Path
import plistlib
import shutil
from typing import Any

HERE = Path(__file__).resolve().parent


def make_project(output: Path) -> None:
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
            INFOPLIST_KEY_UILaunchScreen_Generation="YES",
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
    project = object_id(
        "PBXProject",
        mainGroup=main,
        productRefGroup=products,
        projectDirPath="",
        packageReferences=[package],
        targets=[target],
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    dependency = parser.add_mutually_exclusive_group(required=True)
    dependency.add_argument("--local-package", type=Path)
    dependency.add_argument("--package-url")
    parser.add_argument("--version", required=True)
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
    shutil.copy2(HERE.parent / "consumer/consumer.xr", target / "UI/main.xr")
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
    make_project(args.out)


if __name__ == "__main__":
    main()
