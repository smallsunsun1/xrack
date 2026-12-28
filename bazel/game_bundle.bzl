"""Package declared native game outputs and optional media as one release."""

GameBundleInfo = provider(
    doc = "An installed-layout manifest and the full or incremental delivery directory.",
    fields = {
        "directory": "Directory containing release.json and per-group .xrc containers.",
        "manifest": "The release.json file alone, for building a subsequent patch.",
    },
)

def _add(files, name, item):
    if item.is_directory:
        fail("Declare the individual game files in %s" % item.path)
    if name in files:
        fail("Two inputs install as %s: %s and %s" % (name, files[name], item))
    files[name] = item

def _parallel_resources(_os, _inputs):
    return {"cpu": 4, "memory": 384}

def _game_bundle_impl(ctx):
    files = {}
    prefix = ctx.label.package + "/" if ctx.label.package else ""
    for item in ctx.files.srcs:
        short = item.short_path
        if short.startswith("../"):
            short = short.split("/", 2)[2]
        if item.owner.workspace_name != ctx.label.workspace_name or not short.startswith(prefix):
            fail("Use mapped for inputs outside this package: %s" % item.path)
        _add(files, short[len(prefix):], item)
    for target, name in ctx.attr.mapped.items():
        items = target[DefaultInfo].files.to_list()
        folder = not name or name.endswith("/")
        if not items or (len(items) != 1 and not folder):
            fail("Expected a single file or a directory prefix for %s" % target.label)
        for item in items:
            _add(files, name + item.basename if folder else name, item)
    if ctx.attr.base and ctx.file.base_manifest:
        fail("Choose a previous bundle or a saved manifest")
    previous = ctx.attr.base[GameBundleInfo].manifest if ctx.attr.base else ctx.file.base_manifest
    mapping = ctx.actions.declare_file(ctx.label.name + ".inputs.json")
    directory = ctx.actions.declare_directory(ctx.label.name + ".xrpkg")
    manifest = ctx.actions.declare_file(ctx.label.name + ".release.json")
    ctx.actions.write(mapping, json.encode({name: f.path for name, f in files.items()}))
    inputs = files.values() + [mapping, ctx.file.recipe]
    args = ctx.actions.args()
    args.add(mapping)
    args.add(ctx.file.recipe)
    args.add(directory.path)
    args.add(manifest)
    args.add("v2" if ctx.attr.content_defined else "v1")
    args.add("4" if ctx.attr.parallel_compression else "1")
    args.add(str(ctx.attr.compression_level))
    if ctx.attr.compact_update and not previous:
        fail("compact_update requires base or base_manifest")
    args.add("compact" if ctx.attr.compact_update else "complete")
    if previous:
        inputs.append(previous)
        args.add(previous)
    ctx.actions.run(
        executable = ctx.executable._packer,
        inputs = depset(inputs),
        outputs = [directory, manifest],
        arguments = [args],
        mnemonic = "XrackGameBundle",
        progress_message = "Packaging game %{label}",
        resource_set = _parallel_resources if ctx.attr.parallel_compression else None,
    )
    return [
        DefaultInfo(files = depset([directory])),
        GameBundleInfo(directory = directory, manifest = manifest),
        OutputGroupInfo(release_manifest = depset([manifest])),
    ]

xr_game_bundle = rule(
    implementation = _game_bundle_impl,
    doc = "Pack a native game with the same JSON recipe used by //tools:game_bundle.",
    attrs = {
        "base": attr.label(providers = [GameBundleInfo], doc = "Previous xr_game_bundle. Only its manifest is read."),
        "base_manifest": attr.label(allow_single_file = [".json"], doc = "Previously archived release manifest."),
        "compact_update": attr.bool(doc = "Ship only changed file records. The separate release_manifest retains the full inventory."),
        "compression_level": attr.int(default = 1, values = range(10), doc = "zlib compression level. Zero stores uncompressed blocks."),
        "content_defined": attr.bool(doc = "Enable content-defined blocks for the initial release."),
        "parallel_compression": attr.bool(doc = "Use four workers with a bounded queue. Keeps block order and file offsets deterministic."),
        "mapped": attr.label_keyed_string_dict(allow_files = True, doc = "Map a label to a destination path. An empty or slash-terminated value installs basenames under that prefix."),
        "recipe": attr.label(allow_single_file = [".json"], mandatory = True, doc = "Inventory, groups and build identity."),
        "srcs": attr.label_list(allow_files = True, doc = "Files installed at paths relative to this Bazel package."),
        "_packer": attr.label(default = Label("//tools:game_bundle_action"), cfg = "exec", executable = True),
    },
)

