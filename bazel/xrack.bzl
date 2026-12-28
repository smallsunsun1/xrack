"""Compile a .xr file to Rust and expose it as a normal rules_rust library."""

load("@bazel_skylib//lib:shell.bzl", "shell")
load("@rules_rust//rust:defs.bzl", "rust_library", "rust_test")

# Selected by bazel build --config=ui-sources. Only tag generation actions.
_CODEGEN_TAGS = ["xrack-ui-codegen"]
_COMPILER = Label("//crates/xrack-compiler:xrackc")
_GENERATOR = Label("//crates/xrack-compiler:xrack_codegen_driver")
_RUNTIME = Label("//crates/xrack-runtime:xrack_runtime")
_NATIVE_ASSETS = Label("//crates/xrack-assets:xrack_assets")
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

def _modular_codegen_impl(ctx):
    args = ctx.actions.args()
    args.add_all(["--emit", "rust", "--restrict-assets", "--restrict-sources"])
    args.add("--rust-component", ctx.attr.component)
    args.add("--aot-crate", ctx.attr.crate_name)
    if ctx.attr.asset_runfile:
        args.add("--rust-external-assets")
        args.add("--asset-runfile", ctx.attr.asset_runfile)
        args.add_all(ctx.attr.file_shards, before_each = "--file-shard")
        if ctx.attr.file_shards:
            args.add("--split-asset-plans")
        if ctx.attr.split_meshes:
            args.add("--split-meshes")
        if ctx.attr.mesh_shards:
            args.add("--mesh-shards")
    elif ctx.files.assets:
        args.add("--rust-asset-pack")
    if ctx.attr.values:
        args.add("--aot-values")
    if ctx.attr.runtime_values:
        args.add("--aot-runtime-values")
    if ctx.attr.panel_shards:
        args.add("--aot-panel-shards", str(ctx.attr.panel_shards))
    else:
        args.add_all(ctx.attr.panels, before_each = "--aot-panel")
    for target, descriptor in ctx.attr.units.items():
        files = target.files.to_list()
        if len(files) != 1 or files[0] not in ctx.files.sources:
            fail("AOT unit file must appear in sources: %s" % target.label)
        args.add("--aot-unit", descriptor + "=" + files[0].path)
    args.add_all(ctx.files.assets, before_each = "--asset")
    args.add_all(ctx.files.sources, before_each = "--source")
    args.add("-o", ctx.outputs.outs[0])
    args.add(ctx.file.src)
    requirements = {}
    if ctx.attr.worker:
        args.use_param_file("@%s", use_always = True)
        args.set_param_file_format("multiline")
        requirements = {"supports-workers": "1", "requires-worker-protocol": "json"}
    ctx.actions.run(
        executable = ctx.executable.compiler,
        arguments = [args],
        inputs = [ctx.file.src] + ctx.files.assets + ctx.files.sources,
        outputs = ctx.outputs.outs,
        mnemonic = "XrackCodegen",
        progress_message = "Generating XRack AOT %{label}",
        env = {"XRACK_IMPORT_PATH": "crates"} if ctx.attr.sdk else {},
        execution_requirements = requirements,
    )

_modular_codegen = rule(
    implementation = _modular_codegen_impl,
    attrs = {
        "src": attr.label(allow_single_file = True, mandatory = True),
        "compiler": attr.label(executable = True, cfg = "exec", mandatory = True),
        "sources": attr.label_list(allow_files = True),
        "assets": attr.label_list(allow_files = True),
        "asset_runfile": attr.string(),
        "file_shards": attr.string_list(),
        "split_meshes": attr.bool(),
        "mesh_shards": attr.bool(),
        "units": attr.label_keyed_string_dict(allow_files = True),
        "panels": attr.string_list(),
        "panel_shards": attr.int(),
        "values": attr.bool(),
        "runtime_values": attr.bool(),
        "worker": attr.bool(),
        "sdk": attr.bool(),
        "component": attr.string(mandatory = True),
        "crate_name": attr.string(mandatory = True),
        "outs": attr.output_list(mandatory = True),
    },
)

def _panel_names(count):
    if count < 1 or count > 256:
        fail("Use 1 to 256 automatic panel shards")
    return ["panel_%d" % i for i in range(count)]

def xr_aot_mount_deps(name, panel_shards):
    """Direct deps for a binary compiling its generated _mounts.rs at the entry point."""
    return [_RUNTIME, ":" + name + "_shared"] + [
        ":" + name + "_" + key
        for key in _panel_names(panel_shards)
    ]

