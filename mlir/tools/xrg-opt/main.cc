#include "ShaderTemplates.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/Verifier.h"
#include "mlir/Pass/PassManager.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "xrack/Pass/RenderPipelines.h"
#include "xrack/Target/ExecutionPlan/Bytecode.h"
#include <chrono>
#include <string>

namespace {
using namespace mlir;
using namespace xrg;
using Clock = std::chrono::steady_clock;

OwningOpRef<ModuleOp> build(MLIRContext &ctx, unsigned mask, unsigned bounces) {
  OpBuilder b(&ctx);
  Location loc = b.getUnknownLoc();
  OwningOpRef<ModuleOp> module = ModuleOp::create(loc);
  b.setInsertionPointToStart(module->getBody());
  Value params = InitialOp::create(b, loc, b.getI32Type()).getGrid();
  auto copy = [&](unsigned level) {
    return CopyOp::create(b, loc, b.getI32Type(), b.getI32IntegerAttr(level))
        .getGrid();
  };
  for (unsigned level = 0; level < 4; ++level) {
    if (!(mask & (1u << level)))
      continue;
    if (level)
      params = copy(level);
    Value light = InjectOp::create(b, loc, b.getI64Type(), params).getLight();
    for (unsigned i = 0; i < bounces; ++i)
      light = BounceOp::create(b, loc, b.getI64Type(), params, light,
                               b.getI32IntegerAttr(i))
                  .getNext();
    AccumulateOp::create(b, loc, params, light);
    if (level)
      params = copy(0);
  }
  ExportOp::create(b, loc, params);
  return module;
}

struct Variant {
  StringRef name, pipeline;
};
constexpr Variant variants[] = {{"raw", ""},
                                {"copy", "c"},
                                {"merge", "m"},
                                {"both", "cm"},
                                {"reverse", "mc"},
                                {"repeat", "cmcm"},
                                {"finish", "cmf"},
                                {"albedo", "cmh"},
                                {"fused", "cmhf"},
                                {"fused-reverse", "fhmc"},
                                {"fused-repeat", "cmhfcmhf"}};

int run(StringRef mode) {
  if (mode == "--shader-ir" || mode == "--shader-ir-raw")
    return xrs::generate(mode, llvm::outs()) ? 0 : 1;
  MLIRContext ctx(MLIRContext::Threading::DISABLED);
  ctx.getOrLoadDialect<XRGDialect>();
  bool emit = mode == "--emit", dump = mode == "--dump";
  if (!emit && !dump && mode != "--bench") {
    llvm::errs() << "usage: xrg-opt "
                    "--emit|--dump|--bench|--shader-ir[-raw]\n";
    return 2;
  }
  auto &os = llvm::outs();
  if (emit)
    os << "pub const FUSION_BATCH: usize = " << xrg::MaxImageStages
       << ";\npub static TABLE: &[&[u8]] = &[\n";
  else if (!dump)
    os << "variant,round,mask,bounces,compile_ns,bytes\n";
  std::string layouts;
  llvm::raw_string_ostream slots(layouts);
  for (auto [name, pipeline] : variants) {
    PassManager manager(&ctx);
    if (!buildLightingPipeline(manager, pipeline))
      return 2;
    for (int round = 0; round < (emit || dump ? 1 : 8); ++round) {
      for (unsigned mask = 0; mask < 16; ++mask) {
        for (unsigned bounces = 1; bounces <= 12; ++bounces) {
          if (dump && (mask != 15 || bounces != 2))
            continue;
          auto start = Clock::now();
          auto module = build(ctx, mask, bounces);
          Code code;
          if (failed(verify(*module)) || failed(manager.run(*module)) ||
              failed(lowerRegion(*module, code)))
            return 1;
          auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(
                        Clock::now() - start)
                        .count();
          if (emit && name == "fused" && mask == 1) {
            slots << "    &[";
            unsigned count = 0;
            for (auto step : module->getOps<BounceOp>()) {
              auto slot = step->getAttrOfType<IntegerAttr>("xrg.rgb_slot");
              if (!slot || slot.getInt() > 1)
                return 1;
              slots << slot.getInt() << ",";
              ++count;
            }
            if (count + 1 != bounces)
              return 1;
            slots << "],\n";
          }
          if (emit) {
            os << "    &[";
            for (auto byte : code)
              os << unsigned(byte) << ",";
            os << "],\n";
          } else if (dump) {
            os << "// " << name << "\n" << *module << "\n";
          } else {
            os << name << ',' << round << ',' << mask << ',' << bounces << ','
               << ns << ',' << code.size() << '\n';
          }
        }
      }
    }
  }
  if (emit) {
    os << "];\n";
    os << "pub static SCRATCH:&[&[usize]]=&[\n" << layouts << "];\n";
    if (!xrs::generate(mode, os))
      return 1;
  }
  return 0;
}
} // namespace

int main(int argc, char **argv) { return run(argc == 2 ? argv[1] : ""); }
