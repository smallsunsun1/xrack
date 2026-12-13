"""Compile a .xr file to Rust and expose it as a normal rules_rust library."""

load("@bazel_skylib//lib:shell.bzl", "shell")
load("@rules_rust//rust:defs.bzl", "rust_library", "rust_test")

# Selected by bazel build --config=ui-sources. Only tag generation actions.
_CODEGEN_TAGS = ["xrack-ui-codegen"]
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
        tags = _CODEGEN_TAGS,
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

def xr_ui_library(name, src, visibility = None, assets = [], sources = [], live_reload = False, compiler = _COMPILER, ui_sdk_imports = False, mobile_live = False, crate_name = None, mesh_assets = [], component = None):
    """Generate a Rust UI library using the XRack compiler for the execution platform."""
    generated = name + ".rs"
    if live_reload and mobile_live:
        fail("Select either desktop or mobile live reload")
    live_host = [_MOBILE_LIVE] if mobile_live else ([_LIVE_RELOAD] if live_reload else [])
    if live_host and (mesh_assets or component != None):
        fail("mesh_assets and component require an AOT UI library")
    compiler = native.package_relative_label(compiler)
    all_assets = assets + mesh_assets
    asset_args = "".join([" --asset \"$(location %s)\"" % asset for asset in all_assets])
    source_args = "".join([" --source \"$(location %s)\"" % file for file in sources])
    imports = "XRACK_IMPORT_PATH=crates " if ui_sdk_imports else ""

    # Keep large resources out of the Rust source. The companion is consumed by
    # include_bytes! in the same package and never needed in runtime runfiles.
    packed = [generated + ".bin"] if all_assets and not live_host else []
    manifest = [generated + ".meshes.json"] if mesh_assets else []
    pack_arg = " --rust-asset-pack" if packed else ""
    if mesh_assets:
        pack_arg += " --split-meshes"
    if component != None:
        pack_arg += " --rust-component " + shell.quote(component)
    native.genrule(
        name = name + "_codegen",
        tags = _CODEGEN_TAGS,
        srcs = [src] + all_assets + sources,
        outs = [generated] + packed + manifest,
        tools = [compiler],
        cmd = imports + '"$(execpath %s)" --emit %s%s --restrict-assets --restrict-sources%s%s -o "$(location :%s)" "$(location %s)"' % (compiler, "rust-live" if live_host else "rust", pack_arg, asset_args, source_args, generated, src),
    )

    ui_flags = select({
        Label("//bazel:fast_ui_enabled"): ["-Copt-level=0"],
        "//conditions:default": [],
    })
    mesh_deps = []
    if mesh_assets:
        # Only the sorted requests and the mesh inputs enter this action.
        # Unchanged manifest contents let Bazel skip import and rustc entirely.
        library = name + "_meshes"
        mesh_src = library + ".rs"
        mesh_args = "".join([" --asset \"$(location %s)\"" % asset for asset in mesh_assets])
        native.genrule(
            name = library + "_codegen",
            tags = _CODEGEN_TAGS,
            srcs = manifest + mesh_assets,
            outs = [mesh_src, mesh_src + ".bin"],
            tools = [compiler],
            cmd = '"$(execpath %s)" --emit rust-meshes --restrict-assets%s -o "$(location :%s)" "$(location :%s)"' % (compiler, mesh_args, mesh_src, manifest[0]),
        )
        rust_library(
            name = library,
            srcs = [mesh_src],
            compile_data = [mesh_src + ".bin"],
            crate_root = mesh_src,
            edition = "2024",
            rustc_flags = ui_flags,
            tags = ["no-clippy"],
            deps = [_RUNTIME],
        )
        mesh_deps = [":" + library]

    # A mobile Live app builds its wrapper in a cross-compiled configuration.
    # Also materialize the host copy named by rust-project.json on editor sync.
    source = generated
    if mobile_live:
        rust_generated_source(
            name = name + "_rust_src",
            src = generated,
        )
        source = ":" + name + "_rust_src"
    rust_library(
        name = name,
        crate_name = crate_name or name.replace("-", "_"),
        srcs = [source],
        compile_data = packed,
        crate_root = generated,
        rustc_flags = ui_flags,
        aliases = {dep: "xrack_mesh_library" for dep in mesh_deps},
        edition = "2024",
        # The compiler tests verify the generated source. Lint the generator itself.
        tags = ["no-clippy"],
        deps = [_RUNTIME] + live_host + mesh_deps,
        visibility = visibility,
    )
