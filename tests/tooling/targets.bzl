"""Tooling targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_library")

def tooling_targets():
    xr_ui_library(
        name = "ui_log",
        src = "tooling/ui_log.xr",
    )

    rust_test(
        name = "ui_log_test",
        size = "small",
        srcs = ["tooling/ui_log_test.rs"],
        compile_data = ["tooling/ui_log.xr"],
        edition = "2024",
        deps = [
            ":ui_log",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
            "@crates//:tracing",
            "@crates//:tracing-subscriber",
        ],
    )

    rust_test(
        name = "ui_replay_test",
        size = "small",
        srcs = [
            "tooling/ui_replay_test.rs",
        ],
        compile_data = [
            "tooling/async_search_replay.json",
            "tooling/async_search_scene.json",
            "tooling/ui_replay_report.html",
            "//examples/async_demo:async.xr",
        ],
        edition = "2024",
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:async_ui",
            "//examples/async_demo:search_completion",
            "//examples/async_demo:trace_capture",
            "@crates//:serde",
            "@crates//:serde_json",
            "@crates//:tracing",
            "@crates//:tracing-subscriber",
        ],
    )

    rust_test(
        name = "ui_motion_timeline_test",
        size = "small",
        srcs = ["tooling/ui_motion_timeline_test.rs"],
        compile_data = [
            "tooling/ui_motion_report.html",
            "//examples/layout:layout.xr",
        ],
        edition = "2024",
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
            "//examples/async_demo:trace_capture",
            "//examples/layout:layout_ui",
            "@crates//:pollster",
            "@crates//:serde",
            "@crates//:serde_json",
            "@crates//:tracing",
            "@crates//:tracing-subscriber",
            "@crates//:wgpu",
        ],
    )