def _asset_names(files, suffix):
    names = []
    seen = {}
    for source in files:
        leaf = native.package_relative_label(source).name.split("/")[-1]
        if not leaf.lower().endswith(suffix) or leaf.lower() in seen:
            fail("Standalone assets need unique %s base names: %s" % (suffix, leaf))
        seen[leaf.lower()] = True
        names.append(leaf)
    return names

def _import_plan(generated, key):
    return generated + ".import." + key + ".json"

def _asset_packs(name, compiler, manifest, meshes, shards, textures):
    """Isolate changes to a standalone GLB or PNG from the UI action."""
    outputs = []
    jobs = []
    if meshes and not shards:
        # A glTF with external buffers and textures still needs its whole
        # declared closure. Separate PNG requests must not invalidate it.
        group = _import_plan(name + ".rs", "meshes") if textures else manifest
        jobs.append(("meshes", meshes, group, False))
    if shards:
        for src, leaf in zip(meshes, _asset_names(meshes, ".glb")):
            jobs.append(("mesh." + leaf, [src], _import_plan(name + ".rs", leaf), True))
    for src, leaf in zip(textures, _asset_names(textures, ".png")):
        jobs.append(("texture." + leaf, [src], _import_plan(name + ".rs", leaf), True))
    for key, inputs, plan, separate in jobs:
        out = name + "." + key + ".xra"
        args = "".join([' --asset "$(location %s)"' % item for item in inputs])
        if separate:
            args += " --mesh-shards"
        native.genrule(
            name = name + "_cook_" + key,
            tags = _CODEGEN_TAGS,
            srcs = [plan] + inputs,
            outs = [out],
            tools = [compiler],
            cmd = '"$(execpath %s)" --emit rust-meshes --rust-external-assets --restrict-assets%s -o "$@" "$(location :%s)"' % (compiler, args, plan),
        )
        outputs.append(out)
    return outputs

