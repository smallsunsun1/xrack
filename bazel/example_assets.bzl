"""Stage versioned data next to an example's .xr file for sandboxed builds."""

load("@bazel_skylib//rules:copy_file.bzl", "copy_file")
load("@rules_python//python:defs.bzl", "py_binary")

def example_assets(src, repository, meshes, images, local, derived_meshes = []):
    """Return an input tree with the same relative paths as the editor checkout.

    Only downloaded files come from the pinned repository. Each output has
    one input so UI edits cannot invalidate the split mesh compilation.
    Derived meshes are generated next to the staged assets and materialized
    by the same verified editor launcher as the original meshes.
    """
    remote = meshes + images
    for path in [src] + local + remote:
        copy_file(
            name = "_copy_" + path.replace("/", "_"),
            src = repository + "//:" + path if path in remote else path,
            out = "bundle/" + path,
        )

    return struct(
        src = "bundle/" + src,
        meshes = ["bundle/" + path for path in meshes] + derived_meshes,
        images = ["bundle/" + path for path in images],
        local = ["bundle/" + path for path in local],
        downloads = ["bundle/" + path for path in remote] + derived_meshes,
    )

def example_asset_launcher(name, bundle, src, executable = None):
    """Restore editor files on demand, optionally starting a live host."""
    script = "//tools/example_assets:prepare.py"
    inventory = "assets/SOURCES.json"
    py_binary(
        name = name,
        srcs = [script],
        main = script,
        args = [
            native.package_name() + "/" + src,
            "$(rlocationpath %s)" % inventory,
            "$(rlocationpath %s)" % executable if executable else "-",
        ] + ["$(rlocationpath %s)" % path for path in bundle.downloads] + ["--"],
        data = [src, inventory] + bundle.downloads + ([executable] if executable else []),
        deps = ["@rules_python//python/runfiles"],
    )
