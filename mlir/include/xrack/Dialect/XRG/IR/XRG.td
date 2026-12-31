include "mlir/IR/OpBase.td"

def XRG_Dialect : Dialect {
  let name = "xrg";
  let cppNamespace = "::xrg";
  let summary = "XRack render graph planning and specialization";
}

class XRG_Op<string mnemonic> : Op<XRG_Dialect, mnemonic>;

// i32 identifies a version of the parameter buffer. i64 identifies the
// irradiance produced by a dispatch, not a host pointer or a device handle.
def XRG_InitialOp : XRG_Op<"initial"> {
  let results = (outs I32:$grid);
}
def XRG_CopyOp : XRG_Op<"copy"> {
  let arguments = (ins I32Attr:$level);
  let results = (outs I32:$grid);
}
def XRG_InjectOp : XRG_Op<"inject"> {
  let arguments = (ins I32:$grid);
  let results = (outs I64:$light);
}
def XRG_BounceOp : XRG_Op<"bounce"> {
  let arguments = (ins I32:$grid, I64:$light, I32Attr:$index);
  let results = (outs I64:$next);
}
def XRG_AccumulateOp : XRG_Op<"accumulate"> {
  let arguments = (ins I32:$grid, I64:$light);
}
// An observable exit use. A following particle/draw pass expects grid zero.
def XRG_ExportOp : XRG_Op<"export"> {
  let arguments = (ins I32:$grid);
}

// Final propagation consumed exclusively by the same cell's history store.
def XRG_FinishOp : XRG_Op<"finish"> {
  let arguments = (ins I32:$grid, I64:$light, I32Attr:$index);
}

// A versioned task result is an ordering token. Inputs may fan out into
// arbitrary Rust-defined branches and need not describe lighting.
// Kind 5 marks a pure unary image filter with an optional imported input.
// Kinds 6,7,8 respectively certify the shadow sample pattern, clustered
// light count and a standard forward receiver. A zero weight preserves
// input order unless another dependency has a longer critical path.
def XRG_TaskOp : XRG_Op<"task"> {
  let arguments = (ins Variadic<I32>:$inputs, I32Attr:$id, I32Attr:$phase,
                       I32Attr:$kind, I32Attr:$parameter, I32Attr:$weight, StrAttr:$label);
  let results = (outs I32:$token);
}
def XRG_OutputsOp : XRG_Op<"outputs"> {
  let arguments = (ins Variadic<I32>:$roots);
}

// Immutable image versions, in declaration order. Kernel and storage are
// graph-local equivalence classes. Zero disables merging or denotes an
// externally supplied destination, respectively.
def XRG_ImageOp : XRG_Op<"image"> {
  let arguments = (ins Variadic<I32>:$inputs, I32Attr:$id, I32Attr:$kernel,
                       I32Attr:$storage, BoolAttr:$fusible);
  let results = (outs I32:$image);
}

// Linear regions submitted by the packager and by a live feature use
// identical stage costs. A barrier must remain a one-stage program.
def XRG_ProgramStageOp : XRG_Op<"program_stage"> {
  let arguments = (ins I32Attr:$expressions, I32Attr:$samples, BoolAttr:$eligible);
}
def XRG_ProgramBudgetOp : XRG_Op<"program_budget"> {
  let arguments = (ins I32Attr:$lanes, BoolAttr:$raster);
}

// One immutable row buffer can feed several image readers. A transfer
// boundary retains host-visible writes, exports and explicit dependencies.
def XRG_RowsOp : XRG_Op<"rows"> {
  let arguments = (ins I32Attr:$id);
  let results = (outs I32:$buffer);
}
def XRG_StoreRowsOp : XRG_Op<"store_rows"> {
  let arguments = (ins I32:$buffer, I32Attr:$layout, BoolAttr:$imported,
                       BoolAttr:$exported, BoolAttr:$dedicated, BoolAttr:$ordered);
  let results = (outs I32:$image);
}
def XRG_LoadRowsOp : XRG_Op<"load_rows"> {
  let arguments = (ins I32:$image, I32Attr:$layout, BoolAttr:$ordered);
  let results = (outs I32:$buffer);
}

// Frame declarations. Resource classes are target-verified descriptor
// equivalence classes. Class zero has no reusable backing. Buffer coordinates
// are bytes and texture coordinates are layer * mip_count + mip.
def XRG_ResourceOp : XRG_Op<"resource"> {
  let arguments = (ins I32Attr:$id, I32Attr:$storage, I64Attr:$units,
                       I64Attr:$bytes, StrAttr:$label);
  let results = (outs I64:$allocation);
}
def XRG_ViewOp : XRG_Op<"view"> {
  let arguments = (ins I64:$allocation, I64Attr:$start, I64Attr:$limit,
                       I64Attr:$bytes);
  let results = (outs I64:$slice);
}
def XRG_AccessOp : XRG_Op<"access"> {
  let arguments = (ins I32:$task, I64:$slice, I32Attr:$state,
                       BoolAttr:$reads, BoolAttr:$writes);
}
// Exported versions extend through the end of the frame. Their writers
// remain live even without an in-frame reader. Empty imports have no writer.
def XRG_HistoryOp : XRG_Op<"history"> {
  let arguments = (ins I64:$allocation, Variadic<I32>:$writers,
                       BoolAttr:$imported, BoolAttr:$exported);
}
// A barrier orders two live tasks. An obsolete writer retained only by
// a write-after-write hazard is not a liveness root.
def XRG_BarrierOp : XRG_Op<"barrier"> {
  let arguments = (ins I32:$producer, I32:$consumer);
}
def XRG_ProfileOp : XRG_Op<"profile"> {
  let arguments = (ins I32:$task, I64Attr:$nanoseconds);
}

// A lowered variant contains one queue instruction per live task and
// explicit storage reuse proofs. Times are unit costs without a profile.
def XRG_QueueOp : XRG_Op<"queue"> {
  let arguments = (ins I32:$task, I32Attr:$lane, I64Attr:$ready,
                       I64Attr:$critical);
}
def XRG_AliasOp : XRG_Op<"alias"> {
  let arguments = (ins I64:$previous, I64:$next);
}
def XRG_VariantOp : XRG_Op<"variant"> {
  let arguments = (ins I64Attr:$span, I64Attr:$allocated,
                       I64Attr:$reads, I64Attr:$writes,
                       I32Attr:$waits, BoolAttr:$measured);
}
