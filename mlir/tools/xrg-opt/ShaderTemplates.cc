#include "ShaderTemplates.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/Verifier.h"
#include "mlir/Pass/PassManager.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Pass/RenderPipelines.h"
#include "xrack/Target/Naga/Instructions.h"
#include "llvm/ADT/StringExtras.h"
#include <string>

namespace xrs {
using namespace mlir;
namespace {
enum class Stage { Seed, Step, Finish, Record, Replay };
struct Spec {
  Stage stage;
  bool first, cache;
  std::string name;
};

// One SSA module per entry point. Edges carry actual values, not snippets
// of target source. The first stencil reads the seed without a second write.
OwningOpRef<ModuleOp> makeKernel(MLIRContext &ctx, const Spec &s) {
  OpBuilder b(&ctx);
  auto loc = b.getUnknownLoc();
  OwningOpRef<ModuleOp> m = ModuleOp::create(loc);
  (*m)->setAttr("xrs.kernel", b.getStringAttr(s.name));
  b.setInsertionPointToStart(m->getBody());
  Type rgb = VectorType::get({3}, b.getF32Type());
  Type rgba = VectorType::get({4}, b.getF32Type());
  auto cell = CellOp::create(b, loc, VectorType::get({3}, b.getI32Type()))
                  .getPosition();
  Value signal;
  if (s.stage == Stage::Seed) {
    auto energy = IlluminationOp::create(b, loc, rgba, cell);
    SaveSeedOp::create(b, loc, cell, energy.getValue());
    if (s.cache) {
      auto tint = MaterialOp::create(b, loc, rgb, cell);
      SaveAlbedoOp::create(b, loc, cell, tint.getValue());
    }
    return m;
  }
  if (s.stage == Stage::Replay) {
    signal = SolutionOp::create(b, loc, rgba, cell).getValue();
  } else {
    Value initial = SeedOp::create(b, loc, rgba, cell).getValue();
    Value tint;
    if (s.cache)
      tint = AlbedoOp::create(b, loc, rgb, cell).getValue();
    else
      tint = MaterialOp::create(b, loc, rgb, cell).getValue();
    Value neighbors =
        GatherOp::create(b, loc, rgb, cell, b.getBoolAttr(s.first)).getSum();
    Value alpha = AlphaOp::create(b, loc, b.getF32Type(), initial).getValue();
    Value color = ColorOp::create(b, loc, rgb, initial).getValue();
    Value mask = ScaleOp::create(b, loc, rgb, alpha, tint).getValue();
    Value incoming = MulOp::create(b, loc, rgb, mask, neighbors).getValue();
    Value reflected = ReflectOp::create(b, loc, rgb, incoming).getValue();
    Value next = AddOp::create(b, loc, rgb, color, reflected).getValue();
    if (s.stage == Stage::Step) {
      // The alpha component is invariant and is reloaded from the seed.
      SaveBounceOp::create(b, loc, cell, next);
      return m;
    }
    Value packed = PackOp::create(b, loc, rgba, next, alpha).getValue();
    Value rounded = RoundOp::create(b, loc, rgba, packed).getValue();
    // The guarded tile producer and the post-barrier consumer have separate
    // scopes. Rematerialize the immutable seed in the consumer.
    Value seed = SeedOp::create(b, loc, rgba, cell).getValue();
    signal = IndirectOp::create(b, loc, rgba, rounded, seed).getValue();
    if (s.stage == Stage::Record)
      SaveSolutionOp::create(b, loc, cell, signal);
  }
  Value old = HistoryOp::create(b, loc, rgba, cell).getValue();
  Value blended = BlendOp::create(b, loc, rgba, signal, old).getValue();
  SaveHistoryOp::create(b, loc, cell, blended);
  return m;
}
} // namespace

bool generate(StringRef mode, llvm::raw_ostream &out) {
  MLIRContext context(MLIRContext::Threading::DISABLED);
  context.getOrLoadDialect<XRSDialect>();
  PassManager pipeline(&context);
  buildShaderPipeline(pipeline);
  std::string descriptors, selection;
  llvm::raw_string_ostream select(selection);
  unsigned ordinal = 0;
  llvm::raw_string_ostream table(descriptors);
  for (auto [kind, stem] : {std::pair{Stage::Seed, "seed"},
                            {Stage::Step, "step"},
                            {Stage::Finish, "finish"},
                            {Stage::Record, "record"},
                            {Stage::Replay, "replay"}}) {
    for (bool first : {false, true}) {
      if (first && (kind == Stage::Seed || kind == Stage::Replay))
        continue;
      for (bool cache : {false, true}) {
        if (cache && kind == Stage::Replay)
          continue;
        Spec spec{kind, first, cache,
                  std::string("xrs_") + stem + (first ? "_seed" : "") +
                      (cache ? "_cached" : "")};
        auto module = makeKernel(context, spec);
        if (failed(verify(*module)))
          return false;
        if (mode == "--shader-ir-raw")
          out << *module << "\n";
        if (failed(pipeline.run(*module)))
          return false;
        if (mode == "--shader-ir")
          out << *module << "\n";
        llvm::SmallVector<XrsInstruction> operations;
        if (!encodeShader(*module->getBody(), operations))
          return false;
        std::string variant = stem;
        variant[0] = llvm::toUpper(variant[0]);
        select << "    (Kernel::" << variant << ", "
               << (first ? "true" : "false") << ", "
               << (cache ? "true" : "false") << ") => Some(" << ordinal++
               << "),\n";
        table << "    (\"" << spec.name << "\", &[";
        for (auto [op, a, b, c] : operations)
          table << "crate::xrs_ir::XrsInstruction{op:" << unsigned(op)
                << ",a:" << a << ",b:" << b << ",c:" << c << "},";
        table << "]),\n";
      }
    }
  }
  if (mode == "--emit")
    out << "pub(crate) static "
           "KERNELS:&[(&str,&[crate::xrs_ir::XrsInstruction])] = &[\n"
        << descriptors << "];\n"
        << "#[derive(Clone,Copy,PartialEq,Eq,Debug)]\npub enum Kernel { "
           "Seed,Step,Finish,Record,Replay }\n"
        << "pub fn select_kernel(kind:Kernel, first:bool, "
           "cache:bool)->Option<usize> {\n match (kind,first,cache) {\n"
        << selection << "    _ => None,\n }\n}\n";
  return true;
}
} // namespace xrs
