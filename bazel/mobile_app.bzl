"""Package one XRack Rust application for Android and iOS."""

load("@rules_android//android:rules.bzl", "android_application", "android_binary")
load("@rules_apple//apple:ios.bzl", "ios_application")
load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_rust//rust:defs.bzl", "rust_shared_library", "rust_static_library")
load("//bazel:mobile_associations.bzl", "mobile_link_associations")
load("//bazel:mobile_capabilities.bzl", "ios_plist_fragment", "ios_usage_resources", "resolve_capabilities", _xml = "xml_escape")
load("//bazel:mobile_links.bzl", "mobile_link_library", "resolve_deep_links")
load("//bazel:xrack.bzl", "xr_ui_library")

_ANDROID_ACTIVITY = Label("//platforms/android:native_host")
_ANDROID_BUNDLE_CONFIG = Label("//platforms/android:BundleConfig.pb.json")
_ANDROID_MANIFEST = Label("//bazel:mobile/AndroidManifest.xml.in")
_PACKAGE_CHECKER = Label("//examples/android:check_android_package")
_BUNDLETOOL = Label("@rules_android//tools/android:bundletool")
_IOS_INFO_PLIST = Label("//bazel:mobile/Info.plist.in")
_IOS_SIM_KEYCHAIN = Label("//bazel:mobile/SimulatorKeychain.entitlements")
_IOS_SCENE_PLIST = Label("//platforms/ios:host/SceneInfo.plist")
_IOS_START = Label("//platforms/ios:host/start.c")
_PLATFORM = Label("//crates/xrack-platform-winit:xrack_platform_winit")
_MOBILE_PREVIEW = Label("//crates/xrack-preview:xrack_preview_mobile")
_LIVE_BUNDLE = Label("//bazel:mobile_live_bundle")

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
        app_icon_background = None,
        ios_development_region = None,
        mobile_live = False,
        native_mlir = False,
        capabilities = {},
        deep_links = {},
        link_associations = {}):
    """Declare android_<name>, android_<name>_bundle, ios_<name> and ios_<name>_device_binary.

    Set native_mlir for a Rust host that links the actor compiler without
    enabling the development live-reload service.
    The Rust crate root calls xrack_platform_winit::mobile_main!. A custom Android
    manifest can use ${xrackNativeLibrary} for android.app.lib_name. The native-rule
    options accept app-specific inputs such as Android signing keys and the iOS
    provisioning profile, entitlements and app icons.
    Pass ios_keychain = True to give a simulator app its own Keychain
    access group. App-provided signing inputs take precedence.
    For a generated Android manifest, android_locale_config names the locale
    configuration resource included in android_resources (for example "@xml/locales").
    Add permissions by name with android_permissions when using the generated manifest.
    capabilities maps mobile services to usage descriptions or boolean opt-ins.
    deep_links maps Rust enum variants to URL patterns such as
    {"Order": "dev.example.shop://orders/{id}"}. This supplies the app_links crate.
    For HTTPS routes, link_associations accepts android_sha256 fingerprints and
    ios_app_id_prefix to produce the <name>_link_associations website files.
    Localized descriptions must include a fallback in ios_development_region.
    ios_development_region sets the generated Info.plist's fallback language (default en).
    app_icon accepts a PNG or SVG foreground. The solid background defaults to white.
    Build android_<name>_universal_check with --config=android-universal to verify
    both the packaged native libraries and their page alignment.
    A custom Android manifest must reference @mipmap/xrack_launcher. An explicit
    ios_options["app_icons"] takes precedence over the shared artwork on iOS.
    """
    android_target = "android_" + name
    if mobile_live:
        if android_manifest != None or not android_application_id.endswith(".live") or not ios_bundle_id.endswith(".live"):
            fail("Mobile live builds require separate .live app IDs and a generated manifest")
        deps = deps + [_MOBILE_PREVIEW]
    android_native = android_target + "_native"
    android_library = android_native.replace("-", "_").replace(".", "_")
    ios_target = "ios_" + name
    ios_core = ios_target + "_core"
    android_constraints = [Label("@platforms//os:android")] + target_compatible_with
    ios_constraints = [Label("@platforms//os:ios")] + target_compatible_with
    if mobile_live:
        ios_constraints = ios_constraints + [Label("@apple_support//constraints:simulator")]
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

    region = "en" if ios_development_region == None else ios_development_region.strip()
    if not region:
        fail("ios_development_region must be a nonempty language identifier")
    services = resolve_capabilities(capabilities, region, android_permissions)
    links = resolve_deep_links(deep_links, ios_bundle_id, mobile_live)
    if links.routes:
        if android_manifest != None:
            fail("deep_links requires the generated Android manifest")
        mobile_link_library(name + "_links", links.routes)
        deps = deps + [":" + name + "_links"]
    if link_associations != {}:
        mobile_link_associations(name + "_link_associations", links.routes, android_application_id, ios_bundle_id, link_associations)
    if links.entitlements and "entitlements" not in apple:
        # Preserve the simulator keychain configuration if requested.
        entitlements = ios_plist_fragment(ios_target + "_domains", links.entitlements)
        apple["entitlements"] = select({
            Label("@apple_support//constraints:device"): entitlements,
            "//conditions:default": _IOS_SIM_KEYCHAIN if ios_keychain else None,
        })
    if android_manifest == None:
        android_manifest = android_target + "_AndroidManifest.xml"
        locale_attribute = ""
        if android_locale_config:
            locale_attribute = " android:localeConfig=\"%s\"" % _xml(android_locale_config)
        manifest_metadata = dict(metadata)
        manifest_metadata.update({
            "@XRACK_DEBUGGABLE@": ' android:debuggable="true"' if mobile_live else "",
            "@XRACK_ICON@": ' android:icon="@mipmap/xrack_launcher"' if app_icon else "",
            "@XRACK_LOCALE_CONFIG@": locale_attribute,
            "@XRACK_PACKAGE@": _xml(android_application_id),
            "@XRACK_NATIVE_LIBRARY@": _xml(android_library),
            "@XRACK_PERMISSIONS@": services.permissions,
            "@XRACK_RECEIVERS@": services.receiver,
            "@XRACK_LINK_FILTERS@": links.android,
        })
        _expand_metadata(
            name = android_target + "_manifest",
            out = android_manifest,
            template = _ANDROID_MANIFEST,
            substitutions = manifest_metadata,
        )
    elif android_locale_config:
        fail("Set android:localeConfig in the supplied android_manifest")
    elif services.permissions:
        fail("Use the generated Android manifest for capabilities and android_permissions, or declare permissions in the custom manifest")
    if services.localized:
        apple["resources"] = apple.get("resources", []) + ios_usage_resources(ios_target, services.localized)
    if not ios_infoplists:
        info_plist = ios_target + "_Info.plist"
        _expand_metadata(
            name = ios_target + "_info_plist",
            out = info_plist,
            template = _IOS_INFO_PLIST,
            substitutions = metadata | {
                "@XRACK_DEVELOPMENT_REGION@": _xml(region),
                "@XRACK_USAGE@": services.usage + links.plist,
                "@XRACK_LAUNCH_SCREEN@": "" if apple.get("launch_storyboard") else "<key>UILaunchScreen</key><dict/>",
            },
        )
        ios_infoplists = [info_plist]
    elif ios_development_region != None:
        fail("Set CFBundleDevelopmentRegion in the supplied ios_infoplists")
    elif services.usage or links.plist:
        ios_infoplists = ios_infoplists + [ios_plist_fragment(ios_target + "_metadata", services.usage + links.plist)]

    rust_shared_library(
        name = android_native,
        crate_features = ["xrack-mobile-live"] if mobile_live else [],
        rustc_flags = ["-Clink-arg=-lc++_static", "-Clink-arg=-lc++abi"] if mobile_live or native_mlir else [],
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

    if not mobile_live:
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
        apk_file = ":" + android_target + ".apk"
        bundle_file = ":" + android_target + "_bundle_unsigned.aab"
        native.genrule(
            name = android_target + "_universal_check",
            srcs = [apk_file, bundle_file],
            outs = [android_target + "_universal_check.txt"],
            cmd = '"$(execpath %s)" --bundletool "$(execpath %s)" ' % (_PACKAGE_CHECKER, _BUNDLETOOL) +
                  '--universal-runtime "lib%s.so" ' % android_library +
                  '"$(execpath %s)" "$(execpath %s)" > "$@"' % (apk_file, bundle_file),
            tags = ["manual"],
            target_compatible_with = android_constraints,
            tools = [_PACKAGE_CHECKER, _BUNDLETOOL],
            visibility = visibility,
        )

    rust_static_library(
        name = ios_core,
        crate_features = ["xrack-mobile-live"] if mobile_live else [],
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

    if not mobile_live:
        # Check the device entry point and its native dependencies without signing
        # or attempting to install a simulator binary on a phone.
        cc_binary(
            name = ios_target + "_device_binary",
            linkopts = apple.get("linkopts", []),
            tags = ["manual"],
            target_compatible_with = [
                Label("@apple_support//constraints:device"),
                Label("@platforms//cpu:arm64"),
            ] + ios_constraints,
            visibility = visibility,
            deps = [":" + ios_target + "_start"],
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

def xr_mobile_live_application(name, src, ui, android_application_id, ios_bundle_id, display_name, compiler = Label("//crates/xrack-compiler:xrackc"), sources = [], assets = [], ui_crate = "app_ui", deps = [], **options):
    """A separately identified development host and a fast, UI-only bundle target."""
    compiler = native.package_relative_label(compiler)
    xr_ui_library(
        name = name + "_ui",
        src = ui,
        compiler = compiler,
        sources = sources,
        assets = assets,
        mobile_live = True,
        crate_name = ui_crate,
    )
    native.genrule(
        name = name + "_bundle",
        outs = [name + "_bundle.tar"],
        srcs = [ui] + sources + assets,
        tools = [compiler, _LIVE_BUNDLE],
        tags = ["manual"],
        cmd = '"$(execpath %s)" --compiler "$(execpath %s)" --ui "$(location %s)" --out "$@"' % (_LIVE_BUNDLE, compiler, ui) +
              "".join([' --source "$(location %s)"' % item for item in sources]) +
              "".join([' --asset "$(location %s)"' % item for item in assets]),
    )
    xr_mobile_application(
        name = name,
        src = src,
        display_name = display_name + " Live",
        android_application_id = android_application_id + ".live",
        ios_bundle_id = ios_bundle_id + ".live",
        mobile_live = True,
        deps = deps + [":" + name + "_ui"],
        **options
    )
