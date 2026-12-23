#ifndef XRACK_VERIFY_ITEM_SCHEMA_H
#define XRACK_VERIFY_ITEM_SCHEMA_H

#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/Support/JSON.h"

namespace xrack::dialect::verification {
enum class PropertyEffect {
  Layout, Paint, Accessibility, FixedText, FixedImage, WindowLayer
};
llvm::StringRef partParents(ItemKind part);
bool acceptsPart(ItemKind control, ItemKind part);
bool isIndexedSelector(ItemKind kind);
bool supportsFixedChildren(ElementOp element);
PropertyEffect intrinsicEffect(ElementOp element, llvm::StringRef name);

bool validDelegate(ItemKind base, llvm::StringRef alias);
mlir::LogicalResult verifyIntrinsicBindings(ElementOp element);
mlir::LogicalResult verifyIntrinsicLink(ElementOp element, ControlLinkOp link);
mlir::LogicalResult verifyIntrinsicEvent(ElementOp element, HandlerOp handler,
                                         const llvm::json::Array &parameters);
} // namespace xrack::dialect::verification
#endif
