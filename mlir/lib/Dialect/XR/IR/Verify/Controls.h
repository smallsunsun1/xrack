#ifndef XRACK_MLIR_VERIFY_CONTROLS_H
#define XRACK_MLIR_VERIFY_CONTROLS_H

#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/StringSet.h"

namespace xrack::dialect::verification {
bool isSceneTextureSize(llvm::StringRef name);
bool spatialPoseOwner(ItemKind kind);
mlir::Type spatialPoseType(llvm::StringRef property, mlir::MLIRContext *ctx);
mlir::Type characterStateType(llvm::StringRef name, mlir::MLIRContext *ctx);
bool isSpatialPoseProperty(ItemKind kind, llvm::StringRef name,
                           mlir::MLIRContext *ctx);
mlir::Type sceneMountPropertyType(llvm::StringRef name, mlir::MLIRContext *ctx);
bool validSceneMountPlacement(mlir::Operation *op);
bool geometryProperty(llvm::StringRef name);
bool isPane(ItemKind kind);
bool isTextSubmissionRule(ItemKind kind, llvm::StringRef name);
bool isTextEditor(ItemKind kind);
bool supportsTextQuery(ItemKind kind, llvm::StringRef name);
bool validTextEditorAppearance(ItemKind kind, llvm::StringRef name,
                               mlir::Type type);
bool isTextCommandProperty(ItemKind kind, llvm::StringRef name);
bool isTextSelectionProperty(ItemKind kind, llvm::StringRef name);
bool isWindow(ItemKind kind);
bool validApplicationWindowBinding(ItemKind kind, llvm::StringRef name,
                                   mlir::Type type);
bool isPushButton(ItemKind kind);
bool validButtonGeometryBinding(ItemKind kind, llvm::StringRef name,
                                mlir::Type type);
bool validPaneBinding(ItemKind kind, llvm::StringRef name, mlir::Type type);
bool windowStatusProperty(llvm::StringRef name);
bool windowGeometryLength(llvm::StringRef name);
mlir::Type touchAreaType(mlir::MLIRContext *context, llvm::StringRef property);
bool usesListTemplate(ItemKind kind);
bool isSwipeSlot(ItemKind kind);
bool isTableView(ItemKind kind);
bool isSelectionList(ItemKind kind);
bool isRowSelectionView(ItemKind kind);
bool isRowKeyView(ItemKind kind);
bool isKeyedRowView(ElementOp view);
bool isSelectedIndexProperty(ItemKind kind, llvm::StringRef name);
bool isVirtualView(ItemKind kind);
bool isContentViewport(ItemKind kind);
bool isViewCountProperty(ItemKind kind, llvm::StringRef name);
bool isViewport(ItemKind kind);
bool isScrollControl(ItemKind kind);
bool isScrollThumbMetric(llvm::StringRef name);
bool isScrollStateMetric(ItemKind kind, llvm::StringRef name);
mlir::Type scaleRotateType(mlir::MLIRContext *context, llvm::StringRef name);
mlir::Type swipeType(mlir::MLIRContext *context, llvm::StringRef name);
bool isScrollBarExtent(llvm::StringRef name);
bool isViewportProperty(llvm::StringRef name);
bool isViewportOffset(ItemKind kind, llvm::StringRef name);
bool isStaticViewport(ElementOp target);
ReadOp writableNavigationModelRead(ElementOp target);
bool isTimePicker(ItemKind kind);
bool isPickerPopup(ItemKind kind);
bool isWindowOverlay(ItemKind kind);
bool isNativeDialog(ItemKind kind);
llvm::StringRef comboValueTypeName(mlir::Type type);
mlir::LogicalResult verifyStackRoute(mlir::Operation *op, ElementOp view,
                                     mlir::Value input,
                                     llvm::StringSet<> *seen = nullptr);
bool isNavigationGroup(ItemKind kind);
bool hasNavigationValue(ElementOp element);
ElementOp enclosingVisualTemplate(mlir::Operation *op);
bool isVirtualItemDelegate(ElementOp element);
bool isVirtualSwitchPart(ItemKind owner, ElementOp part);
ElementOp enclosingTreeRow(ElementOp element);
bool hasStaticEditorPath(ElementOp element, ElementOp row);
mlir::Value recordFieldBase(mlir::Value value);
bool forbiddenInTooltip(ItemKind kind);
bool validCompositionBinding(ItemKind kind, llvm::StringRef name,
                             mlir::Type type);
bool validTransformBinding(ItemKind kind, llvm::StringRef name,
                           mlir::Type type);
bool anchorTargetProperty(llvm::StringRef name);
bool anchorMarginProperty(llvm::StringRef name);
bool validAnchorBinding(llvm::StringRef name, mlir::Type type);
bool validBoxShadowBinding(ItemKind kind, llvm::StringRef name,
                           mlir::Type type);
bool validImageBinding(ItemKind kind, llvm::StringRef name, mlir::Type type);
bool nonExclusiveGroup(ElementOp element);
bool nonExclusiveButtonGroup(ElementOp element);
RepeatOp instanceRepeat(InstanceOp instance);
ReadOp instanceRowModel(InstanceLinkOp link);
InstanceLinkOp clipboardTarget(ClipboardPasteOp parser);
ReturnOp clipboardResult(ClipboardPasteOp parser);
ReadOp editableRowModel(RowLinkOp link);
bool physicsUsesShapeList(llvm::StringRef operation);
bool physicsSyncsJoints(llvm::StringRef operation);
bool physicsSyncsBodies(llvm::StringRef operation);
bool staticPropertyOwner(mlir::Operation *op);
bool matchesDeclaredType(mlir::Type type, llvm::StringRef declared);
bool focusTargetKind(ItemKind kind);
} // namespace xrack::dialect::verification

#endif
