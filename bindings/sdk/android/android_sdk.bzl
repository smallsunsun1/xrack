"""Prepare the Android runtime for distribution and assemble the universal AAR."""

load("@rules_cc//cc:find_cc_toolchain.bzl", "find_cc_toolchain", "use_cc_toolchain")

def _android_sdk_library_impl(ctx):
    source = ctx.file.runtime
    if ctx.var["COMPILATION_MODE"] != "opt":
        return [DefaultInfo(files = depset([source]))]

    # Keep the original shared library for symbolication. The consuming app may
    # not have an NDK installed, so strip the copy before publishing the AAR.
    cc = find_cc_toolchain(ctx)
    library = ctx.actions.declare_file(ctx.label.name + "/" + source.basename)
    ctx.actions.run(
        executable = cc.strip_executable,
        arguments = ["--strip-unneeded", "-o", library.path, source.path],
        inputs = depset([source], transitive = [cc.all_files]),
        outputs = [library],
        mnemonic = "XRackStripAndroidRuntime",
        progress_message = "Stripping the XRack Android SDK runtime for %{label}",
    )
    return [DefaultInfo(files = depset([library]))]

android_sdk_library = rule(
    implementation = _android_sdk_library_impl,
    attrs = {
        "runtime": attr.label(allow_single_file = [".so"], mandatory = True),
    },
    toolchains = use_cc_toolchain(),
)

_PLATFORM = "//command_line_option:platforms"
_ANDROID_PLATFORMS = str(Label("@rules_android//flags:android_platforms"))
_ABI_PLATFORMS = {
    "arm64-v8a": Label("//bazel:arm64-v8a"),
    "x86_64": Label("//bazel:x86_64"),
}

def _abi_split(_settings, _attr):
    return {
        abi: {_PLATFORM: [str(platform)], _ANDROID_PLATFORMS: [str(platform)]}
        for abi, platform in _ABI_PLATFORMS.items()
    }

_abis = transition(
    implementation = _abi_split,
    inputs = [],
    outputs = [_PLATFORM, _ANDROID_PLATFORMS],
)

def _android_universal_aar_impl(ctx):
    libraries = []
    for abi, target in sorted(ctx.split_attr.runtime.items()):
        files = target[DefaultInfo].files.to_list()
        if len(files) != 1:
            fail("Expected one XRack runtime shared library for {}".format(abi))
        libraries.append(files[0])

    args = ctx.actions.args()
    args.add("aar")
    args.add("--host", ctx.file.host)
    args.add_all(libraries, before_each = "--library")
    args.add("--out", ctx.outputs.out)
    ctx.actions.run(
        executable = ctx.attr.packager[DefaultInfo].files_to_run,
        arguments = [args],
        inputs = [ctx.file.host] + libraries,
        outputs = [ctx.outputs.out],
        mnemonic = "XRackAndroidAar",
        progress_message = "Assembling the XRack Android AAR for arm64-v8a and x86_64",
    )
    return [DefaultInfo(files = depset([ctx.outputs.out]))]

android_universal_aar = rule(
    implementation = _android_universal_aar_impl,
    attrs = {
        "host": attr.label(allow_single_file = [".aar"], mandatory = True),
        "out": attr.output(mandatory = True),
        "packager": attr.label(cfg = "exec", executable = True, mandatory = True),
        "runtime": attr.label(cfg = _abis, mandatory = True),
        "_allowlist_function_transition": attr.label(
            default = "@bazel_tools//tools/allowlists/function_transition_allowlist",
        ),
    },
)
