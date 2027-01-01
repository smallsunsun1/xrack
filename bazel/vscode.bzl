"""Build a native VSIX with declared Bazel tools, sources, and notices."""

load("@aspect_rules_js//js:providers.bzl", "JsInfo")
load("@rules_cc//cc:find_cc_toolchain.bzl", "find_cc_toolchain", "use_cc_toolchain")

_CargoNotices = provider(fields = ["files"])

def preview_sdk_sources():
    native.filegroup(
        name = "preview_sdk_sources",
        # The preview host builds the extracted workspace with Cargo.
        # Include the declared host-side generators as well as runtime sources.
        srcs = native.glob(["src/**"]) + native.glob([
            "LICENSE*",
            "build.rs",
            "schema/**/*.rs",
        ], allow_empty = True) + ["Cargo.toml"],
        visibility = ["//tools:__pkg__"],
    )

def _cargo_notices_impl(target, ctx):
    files = []
    repo = target.label.repo_name
    if "crates__" in repo and hasattr(ctx.rule.files, "compile_data"):
        prefix = "../" + repo + "/"
        for file in ctx.rule.files.compile_data:
            if not file.short_path.startswith(prefix):
                continue
            name = file.basename.lower()
            if file.basename in ["Cargo.toml", "Cargo.toml.orig"] or any([name.startswith(kind) for kind in ["license", "licence", "copying", "notice", "unlicense"]]):
                files.append(file)
    transitive = []
    for attribute in ["deps", "proc_macro_deps", "link_deps", "actual"]:
        deps = getattr(ctx.rule.attr, attribute, [])
        if type(deps) == "Target":
            deps = [deps]
        for dep in deps:
            if _CargoNotices in dep:
                transitive.append(dep[_CargoNotices].files)
    return [_CargoNotices(files = depset(files, transitive = transitive))]

_cargo_notices = aspect(
    implementation = _cargo_notices_impl,
    attr_aspects = ["deps", "proc_macro_deps", "link_deps", "actual"],
)

def _vscode_package_impl(ctx):
    sources = []

    # On Windows a Rust executable also publishes its DLLs. Both servers
    # share the same allocator, so stage the LSP's copy of each DLL once.
    lsp = ctx.attr.lsp[DefaultInfo].files_to_run.executable
    preview = ctx.attr.preview[DefaultInfo].files_to_run.executable
    for file in ctx.files.lsp:
        if file.extension == "dll" and "mimalloc" in file.basename:
            sources.append(("server/" + file.basename, file))
    extension_prefix = "crates/xrack-lsp/vscode/"
    for file in ctx.files.extension:
        relative = file.short_path if file.short_path.startswith("templates/") else file.short_path[len(extension_prefix):]
        if relative.startswith("generated/"):
            relative = relative[len("generated/"):]
        sources.append((relative, file))
    for file in ctx.files.sdk:
        sources.append(("preview-sdk/" + file.short_path, file))
    for file in ctx.files.ui_modules:
        sources.append(("share/xrack/" + file.short_path[len("crates/xrack/"):], file))
    for file in ctx.files.native_notices:
        sources.append(("server/" + file.short_path.split("/", 2)[2], file))
    for file in ctx.files.local_notices:
        sources.append(("server/licenses/" + file.basename, file))

    cargo = depset(transitive = [
        binary[_CargoNotices].files
        for binary in [ctx.attr.compiler, ctx.attr.lsp, ctx.attr.preview]
    ]).to_list()
    npm_sources = ctx.attr.npm[JsInfo].npm_sources
    inventory = ctx.actions.declare_file(ctx.label.name + ".json")
    ctx.actions.write(inventory, json.encode({
        "sources": sorted([[destination, source.path] for destination, source in sources]),
        "npm_directories": sorted([file.path for file in npm_sources.to_list() if file.is_directory]),
        "cargo": sorted([[file.short_path[3:], file.path] for file in cargo]),
    }))

    result = ctx.actions.declare_file("xrack-" + ctx.attr.version + "-" + ctx.attr.platform + ".vsix")
    args = ctx.actions.args()
    args.add("--input", inventory)
    args.add("--output", result)
    args.add("--platform", ctx.attr.platform)
    args.add("--compiler", ctx.file.compiler)
    args.add("--lsp", lsp)
    args.add("--preview", preview)
    args.add("--media", ctx.file.media)
    args.add("--workspace-manifest", ctx.file.workspace_manifest)
    args.add("--rust-toolchain", ctx.file.rust_toolchain)
    args.add("--license-mit", ctx.file.license_mit)
    args.add("--license-apache", ctx.file.license_apache)
    args.add("--vsce", ctx.executable.vsce)
    tools = [npm_sources]
    if ctx.attr.platform.startswith("linux-"):
        cc = find_cc_toolchain(ctx)
        args.add("--strip", cc.strip_executable)
        tools.append(cc.all_files)

    ctx.actions.run(
        mnemonic = "PackageVsix",
        executable = ctx.executable._packager,
        arguments = [args],
        tools = [ctx.attr.vsce[DefaultInfo].files_to_run],
        inputs = depset(
            [source for _, source in sources] + cargo + ctx.files.fallback_notices + [
                inventory,
                ctx.file.compiler,
                lsp,
                preview,
                ctx.file.media,
                ctx.file.workspace_manifest,
                ctx.file.rust_toolchain,
                ctx.file.license_mit,
                ctx.file.license_apache,
            ],
            transitive = tools,
        ),
        env = {"PYTHONDONTWRITEBYTECODE": "1", "SOURCE_DATE_EPOCH": "315532800"},
        execution_requirements = {"block-network": "1"},
        outputs = [result],
    )
    return DefaultInfo(files = depset([result]))

vscode_package = rule(
    implementation = _vscode_package_impl,
    attrs = {
        "compiler": attr.label(mandatory = True, allow_single_file = True, aspects = [_cargo_notices]),
        "lsp": attr.label(mandatory = True, executable = True, cfg = "target", aspects = [_cargo_notices]),
        "preview": attr.label(mandatory = True, executable = True, cfg = "target", aspects = [_cargo_notices]),
        "media": attr.label(mandatory = True, allow_single_file = True),
        "extension": attr.label_list(allow_files = True),
        "sdk": attr.label_list(allow_files = True),
        "ui_modules": attr.label_list(allow_files = True),
        "npm": attr.label(mandatory = True, providers = [JsInfo]),
        "native_notices": attr.label_list(allow_files = True),
        "local_notices": attr.label_list(allow_files = True),
        "fallback_notices": attr.label_list(allow_files = True),
        "workspace_manifest": attr.label(mandatory = True, allow_single_file = True),
        "rust_toolchain": attr.label(mandatory = True, allow_single_file = True),
        "license_mit": attr.label(mandatory = True, allow_single_file = True),
        "license_apache": attr.label(mandatory = True, allow_single_file = True),
        "vsce": attr.label(mandatory = True, cfg = "exec", executable = True),
        "platform": attr.string(mandatory = True),
        "version": attr.string(mandatory = True),
        "_packager": attr.label(default = Label("//tools:build_vscode"), cfg = "exec", executable = True),
    },
    toolchains = use_cc_toolchain(),
)
