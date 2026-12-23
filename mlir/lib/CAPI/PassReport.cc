#include "mlir/CAPI/Pass.h"
#include "mlir/CAPI/Support.h"
#include "mlir/IR/BuiltinOps.h"
#include "mlir/IR/OperationSupport.h"
#include "mlir/Pass/Pass.h"
#include "mlir/Pass/PassInstrumentation.h"
#include "xrack-c/Xrack.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
#include <chrono>
#include <cstdint>
#include <memory>

namespace {
using namespace mlir;
using Clock = std::chrono::steady_clock;

// The context owns names and locations. Never dereference operations from
// a pre-pass snapshot after a rewrite may have erased them.
struct Entry {
  uintptr_t id;
  StringRef op;
  Location location;
  llvm::hash_code hash;
  bool seen = false;
};

struct Snapshot {
  SmallVector<Entry, 0> entries;
  llvm::DenseMap<uintptr_t, unsigned> byId;
  explicit Snapshot(Operation *root) {
    root->walk<WalkOrder::PreOrder>([&](Operation *op) {
      if (op == root)
        return;
      auto id = reinterpret_cast<uintptr_t>(op);
      byId.try_emplace(id, entries.size());
      entries.push_back(
          {id, op->getName().getStringRef(), op->getLoc(),
           llvm::hash_combine(OperationEquivalence::computeHash(op),
                              op->getParentOp(),
                              op->getDiscardableAttrDictionary())});
    });
  }
};

class PassReport final : public PassInstrumentation {
  MlirStringCallback callback;
  void *data;
  std::unique_ptr<Snapshot> before;
  Clock::time_point start;
  Pass *current = nullptr;
  unsigned remaining = 1024;

public:
  PassReport(MlirStringCallback callback, void *data)
      : callback(callback), data(data) {}
  void runBeforePass(Pass *pass, Operation *root) override {
    if (!isa<ModuleOp>(root) || current)
      return;
    current = pass;
    before = std::make_unique<Snapshot>(root);
    start = Clock::now();
  }
  void runAfterPass(Pass *pass, Operation *root) override {
    if (pass != current)
      return;
    auto us = std::chrono::duration_cast<std::chrono::microseconds>(
                  Clock::now() - start)
                  .count();
    Snapshot after(root);
    llvm::json::Array sites;
    int64_t added = 0, removed = 0, changed = 0, omitted = 0;
    auto note = [&](const Entry &e, StringRef action) {
      if (!remaining || sites.size() >= 128) {
        ++omitted;
        return;
      }
      llvm::json::Object site{{"operation", e.op.str()},
                              {"change", action.str()}};
      if (auto file = e.location->findInstanceOf<FileLineColLoc>()) {
        site["file"] = file.getFilename().getValue().str();
        site["line"] = file.getLine();
        site["column"] = file.getColumn();
      }
      --remaining;
      sites.push_back(std::move(site));
    };
    for (auto &e : after.entries) {
      auto old = before->byId.find(e.id);
      if (old != before->byId.end()) {
        auto &prior = before->entries[old->second];
        if (prior.op == e.op && prior.location == e.location) {
          prior.seen = true;
          if (prior.hash != e.hash) {
            ++changed;
            note(e, "changed");
          }
          continue;
        }
      }
      ++added;
      note(e, "added");
    }
    for (const auto &e : before->entries)
      if (!e.seen) {
        ++removed;
        note(e, "removed");
      }
    auto name = pass->getArgument();
    if (name.empty())
      name = pass->getName();
    llvm::json::Object record{
        {"pass", name.str()},
        {"before", static_cast<int64_t>(before->entries.size())},
        {"after", static_cast<int64_t>(after.entries.size())},
        {"added", added},
        {"removed", removed},
        {"changed", changed},
        {"elapsedUs", static_cast<int64_t>(us)},
        {"sites", std::move(sites)},
        {"omitted", omitted}};
    std::string line;
    llvm::raw_string_ostream os(line);
    os << llvm::json::Value(std::move(record)) << "\n";
    callback(wrap(StringRef(line)), data);
    before.reset();
    current = nullptr;
  }
};
} // namespace

extern "C" void xrackMlirEnablePassReport(MlirPassManager manager,
                                          MlirStringCallback callback,
                                          void *userData) {
  if (callback)
    unwrap(manager)->addInstrumentation(
        std::make_unique<PassReport>(callback, userData));
}
