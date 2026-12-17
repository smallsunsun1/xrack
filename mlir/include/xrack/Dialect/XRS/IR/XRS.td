include "mlir/IR/OpBase.td"
include "mlir/Interfaces/SideEffectInterfaces.td"

def XRS_Dialect : Dialect {
  let name = "xrs";
  let cppNamespace = "::xrs";
  let summary = "Typed SSA for XRack compute and fragment kernels";
}

class XRS_Op<string mnemonic, list<Trait> traits = []> :
    Op<XRS_Dialect, mnemonic, traits>;
// Make vector parameters available to non-C++ TableGen backends too.
class XRS_Vector<int lanes, Type element> :
    FixedVectorOfLengthAndType<[lanes], [element]> {
  int rustLanes = lanes;
  Type rustElement = element;
}
def Cell : XRS_Vector<3, I32>;
def RGB : XRS_Vector<3, F32>;
def RGBA : XRS_Vector<4, F32>;

def XRS_CellOp : XRS_Op<"cell"> {
  let results = (outs Cell:$position);
}
// Grid-local loads and six-neighbor stencils.
class XRS_Sample<string mnemonic, Type result> : XRS_Op<mnemonic> {
  let arguments = (ins Cell:$cell);
  let results = (outs result:$value);
}
def XRS_IlluminationOp : XRS_Sample<"illumination", RGBA>;
def XRS_MaterialOp : XRS_Sample<"material", RGB>;
def XRS_SeedOp : XRS_Sample<"load_seed", RGBA>;
def XRS_AlbedoOp : XRS_Sample<"load_material", RGB>;
def XRS_SolutionOp : XRS_Sample<"load_solution", RGBA>;
def XRS_HistoryOp : XRS_Sample<"load_history", RGBA>;
def XRS_GatherOp : XRS_Op<"gather6"> {
  let arguments = (ins Cell:$cell, BoolAttr:$fromSeed);
  let results = (outs RGB:$sum);
}

class XRS_Unary<string mnemonic, Type src, Type dst, list<Trait> traits = []> :
    XRS_Op<mnemonic, traits> {
  let arguments = (ins src:$arg);
  let results = (outs dst:$value);
}
def XRS_ColorOp : XRS_Unary<"rgb", RGBA, RGB, [Pure]>;
def XRS_AlphaOp : XRS_Unary<"alpha", RGBA, F32, [Pure]>;
def XRS_ReflectOp : XRS_Unary<"reflect", RGB, RGB>;
// The scratch round trip and barrier cannot be optimized away.
def XRS_RoundOp : XRS_Unary<"round_workgroup", RGBA, RGBA>;

class XRS_Binary<string mnemonic, Type lhsType, Type rhsType, Type dst,
                 list<Trait> traits = []> : XRS_Op<mnemonic, traits> {
  let arguments = (ins lhsType:$lhs, rhsType:$rhs);
  let results = (outs dst:$value);
}
def XRS_MulOp : XRS_Binary<"mul", RGB, RGB, RGB, [Pure]>;
def XRS_AddOp : XRS_Binary<"add", RGB, RGB, RGB, [Pure]>;
def XRS_ScaleOp : XRS_Binary<"scale", F32, RGB, RGB, [Pure]>;
def XRS_PackOp : XRS_Binary<"pack", RGB, F32, RGBA, [Pure]>;
def XRS_IndirectOp : XRS_Binary<"indirect", RGBA, RGBA, RGBA>;
def XRS_BlendOp : XRS_Binary<"blend", RGBA, RGBA, RGBA>;

class XRS_Write<string mnemonic, Type dataType> : XRS_Op<mnemonic> {
  let arguments = (ins Cell:$cell, dataType:$data);
}
def XRS_SaveSeedOp : XRS_Write<"store_seed", RGBA>;
def XRS_SaveAlbedoOp : XRS_Write<"store_material", RGB>;
def XRS_SaveBounceOp : XRS_Write<"store_bounce", RGB>;
def XRS_SaveSolutionOp : XRS_Write<"store_solution", RGBA>;
def XRS_SaveHistoryOp : XRS_Write<"store_history", RGBA>;

