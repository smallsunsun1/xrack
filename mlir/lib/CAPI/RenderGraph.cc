#include "mlir/CAPI/IR.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/Verifier.h"
#include "mlir/Pass/PassManager.h"
#include "xrack-c/Render.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/SpecializeLighting.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Pass/RenderPipelines.h"
#include "xrack/Target/ExecutionPlan/Bytecode.h"
#include "llvm/Support/raw_ostream.h"
#include <chrono>
#include <string>

namespace {
using namespace mlir;
using namespace xrg;
using Clock = std::chrono::steady_clock;
uint64_t elapsed(Clock::time_point start) {
  return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now() -
                                                              start)
      .count();
}

struct Compiler {
  PassManager schedule, lighting;
  std::string trace;
  explicit Compiler(MLIRContext &context)
      : schedule(&context), lighting(&context) {
    context.getOrLoadDialect<XRGDialect>();
    context.getOrLoadDialect<xrs::XRSDialect>();
    buildSchedulePipeline(schedule);
    buildLightingPipeline(lighting, "cmhf");
  }
};
} // namespace

extern "C" void *xrackXrgCreate(void *context) {
  if (!context)
    return nullptr;
  return new Compiler(*unwrap(MlirContext{context}));
}
extern "C" void xrackXrgDestroy(void *pipeline) {
  delete static_cast<Compiler *>(pipeline);
}
extern "C" XrgResult xrackXrgCompile(void *pipeline, const void *module,
                                     uint32_t *order, uint8_t *code,
                                     uint8_t *slots, uint8_t *filters,
                                     size_t capacity, int dump) {
  XrgResult result{};
  auto fail = [&](const char *s) {
    result.error = s;
    return result;
  };
  if (!pipeline || !module || !capacity || !order || !slots || !code)
    return fail("invalid render graph input");
  auto &compiler = *static_cast<Compiler *>(pipeline);
  compiler.trace.clear();
  auto start = Clock::now();
  auto graph = unwrap(MlirModule{module});
  if (graph->getContext() != compiler.schedule.getContext() ||
      graph.getBody()->empty() || !isa<OutputsOp>(graph.getBody()->back()) ||
      failed(verify(graph)))
    return fail("invalid XRG SSA");
  result.verify_ns = elapsed(start);
  auto loc = graph.getLoc();
  llvm::raw_string_ostream log(compiler.trace);
  if (dump)
    log << "// Rust DAG before optimization\n" << graph << "\n";
  start = Clock::now();
  if (failed(compiler.schedule.run(graph)))
    return fail("invalid render phase dependency");
  OwningOpRef<ModuleOp> body = ModuleOp::create(loc);
  if (!specializeLighting(graph, *body) || failed(verify(*body)))
    return fail("invalid light region");
  if (dump)
    log << "// Scheduled DAG\n"
        << graph << "\n// Lighting before passes\n"
        << *body << "\n";
  if (failed(compiler.lighting.run(*body)))
    return fail("XRG lighting optimization failed");
  result.optimize_ns = elapsed(start);
  if (dump)
    log << "// Optimized lighting\n" << *body << "\n";
  start = Clock::now();
  xrg::Code bytes;
  if (failed(lowerRegion(*body, bytes)) || bytes.size() > capacity)
    return fail("invalid XRG command stream");
  for (auto task : graph.getOps<TaskOp>()) {
    if (result.tasks >= capacity)
      return fail("too many tasks");
    if (filters)
      filters[result.tasks] = 0;
    if (task.getKind() == 5) {
      if (!filters)
        return fail("missing filter schedule buffer");
      if (auto attr = task->getAttrOfType<IntegerAttr>("xrg.filter_depth")) {
        auto keep = task->getAttrOfType<BoolAttr>("xrg.keep_first");
        if (!keep || attr.getInt() < 2 || attr.getInt() > 7)
          return fail("invalid filter chain");
        filters[result.tasks] =
            uint8_t(attr.getInt()) | (keep.getValue() ? 8 : 0);
      }
    }
    order[result.tasks++] = task.getId();
  }
  for (auto op : body->getOps<BounceOp>()) {
    auto slot = op->getAttrOfType<IntegerAttr>("xrg.rgb_slot");
    if (!slot || slot.getInt() < 0 || slot.getInt() > 1 ||
        result.slots >= capacity)
      return fail("invalid XRG scratch slot");
    slots[result.slots++] = uint8_t(slot.getInt());
  }
  std::copy(bytes.begin(), bytes.end(), code);
  result.bytes = bytes.size();
  result.export_ns = elapsed(start);
  if (dump)
    result.dump = compiler.trace.c_str();
  return result;
}

#include "xrack-c/xrg_ops.cpp.inc"
