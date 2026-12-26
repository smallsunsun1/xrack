"""Use the desktop allocator for Rust and native code in Bazel tools and their tests."""

load("@rules_cc//cc/common:cc_info.bzl", "CcInfo")
load("@rules_rust//rust:defs.bzl", "rust_binary", "rust_test")

def _windows(items):
    return select({
        "@platforms//os:windows": items,
        "//conditions:default": [],
    })

def mimalloc_binary(name, deps = [], rustc_flags = [], **kwargs):
    """Link the native CRT override and opt into its Rust allocator on Windows."""
    rust_binary(
        name = name,
        deps = deps + _windows(["//bazel/allocator:windows_allocator"]),
        rustc_flags = rustc_flags + _windows(["--cfg=xrack_windows_allocator"]),
        malloc = "@mimalloc",
        **kwargs
    )

def _windows_allocator_impl(ctx):
    # The Windows test runner launches the executable through its runfiles path.
    # The DLLs beside the original executable in bazel-bin are not siblings there.
    siblings = {}
    for linker_input in ctx.attr.allocator[CcInfo].linking_context.linker_inputs.to_list():
        for library in linker_input.libraries:
            dll = library.dynamic_library
            if dll and dll.extension == "dll":
                siblings[ctx.label.package + "/" + dll.basename] = dll
    if not siblings:
        fail("Windows mimalloc did not supply any runtime DLLs")
    return [DefaultInfo(runfiles = ctx.runfiles(symlinks = siblings))]

_windows_allocator = rule(
    implementation = _windows_allocator_impl,
    attrs = {"allocator": attr.label(mandatory = True, providers = [CcInfo])},
)

def mimalloc_test(name, data = [], deps = [], rustc_flags = [], **kwargs):
    """Run a Rust test with the same mimalloc provider as the desktop binaries."""
    runtime = name + "_windows_allocator"
    _windows_allocator(
        name = runtime,
        allocator = "@mimalloc",
        tags = ["manual"],
        target_compatible_with = ["@platforms//os:windows"],
        testonly = True,
        visibility = ["//visibility:private"],
    )
    rust_test(
        name = name,
        data = data + _windows([":" + runtime]),
        # Tests of a binary inherit its dependencies. Standalone tests must opt in here.
        deps = deps if "crate" in kwargs else deps + _windows(["//bazel/allocator:windows_allocator"]),
        rustc_flags = rustc_flags + _windows(["--cfg=xrack_windows_allocator"]),
        malloc = "@mimalloc",
        **kwargs
    )
