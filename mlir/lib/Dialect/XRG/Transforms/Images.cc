#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
#include <algorithm>
#include <map>
#include <vector>

namespace xrg {
using namespace mlir;
namespace {
// Bypass a lossless image round trip only for an immutable version with
// the same encoding and pitch. Other consumers keep the materialized image.
struct ForwardRows : PassWrapper<ForwardRows, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(ForwardRows)
  StringRef getArgument() const override { return "xrg-forward-rows"; }
  void runOnOperation() override {
    auto module = getOperation();
    for (auto load : llvm::make_early_inc_range(module.getOps<LoadRowsOp>())) {
      auto store = load.getImage().getDefiningOp<StoreRowsOp>();
      if (!store || store.getLayout() != load.getLayout() ||
          load.getOrdered() || store.getOrdered() || store.getImported() ||
          store.getExported() || store.getDedicated())
        continue;
      load.getBuffer().replaceAllUsesWith(store.getBuffer());
      load.erase();
      if (store.getImage().use_empty())
        store.erase();
    }
  }
};

// Choose a legal prefix for each possible restart point. A materialized
// boundary costs one extra write/read. Wider programs avoid traffic but
// increase register pressure and may recompute a stencil's entire prefix.
struct PlanPrograms : PassWrapper<PlanPrograms, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(PlanPrograms)
  StringRef getArgument() const override { return "xrg-plan-programs"; }
  void runOnOperation() override {
    auto root = getOperation();
    auto &block = *root.getBody();
    if (block.empty() || !isa<ProgramBudgetOp>(block.back()))
      return signalPassFailure();
    auto budget = cast<ProgramBudgetOp>(block.back());
    uint64_t lanes = std::clamp<uint64_t>(budget.getLanes(), 64, 512);
    SmallVector<ProgramStageOp> stages;
    for (auto &op : llvm::drop_end(block)) {
      auto stage = dyn_cast<ProgramStageOp>(&op);
      if (!stage)
        return signalPassFailure();
      stages.push_back(stage);
    }
    Builder b(root.getContext());
    // Only the suffix needs temporary storage. It is bounded by taking
    // single draws at every stage, regardless of the estimated replay cost.
    const size_t n = stages.size();
    SmallVector<uint64_t> suffix(n + 1, 0);
    for (size_t start = n; start-- > 0;) {
      size_t width = 1;
      suffix[start] = suffix[start + 1] + 1024;
      uint64_t body = 0, replay = 0, windows = 1;
      for (size_t i = start; i < n && i - start < MaxImageStages; ++i) {
        auto stage = stages[i];
        if (!stage.getEligible())
          break;
        uint64_t taps = stage.getSamples();
        if (i != start && taps > 1 && ++windows > 8)
          break;
        uint64_t cost = std::min<uint64_t>(stage.getExpressions(), 1u << 20);
        body += cost;
        replay = (taps && replay > (UINT64_MAX - cost) / taps)
                     ? UINT64_MAX
                     : replay * taps + cost;
        if (i == start)
          continue;
        uint64_t extra = replay > body ? replay - body : 0;
        if (!budget.getRaster())
          extra = std::min(extra, (windows - 1) * 96);
        uint64_t pressure = body > lanes ? body - lanes : 0;
        uint64_t base = suffix[i + 1] + 768 + pressure * pressure / 1024;
        // Compare before adding the replay cost, which can saturate.
        if (base < suffix[start] && extra < suffix[start] - base) {
          suffix[start] = base + extra;
          width = i - start + 1;
        }
      }
      stages[start]->setAttr("xrg.width", b.getI32IntegerAttr(width));
      stages[start]->setAttr("xrg.suffix", b.getI64IntegerAttr(suffix[start]));
    }
  }
};

