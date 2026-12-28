"""Build a separate Windows player directory for explicitly requested binaries."""

load("//bazel:game_bundle.bzl", "PlayerReceiptInfo", "write_player_receipt")

def _install_names(files):
    names = {}
    seen = {}
    for f in files:
        name = "NVIDIA-DLSS-LICENSE.txt" if f.basename == "LICENSE.txt" else f.basename
        key = name.lower()
        if key in seen and seen[key] != f:
            fail("Conflicting files in DLSS package: %s and %s" % (seen[key], f))
        seen[key] = f
        names[name] = f
    return names

def _runtime_receipt(ctx, info):
    # Only release preparation hashes the libraries. The receipt records
    # their installed names and pins the complete player receipt by digest.
    dlls = [f for f in info.runfiles.to_list() if f.basename.lower().endswith(".dll")]
    files = _install_names(ctx.files._runtime + dlls)
    out = write_player_receipt(
        ctx,
        ctx.label.name + ".dlss",
        {info.file.basename: info.file},
        files,
        info.packer,
    )
    return [OutputGroupInfo(dlss_bundle = depset([out]))]

def _bundle(target, ctx):
    if PlayerReceiptInfo in target:
        return _runtime_receipt(ctx, target[PlayerReceiptInfo])
    if ctx.rule.kind != "rust_binary":
        return []
    exe = target[DefaultInfo].files_to_run.executable
    if not exe:
        return []
    args = ctx.actions.args()
    outputs = []
    files = [exe] + ctx.files._runtime
    content = {}
    for f in target[DefaultInfo].default_runfiles.files.to_list():
        key = f.basename.lower()
        if key.endswith(".dll") or key.endswith(".xrassets"):
            files.append(f)
        elif key.endswith(".xra"):
            if key in content and content[key] != f:
                fail("Runtime asset name collision: %s and %s" % (content[key], f))
            content[key] = f
    for name, f in _install_names(files).items():
        out = ctx.actions.declare_file(ctx.label.name + ".dlss/" + name)
        outputs.append(out)
        args.add(f)
        args.add(out)
    ctx.actions.run(
        executable = ctx.executable._stage,
        inputs = depset(files),
        outputs = outputs,
        arguments = [args],
        mnemonic = "XrackDlssBundle",
    )
    # Do not make the binary, NGX or unrelated art depend on a changed mesh.
    for key in sorted(content):
        src = content[key]
        out = ctx.actions.declare_file(ctx.label.name + ".dlss/content/" + src.basename)
        outputs.append(out)
        ctx.actions.run(
            executable = ctx.executable._stage,
            inputs = [src],
            outputs = [out],
            arguments = [src.path, out.path],
            mnemonic = "XrackStageAsset",
        )
    return [OutputGroupInfo(dlss_bundle = depset(outputs))]

dlss_bundle = aspect(
    implementation = _bundle,
    attrs = {
        "_runtime": attr.label(default = "//crates/xrack-renderer-wgpu/native/ngx:runtime"),
        "_stage": attr.label(default = "//bazel/dlss:stage", executable = True, cfg = "exec"),
    },
)
