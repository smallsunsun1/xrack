"""Build the compiler from schemas and offline asset processors, without live UI services."""

load("@rules_rust//rust:defs.bzl", "rust_library")

# Entry points in the interpreter and public compiler use the full library.
# No binary may link both representations of a given crate.
_TOOL_LIBRARIES = [
    "//crates/xrack-assets:xrack_assets",
    "//crates/xrack-scene-import:xrack_scene_import",
    "//crates/xrack-resources:xrack_resources",
    "//crates/xrack-codegen:xrack_codegen",
    "//crates/xrack-runtime:xrack_runtime",
]

def compiler_library(name, srcs, local_deps, deps, visibility, crate_root, data_root = None, data_srcs = None, data_deps = None, runtime_inputs = [], runtime_env = {}, compile_data = [], **kwargs):
    """Keep the crate name and inputs stable across the two host profiles."""
    rust_library(
        name = name,
        srcs = srcs,
        crate_root = crate_root,
        deps = local_deps + deps,
        compile_data = compile_data + runtime_inputs,
        rustc_env = runtime_env,
        visibility = visibility,
        **kwargs
    )
    rust_library(
        name = name + "_for_codegen",
        srcs = srcs if data_srcs == None else data_srcs,
        crate_root = crate_root if data_root == None else data_root,
        compile_data = compile_data,
        deps = [
            dep + "_for_codegen" if dep in _TOOL_LIBRARIES else dep
            for dep in local_deps
        ] + (deps if data_deps == None else data_deps),
        rustc_flags = ["--cfg=xrack_compiler_data"],
        tags = ["manual"],
        visibility = ["//crates:__subpackages__"],
        **kwargs
    )
