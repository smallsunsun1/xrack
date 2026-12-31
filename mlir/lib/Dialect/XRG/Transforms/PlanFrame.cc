#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
#include <algorithm>
#include <array>
#include <limits>
#include <map>
#include <queue>
#include <tuple>
#include <utility>
#include <vector>

namespace xrg {
namespace {
using namespace mlir;
using Cycles = std::array<uint32_t, 2>;
constexpr uint32_t none = UINT32_MAX;
uint64_t add(uint64_t a, uint64_t b) {
  return a > UINT64_MAX - b ? UINT64_MAX : a + b;
}

struct Allocation {
  ResourceOp op;
  bool imported = false, exported = false, history = false;
  uint32_t first = none, last = none;
  Cycles acquire = {none, none}, retire = {};
};
struct Node {
  TaskOp op;
  SmallVector<uint32_t, 4> inputs, barriers, successors, resources;
  uint64_t duration = 0, critical = 0, released = 0, reserved = 0;
  uint64_t reads = 0, writes = 0, finish = 0;
  Cycles clock = {};
  Value source, destination;
  bool unary = true;
  uint32_t region = 0, pending = 0, localDepth = 0;
  bool live = false;
  uint32_t lane() { return op.getPhase(); }
};

struct Graph {
  ModuleOp module;
  std::vector<Node> nodes;
  std::vector<Allocation> allocations;
  SmallVector<uint32_t> roots;
  uint32_t count = 0;
  bool measured = false;

  uint32_t task(Value v) {
    auto op = v.getDefiningOp<TaskOp>();
    return op && op.getId() < nodes.size() && nodes[op.getId()].op == op
               ? op.getId()
               : none;
  }
  uint32_t resource(Value v) {
    auto op = v.getDefiningOp<ResourceOp>();
    return op && op.getId() < allocations.size() &&
                   allocations[op.getId()].op == op
               ? op.getId()
               : none;
  }

  // The host interns one view per disjoint range. Check the export at
  // the IR boundary before letting dead-store elimination drop a writer.
  // Read-only accesses and superseded versions cannot satisfy history.
  bool exportRoots(HistoryOp history, Allocation &r) {
    SmallVector<std::pair<uint64_t, uint64_t>, 4> ranges;
    SmallVector<uint32_t, 4> expected, declared;
    for (Operation *op : history.getAllocation().getUsers()) {
      auto view = dyn_cast<ViewOp>(op);
      if (!view)
        continue;
      uint32_t last = none;
      for (Operation *use : view.getSlice().getUsers()) {
        auto access = dyn_cast<AccessOp>(use);
        if (!access || !access.getWrites())
          continue;
        uint32_t id = task(access.getTask());
        if (id == none)
          return false;
        last = last == none ? id : std::max(last, id);
      }
      if (last == none && !r.imported)
        return false;
      if (last != none)
        expected.push_back(last);
      ranges.emplace_back(view.getStart(), view.getLimit());
    }
    llvm::sort(ranges);
    uint64_t end = 0;
    for (auto [start, limit] : ranges) {
      if (start < end || (!r.imported && start != end))
        return false;
      end = limit;
    }
    if (!r.imported && end != r.op.getUnits())
      return false;
    for (auto v : history.getWriters())
      declared.push_back(task(v));
    llvm::sort(declared);
    llvm::sort(expected);
    expected.erase(std::unique(expected.begin(), expected.end()),
                   expected.end());
    if (declared != expected)
      return false;
    roots.append(expected);
    return true;
  }