// The propagation equation's explicit multiply-add. Keep the coefficient
// on the material side to match the existing Metal kernel's FP32 rounding.
def XRS_FmaOp : XRS_Op<"fma"> {
  let arguments = (ins RGB:$sum, RGB:$coefficient, RGB:$initial);
  let results = (outs RGB:$value);
}

// A pixel program evaluates at one output coordinate. Only the leaves sample
// external textures (including the scene's optional sharpening neighborhood).
// External sampled textures and uniforms are immutable for the entire program.
class XRS_PixelInput<string mnemonic> : XRS_Op<mnemonic, [Pure]> {
  let results = (outs RGBA:$value);
}
def XRS_SceneOp : XRS_PixelInput<"scene">;
def XRS_BloomOp : XRS_PixelInput<"bloom">;
def XRS_FlareOp : XRS_PixelInput<"flare">;
def XRS_BlackOp : XRS_PixelInput<"black">;

def XRS_ChooseOp : XRS_Op<"choose", [Pure]> {
  let arguments = (ins BoolAttr:$enabled, RGBA:$on, RGBA:$off);
  let results = (outs RGBA:$value);
}
def XRS_DisplayOp : XRS_Binary<"display", RGBA, RGBA, RGBA, [Pure]>;
def XRS_DisplayBloomOp : XRS_Op<"display_bloom", [Pure]> {
  let arguments = (ins RGBA:$scene, RGBA:$glow, RGBA:$flare);
  let results = (outs RGBA:$value);
}
def XRS_LutOp : XRS_Unary<"lut", RGBA, RGBA, [Pure]>;
// The host verifies this RGBA helper is independent of resources before use.
def XRS_GradeOp : XRS_Unary<"grade", RGBA, RGBA, [Pure]>;
def XRS_EncodeOp : XRS_Unary<"encode", RGBA, RGBA, [Pure]>;

// A virtual same-extent RGBA32F image, never an implicit precision conversion.
// A required boundary forbids inlining even when its consumer is pointwise.
def XRS_MaterializeOp : XRS_Op<"materialize"> {
  let arguments = (ins RGBA:$arg, BoolAttr:$required);
  let results = (outs RGBA:$value);
}
// Signed texel offsets encoded as i32 attributes, with clamp-to-edge reads.
def XRS_OffsetOp : XRS_Op<"offset", [Pure]> {
  let arguments = (ins RGBA:$image, I32Attr:$dx, I32Attr:$dy);
  let results = (outs RGBA:$value);
}
// The importer proves the effect only samples its input at the current UV.
// Virtual image boundaries may be removed, but half-float conversion must stay.
def XRS_ApplyEffectOp : XRS_Op<"apply_effect", [Pure]> {
  let arguments = (ins RGBA:$input, I32Attr:$stage);
  let results = (outs RGBA:$value);
}
def XRS_HalfColorOp : XRS_Unary<"half_color", RGBA, RGBA, [Pure]>;
def XRS_PresentOp : XRS_Op<"present"> {
  let arguments = (ins RGBA:$color);
}

// Structured filters. An image token names one immutable RGBA16F level.
// A tap samples a clamped bilinear footprint at a signed quarter-texel
// offset from the pixel center mapped by the enclosing filter's stride.
def XRS_ImageInOp : XRS_Op<"image_in"> {
  let arguments = (ins I32Attr:$lanes, I32Attr:$bytes);
  let results = (outs I64:$image);
}
// Integer pixel offsets proven by the Naga importer, in full RGBA.
def XRS_NeighborOp : XRS_Op<"neighbor", [Pure]> {
  let arguments = (ins I64:$image, I32Attr:$dx, I32Attr:$dy);
  let results = (outs RGBA:$color);
}
def XRS_EffectWindowOp : XRS_Op<"effect_window"> {
  let arguments = (ins Variadic<RGBA>:$taps, I32Attr:$first, I32Attr:$count);
  let results = (outs I64:$image);
}
def XRS_TapOp : XRS_Op<"tap", [Pure]> {
  let arguments = (ins I64:$image, I32Attr:$dx4, I32Attr:$dy4);
  let results = (outs RGB:$color);
}
def XRS_HighlightOp : XRS_Unary<"highlight", RGB, RGB, [Pure]>;
def XRS_GainOp : XRS_Op<"gain", [Pure]> {
  let arguments = (ins RGB:$color, I32Attr:$numerator);
  let results = (outs RGB:$value);
}
def XRS_FilterOp : XRS_Op<"filter"> {
  let arguments = (ins RGB:$color, I32Attr:$stride, BoolAttr:$keep);
  let results = (outs I64:$image);
}

