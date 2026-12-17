include "mlir/IR/OpBase.td"

def XRG_Dialect : Dialect {
  let name = "xrg";
  let cppNamespace = "::xrg";
  let summary = "XRack irradiance subgraph scheduling experiment";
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