  // Inputs are reaching definitions and explicit control edges from the
  // target's range validator. Order-only constraints must not keep dead stores.
  bool load() {
    if (module.getBody()->empty() || !isa<OutputsOp>(module.getBody()->back()))
      return false;
    for (Operation &op : *module.getBody()) {
      if (auto r = dyn_cast<ResourceOp>(op)) {
        if (r.getId() != allocations.size() || !r.getUnits())
          return false;
        allocations.emplace_back().op = r;
      } else if (auto v = dyn_cast<ViewOp>(op)) {
        uint32_t id = resource(v.getAllocation());
        if (id == none || v.getStart() >= v.getLimit() ||
            v.getLimit() > allocations[id].op.getUnits() ||
            v.getBytes() > allocations[id].op.getBytes())
          return false;
      } else if (auto t = dyn_cast<TaskOp>(op)) {
        if (t.getId() != nodes.size() || t.getPhase() > 1 ||
            t.getParameter() > 1 || t.getWeight() ||
            (t.getKind() && t.getKind() != 10 && t.getKind() != 11))
          return false;
        auto &node = nodes.emplace_back();
        node.op = t;
        for (auto v : t.getInputs()) {
          uint32_t id = task(v);
          if (id >= t.getId())
            return false;
          node.inputs.push_back(id);
        }
      } else if (auto a = dyn_cast<AccessOp>(op)) {
        auto view = a.getSlice().getDefiningOp<ViewOp>();
        uint32_t id = task(a.getTask());
        if (!view || id == none || (!a.getReads() && !a.getWrites()))
          return false;
        uint32_t r = resource(view.getAllocation());
        if (r == none)
          return false;
        Node &n = nodes[id];
        n.resources.push_back(r);
        if (n.op.getKind()) {
          Value &port = a.getWrites() ? n.destination : n.source;
          n.unary &= !port && a.getReads() != a.getWrites();
          port = a.getSlice();
        }
        if (a.getReads())
          n.reads = add(n.reads, view.getBytes());
        if (a.getWrites())
          n.writes = add(n.writes, view.getBytes());
      } else if (auto b = dyn_cast<BarrierOp>(op)) {
        uint32_t from = task(b.getProducer()), to = task(b.getConsumer());
        if (to == none || from >= to)
          return false;
        nodes[to].barriers.push_back(from);
      } else if (auto h = dyn_cast<HistoryOp>(op)) {
        uint32_t id = resource(h.getAllocation());
        if (id == none || allocations[id].history ||
            !(h.getExported() || h.getImported()) ||
            (!h.getExported() && !h.getWriters().empty()))
          return false;
        auto &r = allocations[id];
        r.history = true;
        r.imported = h.getImported();
        r.exported = h.getExported();
        if (r.imported && r.op.getStorage())
          return false;
        if (r.exported && !exportRoots(h, r))
          return false;
      } else if (auto p = dyn_cast<ProfileOp>(op)) {
        uint32_t i = task(p.getTask());
        if (i == none || nodes[i].duration || !p.getNanoseconds() ||
            p.getNanoseconds() > 1000000000)
          return false;
        nodes[i].duration = p.getNanoseconds();
      } else if (auto o = dyn_cast<OutputsOp>(op)) {
        if (&op != &module.getBody()->back())
          return false;
        for (auto v : o.getRoots()) {
          uint32_t id = task(v);
          if (id == none)
            return false;
          roots.push_back(id);
        }
      } else {
        return false;
      }
    }
    return true;
  }