// Keep full argument order, including repeated operands. A digest alone is
// insufficient to prove equality of two distinct shader invocations.
struct FoldImages : PassWrapper<FoldImages, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(FoldImages)
  StringRef getArgument() const override { return "xrg-fold-images"; }
  void runOnOperation() override {
    ModuleOp root = getOperation();
    auto &block = *root.getBody();
    if (block.empty() || !isa<OutputsOp>(block.back()))
      return signalPassFailure();
    SmallVector<ImageOp> images;
    for (auto &op : llvm::drop_end(block)) {
      auto image = dyn_cast<ImageOp>(&op);
      if (!image || image.getId() != images.size())
        return signalPassFailure();
      for (auto v : image.getInputs())
        if (!v.getDefiningOp<ImageOp>())
          return signalPassFailure();
      images.push_back(image);
    }
    // External writes are roots even if no later shader consumes the image.
    SmallVector<int32_t> aliases(images.size(), -1);
    for (auto image : llvm::reverse(images)) {
      if (image.getStorage() && image.getImage().use_empty())
        image.erase();
    }
    std::map<std::vector<uint32_t>, ImageOp> unique;
    for (auto image : llvm::make_early_inc_range(root.getOps<ImageOp>())) {
      unsigned id = image.getId();
      aliases[id] = id;
      if (!image.getStorage() || !image.getKernel())
        continue;
      std::vector<uint32_t> key{image.getStorage(), image.getKernel(),
                                uint32_t(image.getFusible())};
      for (Value input : image.getInputs())
        key.push_back(input.getDefiningOp<ImageOp>().getId());
      auto [it, inserted] = unique.try_emplace(std::move(key), image);
      if (inserted)
        continue;
      aliases[id] = it->second.getId();
      image.getImage().replaceAllUsesWith(it->second.getImage());
      image.erase();
    }
    // Preserve the value proof even when a subsequent fusion removes a store.
    auto values = Builder(root.getContext()).getDenseI32ArrayAttr(aliases);
    root->setAttr("xrg.values", values);
    root->setAttr("xrg.producers", values);
  }
};

// Only verified effects may replace a stored input by registers or a shared
// tile. FoldImages must run first: fan-out and exports are uses of the
// canonical producer. The last stage keeps its ID, output format and downstream
// users.
struct FuseImages : PassWrapper<FuseImages, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(FuseImages)
  StringRef getArgument() const override { return "xrg-fuse-images"; }
  void runOnOperation() override {
    auto root = getOperation();
    auto attr = root->getAttrOfType<DenseI32ArrayAttr>("xrg.producers");
    if (!attr)
      return signalPassFailure();
    SmallVector<int32_t> aliases(attr.asArrayRef());
    SmallVector<int32_t> previous(aliases.size(), -1);
    Builder b(root.getContext());
    // A pure producer may be separated from its only consumer by a
    // different pure branch. Keep a hard boundary at opaque or external
    // work and never extend a different allocation class across that gap.
    unsigned begin = 0;
    for (auto image : root.getOps<ImageOp>()) {
      if (!image.getFusible() || !image.getStorage() || !image.getKernel()) {
        begin = image.getId() + 1;
        continue;
      }
      if (image.getInputs().size() != 1)
        continue;
      auto producer = image.getInputs().front().getDefiningOp<ImageOp>();
      if (!producer || producer.getId() < begin || !producer.getFusible() ||
          !producer.getKernel() || producer.getInputs().size() > 1 ||
          !producer.getImage().hasOneUse() ||
          producer.getStorage() != image.getStorage())
        continue;
      if (producer.getOperation() != image->getPrevNode() &&
          !producer.getInputs().empty()) {
        auto input = producer.getInputs().front().getDefiningOp<ImageOp>();
        if (!input ||
            (input.getStorage() && input.getStorage() != producer.getStorage()))
          continue;
      }
      SmallVector<int32_t, 8> chain;
      if (auto stages =
              producer->getAttrOfType<DenseI32ArrayAttr>("xrg.stages"))
        llvm::append_range(chain, stages.asArrayRef());
      else
        chain.push_back(producer.getId());
      if (chain.size() >= MaxImageStages)
        continue;
      chain.push_back(image.getId());
      image->setAttr("xrg.stages", b.getDenseI32ArrayAttr(chain));
      previous[image.getId()] = producer.getId();
      aliases[producer.getId()] = -1;
      image->setOperands(producer.getInputs());
      producer.erase();
    }
    for (auto &a : aliases)
      if (a >= 0 && aliases[a] < 0)
        a = -1;
    root->setAttr("xrg.producers", b.getDenseI32ArrayAttr(aliases));
    root->setAttr("xrg.previous", b.getDenseI32ArrayAttr(previous));
  }
};

using Order = SmallVector<ImageOp>;
using Pressure = std::map<unsigned, unsigned>;

// Live ranges are measured in the chosen schedule, never declaration IDs.
static SmallVector<unsigned> lastReads(Order &order, unsigned count) {
  SmallVector<unsigned> rank(count), last;
  for (auto [i, image] : llvm::enumerate(order))
    rank[image.getId()] = i;
  for (auto image : order) {
    unsigned end = rank[image.getId()];
    for (Operation *user : image.getImage().getUsers()) {
      if (auto consumer = dyn_cast<ImageOp>(user))
        end = std::max(end, rank[consumer.getId()]);
      else
        end = count;
    }
    last.push_back(end);
  }
  return last;
}

