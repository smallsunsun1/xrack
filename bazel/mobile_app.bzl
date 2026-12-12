"""Package one XRack Rust application for Android and iOS."""

load("@rules_android//android:rules.bzl", "android_application", "android_binary")
load("@rules_apple//apple:ios.bzl", "ios_application")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_rust//rust:defs.bzl", "rust_shared_library", "rust_static_library")

_ANDROID_ACTIVITY = Label("//crates/xrack-platform-winit/android:activity")
_ANDROID_BUNDLE_CONFIG = Label("//crates/xrack-platform-winit/android:BundleConfig.pb.json")
_ANDROID_MANIFEST = Label("//bazel:mobile/AndroidManifest.xml.in")
_IOS_INFO_PLIST = Label("//bazel:mobile/Info.plist.in")
_IOS_SIM_KEYCHAIN = Label("//bazel:mobile/SimulatorKeychain.entitlements")
_IOS_SCENE_PLIST = Label("//crates/xrack-platform-winit:ios/SceneInfo.plist")
_IOS_START = Label("//crates/xrack-platform-winit:ios/start.c")
_PLATFORM = Label("//crates/xrack-platform-winit:xrack_platform_winit")

XRACK_IOS_LINKOPTS = [
    "-framework UIKit",
    "-framework WebKit",
    "-framework UniformTypeIdentifiers",
    "-framework Foundation",
    "-framework CoreFoundation",
    "-framework CoreGraphics",
    "-framework CoreText",
    "-framework EventKit",
    "-framework EventKitUI",
    "-framework ImageIO",
    "-framework Metal",
    "-framework Network",
    "-framework Photos",
    "-framework PhotosUI",
    "-framework QuartzCore",
    "-framework QuickLook",
    "-liconv",
    "-lobjc",
]

def _expand_metadata_impl(ctx):
    ctx.actions.expand_template(
        template = ctx.file.template,
        output = ctx.outputs.out,
        substitutions = ctx.attr.substitutions,
    )

_expand_metadata = rule(
    implementation = _expand_metadata_impl,
    attrs = {
        "out": attr.output(mandatory = True),
        "substitutions": attr.string_dict(mandatory = True),
        "template": attr.label(allow_single_file = True, mandatory = True),
    },
)

def _xml(value):
    return value.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;").replace("'", "&apos;")

def _manifest_values(options, application_id, library):
    values = dict(options.pop("manifest_values", {}))
    values.update({
        "applicationId": application_id,
        "xrackNativeLibrary": library,
    })
    return values

def _app_icon_impl(ctx):
    ios = ctx.attr.platform == "ios"
    base = ctx.label.name + "/"
    background = ctx.attr.background
    if len(background) != 7 or background[0] != "#" or not all([c in "0123456789abcdefABCDEF" for c in background[1:].elems()]):
        fail("app_icon_background must be #RRGGBB")

    if ios:
        root = base + "Assets.xcassets/AppIcon.appiconset/"
        image = ctx.actions.declare_file(root + "Icon.png")
        metadata = ctx.actions.declare_file(root + "Contents.json")
        ctx.actions.write(metadata, json.encode({
            "images": [{
                "filename": "Icon.png",
                "idiom": "universal",
                "platform": "ios",
                "size": "1024x1024",
            }],
            "info": {"author": "xrack", "version": 1},
        }))
        files = [image, metadata]
    else:
        root = base + "res/"
        image = ctx.actions.declare_file(root + "drawable-xxxhdpi/xrack_launcher_foreground.png")
        color = ctx.actions.declare_file(root + "values/xrack_launcher.xml")
        icon = ctx.actions.declare_file(root + "mipmap-anydpi-v26/xrack_launcher.xml")
        ctx.actions.write(color, '<resources><color name="xrack_launcher_background">%s</color></resources>\n' % background)
        ctx.actions.write(icon, """<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/xrack_launcher_background" />
    <foreground android:drawable="@drawable/xrack_launcher_foreground" />
</adaptive-icon>
""")
        files = [image, color, icon]

    args = ctx.actions.args()
    args.add("--source", ctx.file.src)
    args.add("--output", image)
    args.add("--platform", ctx.attr.platform)
    args.add("--background", background)
    ctx.actions.run(
        executable = ctx.executable._tool,
        arguments = [args],
        inputs = [ctx.file.src],
        outputs = [image],
        mnemonic = "XRackAppIcon",
        progress_message = "Preparing app icon for %{label}",
    )
    return [DefaultInfo(files = depset(files))]

_app_icon = rule(
    implementation = _app_icon_impl,
    attrs = {
        "background": attr.string(mandatory = True),
        "platform": attr.string(mandatory = True, values = ["android", "ios"]),
        "src": attr.label(mandatory = True, allow_single_file = [".png", ".svg"]),
        "_tool": attr.label(default = Label("//bazel:mobile_icon"), executable = True, cfg = "exec"),
    },
)

