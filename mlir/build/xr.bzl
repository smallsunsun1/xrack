"""TableGen and native libraries for the XR UI dialect."""

load("@llvm-project//mlir:tblgen.bzl", "gentbl_cc_library")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_rust//rust:defs.bzl", "rust_binary")

def _xr_tables():
    rust_binary(
        name = "item_kind_tablegen",
        srcs = ["tools/xrack-tblgen/item_kind_tablegen.rs"],
        edition = "2024",
        deps = ["//crates/xrack-syntax:xrack_syntax"],
    )

    rust_binary(
        name = "native_calls",
        srcs = ["tools/xrack-tblgen/native_calls.rs"],
        edition = "2024",
        deps = ["//crates/xrack-syntax:xrack_syntax"],
    )

    native.genrule(
        name = "native_calls_inc",
        outs = ["include/xrack/Dialect/XR/IR/XrackNativeCalls.inc"],
        cmd = "$(location :native_calls) > $@",
        tools = [":native_calls"],
    )

    rust_binary(
        name = "item_schema",
        srcs = ["tools/xrack-tblgen/item_schema.rs"],
        edition = "2024",
        deps = [
            "//crates/xrack-ir:xrack_ir",
            "//crates/xrack-syntax:xrack_syntax",
            "@crates//:serde_json",
        ],
    )

    native.genrule(
        name = "item_schema_inc",
        outs = ["include/xrack/Dialect/XR/IR/XrackItemSchema.inc"],
        cmd = "$(location :item_schema) > $@",
        tools = [":item_schema"],
    )

    native.genrule(
        name = "item_kind_td",
        outs = ["include/xrack/Dialect/XR/IR/XrackItemKinds.td"],
        cmd = "$(location :item_kind_tablegen) > $@",
        tools = [":item_kind_tablegen"],
    )

    gentbl_cc_library(
        name = "xrack_inc_gen",
        includes = ["include"],
        tbl_outs = {
            "include/xrack/Dialect/XR/IR/XrackAttrs.cpp.inc": ["-gen-attrdef-defs", "-attrdefs-dialect=xr"],
            "include/xrack/Dialect/XR/IR/XrackAttrs.h.inc": ["-gen-attrdef-decls", "-attrdefs-dialect=xr"],
            "include/xrack/Dialect/XR/IR/XrackEnums.cpp.inc": ["-gen-enum-defs"],
            "include/xrack/Dialect/XR/IR/XrackEnums.h.inc": ["-gen-enum-decls"],
            "include/xrack/Dialect/XR/IR/XrackDialect.cpp.inc": [
                "-gen-dialect-defs",
                "-dialect=xr",
            ],
            "include/xrack/Dialect/XR/IR/XrackDialect.h.inc": [
                "-gen-dialect-decls",
                "-dialect=xr",
            ],
            "include/xrack/Dialect/XR/IR/XrackOps.cpp.inc": ["-gen-op-defs"],
            "include/xrack/Dialect/XR/IR/XrackOps.h.inc": ["-gen-op-decls"],
            "include/xrack/Dialect/XR/IR/XrackTypes.cpp.inc": [
                "-gen-typedef-defs",
                "-typedefs-dialect=xr",
            ],
            "include/xrack/Dialect/XR/IR/XrackTypes.h.inc": [
                "-gen-typedef-decls",
                "-typedefs-dialect=xr",
            ],
        },
        tblgen = "@llvm-project//mlir:mlir-tblgen",
        td_file = "include/xrack/Dialect/XR/IR/Xrack.td",
        td_srcs = [
            ":item_kind_td",
            "@llvm-project//mlir:include/mlir/IR/EnumAttr.td",
        ],
        deps = [
            "@llvm-project//mlir:OpBaseTdFiles",
            "@llvm-project//mlir:SideEffectInterfacesTdFiles",
        ],
    )

    gentbl_cc_library(
        name = "xrack_passes_inc_gen",
        includes = ["include"],
        tbl_outs = {"include/xrack/Dialect/XR/Transforms/Passes.h.inc": [
            "-gen-pass-decls",
            "-name=Xrack",
        ]},
        tblgen = "@llvm-project//mlir:mlir-tblgen",
        td_file = "include/xrack/Dialect/XR/Transforms/Passes.td",
        deps = ["@llvm-project//mlir:PassBaseTdFiles"],
    )

