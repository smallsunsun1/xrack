"""Limit the final Studio link to the already-built native host."""

load("@rules_cc//cc/common:cc_common.bzl", "cc_common")
load("@rules_cc//cc/common:cc_info.bzl", "CcInfo")
load("@rules_rust//rust:rust_common.bzl", "CrateInfo", "DepInfo")

def _studio_dynamic_host_impl(ctx):
    host = ctx.attr.host
    crate = host[CrateInfo]
    deps = host[DepInfo]
    if crate.type != "dylib":
        fail("A Studio host must be a Rust dylib")
    # Keep rlibs available for rustc metadata resolution. The native static
    # archives and MLIR link flags were consumed by the host link already.
    inputs = [
        item
        for item in host[CcInfo].linking_context.linker_inputs.to_list()
        if item.owner == host.label
    ]
    if not inputs:
        fail("Missing native linker input for %s" % host.label)
    return [
        host[DefaultInfo],
        crate,
        DepInfo(
            direct_crates = deps.direct_crates,
            transitive_crates = deps.transitive_crates,
            transitive_data = deps.transitive_data,
            transitive_proc_macro_data = deps.transitive_proc_macro_data,
            transitive_noncrates = depset(order = "topological"),
            transitive_crate_outputs = deps.transitive_crate_outputs,
            transitive_metadata_outputs = deps.transitive_metadata_outputs,
            transitive_build_infos = deps.transitive_build_infos,
            link_search_path_files = deps.link_search_path_files,
            dep_env = deps.dep_env,
        ),
        CcInfo(linking_context = cc_common.create_linking_context(linker_inputs = depset(inputs))),
    ]

studio_dynamic_host = rule(
    implementation = _studio_dynamic_host_impl,
    attrs = {"host": attr.label(mandatory = True, providers = [CrateInfo, DepInfo, CcInfo])},
)
