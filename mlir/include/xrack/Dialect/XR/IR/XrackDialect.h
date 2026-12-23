#ifndef XRACK_MLIR_XRACK_DIALECT_H
#define XRACK_MLIR_XRACK_DIALECT_H

#include "mlir/IR/BuiltinOps.h"
#include "mlir/IR/Dialect.h"
#include "mlir/IR/OpDefinition.h"
#include "mlir/IR/SymbolTable.h"
#include "mlir/Interfaces/SideEffectInterfaces.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h.inc"
#include "llvm/ADT/StringRef.h"
#include <optional>

#define GET_TYPEDEF_CLASSES
#include "xrack/Dialect/XR/IR/XrackTypes.h.inc"

#include "xrack/Dialect/XR/IR/XrackEnums.h.inc"

#define GET_ATTRDEF_CLASSES
#include "xrack/Dialect/XR/IR/XrackAttrs.h.inc"

namespace mlir::OpTrait {
template <typename Concrete>
class XrackExpression : public TraitBase<Concrete, XrackExpression> {};
} // namespace mlir::OpTrait

#define GET_OP_CLASSES
#include "xrack/Dialect/XR/IR/XrackOps.h.inc"

namespace xrack::dialect {
/// Key used to reference an element or instance within its component.
llvm::StringRef scopedOwnerKey(::mlir::Operation *op);

/// XR expressions evaluate at their use sites. Standalone actions are separate operations.
bool isExpression(::mlir::Operation &op);

/// Spatial queries that return an ordered snapshot of distinct bodies.
inline bool isSpatialListQuery(llvm::StringRef name) {
  return name == "shape-overlap" || name == "shape-cast-all" ||
         name == "ray-cast-all";
}

/// Decode a finite XR float, length or percentage literal.
std::optional<double> parseFloatLiteral(llvm::StringRef spelling);
std::optional<llvm::SmallVector<double, 6>>
parseGeometryLiteral(mlir::Type type, llvm::StringRef spelling);
using RotationTrackKeys = llvm::SmallVector<double, 10>;
/// Flattened keys in (seconds, x, y, z, w) order.
std::optional<RotationTrackKeys> parseRotationTrackLiteral(llvm::StringRef spelling);

inline constexpr unsigned MaxProceduralTextureBytes = 16 * 1024 * 1024;
// A packed 2D texture can use its entire byte budget for a single row.
inline constexpr unsigned MaxTextureDataDimension = MaxProceduralTextureBytes / 4;
inline constexpr unsigned MaxVolumeDataDimension = 256;

/// Check the XR compiler's top-level contract, beyond the per-operation ODS
/// checks.
::mlir::LogicalResult verifyModule(::mlir::ModuleOp module);
} // namespace xrack::dialect

#endif
