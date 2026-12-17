"""Build the two experimental dialects separately from the production XR pipeline."""

load("@llvm-project//mlir:tblgen.bzl", "gentbl_cc_library", "gentbl_filegroup")
load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

_RENDER_CLIENTS = ["//mlir/bindings/rust:__pkg__", "//mlir/xrg:__pkg__"]
_LLVM = "@llvm-project//llvm:Support"
_IR = "@llvm-project//mlir:IR"
_PASS = "@llvm-project//mlir:Pass"
_CAPI = "@llvm-project//mlir:CAPIIR"

def _dialect(name, transforms, transform_headers = []):
    key = name.lower()
    prefix = "include/xrack/Dialect/" + name + "/"
    ir = prefix + "IR/" + name
    td = ir + ".td"
    td_deps = ["@llvm-project//mlir:OpBaseTdFiles"]
    ir_deps = [_LLVM, _IR]
    if name == "XRS":
        td_deps.append("@llvm-project//mlir:SideEffectInterfacesTdFiles")
        ir_deps.append("@llvm-project//mlir:SideEffectInterfaces")
    source = "lib/Dialect/" + name + "/"
    native.exports_files([td], visibility = _RENDER_CLIENTS)
    gentbl_cc_library(
        name = key + "_inc",
        tbl_outs = {
            ir + "Dialect.cpp.inc": ["-gen-dialect-defs", "-dialect=" + key],
            ir + "Dialect.h.inc": ["-gen-dialect-decls", "-dialect=" + key],
            ir + "Ops.cpp.inc": ["-gen-op-defs"],
            ir + "Ops.h.inc": ["-gen-op-decls"],
        },
        tblgen = "@llvm-project//mlir:mlir-tblgen",
        td_file = td,
        tags = ["manual"],
        deps = td_deps,
    )
    cc_library(
        name = key + "_dialect",
        srcs = [source + "IR/" + name + "Dialect.cc"],
        hdrs = [ir + "Dialect.h"] + ([prefix + "IR/Indexing.h"] if name == "XRS" else []),
        includes = ["include"],
        tags = ["manual"],
        deps = [":" + key + "_inc"] + ir_deps,
    )
    cc_library(
        name = key + "_transforms",
        srcs = [source + "Transforms/" + t + ".cc" for t in transforms],
        hdrs = [prefix + "Transforms/" + h for h in ["Passes.h"] + transform_headers],
        includes = ["include"],
        linkstatic = True,
        tags = ["manual"],
        deps = [":" + key + "_dialect", _LLVM, _IR, _PASS],
    )
    gentbl_filegroup(
        name = key + "_native_builders",
        visibility = ["//mlir/xrg:__pkg__"],
        tbl_outs = {
            "include/xrack-c/" + key + "_ops.h": ["-emit=header"],
            "include/xrack-c/" + key + "_ops.cpp.inc": ["-emit=native"],
        },
        tblgen = ":rust-op-tblgen",
        td_file = td,
        tags = ["manual"],
        deps = td_deps,
    )

def render_libraries(name):
    """Declare the native renderer libraries within the //mlir package.

    Args:
        name: Name of the native render C ABI library.
    """
    cc_binary(
        name = "rust-op-tblgen",
        srcs = ["tools/rust-op-tblgen/main.cc"],
        tags = ["manual"],
        visibility = _RENDER_CLIENTS,
        deps = [_LLVM, "@llvm-project//llvm:TableGen"],
    )
    _dialect(
        "XRG",
        ["Schedule", "Images", "FilterChains", "SpecializeReceiver", "SpecializeLighting", "Lighting", "AssignScratch"],
        transform_headers = ["SpecializeLighting.h"],
    )
    _dialect("XRS", ["ContractStencil", "PixelFusion", "TileFilters"])
    native.exports_files(["include/xrack/Target/Naga/Schedule.td"], visibility = _RENDER_CLIENTS)
    gentbl_filegroup(
        name = "schedule_inc",
        tbl_outs = {"include/xrack/Target/Naga/Schedule.h.inc": ["-emit=schedule-cpp"]},
        tblgen = ":rust-op-tblgen",
        td_file = "include/xrack/Target/Naga/Schedule.td",
        tags = ["manual"],
    )

    cc_library(
        name = "render_pipelines",
        srcs = ["lib/Pass/RenderPipelines.cc"],
        hdrs = ["include/xrack/Pass/RenderPipelines.h"],
        includes = ["include"],
        tags = ["manual"],
        deps = [":xrg_transforms", ":xrs_transforms", _LLVM, _PASS, "@llvm-project//mlir:Transforms"],
    )
    cc_library(
        name = "xrg_bytecode",
        srcs = ["lib/Target/ExecutionPlan/Bytecode.cc"],
        hdrs = ["include/xrack/Target/ExecutionPlan/Bytecode.h"],
        includes = ["include"],
        tags = ["manual"],
        deps = [":xrg_dialect", _LLVM, _IR],
    )
    cc_library(
        name = "xrs_instructions",
        srcs = ["lib/Target/Naga/Instructions.cc"],
        hdrs = ["include/xrack/Target/Naga/Instructions.h", "include/xrack-c/ShaderIR.h"],
        visibility = _RENDER_CLIENTS,
        includes = ["include"],
        linkstatic = True,
        tags = ["manual"],
        deps = [":xrs_dialect", _LLVM, _IR],
    )
    cc_library(
        name = "render_targets",
        tags = ["manual"],
        visibility = _RENDER_CLIENTS,
        deps = [
            ":render_pipelines",
            ":xrg_bytecode",
            ":xrs_instructions",
        ],
    )
    native.exports_files(["include/xrack-c/Render.h", "include/xrack-c/ShaderIR.h"], visibility = _RENDER_CLIENTS)
    cc_library(
        name = name,
        srcs = [
            "lib/CAPI/RenderGraph.cc",
            "lib/CAPI/Shader.cc",
            "lib/Target/Naga/Lower.cc",
            "lib/Target/Naga/Schedule.cc",
            "lib/Dialect/XRS/Transforms/Workgroup.cc",
            "lib/Dialect/XRS/Transforms/Window.cc",
        ],
        hdrs = [
            "include/xrack-c/Render.h",
            "include/xrack/Target/Naga/Schedule.h",
            ":schedule_inc",
            ":xrg_native_builders",
            ":xrs_native_builders",
        ],
        includes = ["include"],
        linkstatic = True,
        tags = ["manual"],
        visibility = _RENDER_CLIENTS,
        deps = [
            ":render_targets",
            ":xrg_dialect",
            ":xrs_dialect",
            ":xrg_transforms",
            _LLVM,
            "@llvm-project//mlir:ArithDialect",
            "@llvm-project//mlir:FuncDialect",
            "@llvm-project//mlir:MathDialect",
            "@llvm-project//mlir:GPUDialect",
            "@llvm-project//mlir:MemRefDialect",
            "@llvm-project//mlir:SCFDialect",
            "@llvm-project//mlir:SCFUtils",
            "@llvm-project//mlir:VectorDialect",
            "@llvm-project//mlir:Transforms",
            _CAPI,
            _IR,
            _PASS,
        ],
    )

    native.filegroup(
        name = "xrg_opt_sources",
        srcs = [
            "tools/xrg-opt/ShaderTemplates.cc",
            "tools/xrg-opt/ShaderTemplates.h",
            "tools/xrg-opt/main.cc",
        ],
        visibility = ["//mlir/xrg:__pkg__"],
    )
    native.exports_files(["benchmarks/plan_bench.rs"], visibility = ["//mlir/xrg:__pkg__"])
