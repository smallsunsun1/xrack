#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/Support/JSON.h"
#include <utility>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRFOLDRECORDPROJECTIONS
#define GEN_PASS_DEF_XRSPECIALIZEROTATIONTRACKS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
// A record constructor eagerly evaluates every field. Literal leaves and
// nested literal records are safe to discard, including the unselected fields.
class ConstantRecordValues {
public:
  bool contains(Value value) {
    if (auto found = values.find(value); found != values.end())
      return found->second;
    auto *definition = value.getDefiningOp();
    bool constant = isa_and_nonnull<LiteralOp>(definition) ||
                    (isa_and_nonnull<MakeRecordOp, MakeDateOp, MakeTimeOp, MakeFontOp>(definition) &&
                     llvm::all_of(definition->getOperands(), [&](Value field) {
                       return contains(field);
                     }));
    return values.try_emplace(value, constant).first->second;
  }

private:
  llvm::DenseMap<Value, bool> values;
};

class RecordLayouts {
public:
  explicit RecordLayouts(ModuleOp module) {
    for (auto declaration : module.getOps<RecordDeclOp>()) {
      auto parsed = llvm::json::parse(declaration.getFields());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        continue;
      }
      const auto *fields = parsed->getAsArray();
      if (!fields)
        continue;
      auto &indices = layouts[declaration.getSymName()];
      for (auto [index, field] : llvm::enumerate(*fields))
        if (auto *entry = field.getAsObject())
          if (auto name = entry->getString("name"))
            indices.try_emplace(*name, index);
    }
  }

  Value field(Value record, llvm::StringRef fieldName) const {
    auto make = record.getDefiningOp<MakeRecordOp>();
    if (!make)
      return {};
    auto layout = layouts.find(cast<RecordType>(record.getType()).getName());
    if (layout == layouts.end())
      return {};
    auto field = layout->second.find(fieldName);
    if (field == layout->second.end() || field->second >= make.getFields().size())
      return {};
    return make.getFields()[field->second];
  }

private:
  llvm::StringMap<llvm::StringMap<size_t>> layouts;
};

LiteralOp projectedLiteral(GetFieldOp field, const RecordLayouts &layouts,
                           const PropertyAnalysis &properties,
                           ConstantRecordValues &constants) {
  llvm::SmallVector<llvm::StringRef, 4> path;
  Value record;
  do {
    path.push_back(field.getValue());
    record = field.getInput();
    field = record.getDefiningOp<GetFieldOp>();
  } while (field);

  if (auto read = record.getDefiningOp<ReadOp>()) {
    auto property = properties.resolve(read);
    if (!properties.isImmutablePrivate(property))
      return {};
    record = property.getInitial();
  }
  if (!constants.contains(record))
    return {};
  for (auto name : llvm::reverse(path)) {
    record = layouts.field(record, name);
    if (!record)
      return {};
  }
  return record.getDefiningOp<LiteralOp>();
}

struct FoldRecordProjections
    : impl::XrFoldRecordProjectionsBase<FoldRecordProjections> {
  void runOnOperation() override {
    auto module = getOperation();
    const PropertyAnalysis *properties = nullptr;
    std::optional<RecordLayouts> layouts;
    bool changed = false;
    for (;;) {
      ConstantRecordValues constants;
      llvm::SmallVector<std::pair<GetFieldOp, StringAttr>> projections;
      module.walk([&](GetFieldOp field) {
        if (!layouts) {
          layouts.emplace(module);
          properties = &getAnalysis<PropertyAnalysis>();
        }
        if (auto literal = projectedLiteral(field, *layouts, *properties, constants);
            literal && literal.getResult().getType() == field.getResult().getType())
          projections.emplace_back(field, literal.getValueAttr());
      });
      if (projections.empty()) {
        if (!changed)
          markAllAnalysesPreserved();
        return;
      }
      changed = true;
      IRRewriter rewriter(&getContext());
      for (auto [field, spelling] : projections) {
        rewriter.setInsertionPoint(field);
        rewriter.replaceOpWithNewOp<LiteralOp>(field, field.getResult().getType(),
                                               spelling);
      }
      if (failed(foldConstants(module, *properties))) {
        signalPassFailure();
        return;
      }
    }
  }
};

struct SpecializeRotationTracks
    : impl::XrSpecializeRotationTracksBase<SpecializeRotationTracks> {
  void runOnOperation() override {
    auto module = getOperation();
    llvm::SmallVector<GeometryFunctionOp> tracks;
    module.walk([&](GeometryFunctionOp op) {
      if (op.getValue() == "quaternion-track")
        tracks.push_back(op);
    });
    if (tracks.empty()) {
      markAllAnalysesPreserved();
      return;
    }
    const auto &layouts = getAnalysis<RecordLayouts>();
    IRRewriter rewriter(&getContext());
    bool changed = false;
    for (auto track : tracks) {
      auto value = track.getInputs().front();
      auto array = value.getDefiningOp<RecordArrayOp>();
      if (!array || !value.hasOneUse() || array.getItems().empty())
        continue;
      ConstantRecordValues constants;
      llvm::SmallVector<Value> inputs;
      inputs.reserve(array.getItems().size() * 2);
      double previous = -1.0;
      for (Value row : array.getItems()) {
        auto time = layouts.field(row, "time");
        auto orientation = layouts.field(row, "orientation");
        auto literal = time ? time.getDefiningOp<LiteralOp>() : LiteralOp();
        auto seconds = literal ? parseFloatLiteral(literal.getValue()) : std::nullopt;
        if (!seconds || *seconds < 0.0 || *seconds <= previous || !orientation)
          break;
        // The model and record shells can go away. Keep the rotation reads in
        // row order and only discard auxiliary fields that are safe literals.
        auto record = row.getDefiningOp<MakeRecordOp>();
        if (llvm::any_of(record.getFields(), [&](Value field) {
              return field != time && field != orientation && !constants.contains(field);
            }))
          break;
        previous = *seconds;
        inputs.append({time, orientation});
      }
      if (inputs.size() != array.getItems().size() * 2)
        continue;
      rewriter.setInsertionPoint(track);
      rewriter.replaceOpWithNewOp<GeometryFunctionOp>(
          track, track.getResult().getType(), inputs, "quaternion-track-keys");
      changed = true;
    }
    if (!changed)
      markAllAnalysesPreserved();
    else if (failed(foldConstants(module, getAnalysis<PropertyAnalysis>())))
      signalPassFailure();
  }
};
} // namespace
} // namespace xrack::dialect
