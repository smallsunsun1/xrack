"""Build a separate Windows player directory for explicitly requested binaries."""

def _bundle(target, ctx):
    if ctx.rule.kind != "rust_binary":
        return []
    exe = target[DefaultInfo].files_to_run.executable
    if not exe:
        return []
    paths = {}
    args = ctx.actions.args()
    outputs = []
    files = [exe] + ctx.files._runtime
    for f in target[DefaultInfo].default_runfiles.files.to_list():
        if f.basename.lower().endswith(".dll"):
            files.append(f)
    for f in files:
        name = "NVIDIA-DLSS-LICENSE.txt" if f.basename == "LICENSE.txt" else f.basename
        key = name.lower()
        if key in paths:
            if paths[key] != f:
                fail("Conflicting DLLs in DLSS package: %s and %s" % (paths[key], f))
            continue
        paths[key] = f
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
    return [OutputGroupInfo(dlss_bundle = depset(outputs))]

dlss_bundle = aspect(
    implementation = _bundle,
    attrs = {
        "_runtime": attr.label(default = "//bindings/sdk/dlss-vulkan:runtime"),
        "_stage": attr.label(default = "//bindings/sdk/dlss-vulkan:stage", executable = True, cfg = "exec"),
    },
)
