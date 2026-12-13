"""Reuse the generator's portable audio C bindings in standalone applications."""

_HEADER = Label("//crates/xrack-media:audio_device.h")
_GENERATED = Label("//crates/xrack-media:audio_bindings.rs")

def _mobile_audio_impl(ctx):
    # audio_device.h uses only opaque pointers, fixed-width primitives and
    # size_t. The generated Rust declarations use target-native C types.
    tools = ctx.workspace_root.get_child(".xrack-tools")
    header = tools.get_child("audio_device.h")
    bindings = tools.get_child("audio_bindings.rs")
    ctx.watch(header)
    ctx.watch(bindings)
    if header.exists and bindings.exists and ctx.read(header) == ctx.read(_HEADER):
        ctx.file("audio_bindings.rs", ctx.read(bindings), executable = False)
        ctx.file("BUILD.bazel", 'exports_files(["audio_bindings.rs"])\n')
    else:
        ctx.file("BUILD.bazel", """
alias(
    name = "audio_bindings.rs",
    actual = "%s",
    visibility = ["//visibility:public"],
)
""" % _GENERATED)

mobile_audio = repository_rule(implementation = _mobile_audio_impl)
