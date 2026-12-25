"""Mlir targets in the //tests package."""

load("@rules_rust//rust:defs.bzl", "rust_test")

def mlir_targets():
    rust_test(
        name = "mlir_pass_test",
        size = "small",
        srcs = ["mlir/mlir_pass_test.rs"],
        edition = "2024",
        deps = ["//crates/xrack-compiler:xrack_compiler"],
    )

    native.filegroup(
        name = "mlir_filecheck_cases",
        srcs = native.glob(["mlir/cases/*.mlir", "mlir/cases/*.xr"]),
    )

    rust_test(
        name = "mlir_lsp_test",
        size = "small",
        srcs = ["mlir/mlir_lsp_test.rs"],
        data = ["//mlir:xrack-mlir-lsp-server"],
        edition = "2024",
        env = {"XRACK_MLIR_LSP": "$(rlocationpath //mlir:xrack-mlir-lsp-server)"},
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "@crates//:serde_json",
            "@rules_rust//rust/runfiles",
        ],
    )

    rust_test(
        name = "mlir_filecheck_test",
        size = "small",
        srcs = ["mlir/mlir_filecheck_test.rs"],
        data = [
            ":mlir_filecheck_cases",
            "@llvm-project//llvm:FileCheck",
        ],
        edition = "2024",
        env = {
            "XRACK_FILECHECK": "$(rlocationpath @llvm-project//llvm:FileCheck)",
            "XRACK_FILECHECK_CASES": "$(rlocationpaths :mlir_filecheck_cases)",
        },
        deps = [
            "//crates/xrack-compiler:xrack_compiler",
            "@rules_rust//rust/runfiles",
        ],
    )
