"""Expose the native third-party notices used by the VS Code package."""

_NOTICES = {
    "mimalloc.txt": Label("@mimalloc//:LICENSE"),
    "llvm.txt": Label("@llvm-project//llvm:LICENSE.TXT"),
    "mlir.txt": Label("@llvm-project//mlir:LICENSE.TXT"),
    "zlib-ng.md": Label("@@zlib-ng+//:LICENSE.md"),
    "zstd.txt": Label("@@zstd+//:LICENSE"),
    "media/FFmpeg-LGPL-2.1.txt": Label("@ffmpeg//:COPYING.LGPLv2.1"),
    "media/miniaudio.txt": Label("@miniaudio//:LICENSE"),
    "media/zlib.txt": Label("@@zlib+//:LICENSE"),
    "media/bzip2.txt": Label("@@bzip2+//:LICENSE"),
    "media/OpenSSL.txt": Label("@openssl//:LICENSE.txt"),
}

_NON_DARWIN_NOTICES = {
    runtime + ".txt": Label("@llvm-project//" + runtime + ":LICENSE.TXT")
    for runtime in ["libcxx", "libcxxabi", "libunwind", "compiler-rt"]
}

def _native_notices_impl(ctx):
    notices = dict(_NOTICES)
    if ctx.os.name != "mac os x":
        notices.update(_NON_DARWIN_NOTICES)
    if ctx.os.name == "linux":
        notices["media/ALSA-LGPL.txt"] = Label("@@alsa_lib+//:COPYING")
    for destination, source in notices.items():
        ctx.symlink(ctx.path(source), "licenses/" + destination)
    rust_notice = ctx.path(Label("@xrack_rust_host_tools//:share/doc/rust/COPYRIGHT-library.html"))
    ctx.symlink(rust_notice, "licenses/rust-library.html")
    for notice in rust_notice.dirname.get_child("licenses").readdir():
        ctx.symlink(notice, "licenses/rust/" + notice.basename)
    ctx.file("BUILD.bazel", """filegroup(
    name = "files",
    srcs = glob(["licenses/**"], allow_empty = False),
    visibility = ["//visibility:public"],
)
""")

native_notices = repository_rule(
    implementation = _native_notices_impl,
    doc = "Makes the original notices available as Bazel runfiles.",
)