static Pressure pressure(Order &order, unsigned count) {
  auto last = lastReads(order, count);
  Pressure live, peak;
  std::vector<SmallVector<unsigned, 1>> release(count + 1);
  for (auto [i, image] : llvm::enumerate(order)) {
    auto t = image.getStorage();
    peak[t] = std::max(peak[t], ++live[t]);
    release[last[i]].push_back(t);
    for (auto type : release[i])
      --live[type];
  }
  return peak;
}

// Try to finish each operand subtree just before the join that consumes it.
// Never increase pressure in any descriptor class. Stable ties avoid churn.
struct ScheduleImages : PassWrapper<ScheduleImages, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(ScheduleImages)
  StringRef getArgument() const override { return "xrg-schedule-images"; }
  void runOnOperation() override {
    auto root = getOperation();
    auto &body = *root.getBody();
    auto count = root->getAttrOfType<DenseI32ArrayAttr>("xrg.producers");
    if (!count || body.empty() || !isa<OutputsOp>(body.back()))
      return signalPassFailure();
    auto outputs = cast<OutputsOp>(body.back());
    Order original, post;
    for (auto image : root.getOps<ImageOp>()) {
      if (!image.getKernel() || !image.getStorage())
        return;
      original.push_back(image);
    }
    SmallVector<bool> seen(count.size(), false);
    SmallVector<std::pair<ImageOp, bool>> stack;
    for (auto v : llvm::reverse(outputs.getRoots()))
      stack.emplace_back(v.getDefiningOp<ImageOp>(), false);
    while (!stack.empty()) {
      auto [image, finish] = stack.pop_back_val();
      if (!image || image.getId() >= seen.size())
        return signalPassFailure();
      if (finish) {
        post.push_back(image);
        continue;
      }
      if (seen[image.getId()])
        continue;
      seen[image.getId()] = true;
      stack.emplace_back(image, true);
      for (auto input : llvm::reverse(image.getInputs()))
        stack.emplace_back(input.getDefiningOp<ImageOp>(), false);
    }
    if (post.size() != original.size())
      return signalPassFailure();
    if (post == original)
      return;
    auto before = pressure(original, count.size()),
         after = pressure(post, count.size());
    bool improves = false;
    for (auto [type, peak] : before) {
      if (after[type] > peak)
        return;
      improves |= after[type] < peak;
    }
    if (improves) {
      for (auto image : post)
        image->moveBefore(outputs);
      root->setAttr("xrg.reordered", UnitAttr::get(root.getContext()));
    }
  }
};

// Slots have exact descriptor compatibility. No read and write may use the
// same texture in the same pass, so release only after the last consumer.
struct AssignImages : PassWrapper<AssignImages, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(AssignImages)
  StringRef getArgument() const override { return "xrg-assign-images"; }
  void runOnOperation() override {
    auto root = getOperation();
    auto producers = root->getAttrOfType<DenseI32ArrayAttr>("xrg.producers");
    if (!producers)
      return signalPassFailure();
    auto count = uint32_t(producers.size());
    Builder b(root.getContext());
    using Slot = std::pair<uint32_t, uint32_t>;
    std::vector<SmallVector<Slot, 1>> release(count + 1);
    std::map<uint32_t, SmallVector<uint32_t>> reusable;
    uint32_t next = 0;
    Order order(root.getOps<ImageOp>());
    auto last = lastReads(order, count);
    for (auto [position, image] : llvm::enumerate(order)) {
      image->setAttr("xrg.last", b.getI32IntegerAttr(last[position]));
      if (uint32_t type = image.getStorage()) {
        auto &available = reusable[type];
        uint32_t slot = available.empty() ? next++ : available.pop_back_val();
        image->setAttr("xrg.slot", b.getI32IntegerAttr(slot));
        release[last[position]].emplace_back(type, slot);
      }
      for (auto [type, slot] : release[position])
        reusable[type].push_back(slot);
    }
    root->setAttr("xrg.slots", b.getI32IntegerAttr(next));
  }
};

} // namespace
std::unique_ptr<mlir::Pass> createForwardRowsPass() {
  return std::make_unique<ForwardRows>();
}
std::unique_ptr<mlir::Pass> createPlanProgramsPass() {
  return std::make_unique<PlanPrograms>();
}
std::unique_ptr<mlir::Pass> createFoldImagesPass() {
  return std::make_unique<FoldImages>();
}
std::unique_ptr<mlir::Pass> createFuseImagesPass() {
  return std::make_unique<FuseImages>();
}
std::unique_ptr<mlir::Pass> createScheduleImagesPass() {
  return std::make_unique<ScheduleImages>();
}
std::unique_ptr<mlir::Pass> createAssignImagesPass() {
  return std::make_unique<AssignImages>();
}
} // namespace xrg