// Scalar functions imported from WGSL or declared with typed builders.
// Argument count includes unused parameters. Literals preserve exact f32 bits.
def XRS_SignatureOp : XRS_Op<"signature"> {
  let arguments = (ins I32Attr:$arity);
}
def XRS_ParameterOp : XRS_Op<"parameter", [Pure]> {
  let arguments = (ins I32Attr:$index);
  let results = (outs F32:$value);
}
def XRS_FloatOp : XRS_Op<"float_bits", [Pure]> {
  let arguments = (ins I32Attr:$bits);
  let results = (outs F32:$value);
}
def XRS_FaddOp : XRS_Binary<"fadd", F32, F32, F32, [Pure]>;
def XRS_FsubOp : XRS_Binary<"fsub", F32, F32, F32, [Pure]>;
def XRS_FmulOp : XRS_Binary<"fmul", F32, F32, F32, [Pure]>;
def XRS_FdivOp : XRS_Binary<"fdiv", F32, F32, F32, [Pure]>;
def XRS_FmaxOp : XRS_Binary<"fmax", F32, F32, F32, [Pure]>;
def XRS_FminOp : XRS_Binary<"fmin", F32, F32, F32, [Pure]>;
def XRS_FpowOp : XRS_Binary<"fpow", F32, F32, F32, [Pure]>;
def XRS_FabsOp : XRS_Unary<"fabs", F32, F32, [Pure]>;
def XRS_FnegOp : XRS_Unary<"fneg", F32, F32, [Pure]>;
def XRS_FsqrtOp : XRS_Unary<"fsqrt", F32, F32, [Pure]>;
def XRS_SurfaceOp : XRS_Op<"surface"> {
  let arguments = (ins F32:$value);
}

// A validated WGSL window. i32 SSA values reference typed expressions in
// the parent Naga arena. Only induction variables are arithmetic integers.
// A recipe indexes an immutable expression template in the original function.
def XRS_WindowOp : XRS_Op<"window"> {
  let arguments = (ins I32Attr:$radius, BoolAttr:$predicate);
}
def XRS_LocalF32Op : XRS_Op<"local_f32", [Pure]> {
  let arguments = (ins I32Attr:$slot);
  let results = (outs I32:$value);
}
def XRS_CaptureOp : XRS_Op<"capture", [Pure]> {
  let arguments = (ins I32Attr:$slot);
  let results = (outs I32:$value);
}
def XRS_AxisOp : XRS_Op<"axis", [Pure]> {
  let arguments = (ins I32Attr:$axis);
  let results = (outs I32:$value);
}
def XRS_AbsIndexOp : XRS_Unary<"abs_index", I32, I32, [Pure]>;
def XRS_EvalOp : XRS_Op<"eval", [Pure]> {
  let arguments = (ins Variadic<I32>:$inputs, I32Attr:$recipe, StrAttr:$kind);
  let results = (outs I32:$value);
}
// Never mark memory accesses pure. A mutable accumulator can be read between
// stores, and storage buffer reads may be protected by a bounds check.
def XRS_ReadValueOp : XRS_Op<"read_value"> {
  let arguments = (ins I32:$pointer);
  let results = (outs I32:$value);
}
def XRS_AssignOp : XRS_Op<"assign"> {
  let arguments = (ins I32:$pointer, I32:$value);
}
def XRS_BeginIfOp : XRS_Op<"begin_if"> {
  let arguments = (ins I32:$condition);
}
def XRS_OtherwiseOp : XRS_Op<"otherwise">;
def XRS_EndIfOp : XRS_Op<"end_if">;
// True if the signed offset leaves [0, extent). Base and extent index
// immutable Naga values that dominate the specialized region.
def XRS_OutsideOp : XRS_Op<"outside", [Pure]> {
  let arguments = (ins I32:$x, I32:$y, I32Attr:$base, I32Attr:$extent);
  let results = (outs I32:$value);
}
