"""Compiler targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")

def compiler_targets():
    rust_test(
        name = "compiler_test",
        srcs = ["compiler/compiler_navigation.rs", "compiler/compiler_test.rs"] + native.glob(["compiler/cases/*.rs"]),
        crate_root = "compiler/compiler_test.rs",
        compile_data = [
            "language/expressions.xr",
            "//examples/layout:fonts/demo.ttc",
            "//examples/media:assets/nine-slice.svg",
            "//examples/media:assets/pulse.gif",
        ],
        edition = "2024",
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
        ],
    )