def xr_ui_library(name, src, visibility = None, assets = [], sources = [], live_reload = False, compiler = _GENERATOR, ui_sdk_imports = False, mobile_live = False, crate_name = None, mesh_assets = [], component = None, components = [], aot_units = None, aot_values = False, aot_panels = [], aot_panel_shards = 0, external_assets = False, mesh_shards = False, texture_assets = [], aot_runtime_values = False):
    """Generate a Rust UI library using the XRack compiler for the execution platform.

    aot_units maps each private crate suffix to (source or source list, direct
    dependencies). Sources must also appear in sources. Record-only modules
    belong to the shared crate. Pin outputs here during Bazel analysis.
    With aot_values, only the binary should depend on the _values crate.
    The launcher installs either linked constants or the matching runfile.
    aot_panels moves implementation dependencies into the _mounts target.
    Call its install function once before installing the value table.
    aot_panel_shards lets the compiler assign components to a fixed number
    of panel crates without enumerating modules or edges in BUILD files.

    external_assets installs cooked art as <name>_assets runtime data.
    With mesh_shards each standalone GLB in mesh_assets gets an independent
    cook action. Leave it off for meshes with shared file dependencies.
    texture_assets accepts standalone 3D PNGs for the same treatment.
    List images also used by 2D controls in assets.
    aot_runtime_values stores modular AOT literals in a separate runtime
    archive. The program loads it automatically before the first read.
    """
    generated = name + ".rs"
    if live_reload and mobile_live:
        fail("Select either desktop or mobile live reload")
    live_host = [_MOBILE_LIVE] if mobile_live else ([_LIVE_RELOAD] if live_reload else [])
    if component != None and components:
        fail("Set either component or components")
    if live_host and (mesh_assets or component != None or components):
        fail("mesh_assets and component require an AOT UI library")
    compiler = native.package_relative_label(compiler)
    all_assets = assets + ([] if mesh_shards else mesh_assets)
    file_shards = _asset_names(texture_assets, ".png")
    if mesh_shards:
        file_shards += _asset_names(mesh_assets, ".glb")
    asset_args = "".join([" --asset \"$(location %s)\"" % asset for asset in all_assets])
    source_args = "".join([" --source \"$(location %s)\"" % file for file in sources])
    imports = "XRACK_IMPORT_PATH=crates " if ui_sdk_imports else ""

    if aot_runtime_values:
        if not external_assets:
            fail("aot_runtime_values requires external_assets")
        aot_values = True
    if texture_assets and not external_assets:
        fail("texture_assets requires external_assets")
    if external_assets and live_host:
        fail("external_assets requires a native AOT target")
    if mesh_shards and (not external_assets or not mesh_assets):
        fail("mesh_shards requires external_assets and standalone GLBs in mesh_assets")

    # Embedded builds consume .bin through rustc. Native archives are
    # deliberately absent from compile_data and all linker inputs.
    packed = [generated + ".bin"] if all_assets and not live_host and not external_assets else []
    runtime_files = [name + ".xra"] if external_assets else []
    if aot_runtime_values:
        runtime_files.append(name + ".values.xra")
    manifest = [generated + ".meshes.json"] if mesh_assets or texture_assets else []
    pack_arg = " --rust-asset-pack" if packed else ""
    runfile = ""
    if external_assets:
        owner = native.package_relative_label(":" + name)
        runfile = "/".join([part for part in [owner.repo_name or "_main", owner.package, runtime_files[0]] if part])
        pack_arg += " --rust-external-assets --asset-runfile " + shell.quote(runfile)
        if file_shards:
            pack_arg += " --split-asset-plans"
            pack_arg += "".join([" --file-shard " + shell.quote(leaf) for leaf in file_shards])
        if mesh_shards:
            pack_arg += " --mesh-shards"
    if mesh_assets:
        pack_arg += " --split-meshes"
    for entry in ([component] if component != None else components):
        pack_arg += " --rust-component " + shell.quote(entry)
    outputs = [generated] + packed + manifest + runtime_files
    if external_assets and file_shards:
        outputs.extend([_import_plan(generated, leaf) for leaf in file_shards])
        if mesh_assets and not mesh_shards:
            outputs.append(_import_plan(generated, "meshes"))
    if aot_panel_shards:
        if aot_units or aot_panels:
            fail("Automatic panel shards cannot be combined with manual units or panels")
        aot_panels = _panel_names(aot_panel_shards)
        aot_units = {key: ([], []) for key in aot_panels}
    if aot_panels and not aot_values:
        fail("AOT panel factories require launcher values")
    if aot_values and not aot_units:
        fail("Separate AOT values require modular generation")
    if aot_units:
        if live_host or (mesh_assets and not external_assets) or not component or components:
            fail("AOT units require one root, no live host, and external_assets for split meshes")
        crate = crate_name or name.replace("-", "_")
        outputs.extend([name + "_shared.rs", generated + ".units.json"])
        descriptors = {}
        if aot_values and not aot_runtime_values:
            outputs.extend([name + ".values.rs", generated + ".values.json"])
        if aot_panels:
            outputs.append(name + "_mounts.rs")
            for key in aot_panels:
                if key not in aot_units:
                    fail("Unknown AOT panel " + key)
        for key, (files, deps) in aot_units.items():
            if key in ["shared", "root", "values", "mounts"] or (not files and not aot_panel_shards) or any([dep not in aot_units or dep == key for dep in deps]):
                fail("Invalid AOT unit or dependency: " + key)
            outputs.append(name + "_" + key + ".rs")
            members = files if type(files) == "list" else [files]
            for file in members:
                descriptor = key + (":" + ",".join(deps) if deps else "")
                if file in descriptors:
                    fail("Repeated AOT module: " + file)
                descriptors[file] = descriptor
        _modular_codegen(
            name = name + "_codegen",
            tags = _CODEGEN_TAGS,
            src = src,
            sources = sources,
            assets = all_assets,
            asset_runfile = runfile,
            file_shards = file_shards,
            split_meshes = bool(mesh_assets),
            mesh_shards = mesh_shards,
            units = descriptors,
            component = component,
            panels = aot_panels,
            panel_shards = aot_panel_shards,
            values = aot_values,
            runtime_values = aot_runtime_values,
            worker = compiler == _GENERATOR and aot_values and not ui_sdk_imports and not external_assets,
            sdk = ui_sdk_imports,
            compiler = compiler,
            crate_name = crate,
            outs = outputs,
        )
    else:
        native.genrule(
            name = name + "_codegen",
            tags = _CODEGEN_TAGS,
            srcs = [src] + all_assets + sources,
            outs = outputs,
            tools = [compiler],
            cmd = imports + '"$(execpath %s)" --emit %s%s --restrict-assets --restrict-sources%s%s -o "$(location :%s)" "$(location %s)"' % (compiler, "rust-live" if live_host else "rust", pack_arg, asset_args, source_args, generated, src),
        )

    ui_flags = select({
        Label("//bazel:fast_ui_enabled"): ["-Copt-level=0"],
        "//conditions:default": [],
    })
    mesh_deps = []
    if external_assets:
        if manifest:
            runtime_files = runtime_files + _asset_packs(name, compiler, manifest[0], mesh_assets, mesh_shards, texture_assets)
        native.filegroup(
            name = name + "_assets",
            srcs = runtime_files,
            visibility = visibility,
        )
    elif mesh_assets:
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

    if aot_units:
        if aot_values and not aot_runtime_values:
            rust_library(
                name = name + "_values",
                crate_name = crate + "_values",
                srcs = [name + ".values.rs"],
                crate_root = name + ".values.rs",
                edition = "2024",
                rustc_flags = ui_flags,
                tags = ["no-clippy"],
                visibility = visibility,
            )
        _aot_units(name, crate, generated, packed, aot_units, ui_flags, visibility, aot_panels, runtime_files)
        if aot_panels:
            mount_deps = [":" + name + "_" + key for key in aot_panels]
            if aot_panel_shards:
                mount_deps = xr_aot_mount_deps(name, aot_panel_shards)
            elif aot_runtime_values:
                mount_deps.append(":" + name + "_shared")
            rust_library(
                name = name + "_mounts",
                crate_name = crate + "_mounts",
                srcs = [name + "_mounts.rs"],
                crate_root = name + "_mounts.rs",
                edition = "2024",
                rustc_flags = ui_flags,
                deps = mount_deps,
                tags = ["no-clippy"],
                visibility = visibility,
            )
        return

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
        data = runtime_files,
        crate_root = generated,
        rustc_flags = ui_flags,
        aliases = {dep: "xrack_mesh_library" for dep in mesh_deps},
        edition = "2024",
        # The compiler tests verify the generated source. Lint the generator itself.
        tags = ["no-clippy"],
        deps = [_RUNTIME] + live_host + mesh_deps + ([_NATIVE_ASSETS] if external_assets else []),
        visibility = visibility,
    )