  bool analyze() {
    while (!roots.empty()) {
      auto &n = nodes[roots.pop_back_val()];
      if (n.live)
        continue;
      n.live = true;
      roots.append(n.inputs);
      measured |= n.duration != 0;
      ++count;
    }
    uint32_t region = 0;
    for (uint32_t i = 0; i < nodes.size(); ++i) {
      Node &n = nodes[i];
      if (!n.live)
        continue;
      if (measured && !n.duration)
        return false;
      if (!measured)
        n.duration = 1;
      // Each visible effect separates two reorderable regions.
      bool pinned = n.op.getParameter() != 0;
      region += pinned;
      n.region = region;
      region += pinned;
      for (uint32_t input : n.barriers)
        if (nodes[input].live)
          n.inputs.push_back(input);
      llvm::sort(n.inputs);
      n.inputs.erase(std::unique(n.inputs.begin(), n.inputs.end()),
                     n.inputs.end());
      n.pending = n.inputs.size();
      for (auto input : n.inputs)
        nodes[input].successors.push_back(i);
      llvm::sort(n.resources);
      n.resources.erase(std::unique(n.resources.begin(), n.resources.end()),
                        n.resources.end());
      for (auto id : n.resources) {
        auto &r = allocations[id];
        r.first = std::min(r.first, i);
        r.last = i;
      }
    }
    for (auto &r : allocations) {
      if (r.first != none && !r.imported) {
        auto bytes = r.op.getBytes();
        auto &head = nodes[r.first], &tail = nodes[r.last];
        head.reserved = add(head.reserved, bytes);
        if (!r.exported)
          tail.released = add(tail.released, bytes);
      }
      r.first = r.last = none;
    }
    for (auto &n : llvm::reverse(nodes)) {
      for (auto i : n.successors) {
        n.critical = std::max(n.critical, nodes[i].critical);
        if (n.region == nodes[i].region)
          n.localDepth = std::max(n.localDepth, nodes[i].localDepth + 1);
      }
      n.critical = add(n.critical, n.duration);
    }
    return true;
  }

  // Filter roles are certified by reflection. A stencil may lead a run.
  // Every consumer must sample its own coordinate exactly once. The row
  // boundary must be private, immutable, and shared by exactly these tasks.
  // Independent work between them may stay in place. Effects fence the run.
  uint32_t inlineProducer(Node &n) {
    if (!n.unary || n.op.getKind() != 11 || !n.source || !n.destination ||
        n.inputs.size() != 1 || n.op.getInputs().size() != 1 ||
        n.op.getParameter())
      return none;
    uint32_t id = n.inputs.front();
    Node &p = nodes[id];
    if (!p.unary || !p.op.getKind() || !p.source || p.destination != n.source ||
        p.successors.size() != 1 || p.region != n.region ||
        p.lane() != n.lane() || p.op.getParameter())
      return none;
    auto slice = n.source.getDefiningOp<ViewOp>();
    auto &r = allocations[resource(slice.getAllocation())];
    if (!r.op.getStorage() || r.history || slice.getStart() != 0 ||
        slice.getLimit() != r.op.getUnits())
      return none;
    return id;
  }

  // A resource may have readers on both queues. An alias is legal only if
  // every use of the new resource observes the previous owner's retirement.
  uint64_t assign(OpBuilder &b) {
    uint64_t bytes = 0;
    std::vector<uint32_t> order;
    for (uint32_t i = 0; i < allocations.size(); ++i) {
      auto &r = allocations[i];
      if (!r.imported && r.first != none)
        order.push_back(i);
    }
    llvm::sort(order, [&](uint32_t a, uint32_t c) {
      return std::tie(allocations[a].first, a) <
             std::tie(allocations[c].first, c);
    });
    using Owners = std::multimap<uint32_t, uint32_t>;
    std::map<uint32_t, Owners> classes;
    for (uint32_t i : order) {
      auto &r = allocations[i];
      bool claimed = false;
      if (auto cls = r.op.getStorage()) {
        auto &owners = classes[cls];
        for (auto it = owners.begin();
             it != owners.end() && it->first < r.first; ++it) {
          auto &prior = allocations[it->second];
          if (prior.retire[0] > r.acquire[0] ||
              prior.retire[1] > r.acquire[1] ||
              prior.op.getBytes() != r.op.getBytes())
            continue;
          AliasOp::create(b, r.op.getLoc(), prior.op.getAllocation(),
                          r.op.getAllocation());
          owners.erase(it);
          claimed = true;
          break;
        }
        if (!r.exported)
          owners.emplace(r.last, i);
      }
      if (!claimed)
        bytes = add(bytes, r.op.getBytes());
    }
    return bytes;
  }

