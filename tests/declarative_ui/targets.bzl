"""Declarative ui targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")
load("//bazel:xrack.bzl", "xr_ui_test")

def declarative_ui_targets():
    native.genrule(
        name = "declarative_ui_aot_source",
        srcs = [
            "declarative_ui/counter.xr",
            "declarative_ui/test-case.xr",
            "declarative_ui/tst_counter.xr",
            "//crates/xrack:ui/test_case.xr",
        ],
        outs = ["declarative_ui_aot.rs"],
        cmd = "$(location //crates/xrack-compiler:xrackc) --emit ui-test-rust $(location declarative_ui/tst_counter.xr) -o $@",
        tools = ["//crates/xrack-compiler:xrackc"],
    )

    rust_test(
        name = "declarative_ui_aot_test",
        size = "small",
        srcs = [":declarative_ui_aot_source"],
        crate_root = "declarative_ui_aot.rs",
        edition = "2024",
        deps = [
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    native.genrule(
        name = "declarative_timeline_aot_source",
        srcs = [
            "declarative_ui/clock.xr",
            "declarative_ui/tst_timeline.xr",
            "//crates/xrack:ui/test_case.xr",
        ],
        outs = ["declarative_timeline_aot.rs"],
        cmd = "$(location //crates/xrack-compiler:xrackc) --emit ui-test-rust $(location declarative_ui/tst_timeline.xr) -o $@",
        tools = ["//crates/xrack-compiler:xrackc"],
    )

    rust_test(
        name = "declarative_timeline_aot_test",
        size = "small",
        srcs = [":declarative_timeline_aot_source"],
        crate_root = "declarative_timeline_aot.rs",
        edition = "2024",
        deps = [
            "//crates/xrack-runtime:xrack_runtime",
            "//crates/xrack-testing:xrack_testing",
        ],
    )

    xr_ui_test(
        name = "declarative_mobile_aot_test",
        src = "declarative_ui/tst_mobile.xr",
        sources = [
            "declarative_ui/mobile.xr",
            "declarative_ui/test-case.xr",
            "//crates/xrack:ui/test_case.xr",
        ],
    )

    rust_test(
        name = "declarative_ui_cli_test",
        size = "small",
        srcs = ["declarative_ui/declarative_ui_cli_test.rs"],
        data = [
            "declarative_ui/counter.xr",
            "declarative_ui/counter.xrtest",
            "declarative_ui/mobile.xr",
            "declarative_ui/tst_mobile.xr",
            "declarative_ui/test-case.xr",
            "declarative_ui/tst_counter.xr",
            "declarative_ui/clock.xr",
            "declarative_ui/tst_timeline.xr",
            "//crates/xrack:ui/test_case.xr",
            "//crates/xrack-compiler:xrackc",
        ],
        edition = "2024",
        env = {
            "XRACK_TEST_COMPILER": "$(rlocationpath //crates/xrack-compiler:xrackc)",
            "XRACK_TEST_SCENARIO": "$(rlocationpath declarative_ui/counter.xrtest)",
        },
        deps = [
            "@crates//:serde_json",
            "@rules_rust//rust/runfiles",
        ],
    )