def xr_ui_groups(name, src, groups, **kwargs):
    """Build independent AOT crates named <name>_<group> from one document.

    Groups with different public record identities must not share Rust API
    types. Keep roots that exchange records or globals in the same group.
    """
    if not groups:
        fail("Supply at least one AOT group")
    seen = {}
    for group, roots in groups.items():
        if not group or type(roots) != "list" or not roots:
            fail("An AOT group needs a name and a non-empty list of roots")
        for root in roots:
            if root in seen:
                fail("Root %s occurs in both %s and %s" % (root, seen[root], group))
            seen[root] = group
        xr_ui_library(
            name = name + "_" + group,
            src = src,
            components = roots,
            **kwargs
        )

def xr_widget_library(name, widgets, visibility = None):
    """Expose selected SDK controls as an AOT Rust crate, without an app .xr entry."""
    if not widgets or len(depset(widgets).to_list()) != len(widgets):
        fail("Select at least one distinct widget name")
    modules = Label("//crates/xrack:ui_modules")
    generated = name + ".rs"
    components = " ".join(["--rust-component " + shell.quote(widget) for widget in widgets])
    native.genrule(
        name = name + "_codegen",
        tags = _CODEGEN_TAGS,
        srcs = [modules],
        outs = [generated],
        tools = [_GENERATOR],
        cmd = 'set -- $(locations %s); "$(execpath %s)" --emit rust-widgets %s -o "$@" "$$(dirname "$$1")"' % (modules, _GENERATOR, components),
    )
    rust_library(
        name = name,
        srcs = [generated],
        crate_root = generated,
        deps = [Label("//crates/xrack:xrack")],
        edition = "2024",
        rustc_flags = select({
            Label("//bazel:fast_ui_enabled"): ["-Copt-level=0"],
            "//conditions:default": [],
        }),
        tags = ["no-clippy"],
        visibility = visibility,
    )


def _aot_units(name, crate, generated, packed, units, flags, visibility, panels, runtime_files):
    """Create a Bazel action boundary for each declared source module."""
    declared = units.keys()
    for key in ["shared"] + declared + ["root"]:
        src = generated if key == "root" else name + "_" + key + ".rs"
        deps = [] if key == "shared" else ["shared"] + (declared if key == "root" else units[key][1])
        rust_library(
            name = name if key == "root" else name + "_" + key,
            crate_name = crate if key == "root" else crate + "_" + key,
            srcs = [src],
            crate_root = src,
            edition = "2024",
            rustc_flags = flags,
            compile_data = packed if key == "shared" else [],
            data = runtime_files if key == "shared" else [],
            tags = ["no-clippy"],
            deps = [_RUNTIME] + [":" + name + "_" + dep for dep in deps if dep not in panels] + ([_NATIVE_ASSETS] if runtime_files and key == "shared" else []),
            visibility = visibility if key == "root" else ["//visibility:private"],
        )
