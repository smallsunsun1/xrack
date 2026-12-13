"""Compile a .xr file to Rust and expose it as a normal rules_rust library."""

load("@rules_rust//rust:defs.bzl", "rust_library", "rust_test")

_COMPILER = Label("//crates/xrack-compiler:xrackc")
_RUNTIME = Label("//crates/xrack-runtime:xrack_runtime")
_TESTING = Label("//crates/xrack-testing:xrack_testing")
_LIVE_RELOAD = Label("//crates/xrack-preview:xrack_preview_live")
_MOBILE_LIVE = Label("//crates/xrack-preview:xrack_preview_mobile")

def _rust_generated_source_impl(ctx):
    files = depset([ctx.file.src])
    return [
        DefaultInfo(files = files),
        OutputGroupInfo(rust_generated_srcs = files),
    ]

# gen_rust_project requests this output group without compiling the Rust crate.
rust_generated_source = rule(
    implementation = _rust_generated_source_impl,
    attrs = {"src": attr.label(allow_single_file = [".rs"], mandatory = True)},
)

def xr_ui_test(name, src, sources, assets = [], compiler = _COMPILER, size = "small", tags = []):
    """Compile a .xrtest scenario or UiTestCase and run it against Rust AOT."""
    compiler = native.package_relative_label(compiler)
    generated = name + ".rs"
    native.genrule(
        name = name + "_codegen",
        testonly = True,
        srcs = [src] + sources + assets,
        outs = [generated],
        tools = [compiler],
        cmd = '"$(execpath %s)" --emit ui-test-rust "$(location %s)" -o "$@"' % (compiler, src),
    )
    rust_test(
        name = name,
        size = size,
        srcs = [generated],
        crate_root = generated,
        edition = "2024",
        tags = tags + ["no-clippy"],
        deps = [_RUNTIME, _TESTING],
    )

def xr_ui_library(name, src, visibility = None, assets = [], sources = [], live_reload = False, compiler = _COMPILER, ui_sdk_imports = False, mobile_live = False, crate_name = None):
    """Generate a Rust UI library using the XRack compiler for the execution platform."""
    generated = name + ".rs"
    if live_reload and mobile_live:
        fail("Select either desktop or mobile live reload")
    live_host = [_MOBILE_LIVE] if mobile_live else ([_LIVE_RELOAD] if live_reload else [])
    compiler = native.package_relative_label(compiler)
    asset_args = "".join([" --asset \"$(location %s)\"" % asset for asset in assets])
    source_args = "".join([" --source \"$(location %s)\"" % file for file in sources])
    imports = "XRACK_IMPORT_PATH=crates " if ui_sdk_imports else ""
    native.genrule(
        name = name + "_codegen",
        srcs = [src] + assets + sources,
        outs = [generated],
        tools = [compiler],
        cmd = imports + '"$(execpath %s)" --emit %s --restrict-assets --restrict-sources%s%s -o "$@" "$(location %s)"' % (compiler, "rust-live" if live_host else "rust", asset_args, source_args, src),
    )
    rust_library(
        name = name,
        crate_name = crate_name or name.replace("-", "_"),
        srcs = [generated],
        crate_root = generated,
        edition = "2024",
        # The compiler tests verify the generated source. Lint the generator itself.
        tags = ["no-clippy"],
        deps = [_RUNTIME] + live_host,
        visibility = visibility,
    )
