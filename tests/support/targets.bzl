"""Support targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_library")
load("//bazel:xrack.bzl", "xr_ui_groups", "xr_ui_library")

def support_targets():
    rust_library(
        name = "gpu_readback",
        testonly = True,
        srcs = ["support/gpu_readback.rs"],
        edition = "2024",
        visibility = ["//benchmarks:__pkg__", "//examples/agent-workbench:__pkg__", "//examples/charts:__pkg__"],
        deps = [
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "@crates//:wgpu",
        ],
    )

    rust_library(
        name = "parity_support",
        testonly = True,
        srcs = ["support/parity_support.rs"],
        edition = "2024",
        visibility = ["//visibility:public"],
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    xr_ui_groups(
        name = "table_workload",
        visibility = ["//benchmarks:__pkg__"],
        src = "support/table_workload.xr",
        groups = {
            "ui": ["TableWorkload"],
            "probes": ["TraceTable", "PropertyEffectProbe"],
        },
    )

    rust_library(
        name = "control_matrix",
        testonly = True,
        srcs = ["support/control_matrix.rs"],
        edition = "2024",
        deps = [
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    rust_library(
        name = "paint_fixtures",
        testonly = True,
        srcs = ["support/paint.rs"],
        edition = "2024",
        visibility = ["//benchmarks:__pkg__"],
        deps = [
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )

    rust_library(
        name = "table_workload",
        testonly = True,
        srcs = ["support/table_workload.rs"],
        edition = "2024",
        compile_data = ["support/table_workload.xr"],
        visibility = ["//benchmarks:__pkg__"],
        deps = [
            ":table_workload_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    rust_library(
        name = "query_fixtures",
        testonly = True,
        srcs = ["support/query_fixtures.rs"],
        edition = "2024",
        compile_data = ["mlir/cases/batch_queries.xr", "mlir/cases/game_queries.xr", "mlir/cases/spatial_queries.xr"],
        visibility = ["//benchmarks:__pkg__"],
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
        ],
    )

    xr_ui_library(
        name = "city_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "support/city/viewport.xr",
    )

    rust_library(
        name = "city_load",
        visibility = ["//benchmarks:__pkg__"],
        srcs = native.glob(["support/city/*.rs"]),
        crate_root = "support/city/lib.rs",
        edition = "2024",
        tags = ["manual"],
        deps = [
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
        ],
    )

    native.exports_files(["support/city/viewport.xr"], visibility = ["//benchmarks:__pkg__"])

    rust_library(
        name = "projection_fixtures",
        testonly = True,
        srcs = ["support/projection.rs"],
        edition = "2024",
        visibility = ["//benchmarks:__pkg__"],
        deps = [
            ":custom_render_ui",
            "//crates/xrack:xrack_with_game",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )
