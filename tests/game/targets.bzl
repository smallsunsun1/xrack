"""Game targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_library")

def game_targets():
    xr_ui_library(
        name = "batch_queries_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "mlir/cases/batch_queries.xr",
    )

    xr_ui_library(
        name = "game_dispatch_ui",
        src = "mlir/cases/game_dispatch.xr",
    )

    xr_ui_library(
        name = "game_queries_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "mlir/cases/game_queries.xr",
    )

    xr_ui_library(
        name = "spatial_queries_ui",
        visibility = ["//benchmarks:__pkg__"],
        src = "mlir/cases/spatial_queries.xr",
    )

    rust_test(
        name = "game_queries_test",
        size = "small",
        srcs = [
            "game/game_queries_test.rs",
            "game/spatial_queries_test.rs",
        ],
        crate_root = "game/game_queries_test.rs",
        compile_data = [
            "mlir/cases/batch_queries.xr",
            "mlir/cases/game_dispatch.xr",
            "mlir/cases/game_queries.xr",
            "mlir/cases/spatial_queries.xr",
        ],
        edition = "2024",
        deps = [
            ":query_fixtures",
            ":batch_queries_ui",
            ":game_dispatch_ui",
            ":game_queries_ui",
            ":spatial_queries_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )

    rust_test(
        name = "engine_test",
        srcs = ["game/engine_test.rs"],
        env = {"XRACK_SKIN": "$(rootpath //examples/puzzle3d:models/skinned-panel.glb)"},
        data = ["//examples/puzzle3d:models/skinned-panel.glb"],
        compile_data = ["rendering/custom/custom_render.xr", "support/city/viewport.xr"],
        edition = "2024",
        tags = ["local", "manual", "no-sandbox", "requires-gpu"],
        deps = [
            ":city_load",
            ":city_ui",
            ":projection_fixtures",
            ":custom_render_ui",
            "//crates/xrack:xrack_with_game",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-scene-import:xrack_scene_import",
            "@crates//:pollster",
            "@crates//:wgpu",
        ],
    )
