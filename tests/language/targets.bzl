"""Language targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_library")

def language_targets():
    xr_ui_library(
        name = "signals_ui",
        src = "language/signals.xr",
    )

    xr_ui_library(
        name = "signals_live",
        src = "language/signals.xr",
        live_reload = True,
    )

    rust_test(
        name = "signals_test",
        srcs = ["language/signals_test.rs"],
        compile_data = ["language/signals.xr"],
        data = ["language/signals.xr"],
        edition = "2024",
        deps = [
            ":signals_live",
            ":signals_ui",
            "//crates/xrack-testing:xrack_testing",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )

    xr_ui_library(
        name = "dsl_features_ui",
        src = "language/dsl_features.xr",
    )

    rust_test(
        name = "dsl_features_test",
        srcs = ["language/dsl_features_test.rs"],
        compile_data = ["language/dsl_features.xr"],
        edition = "2024",
        deps = [
            ":dsl_features_ui",
            "//crates/xrack-testing:xrack_testing",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )

    xr_ui_library(
        name = "expressions_ui",
        src = "language/expressions.xr",
    )

    xr_ui_library(
        name = "constant_record_ui",
        src = "mlir/cases/constant_record.xr",
    )

    rust_test(
        name = "expressions_test",
        srcs = ["language/expressions_test.rs"],
        edition = "2024",
        deps = [
            ":constant_record_ui",
            ":expressions_ui",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )

    xr_ui_library(
        name = "property_ownership_ui",
        src = "language/property_ownership.xr",
    )

    rust_test(
        name = "property_ownership_test",
        size = "small",
        srcs = ["language/property_ownership_test.rs"],
        compile_data = ["language/property_ownership.xr"],
        edition = "2024",
        deps = [
            ":property_ownership_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-layout:xrack_layout",
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    xr_ui_library(
        name = "enum_payload_ui",
        src = "language/enum_payload.xr",
    )

    rust_test(
        name = "enum_payload_test",
        size = "small",
        srcs = ["language/enum_payload_test.rs"],
        compile_data = ["language/enum_payload.xr"],
        edition = "2024",
        deps = [
            ":enum_payload_ui",
            "//crates/xrack-compiler:xrack_compiler",
            "//crates/xrack-interpreter:xrack_interpreter",
            "//crates/xrack-runtime:xrack_runtime",
        ],
    )