def xr_libraries(name):
    """Declare the XR dialect, property analysis, transforms and pass pipeline.

    Args:
        name: Name of the XR pipeline library.
    """
    _xr_tables()
    cc_library(
        name = "xrack_dialect",
        includes = ["include"],
        srcs = [
            "lib/Dialect/XR/IR/Verify/Actions.cc",
            "lib/Dialect/XR/IR/Verify/Callbacks.cc",
            "lib/Dialect/XR/IR/Verify/Controls.cc",
            "lib/Dialect/XR/IR/Verify/Controls.h",
            "lib/Dialect/XR/IR/Verify/Element.cc",
            "lib/Dialect/XR/IR/Verify/Element.h",
            "lib/Dialect/XR/IR/Verify/ElementBindings.cc",
            "lib/Dialect/XR/IR/Verify/ElementControls.cc",
            "lib/Dialect/XR/IR/Verify/Geometry.cc",
            "lib/Dialect/XR/IR/Verify/ItemSchema.cc",
            ":item_schema_inc",
            ":native_calls_inc",
            "lib/Dialect/XR/IR/Verify/Literals.cc",
            "lib/Dialect/XR/IR/Verify/Module.h",
            "lib/Dialect/XR/IR/Verify/Physics.cc",
            "lib/Dialect/XR/IR/Verify/Records.cc",
            "lib/Dialect/XR/IR/Verify/References.cc",
            "lib/Dialect/XR/IR/XrackDialect.cc",
        ],
        hdrs = [
            "include/xrack/Dialect/XR/IR/ItemSchema.h",
            "include/xrack/Dialect/XR/IR/XrackDialect.h",
        ],
        linkstatic = True,
        deps = [
            ":xrack_inc_gen",
            "@llvm-project//llvm:Support",
            "@llvm-project//mlir:IR",
            "@llvm-project//mlir:SideEffectInterfaces",
        ],
    )

    cc_library(
        name = "xrack_analysis",
        srcs = ["lib/Dialect/XR/Analysis/PropertyAnalysis.cc"],
        hdrs = ["include/xrack/Dialect/XR/Analysis/PropertyAnalysis.h"],
        includes = ["include"],
        linkstatic = True,
        deps = [
            ":xrack_dialect",
            "@llvm-project//llvm:Support",
            "@llvm-project//mlir:IR",
        ],
    )

    cc_library(
        name = "xrack_transforms",
        includes = ["include"],
        srcs = [
            "lib/Dialect/XR/Transforms/ConstantFolding.cc",
            "lib/Dialect/XR/Transforms/Expressions.cc",
            "lib/Dialect/XR/Transforms/GameDispatch.cc",
            "lib/Dialect/XR/Transforms/GameLoops.cc",
            "lib/Dialect/XR/Transforms/GameQueries.cc",
            "lib/Dialect/XR/Transforms/GeometryFolding.cc",
            "lib/Dialect/XR/Transforms/Properties.cc",
            "lib/Dialect/XR/Transforms/Records.cc",
            "lib/Dialect/XR/Transforms/RewriteUtils.cc",
            "lib/Dialect/XR/Transforms/RewriteUtils.h",
            "lib/Dialect/XR/Transforms/ScenePlan.cc",
            "lib/Dialect/XR/Transforms/SpatialQueries.cc",
            "lib/Dialect/XR/Transforms/States.cc",
            "lib/Dialect/XR/Transforms/VisualCache.cc",
            "lib/Dialect/XR/Transforms/Visuals.cc",
        ],
        hdrs = ["include/xrack/Dialect/XR/Transforms/Passes.h"],
        linkstatic = True,
        deps = [
            ":xrack_dialect",
            ":xrack_passes_inc_gen",
            ":xrack_analysis",
            "@llvm-project//llvm:Support",
            "@llvm-project//mlir:IR",
            "@llvm-project//mlir:Pass",
            "@llvm-project//mlir:SideEffectInterfaces",
            "@llvm-project//mlir:TransformUtils",
            "@llvm-project//mlir:Transforms",
        ],
    )

    cc_library(
        name = name,
        srcs = ["lib/Pass/XrackPipeline.cc"],
        hdrs = ["include/xrack/Pass/XrackPipeline.h"],
        includes = ["include"],
        linkstatic = True,
        deps = [
            ":xrack_transforms",
            "@llvm-project//mlir:Pass",
            "@llvm-project//mlir:Transforms",
        ],
    )
