//! Link the same native entry point and Objective-C services used by the
//! mobile host. All inputs except the game library are source files.
use super::{build::run, invalid};
use std::{fs, io, path::Path, process::Command};

const SERVICES: &[(&str, &str)] = &[
    (
        "barcode_scan.m",
        include_str!("../../../../platforms/ios/services/barcode_scan.m"),
    ),
    (
        "calendar_editor.m",
        include_str!("../../../../platforms/ios/services/calendar_editor.m"),
    ),
    (
        "date_time_picker.m",
        include_str!("../../../../platforms/ios/services/date_time_picker.m"),
    ),
    (
        "document_preview.m",
        include_str!("../../../../platforms/ios/services/document_preview.m"),
    ),
    (
        "downloads.m",
        include_str!("../../../../platforms/ios/services/downloads.m"),
    ),
    (
        "pdf_printing.m",
        include_str!("../../../../platforms/ios/services/pdf_printing.m"),
    ),
];

pub(super) fn application(
    simulator: bool,
    root: &Path,
    staging: &Path,
    library: &Path,
    package: &str,
) -> io::Result<()> {
    if !super::valid_name(package) {
        return Err(invalid(
            "Use a portable package name to export a simulator app",
        ));
    }
    let app = staging.join("Game.app");
    fs::create_dir(&app)?;
    let headers = root.join("xrack");
    fs::create_dir(&headers)?;
    fs::write(
        headers.join("host.h"),
        include_str!("../../../../bindings/c/include/xrack/host.h"),
    )?;
    fs::write(
        headers.join("host_ios.h"),
        include_str!("../../../../bindings/c/include/xrack/host_ios.h"),
    )?;
    let start = root.join("start.c");
    fs::write(
        &start,
        include_str!("../../../../platforms/ios/host/start.c"),
    )?;
    let mut command = Command::new("xcrun");
    command
        .args([
            "--sdk",
            if simulator {
                "iphonesimulator"
            } else {
                "iphoneos"
            },
            "clang",
            "-target",
            if simulator {
                "arm64-apple-ios18.0-simulator"
            } else {
                "arm64-apple-ios18.0"
            },
            "-fobjc-arc",
            "-I",
        ])
        .arg(root)
        .arg(start);
    for (name, source) in SERVICES {
        let file = root.join(name);
        fs::write(&file, source)?;
        command.arg(file);
    }
    command
        .arg(library)
        .args(["-Wl,-dead_strip", "-liconv", "-lobjc", "-lc++", "-lz"]);
    for framework in [
        "UIKit",
        "WebKit",
        "UniformTypeIdentifiers",
        "Foundation",
        "CoreFoundation",
        "CoreGraphics",
        "CoreText",
        "EventKit",
        "EventKitUI",
        "ImageIO",
        "Metal",
        "Network",
        "Photos",
        "PhotosUI",
        "QuartzCore",
        "QuickLook",
        "Security",
        "AudioToolbox",
        "CoreAudio",
        "AVFoundation",
        "SystemConfiguration",
        "CoreVideo",
        "CoreMedia",
        "Contacts",
        "CoreLocation",
        "UserNotifications",
    ] {
        command.args(["-framework", framework]);
    }
    run(command.arg("-o").arg(app.join("Game")))?;
    let id = package.replace('_', "-");
    fs::write(
        app.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{package}</string>
<key>CFBundleIdentifier</key><string>org.xrack.local.{id}</string>
<key>CFBundleExecutable</key><string>Game</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>MinimumOSVersion</key><string>18.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
</dict></plist>"#
        ),
    )?;
    if simulator {
        run(Command::new("codesign")
            .args(["--sign", "-", "--force"])
            .arg(&app))?;
    }
    Ok(())
}
