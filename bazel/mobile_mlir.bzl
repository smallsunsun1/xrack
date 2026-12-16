"""Use matching portable bindgen output without shipping a libclang to a device."""

_HEADER = Label("//mlir:include/xrack-c/Xrack.h")
_BINDGEN = Label("//mlir:BUILD.bazel")
_VERSIONS = Label("//:MODULE.bazel")
_GENERATED = Label("//mlir:generated_mobile_bindings")

def _mobile_mlir(ctx):
    tools = ctx.workspace_root.get_child(".xrack-tools")
    files = {}
    for name in ["c_api.h", "mlir-build.txt", "llvm-version.txt", "c_bindings.rs"]:
        path = tools.get_child(name)
        ctx.watch(path)
        if path.exists:
            files[name] = ctx.read(path)
    llvm = [line for line in ctx.read(_VERSIONS).splitlines() if line.startswith("llvm.version(")]
    if (files.get("c_bindings.rs") and llvm and
        files.get("llvm-version.txt") == "\n".join(llvm) and
        files.get("mlir-build.txt") == ctx.read(_BINDGEN) and
        files.get("c_api.h") == ctx.read(_HEADER)):
        ctx.file("c_bindings.rs", files["c_bindings.rs"], executable = False)
        ctx.file("BUILD.bazel", 'exports_files(["c_bindings.rs"])\n')
    else:
        ctx.file("BUILD.bazel", """
alias(
    name = "c_bindings.rs",
    actual = "%s",
    visibility = ["//visibility:public"],
)
""" % _GENERATED)

mobile_mlir = repository_rule(implementation = _mobile_mlir)
