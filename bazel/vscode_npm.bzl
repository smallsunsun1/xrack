"""Read the VSIX version from its extension manifest."""

def _vscode_version_impl(ctx):
    manifest = json.decode(ctx.read(ctx.attr.manifest))
    ctx.file("version.bzl", "VERSION = %r\n" % manifest["version"])
    ctx.file("BUILD.bazel", 'exports_files(["version.bzl"])')

vscode_version = repository_rule(
    implementation = _vscode_version_impl,
    attrs = {"manifest": attr.label(mandatory = True, allow_single_file = True)},
)
