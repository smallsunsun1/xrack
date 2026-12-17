#include "xrack/Target/Naga/Instructions.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/TypeSwitch.h"

namespace xrs {
using namespace mlir;
bool encodeShader(Block &body, llvm::SmallVectorImpl<XrsInstruction> &code) {
  llvm::DenseMap<Value, uint32_t> ids;
  for (Operation &op : body) {
    if (op.getNumOperands() > 3 || op.getNumResults() > 1)
      return false;
    uint32_t operands[3] = {};
    for (auto [i, v] : llvm::enumerate(op.getOperands())) {
      auto it = ids.find(v);
      if (it == ids.end())
        return false;
      operands[i] = it->second;
    }
    auto opcode =
        llvm::TypeSwitch<Operation *, std::optional<XrsOpcode>>(&op)
            .Case<ApplyEffectOp>([&](ApplyEffectOp op) {
              operands[1] = op.getStage();
              return XRS_APPLY_EFFECT;
            })
            .Case<HalfColorOp>([](auto) { return XRS_HALF_COLOR; })
            .Case<SceneOp>([](auto) { return XRS_SCENE; })
            .Case<BloomOp>([](auto) { return XRS_BLOOM; })
            .Case<FlareOp>([](auto) { return XRS_FLARE; })
            .Case<BlackOp>([](auto) { return XRS_BLACK; })
            .Case<DisplayOp>([](auto) { return XRS_DISPLAY; })
            .Case<DisplayBloomOp>([](auto) { return XRS_DISPLAY_BLOOM; })
            .Case<LutOp>([](auto) { return XRS_LUT; })
            .Case<GradeOp>([](auto) { return XRS_GRADE; })
            .Case<EncodeOp>([](auto) { return XRS_ENCODE; })
            .Case<MaterializeOp>([](auto) { return XRS_MATERIALIZE; })
            .Case<OffsetOp>([&](OffsetOp read) {
              operands[1] = read.getDx();
              operands[2] = read.getDy();
              return XRS_OFFSET;
            })
            .Case<PresentOp>([](auto) { return XRS_PRESENT; })
            .Case<ColorOp>([](auto) { return XRS_RGB; })
            .Case<AlphaOp>([](auto) { return XRS_ALPHA; })
            .Case<ScaleOp>([](auto) { return XRS_SCALE; })
            .Case<PackOp>([](auto) { return XRS_PACK; })
            .Case<AddOp>([](auto) { return XRS_ADD; })
            .Case<MulOp>([](auto) { return XRS_MUL; })
            .Case<CellOp>([](auto) { return XRS_CELL; })
            .Case<IlluminationOp>([](auto) { return XRS_ILLUMINATION; })
            .Case<MaterialOp>([](auto) { return XRS_MATERIAL; })
            .Case<SeedOp>([](auto) { return XRS_SEED; })
            .Case<AlbedoOp>([](auto) { return XRS_ALBEDO; })
            .Case<SolutionOp>([](auto) { return XRS_SOLUTION; })
            .Case<HistoryOp>([](auto) { return XRS_HISTORY; })
            .Case<GatherOp>([&](GatherOp gather) {
              operands[1] = gather.getFromSeed();
              return XRS_GATHER;
            })
            .Case<ReflectOp>([](auto) { return XRS_REFLECT; })
            .Case<FmaOp>([](auto) { return XRS_FMA; })
            .Case<RoundOp>([](auto) { return XRS_ROUND; })
            .Case<IndirectOp>([](auto) { return XRS_INDIRECT; })
            .Case<BlendOp>([](auto) { return XRS_BLEND; })
            .Case<SaveSeedOp>([](auto) { return XRS_SAVE_SEED; })
            .Case<SaveAlbedoOp>([](auto) { return XRS_SAVE_ALBEDO; })
            .Case<SaveBounceOp>([](auto) { return XRS_SAVE_BOUNCE; })
            .Case<SaveSolutionOp>([](auto) { return XRS_SAVE_SOLUTION; })
            .Case<SaveHistoryOp>([](auto) { return XRS_SAVE_HISTORY; })
            .Default([](auto) { return std::nullopt; });
    if (!opcode)
      return false;
    code.push_back({*opcode, operands[0], operands[1], operands[2]});
    if (op.getNumResults())
      ids.try_emplace(op.getResult(0), ids.size());
  }
  return true;
}
} // namespace xrs