  bool lower() {
    auto b = OpBuilder::atBlockEnd(module.getBody());
    using Key =
        std::tuple<uint32_t, uint64_t, uint64_t, uint64_t, uint32_t, uint32_t>;
    std::priority_queue<Key> ready;
    auto push = [&](uint32_t i) {
      auto &n = nodes[i];
      // Prefer the longest independent chain inside the current recording
      // region when neither transfer retires or reserves private storage.
      uint32_t depth = !n.released && !n.reserved ? n.localDepth : 0;
      ready.emplace(none - n.region, measured ? n.critical : 0, n.released,
                    UINT64_MAX - n.reserved, depth, none - i);
    };
    for (uint32_t i = 0; i < nodes.size(); ++i)
      if (nodes[i].live && !nodes[i].pending)
        push(i);
    uint32_t rank = 0, waits = 0;
    uint64_t time[2] = {}, reads = 0, writes = 0;
    Cycles lanes[2] = {};
    while (!ready.empty()) {
      uint32_t id = none - std::get<5>(ready.top());
      ready.pop();
      Node &n = nodes[id];
      uint32_t q = n.lane();
      Cycles start = lanes[q];
      for (auto j : n.inputs) {
        Node &p = nodes[j];
        time[q] = std::max(time[q], p.finish);
        for (unsigned k = 0; k != 2; ++k)
          start[k] = std::max(start[k], p.clock[k]);
      }
      // A single wait can subsume multiple data and order dependencies.
      waits += start[1 - q] > lanes[q][1 - q];
      n.clock = start;
      ++n.clock[q];
      lanes[q] = n.clock;
      auto issue = QueueOp::create(b, n.op.getLoc(), n.op.getToken(), q,
                                   time[q], n.critical);
      if (auto previous = inlineProducer(n); previous != none)
        issue->setAttr("xrg.inline_producer", b.getI32IntegerAttr(previous));
      n.finish = time[q] = add(time[q], n.duration);
      reads = add(reads, n.reads);
      writes = add(writes, n.writes);
      for (auto index : n.resources) {
        auto &r = allocations[index];
        r.first = std::min(r.first, rank);
        r.last = rank;
        for (unsigned k = 0; k != 2; ++k) {
          r.acquire[k] = std::min(r.acquire[k], start[k]);
          r.retire[k] = std::max(r.retire[k], n.clock[k]);
        }
      }
      ++rank;
      for (auto next : n.successors)
        if (!--nodes[next].pending)
          push(next);
    }
    if (rank != count)
      return false;
    uint64_t bytes = assign(b);
    VariantOp::create(b, module.getLoc(), std::max(time[0], time[1]), bytes,
                      reads, writes, waits, measured);
    SmallVector<Operation *> dead;
    for (Operation &op : *module.getBody()) {
      if (auto t = dyn_cast<TaskOp>(op)) {
        if (!nodes[t.getId()].live)
          dead.push_back(&op);
      } else if (auto a = dyn_cast<AccessOp>(op)) {
        if (!nodes[task(a.getTask())].live)
          dead.push_back(&op);
      } else if (auto p = dyn_cast<ProfileOp>(op)) {
        if (!nodes[task(p.getTask())].live)
          dead.push_back(&op);
      } else if (auto edge = dyn_cast<BarrierOp>(op)) {
        if (!nodes[task(edge.getProducer())].live ||
            !nodes[task(edge.getConsumer())].live)
          dead.push_back(&op);
      }
    }
    for (Operation *op : llvm::reverse(dead))
      op->erase();
    return true;
  }
};

struct PlanFrame : PassWrapper<PlanFrame, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(PlanFrame)
  StringRef getArgument() const override { return "xrg-plan-frame"; }
  void runOnOperation() override {
    Graph graph{getOperation()};
    if (!graph.load() || !graph.analyze() || !graph.lower())
      signalPassFailure();
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createPlanFramePass() {
  return std::make_unique<PlanFrame>();
}
} // namespace xrg
