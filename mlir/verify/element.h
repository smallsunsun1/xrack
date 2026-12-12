#ifndef XRACK_MLIR_VERIFY_ELEMENT_H
#define XRACK_MLIR_VERIFY_ELEMENT_H

#include "mlir/verify/controls.h"
#include "llvm/ADT/DenseSet.h"
#include <optional>

namespace xrack::dialect::verification {
/// Per-element verifier. Cross-member conflicts are checked in declaration
/// order.
class ElementVerifier {
public:
  ElementVerifier(ElementOp element, ElementOp parent, ItemKind parentKind,
                  bool root)
      : ownerOp(element), kind(element.getItemKind()), parent(parent),
        parentKind(parentKind), root(root), body(element.getBody().front()) {}
  mlir::LogicalResult verify();

private:
  mlir::LogicalResult verifyParts();
  mlir::LogicalResult verifyTemplates();
  mlir::LogicalResult verifyActionGroup();
  mlir::LogicalResult verifyButtonGroup();
  mlir::LogicalResult verifySecondaryWindow();
  mlir::LogicalResult verifyMeshLoader();
  mlir::LogicalResult verifyNativeDialog();
  mlir::LogicalResult verifySoundEffect();
  mlir::LogicalResult verifyClock();
  mlir::LogicalResult verifyAction();
  mlir::LogicalResult verifyRelations();
  mlir::LogicalResult verifyChildrenAndLinks(mlir::Operation &child);
  mlir::LogicalResult verifySpatialInput(BindOp bind);
  mlir::LogicalResult verifySceneNodes(BindOp bind);
  mlir::LogicalResult verifySceneView(BindOp bind);
  mlir::LogicalResult verifyEditors(BindOp bind);
  mlir::LogicalResult verifyIndicatorsAndText(BindOp bind);
  mlir::LogicalResult verifyLayoutAndControls(BindOp bind);
  mlir::LogicalResult verifyActionsAndViews(BindOp bind);
  mlir::LogicalResult verifyListAndStack(BindOp bind);
  mlir::LogicalResult verifyCalendarAndRange(BindOp bind);
  mlir::LogicalResult verifyPanelsAndTables(BindOp bind);
  mlir::LogicalResult verifyMemberRules(mlir::Operation &child);
  mlir::LogicalResult verifyMembers();
  mlir::LogicalResult verifyCounts();

  ElementOp ownerOp;
  const ItemKind kind;
  ElementOp parent;
  const ItemKind parentKind;
  const bool root;
  mlir::Block &body;

  const bool spatialVisual =
      kind == ItemKind::Node3D || kind == ItemKind::Model3D ||
      kind == ItemKind::Item2D || kind == ItemKind::Camera3D ||
      kind == ItemKind::Light3D || kind == ItemKind::ReflectionProbe3D ||
      kind == ItemKind::ParticleSystem3D || kind == ItemKind::FogVolume3D ||
      kind == ItemKind::SectionPlane3D || kind == ItemKind::Path3D ||
      kind == ItemKind::PathFollower3D || kind == ItemKind::Decal3D ||
      kind == ItemKind::PlanarReflection3D;
  const bool pageSlot =
      kind == ItemKind::PageHeader || kind == ItemKind::PageFooter;
  const bool table = isTableView(kind);
  const bool standardTable = kind == ItemKind::StandardTableView;
  const bool tree = kind == ItemKind::TreeView;
  const bool interval = kind == ItemKind::RangeSlider;
  const bool textCell =
      kind == ItemKind::TableCell || kind == ItemKind::TreeCell;
  const bool scrollControl = isScrollControl(kind);
  const bool pushButton = isPushButton(kind);
  ItemKind childKind = kind == ItemKind::RadioGroup  ? ItemKind::RadioButton
                       : kind == ItemKind::TabWidget ? ItemKind::Tab
                       : kind == ItemKind::TabBar    ? ItemKind::TabButton
                       : kind == ItemKind::SwipeView ? ItemKind::SwipePage
                       : kind == ItemKind::StackView ? ItemKind::StackPage
                                                     : ItemKind::Invalid;

  bool virtualDelegate = false;
  bool linkedAction = false;
  bool attachedScroll = false;
  bool attachedRadio = false;
  bool hasCheckRefs = false;

  unsigned options = 0;
  bool repeated = false;
  unsigned listChildren = 0;
  unsigned contextMenus = 0;
  unsigned tooltips = 0;
  unsigned tooltipChildren = 0;
  bool tooltipText = false;
  unsigned cellTextBindings = 0;
  unsigned columns = 0;
  unsigned tableModels = 0;
  unsigned columnFields = 0;
  std::optional<unsigned> cells;
  llvm::StringSet<> intervalEndpoints;
  llvm::StringSet<> viewportOffsets;
  llvm::DenseSet<ItemKind> pageSlots;
  llvm::DenseSet<ItemKind> swipeSlots;
  llvm::StringSet<> animations;
  llvm::StringSet<> visualBindings;
  llvm::StringSet<> eventHandlers;
  ReadOp intervalTarget;
  ReadOp comboTextTarget;
  ReadOp calendarTarget;
  ReadOp viewportTarget;
  bool checkboxBoolean = false;
  bool checkboxState = false;
};
} // namespace xrack::dialect::verification
#endif