def _player_assets_impl(ctx):
    names = {}
    for f in ctx.files.packs:
        if f.extension != "xra" or f.is_directory:
            fail("Expected a cooked .xra asset: %s" % f.path)
        if f.basename.lower() in names:
            fail("Duplicate runtime asset name: %s" % f.basename)
        names[f.basename.lower()] = f.basename
    if not names or "/" in ctx.attr.player or "\\" in ctx.attr.player:
        fail("Set player to the binary's base name and declare its cooked files")
    manifest = ctx.actions.declare_file(ctx.attr.player + ".xrassets")
    ctx.actions.write(manifest, json.encode({"version": 1, "files": sorted(names.values())}))
    return [DefaultInfo(
        files = depset([manifest]),
        runfiles = ctx.runfiles(files = [manifest] + ctx.files.packs),
    )]

xr_player_assets = rule(
    implementation = _player_assets_impl,
    doc = "Declare the adjacent native asset inventory for a Studio-exportable player. Add this label to the executable's data.",
    attrs = {
        "packs": attr.label_list(allow_files = [".xra"], mandatory = True),
        "player": attr.string(mandatory = True),
    },
)

PlayerReceiptInfo = provider(
    doc = "Release identity and executable runfiles used by platform packaging aspects.",
    fields = {
        "file": "Build-only receipt for the authored sources and player.",
        "packer": "Configured receipt writer.",
        "runfiles": "Runfiles from the selected executables.",
    },
)

def write_player_receipt(ctx, stem, names, artifacts, packer):
    """Hash the exact names and contents selected for release staging."""
    spec = ctx.actions.declare_file(stem + ".files.json")
    out = ctx.actions.declare_file(stem + ".xrbuild")
    ctx.actions.write(spec, json.encode({
        "sources": {k: v.path for k, v in names.items()},
        "artifacts": {k: v.path for k, v in artifacts.items()},
    }))
    ctx.actions.run(
        executable = packer,
        inputs = depset(names.values() + artifacts.values() + [spec]),
        outputs = [out],
        arguments = ["receipt", spec.path, out.path],
        mnemonic = "XrackPlayerReceipt",
        progress_message = "Checking release inputs for %{label}",
    )
    return out

def _player_receipt_impl(ctx):
    names = {}
    prefix = ctx.label.package + "/" if ctx.label.package else ""
    for item in ctx.files.srcs:
        short = item.short_path
        if short.startswith("../"):
            short = short.split("/", 2)[2]
        if item.owner.workspace_name != ctx.label.workspace_name or not item.is_source or not short.startswith(prefix):
            fail("Declare sources relative to the player's package: %s" % item.path)
        _add(names, short[len(prefix):], item)
    artifacts = {}
    for item in ctx.files.outputs_to_verify:
        if item.is_source:
            fail("Expected a build output: %s" % item.path)
        _add(artifacts, item.basename, item)
    if not names or not artifacts:
        fail("Specify the authored inputs and the built player files")
    packer = ctx.attr._packer[DefaultInfo].files_to_run
    out = write_player_receipt(ctx, ctx.label.name, names, artifacts, packer)
    runfiles = []
    for target in ctx.attr.outputs_to_verify:
        info = target[DefaultInfo]
        if info.files_to_run and info.files_to_run.executable:
            runfiles.append(info.default_runfiles.files)
    return [
        DefaultInfo(files = depset([out])),
        PlayerReceiptInfo(file = out, packer = packer, runfiles = depset(transitive = runfiles)),
    ]

xr_player_receipt = rule(
    implementation = _player_receipt_impl,
    doc = "Bind a release staging directory to its authored inputs, outside the regular player build.",
    attrs = {
        "outputs_to_verify": attr.label_list(allow_files = True, mandatory = True, doc = "Player and runtime outputs with unique basenames."),
        "srcs": attr.label_list(allow_files = True, mandatory = True, doc = "Declared game sources, including all cook inputs and scripts."),
        "_packer": attr.label(default = Label("//tools:game_bundle_action"), cfg = "exec", executable = True),
    },
)