def xr_mobile_application(
        name,
        src,
        display_name,
        android_application_id,
        ios_bundle_id,
        deps = [],
        srcs = [],
        compile_data = [],
        version = "0.1.0",
        build_number = 1,
        android_manifest = None,
        android_resources = [],
        android_apk_options = {},
        android_bundle_options = {},
        ios_infoplists = [],
        ios_options = {},
        ios_keychain = False,
        target_compatible_with = [],
        visibility = None,
        android_locale_config = None,
        android_permissions = [],
        app_icon = None,
        app_icon_background = None):
    """Declare android_<name>, android_<name>_bundle and ios_<name>.

    The Rust crate root calls xrack_platform_winit::mobile_main!. A custom Android
    manifest can use ${xrackNativeLibrary} for android.app.lib_name. The native-rule
    options accept app-specific inputs such as Android signing keys and the iOS
    provisioning profile, entitlements and app icons.
    Pass ios_keychain = True to give a simulator app its own Keychain
    access group. App-provided signing inputs take precedence.
    For a generated Android manifest, android_locale_config names the locale
    configuration resource included in android_resources (for example "@xml/locales").
    Add permissions by name with android_permissions when using the generated manifest.
    app_icon accepts a PNG or SVG foreground. The solid background defaults to white.
    A custom Android manifest must reference @mipmap/xrack_launcher. An explicit
    ios_options["app_icons"] takes precedence over the shared artwork on iOS.
    """
    android_target = "android_" + name
    android_native = android_target + "_native"
    android_library = android_native.replace("-", "_").replace(".", "_")
    ios_target = "ios_" + name
    ios_core = ios_target + "_core"
    android_constraints = [Label("@platforms//os:android")] + target_compatible_with
    ios_constraints = [Label("@platforms//os:ios")] + target_compatible_with
    metadata = {
        "@XRACK_APP_NAME@": _xml(display_name),
        "@XRACK_BUILD_NUMBER@": str(build_number),
        "@XRACK_VERSION@": _xml(version),
    }

    apple = dict(ios_options)
    if app_icon:
        background = app_icon_background if app_icon_background != None else "#ffffff"
        _app_icon(
            name = android_target + "_icon",
            src = app_icon,
            background = background,
            platform = "android",
        )
        android_resources = android_resources + [":" + android_target + "_icon"]
        if "app_icons" not in apple:
            _app_icon(
                name = ios_target + "_icon",
                src = app_icon,
                background = background,
                platform = "ios",
            )
            apple["app_icons"] = [":" + ios_target + "_icon"]
    elif app_icon_background != None:
        fail("app_icon_background requires app_icon")

    if android_manifest == None:
        android_manifest = android_target + "_AndroidManifest.xml"
        locale_attribute = ""
        if android_locale_config:
            locale_attribute = " android:localeConfig=\"%s\"" % _xml(android_locale_config)
        permissions = "".join([
            "\n    <uses-permission android:name=\"%s\" />" % _xml(permission)
            for permission in android_permissions
        ])
        manifest_metadata = dict(metadata)
        manifest_metadata.update({
            "@XRACK_ICON@": ' android:icon="@mipmap/xrack_launcher"' if app_icon else "",
            "@XRACK_LOCALE_CONFIG@": locale_attribute,
            "@XRACK_PACKAGE@": _xml(android_application_id),
            "@XRACK_NATIVE_LIBRARY@": _xml(android_library),
            "@XRACK_PERMISSIONS@": permissions,
        })
        _expand_metadata(
            name = android_target + "_manifest",
            out = android_manifest,
            template = _ANDROID_MANIFEST,
            substitutions = manifest_metadata,
        )
    elif android_locale_config:
        fail("Set android:localeConfig in the supplied android_manifest")
    elif android_permissions:
        fail("Declare <uses-permission> in the supplied android_manifest")
    if not ios_infoplists:
        info_plist = ios_target + "_Info.plist"
        _expand_metadata(
            name = ios_target + "_info_plist",
            out = info_plist,
            template = _IOS_INFO_PLIST,
            substitutions = metadata,
        )
        ios_infoplists = [info_plist]

    rust_shared_library(
        name = android_native,
        crate_name = android_library,
        srcs = [src] + srcs,
        crate_root = src,
        compile_data = compile_data,
        edition = "2024",
        target_compatible_with = android_constraints,
        deps = [_PLATFORM] + deps,
    )

    apk = dict(android_apk_options)
    apk_values = _manifest_values(apk, android_application_id, android_library)
    android_binary(
        name = android_target,
        manifest = android_manifest,
        manifest_values = apk_values,
        resource_files = android_resources,
        tags = ["manual"],
        target_compatible_with = android_constraints,
        visibility = visibility,
        deps = [":" + android_native, _ANDROID_ACTIVITY],
        **apk
    )

    bundle = dict(android_bundle_options)
    bundle_values = _manifest_values(bundle, android_application_id, android_library)
    bundle["bundle_config_file"] = bundle.get("bundle_config_file") or _ANDROID_BUNDLE_CONFIG
    android_application(
        name = android_target + "_bundle",
        manifest = android_manifest,
        manifest_values = bundle_values,
        resource_files = android_resources,
        tags = ["manual"],
        target_compatible_with = android_constraints,
        visibility = visibility,
        deps = [":" + android_native, _ANDROID_ACTIVITY],
        **bundle
    )

    rust_static_library(
        name = ios_core,
        srcs = [src] + srcs,
        crate_root = src,
        compile_data = compile_data,
        edition = "2024",
        target_compatible_with = ios_constraints,
        deps = [_PLATFORM] + deps,
    )
    cc_library(
        name = ios_target + "_start",
        srcs = [_IOS_START],
        linkopts = XRACK_IOS_LINKOPTS,
        target_compatible_with = ios_constraints,
        deps = [":" + ios_core],
    )

    apple.setdefault("bundle_name", display_name)
    apple.setdefault("families", ["iphone", "ipad"])
    apple.setdefault("minimum_os_version", "18.2")
    if ios_keychain and "entitlements" not in apple and "provisioning_profile" not in apple:
        apple["entitlements"] = _IOS_SIM_KEYCHAIN
    ios_application(
        name = ios_target,
        bundle_id = ios_bundle_id,
        infoplists = ios_infoplists + [_IOS_SCENE_PLIST],
        tags = ["manual"],
        target_compatible_with = target_compatible_with,
        visibility = visibility,
        deps = [":" + ios_target + "_start"],
        **apple
    )
