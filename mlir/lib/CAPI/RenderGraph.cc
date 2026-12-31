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
    if (auto taps = task->getAttrOfType<IntegerAttr>("xrg.receiver_taps")) {
      if (task.getKind() != 8 || result.receiver_taps != 0)
        return fail("ambiguous forward receiver");
      result.receiver_taps = taps.getInt();
      result.single_shadow = task->hasAttr("xrg.single_shadow");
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

extern "C" XrgResult xrackXrgFrame(const void *module, XrgFrame *out,
                                   int dump) {
  XrgResult result{};
  auto fail = [&](const char *s) {
    result.error = s;
    return result;
  };
  if (!module || !out || !out->issues || !out->predecessor ||
      out->tasks > INT32_MAX || out->resources > INT32_MAX)
    return fail("invalid XRG frame buffers");
  auto start = Clock::now();
  auto graph = unwrap(MlirModule{module});
  size_t tasks = 0, resources = 0;
  for (auto &op : *graph.getBody()) {
    tasks += isa<TaskOp>(op);
    resources += isa<ResourceOp>(op);
  }
  if (failed(verify(graph)) || tasks != out->tasks ||
      resources != out->resources)
    return fail("invalid XRG frame SSA");
  result.verify_ns = elapsed(start);
  static thread_local std::string trace;
  trace.clear();
  llvm::raw_string_ostream log(trace);
  if (dump)
    log << "// Declared frame\n" << graph << "\n";
  start = Clock::now();
  PassManager manager(graph.getContext());
  buildFramePipeline(manager);
  if (failed(manager.run(graph)))
    return fail("XRG frame planning failed");
  result.optimize_ns = elapsed(start);
  if (dump)
    log << "// Scheduled frame\n" << graph << "\n";
  start = Clock::now();
  auto variant = dyn_cast<VariantOp>(graph.getBody()->back());
  if (!variant)
    return fail("missing XRG variant");
  out->span = variant.getSpan();
  out->allocated = variant.getAllocated();
  out->reads = variant.getReads();
  out->writes = variant.getWrites();
  out->waits = variant.getWaits();
  out->measured = variant.getMeasured();
  for (auto q : graph.getOps<QueueOp>()) {
    auto task = q.getTask().getDefiningOp<TaskOp>();
    if (!task || task.getId() >= out->tasks || result.tasks >= out->tasks)
      return fail("invalid XRG queue instruction");
    auto previous = q->getAttrOfType<IntegerAttr>("xrg.inline_producer");
    if (previous &&
        (previous.getInt() < 0 || uint64_t(previous.getInt()) >= task.getId()))
      return fail("invalid XRG fusion predecessor");
    out->issues[result.tasks++] = {task.getId(), q.getLane(),
                                   previous ? uint32_t(previous.getInt())
                                            : UINT32_MAX,
                                   q.getReady(), q.getCritical()};
  }
  std::fill_n(out->predecessor, out->resources, UINT32_MAX);
  for (auto alias : graph.getOps<AliasOp>()) {
    auto previous = alias.getPrevious().getDefiningOp<ResourceOp>();
    auto next = alias.getNext().getDefiningOp<ResourceOp>();
    if (!previous || !next || previous.getId() >= out->resources ||
        next.getId() >= out->resources ||
        out->predecessor[next.getId()] != UINT32_MAX)
      return fail("invalid XRG allocation reuse");
    out->predecessor[next.getId()] = previous.getId();
  }
  result.export_ns = elapsed(start);
  if (dump)
    result.dump = trace.c_str();
  return result;
}

extern "C" XrgResult xrackXrgImages(const void *module, XrgImage *images,
                                    size_t count, int dump) {
  XrgResult result{};
  auto fail = [&](const char *s) {
    result.error = s;
    return result;
  };
  if (!module || !images || !count || count > INT32_MAX)
    return fail("invalid XRG image graph");
  auto graph = unwrap(MlirModule{module});
  auto start = Clock::now();
  if (graph.getBody()->getOperations().size() != count + 1 ||
      failed(verify(graph)))
    return fail("invalid image SSA");
  result.verify_ns = elapsed(start);
  static thread_local std::string trace;
  trace.clear();
  llvm::raw_string_ostream log(trace);
  if (dump)
    log << "// Declared images\n" << graph << "\n";
  start = Clock::now();
  PassManager pm(graph.getContext());
  buildImagePipeline(pm);
  if (failed(pm.run(graph)))
    return fail("XRG image planning failed");
  result.optimize_ns = elapsed(start);
  if (dump)
    log << "// Scheduled images\n" << graph << "\n";
  start = Clock::now();
  auto values = graph->getAttrOfType<DenseI32ArrayAttr>("xrg.values");
  if (!values || size_t(values.size()) != count)
    return fail("missing image value proof");
  auto aliases = graph->getAttrOfType<DenseI32ArrayAttr>("xrg.producers");
  auto slots = graph->getAttrOfType<IntegerAttr>("xrg.slots");
  if (!aliases || size_t(aliases.size()) != count || !slots ||
      slots.getInt() < 0 || size_t(slots.getInt()) > count)
    return fail("invalid image layout");
  result.slots = slots.getInt();
  std::fill_n(images, count,
              XrgImage{UINT32_MAX, UINT32_MAX, UINT32_MAX, UINT32_MAX,
                       UINT32_MAX, UINT32_MAX});
  for (auto image : graph.getOps<ImageOp>()) {
    auto last = image->getAttrOfType<IntegerAttr>("xrg.last");
    auto slot = image->getAttrOfType<IntegerAttr>("xrg.slot");
    if (image.getId() >= count || !last ||
        last.getInt() < int64_t(result.tasks) ||
        size_t(last.getInt()) > count ||
        bool(slot) != bool(image.getStorage()) ||
        (slot && (slot.getInt() < 0 || size_t(slot.getInt()) >= result.slots)))
      return fail("invalid image lifetime");
    images[image.getId()] = {image.getId(),
                             uint32_t(last.getInt()),
                             slot ? uint32_t(slot.getInt()) : UINT32_MAX,
                             uint32_t(result.tasks),
                             UINT32_MAX,
                             UINT32_MAX};
    ++result.tasks;
  }
  for (auto [id, v] : llvm::enumerate(aliases.asArrayRef())) {
    if (v == -1)
      continue;
    if (v < 0 || size_t(v) > id || images[v].producer != uint32_t(v))
      return fail("invalid image alias");
    images[id] = images[v];
  }
  auto previous = graph->getAttrOfType<DenseI32ArrayAttr>("xrg.previous");
  if (!previous || size_t(previous.size()) != count)
    return fail("missing fusion links");
  for (auto [id, prev] : llvm::enumerate(previous.asArrayRef())) {
    if (prev < -1 || (prev >= 0 && size_t(prev) >= id))
      return fail("invalid fusion chain");
    int32_t value = values.asArrayRef()[id];
    if (value < -1 || (value >= 0 && size_t(value) > id))
      return fail("invalid canonical image");
    images[id].previous = uint32_t(prev);
    images[id].value = uint32_t(value);
  }
  result.export_ns = elapsed(start);
  if (dump)
    result.dump = trace.c_str();
  return result;
}

#include "xrack-c/xrg_ops.cpp.inc"

extern "C" bool xrackXrgProgramCuts(const void *module, XrgCut *cuts,
                                    size_t count) {
  if (!module || !cuts || !count || count > INT32_MAX)
    return false;
  auto graph = unwrap(MlirModule{module});
  if (graph.getBody()->getOperations().size() != count + 1 ||
      failed(verify(graph)))
    return false;
  PassManager pm(graph.getContext());
  buildProgramPipeline(pm);
  if (failed(pm.run(graph)))
    return false;
  size_t i = 0;
  for (auto stage : graph.getOps<ProgramStageOp>()) {
    auto width = stage->getAttrOfType<IntegerAttr>("xrg.width");
    auto cost = stage->getAttrOfType<IntegerAttr>("xrg.suffix");
    if (!width || !cost || i >= count || width.getInt() < 1 ||
        uint64_t(width.getInt()) > count - i || cost.getInt() < 0)
      return false;
    cuts[i++] = {uint64_t(cost.getInt()), uint32_t(width.getInt())};
  }
  return i == count;
}

extern "C" bool xrackXrgForwardRows(const void *module, uint32_t *rows,
                                    size_t count) {
  if (!module || !rows || !count || count > INT32_MAX)
    return false;
  auto graph = unwrap(MlirModule{module});
  if (graph.getBody()->empty() || failed(verify(graph)))
    return false;
  auto outputs = dyn_cast<OutputsOp>(graph.getBody()->back());
  if (!outputs || outputs.getRoots().size() != count)
    return false;
  PassManager pm(graph.getContext());
  buildRowPipeline(pm);
  if (failed(pm.run(graph)))
    return false;
  for (auto [i, value] : llvm::enumerate(outputs.getRoots())) {
    if (auto source = value.getDefiningOp<RowsOp>())
      rows[i] = source.getId();
    else if (value.getDefiningOp<LoadRowsOp>())
      rows[i] = UINT32_MAX;
    else
      return false;
  }
  return true;
}
