#include "Controls.h"
#include "Element.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include <initializer_list>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

LogicalResult ElementVerifier::verifyIndicatorsAndText(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if (kind == ItemKind::ProgressIndicator || kind == ItemKind::Spinner ||
      kind == ItemKind::BusyIndicator) {
    auto type = bind.getInput().getType();
    if (kind == ItemKind::ProgressIndicator &&
        (name == "position" || name == "visual-position"))
      return child.emitOpError("progress positions are read-only");
    if ((name == "progress" &&
         (kind == ItemKind::BusyIndicator || !isa<FloatType>(type))) ||
        ((name == "minimum" || name == "maximum") &&
         (kind != ItemKind::ProgressIndicator || !isa<FloatType>(type))) ||
        (name == "indeterminate" &&
         (kind == ItemKind::BusyIndicator || !isa<BoolType>(type))) ||
        (name == "running" &&
         (kind != ItemKind::BusyIndicator || !isa<BoolType>(type))) ||
        ((name == "animated" || name == "enabled") && !isa<BoolType>(type)) ||
        ((name == "track-color" || name == "color") && !isa<ColorType>(type)) ||
        (name == "stroke-width" &&
         (kind == ItemKind::ProgressIndicator || !isa<LengthType>(type))))
      return child.emitOpError("incorrect activity indicator property type");
  }
  if ((name == "check-state" || name == "tristate") &&
      (kind != ItemKind::CheckBox ||
       (name == "check-state" &&
        !isa<CheckStateType>(bind.getInput().getType())) ||
       (name == "tristate" && !isa<BoolType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect CheckBox property or type");
  if ((name == "accessible-name" || name == "accessible-description") &&
      !isa<StringType>(bind.getInput().getType()))
    return child.emitOpError("accessibility labels require strings");
  if (name == "accessible-labelled-by")
    return child.emitOpError("accessible-labelled-by requires an xr.accessible_label reference");
  if ((name == "cursor-visible" &&
       (!isTextEditor(kind) || !isa<BoolType>(bind.getInput().getType()))) ||
      (name == "cursor-color" &&
       (!isTextEditor(kind) || !isa<ColorType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect editor cursor property or type");
  if (name == "accessible-ignored" &&
      ((kind != ItemKind::Text && kind != ItemKind::Label &&
        kind != ItemKind::StyledText) ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("accessible-ignored requires a boolean on a text label");
  if (name == "accessible-live" &&
      ((kind != ItemKind::Text && kind != ItemKind::Label) ||
       !isa<AccessibleLiveType>(bind.getInput().getType())))
    return child.emitOpError(
        "accessible-live requires an AccessibleLive on Text or Label");
  if (name == "accessible-heading-level" &&
      ((kind != ItemKind::Text && kind != ItemKind::Label) ||
       !isa<IntType>(bind.getInput().getType())))
    return child.emitOpError(
        "accessible-heading-level requires an integer on Text or Label");
  if (!validAnchorBinding(name, bind.getInput().getType()))
    return bind.emitOpError("incorrect anchor property type");
  if (!validTransformBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError("incorrect visual transform property or type");
  if (name == "clip" && ((kind != ItemKind::Rectangle &&
                          kind != ItemKind::Flickable && !isPane(kind)) ||
                         !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("clip requires a boolean on Rectangle, Flickable, "
                             "Pane or ControlFrame");
  if (!validPaneBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError("incorrect Pane or ControlFrame property type");
  if (!validApplicationWindowBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError(
        "ApplicationWindow padding and spacing require lengths");
  if (kind == ItemKind::MenuBar && name == "background" &&
      !isa<BrushType, ColorType>(bind.getInput().getType()))
    return child.emitOpError("MenuBar background requires a brush");
  if (!validButtonGeometryBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError(
        "incorrect RoundButton or ToolSeparator property type");
  if (!validBoxShadowBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError("incorrect Rectangle shadow property type");
  if (name == "layout-direction" &&
      !isa<LayoutDirectionType>(bind.getInput().getType()))
    return child.emitOpError(
        "layout-direction requires a LayoutDirection value");
  if (!validCompositionBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError(
        name == "cache-rendering-hint"
            ? "cache-rendering-hint requires a boolean on a visual item"
            : "z and opacity require a visual item and a float");
  if (!validImageBinding(kind, name, bind.getInput().getType()))
    return child.emitOpError("incorrect Image property type");
  if (kind == ItemKind::MediaPlayer) {
    auto type = bind.getInput().getType();
    if (((name == "source" || name == "subtitle-file") &&
         !isa<StringType>(type)) ||
        ((name == "autoplay" || name == "muted") && !isa<BoolType>(type)) ||
        ((name == "volume" || name == "playback-rate") &&
         !isa<FloatType>(type)) ||
        ((name == "loops" || name == "audio-track" ||
          name == "subtitle-track" || name == "network-bandwidth") &&
         !isa<IntType>(type)) ||
        (name == "image-fit" && !isa<ImageFitType>(type)) ||
        llvm::StringSwitch<bool>(name)
            .Cases({"duration",       "position",        "ready",
                    "ended",          "playing",         "error",
                    "status",         "seekable",        "has-audio",
                    "has-video",      "audio-tracks",    "subtitle-tracks",
                    "media-title",    "subtitle",        "audio-error",
                    "subtitle-error", "buffer-progress", "bitrate",
                    "live",           "seek-start",      "seek-end",
                    "at-live-edge"},
                   true)
            .Default(false))
      return child.emitOpError("incorrect MediaPlayer property or type");
  }
  if (kind == ItemKind::AnimatedImage &&
      ((name == "current-frame" || name == "frame-count") ||
       ((name == "playing" || name == "paused") &&
        !isa<BoolType>(bind.getInput().getType())) ||
       (name == "speed" && !isa<FloatType>(bind.getInput().getType())) ||
       (name == "loops" && !isa<IntType>(bind.getInput().getType()))))
    return child.emitOpError(
        "incorrect AnimatedImage playback property or type");
  if (!validTextEditorAppearance(kind, name, bind.getInput().getType()))
    return child.emitOpError(
        "incorrect text editor appearance property or type");
  if (name == "link-color" && (!supportsTextQuery(kind, "link-at") ||
                               !isa<ColorType>(bind.getInput().getType())))
    return child.emitOpError("link-color requires a color on StyledText, TextArea or TextEdit");
  if (name == "copy-with-formatting" &&
      (!supportsTextQuery(kind, "link-at") || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("copy-with-formatting requires a boolean on a rich text control");
  if ((name == "selection-color" || name == "selected-text-color") &&
      (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
       !isa<ColorType>(bind.getInput().getType())))
    return child.emitOpError()
           << name << " requires a color on a text editor or StyledText";
  if (kind == ItemKind::Text || kind == ItemKind::Label ||
      kind == ItemKind::StyledText) {
    auto type = bind.getInput().getType();
    if ((name == "text" &&
         !(kind == ItemKind::StyledText ? isa<StyledTextType>(type)
                                        : isa<StringType>(type))) ||
        (kind == ItemKind::StyledText && name == "enabled" &&
         !isa<BoolType>(type)) ||
        (name == "wrap" && !isa<TextWrapType>(type)) ||
        (name == "overflow" && !isa<TextOverflowType>(type)) ||
        (name == "max-lines" && !isa<IntType>(type)) ||
        (name == "horizontal-alignment" &&
         !isa<TextHorizontalAlignmentType>(type)) ||
        (name == "vertical-alignment" && !isa<TextVerticalAlignmentType>(type)))
      return child.emitOpError("incorrect text layout property type");
  }
  if (isTextEditor(kind) && kind != ItemKind::ComboBox &&
      name == "horizontal-alignment" &&
      !isa<TextHorizontalAlignmentType>(bind.getInput().getType()))
    return child.emitOpError(
        "horizontal-alignment requires a TextHorizontalAlignment value");

  return success();
}

LogicalResult ElementVerifier::verifyLayoutAndControls(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if (kind == ItemKind::FlowLayout || kind == ItemKind::ToolBar ||
      kind == ItemKind::FlexboxLayout) {
    auto type = bind.getInput().getType();
    if ((name == "orientation" && !isa<OrientationType>(type)) ||
        (name == "alignment" && !isa<LayoutAlignmentType>(type)) ||
        (kind == ItemKind::ToolBar && name == "wrap" && !isa<BoolType>(type)) ||
        (name == "flex-direction" && !isa<FlexboxLayoutDirectionType>(type)) ||
        (name == "flex-wrap" && !isa<FlexboxLayoutWrapType>(type)) ||
        (name == "cross-axis-line-alignment" &&
         !isa<LayoutAlignmentType>(type)) ||
        (name == "cross-axis-alignment" &&
         !isa<CrossAxisAlignmentType>(type)) ||
        ((name == "spacing" || name == "horizontal-spacing" ||
          name == "spacing-horizontal" || name == "spacing-vertical" ||
          name == "vertical-spacing" || name == "padding" ||
          name == "padding-left" || name == "padding-right" ||
          name == "padding-top" || name == "padding-bottom") &&
         !isa<LengthType>(type)))
      return child.emitOpError() << "incorrect " << kind << " property type";
  }
  if ((isPushButton(kind) || kind == ItemKind::DelayButton ||
       kind == ItemKind::MenuItem) &&
      name == "icon" && !isa<ImageType>(bind.getInput().getType()))
    return child.emitOpError("icon requires an image");
  if (isPushButton(kind) || kind == ItemKind::DelayButton) {
    auto type = bind.getInput().getType();
    if (((name == "icon-only" || name == "colorize-icon") &&
         !isa<BoolType>(type)) ||
        ((name == "icon-size" || name == "spacing") &&
         !isa<LengthType>(type)) ||
        (name == "display" && !isa<ButtonDisplayType>(type)))
      return child.emitOpError("incorrect button icon property type");
    if (isPushButton(kind) && (name == "checked" || name == "checkable") &&
        !isa<BoolType>(type))
      return child.emitOpError("button check properties require bool");
  }
  if (kind == ItemKind::Expander) {
    auto type = bind.getInput().getType();
    if ((name == "title" && !isa<StringType>(type)) ||
        (name == "content-padding" && !isa<LengthType>(type)) ||
        ((name == "enabled" || name == "expanded") && !isa<BoolType>(type)))
      return child.emitOpError("incorrect Expander property type");
  }
  if (kind == ItemKind::GroupBox) {
    auto type = bind.getInput().getType();
    if ((name == "title" && !isa<StringType>(type)) ||
        (name == "content-padding" && !isa<LengthType>(type)) ||
        ((name == "enabled" || name == "checked" || name == "checkable") &&
         !isa<BoolType>(type)))
      return child.emitOpError("incorrect GroupBox property type");
  }
  if (kind == ItemKind::StandardListView) {
    auto type = bind.getInput().getType();
    if ((name == "model" && !isa<StringListType, RecordListType>(type)) ||
        (name == "text-role" &&
         (!isa<StringType>(type) ||
          !bind.getInput().getDefiningOp<LiteralOp>())) ||
        (name == "follow-current" && !isa<BoolType>(type)) ||
        (name == "row-height" && !isa<LengthType>(type)) ||
        (name == "current-index" && !isa<IntType>(type)))
      return child.emitOpError("incorrect StandardListView property type");
  }
  if (kind == ItemKind::GridView) {
    auto type = bind.getInput().getType();
    if (((name == "cell-width" || name == "cell-height" || name == "spacing") &&
         !isa<LengthType>(type)) ||
        ((name == "follow-current" || name == "enabled") &&
         !isa<BoolType>(type)) ||
        (name == "current-index" && !isa<IntType>(type)))
      return child.emitOpError("incorrect GridView property type");
  }
  if (kind == ItemKind::DelayButton) {
    auto type = bind.getInput().getType();
    if ((name == "delay" && !isa<IntType>(type)) ||
        (name == "progress-color" && !isa<ColorType>(type)) ||
        ((name == "enabled" || name == "checked") && !isa<BoolType>(type)))
      return child.emitOpError("incorrect DelayButton property type");
  }
  if (kind == ItemKind::Tumbler || kind == ItemKind::PathView) {
    auto type = bind.getInput().getType();
    if (kind == ItemKind::PathView &&
        ((name == "path" && !isa<StringType>(type)) ||
         ((name == "item-width" || name == "item-height") &&
          !isa<LengthType>(type)) ||
         (name == "orientation" && !isa<OrientationType>(type))))
      return child.emitOpError("incorrect PathView path or item geometry type");
    if (name == "dragging" || name == "flicking" || name == "moving")
      return child.emitOpError() << kind << " motion state is read-only";
    if (name == "flick-deceleration" && !isa<FloatType>(type))
      return child.emitOpError()
             << kind << " flick-deceleration requires float";
    if (name == "current-text" || name == "enabled-role")
      return child.emitOpError() << "cannot bind this " << kind << " property";
    if ((name == "model" && !isa<StringListType, RecordListType>(type)) ||
        ((name == "text-role" || name == "value-role") &&
         !isa<StringType>(type)) ||
        ((name == "current-index" || name == "count" ||
          name == "visible-item-count") &&
         !isa<IntType>(type)) ||
        ((name == "wrap" || name == "enabled") && !isa<BoolType>(type)))
      return child.emitOpError() << "incorrect " << kind << " property type";
    if ((name == "count" || name == "model") &&
        llvm::any_of(body.getOps<BindOp>(), [&](BindOp other) {
          return other.getName() == (name == "model" ? "count" : "model");
        }))
      return child.emitOpError() << kind << " accepts either model or count";
  }
  if (kind == ItemKind::SearchField) {
    auto type = bind.getInput().getType();
    if (((name == "text" || name == "placeholder-text" ||
          name == "suggestions-for") &&
         !isa<StringType>(type)) ||
        (name == "suggestions" && !isa<StringListType>(type)) ||
        ((name == "live" || name == "read-only" || name == "enabled") &&
         !isa<BoolType>(type)))
      return child.emitOpError("incorrect SearchField property type");
  }
  if (kind == ItemKind::ComboBox) {
    auto type = bind.getInput().getType();
    if (((name == "editable" || name == "auto-complete") &&
         !isa<BoolType>(type)) ||
        ((name == "edit-text" || name == "placeholder-text") &&
         !isa<StringType>(type)))
      return child.emitOpError("incorrect editable ComboBox property type");
    if (((name == "text-role" || name == "value-role" ||
          name == "enabled-role") &&
         !isa<StringType>(type)) ||
        (name == "model" && !isa<StringListType, RecordListType>(type)))
      return child.emitOpError("incorrect ComboBox property type");
  }

  return success();
}

LogicalResult ElementVerifier::verifyActionsAndViews(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if (linkedAction) {
    if (name == "checked" || name == "checkable" || name == "shortcut")
      return child.emitOpError("property belongs to the linked Action");
    if ((name == "text" && !isa<StringType>(bind.getInput().getType())) ||
        (name == "enabled" && !isa<BoolType>(bind.getInput().getType())))
      return child.emitOpError("incorrect Action presentation property type");
  }
  if (kind == ItemKind::MenuItem && name == "shortcut" &&
      !isa<StringType>(bind.getInput().getType()))
    return child.emitOpError("menu shortcut requires a string");
  if (kind == ItemKind::StackPage && name == "visible")
    return child.emitOpError("StackView manages StackPage visibility");
  if (kind == ItemKind::StackPage &&
      (name == "active" || name == "stack-index" || name == "argument" ||
       name == "entries" || name == "entry-index"))
    return child.emitOpError("StackPage state is read-only");
  if (isViewCountProperty(kind, name) || isSelectedIndexProperty(kind, name))
    return child.emitOpError(
        "view counts and selection positions are read-only");
  if (isViewport(kind) && isViewportProperty(name)) {
    if (!isViewportOffset(kind, name))
      return child.emitOpError("viewport geometry is read-only");
    if (!isa<LengthType>(bind.getInput().getType()) ||
        !isStaticViewport(ownerOp))
      return child.emitOpError(
          "requires a length on a statically addressed viewport");
    if (!viewportOffsets.insert(name).second)
      return child.emitOpError("duplicate viewport offset");
  }
  if (isViewport(kind) && name == "enabled" &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("viewport enabled requires a boolean");
  if (name == "mouse-drag-pan-enabled" &&
      (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "mouse drag panning requires a boolean on a viewport");
  if ((name == "pull-to-refresh" || name == "refreshing") &&
      (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "pull-to-refresh properties require booleans on a viewport");
  if (name == "dismiss-keyboard-on-drag" &&
      (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "dismiss-keyboard-on-drag requires a boolean on a viewport");
  if (name == "preserve-scroll-anchor" &&
      (!isVirtualView(kind) || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "scroll anchoring requires a boolean on a virtual view");
  if (name == "movable-columns" &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("movable-columns requires a boolean on a table");
  if (name == "movable-rows" &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("movable-rows requires a boolean on a table");
  if ((name == "frozen-columns" || name == "frozen-rows") &&
      (!table || !isa<IntType>(bind.getInput().getType())))
    return child.emitOpError() << name << " requires an integer on a table";
  if (name == "row-header-width" &&
      (!table || !isa<LengthType>(bind.getInput().getType())))
    return child.emitOpError("row-header-width requires a length on a table");
  if (name == "row-header-text" &&
      (kind != ItemKind::TableRow ||
       !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError("row-header-text requires a string on a TableRow");
  if (name == "row-header-field" &&
      (!standardTable || !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError(
        "row-header-field requires a string on a StandardTableView");
  if (name == "resizable-rows" &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("resizable-rows requires a boolean on a table");
  if (name == "copyable" &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("copyable requires a boolean on a table");
  if (kind == ItemKind::WheelHandler &&
      ((name == "enabled" && !isa<BoolType>(bind.getInput().getType())) ||
       (name == "orientation" &&
        !isa<OrientationType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect WheelHandler property type");
  if (kind == ItemKind::HoverHandler) {
    if (name == "hovered" || name == "hover-x" || name == "hover-y")
      return child.emitOpError("hover state is read-only");
    if ((name == "blocking" || name == "enabled") &&
        !isa<BoolType>(bind.getInput().getType()))
      return child.emitOpError("incorrect HoverHandler property type");
  }
  if (kind == ItemKind::TouchArea && touchAreaType(ownerOp.getContext(), name))
    return child.emitOpError("TouchArea state is read-only");
  if (name == "press-and-hold-interval" &&
      ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
        !isPushButton(kind)) ||
       !isa<IntType>(bind.getInput().getType())))
    return child.emitOpError("press-and-hold-interval requires an integer on "
                             "TouchArea or a push button");
  if (name == "accepted-buttons" &&
      ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
       !isa<PointerButtonsType>(bind.getInput().getType())))
    return child.emitOpError(
        "accepted-buttons requires PointerButtons on TouchArea");
  if (name == "wheel-enabled" &&
      (!llvm::is_contained(
           std::initializer_list<ItemKind>{
               ItemKind::Slider, ItemKind::RangeSlider, ItemKind::Dial,
               ItemKind::SpinBox, ItemKind::DoubleSpinBox},
           kind) ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "wheel-enabled requires a boolean on a numeric control");
  if (name == "multi-touch" &&
      ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("multi-touch requires a boolean on TouchArea");
  if (name == "cursor-shape" &&
      ((kind != ItemKind::HoverHandler && kind != ItemKind::TouchArea) ||
       !isa<CursorShapeType>(bind.getInput().getType())))
    return child.emitOpError(
        "cursor-shape requires a CursorShape on HoverHandler or TouchArea");
  if ((name == "pasteable" || name == "undoable") &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError() << name << " requires a boolean on a table view";
  if (supportsTextQuery(kind, name) || geometryProperty(name) ||
      isSpatialPoseProperty(kind, name, ownerOp.getContext()))
    return child.emitOpError("geometry properties are read-only");
  if (name == "clipboard-text") {
    auto row = dyn_cast<ElementOp>(ownerOp->getParentOp());
    if (!row || row.getItemKind() != ItemKind::TableRow ||
        !isa<StringType>(bind.getInput().getType()))
      return child.emitOpError(
          "clipboard-text requires a string on a direct table cell");
  }
  if (name == "row-height-field" &&
      ((!table && kind != ItemKind::ListView &&
        kind != ItemKind::StandardListView && kind != ItemKind::TreeView) ||
       !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError(
        "row-height-field requires a string on a list, tree, or table");

  return success();
}

LogicalResult ElementVerifier::verifyListAndStack(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if ((name == "section-field" || name == "section-height" ||
       name == "sticky-section-headers") &&
      ((kind != ItemKind::ListView && kind != ItemKind::StandardListView) ||
       (name == "section-field" &&
        !isa<StringType>(bind.getInput().getType())) ||
       (name == "section-height" &&
        !isa<LengthType>(bind.getInput().getType())) ||
       (name == "sticky-section-headers" &&
        !isa<BoolType>(bind.getInput().getType()))))
    return child.emitOpError("invalid list section property");
  if (name == "row-key-field" &&
      (!isRowKeyView(kind) || !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError(
        "row-key-field requires a string on a list, grid, or table");
  if ((name == "typeahead-field" || name == "typeahead-enabled") &&
      (!isSelectionList(kind) ||
       (name == "typeahead-field" &&
        !isa<StringType>(bind.getInput().getType())) ||
       (name == "typeahead-enabled" &&
        !isa<BoolType>(bind.getInput().getType()))))
    return child.emitOpError("invalid list or grid typeahead property");
  if (name == "current-key" && isSelectionList(kind) &&
      !isa<IntType>(bind.getInput().getType()))
    return child.emitOpError("current-key requires an integer");
  if (name == "row-visible-field" &&
      (!isVirtualView(kind) || !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError(
        "row-visible-field requires a string on a virtual view");
  if ((name == "filter-field" || name == "filter-text") &&
      ((kind != ItemKind::TreeView && !standardTable) ||
       !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError(
        "filters require string properties on a TreeView or StandardTableView");
  if ((kind == ItemKind::Slider || kind == ItemKind::RangeSlider) &&
      ((name == "live" && !isa<BoolType>(bind.getInput().getType())) ||
       (name == "snap-mode" &&
        !isa<ScrollSnapModeType>(bind.getInput().getType()))))
    return child.emitOpError("invalid slider interaction property type");
  if (kind == ItemKind::StackView && name == "initial-page") {
    if (!isa<StringType>(bind.getInput().getType()))
      return child.emitOpError("initial-page requires a string route");
    if (failed(verifyStackRoute(&child, ownerOp, bind.getInput())))
      return failure();
  }
  if ((kind == ItemKind::StackView || kind == ItemKind::SwipeView) &&
      name == "transition-duration" && !isa<IntType>(bind.getInput().getType()))
    return child.emitOpError("transition-duration requires an integer");
  if (kind == ItemKind::StackView &&
      (name == "current-page" || name == "current-argument" ||
       name == "route-path" || name == "route-arguments" ||
       name == "depth" || name == "can-go-back"))
    return child.emitOpError("StackView state is read-only");
  if (name == "disabled-weekdays" &&
      (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
         kind == ItemKind::DatePickerPopup) ||
       !isa<IntListType>(bind.getInput().getType())))
    return child.emitOpError(
        "disabled-weekdays requires [int] on a date selection control");
  if ((name == "highlight-start" || name == "highlight-end") &&
      (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid) ||
       !isa<DateType>(bind.getInput().getType())))
    return child.emitOpError(
        "calendar highlight endpoints require a Date on Calendar or MonthGrid");
  if (name == "fixed-month" && (kind != ItemKind::MonthGrid ||
                                !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("fixed-month requires a boolean on MonthGrid");
  if (name == "disabled-dates" &&
      (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
         kind == ItemKind::DatePickerPopup) ||
       !isa<DateListType>(bind.getInput().getType())))
    return child.emitOpError(
        "disabled-dates requires [Date] on a date selection control");

  return success();
}

LogicalResult ElementVerifier::verifyCalendarAndRange(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if (kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
      kind == ItemKind::DayOfWeekRow || kind == ItemKind::WeekNumberColumn ||
      kind == ItemKind::DatePickerPopup) {
    auto type = bind.getInput().getType();
    if (((name == "date" || name == "display-month" || name == "minimum-date" ||
          name == "maximum-date" || name == "today") &&
         !isa<DateType>(type)) ||
        (name == "week-start" && !isa<IntType>(type)) ||
        (name == "enabled" && !isa<BoolType>(type)) ||
        (name == "weekday-labels" && !isa<StringListType>(type)))
      return child.emitOpError("incorrect Calendar property type");
    if (kind == ItemKind::DatePickerPopup && name == "display-month")
      return child.emitOpError("DatePickerPopup manages its display month");
    if ((name == "today" && kind != ItemKind::MonthGrid) ||
        (name == "weekday-labels" &&
         (kind == ItemKind::MonthGrid || kind == ItemKind::WeekNumberColumn)) ||
        (name == "display-month" && kind == ItemKind::DayOfWeekRow) ||
        ((name == "date" || name == "minimum-date" || name == "maximum-date") &&
         (kind == ItemKind::DayOfWeekRow ||
          kind == ItemKind::WeekNumberColumn)))
      return child.emitOpError(
          "property is unavailable on this calendar control");
  }
  if ((name == "minimum-time" || name == "maximum-time") &&
      (kind != ItemKind::TimePickerPopup ||
       !isa<TimeType>(bind.getInput().getType())))
    return child.emitOpError("time bounds require a Time on TimePickerPopup");
  if (isTimePicker(kind)) {
    auto type = bind.getInput().getType();
    if ((name == "time" && !isa<TimeType>(type)) ||
        ((name == "use-24-hour-format" || name == "show-seconds" ||
          name == "enabled") &&
         !isa<BoolType>(type)))
      return child.emitOpError("incorrect time picker property type");
  }
  if (kind == ItemKind::ColorPickerPopup) {
    auto type = bind.getInput().getType();
    if ((name == "color" && !isa<ColorType>(type)) ||
        ((name == "show-alpha" || name == "show-color-plane" ||
          name == "enabled") &&
         !isa<BoolType>(type)))
      return child.emitOpError("incorrect color picker property type");
  }
  if (kind == ItemKind::FontPickerPopup) {
    auto type = bind.getInput().getType();
    if ((name == "font" && !isa<FontType>(type)) ||
        (name == "preview-text" && !isa<StringType>(type)) ||
        (name == "enabled" && !isa<BoolType>(type)))
      return child.emitOpError("incorrect font picker property type");
  }
  if ((kind == ItemKind::TimePicker || isPickerPopup(kind)) &&
      (name == "accept-text" || name == "cancel-text" || name == "title") &&
      (!isPickerPopup(kind) || !isa<StringType>(bind.getInput().getType())))
    return child.emitOpError("incorrect picker label property type");
  if ((kind == ItemKind::SwipeView || kind == ItemKind::SwipePage) &&
      (((name == "enabled" || name == "visible" || name == "interactive") &&
        !isa<BoolType>(bind.getInput().getType())) ||
       (name == "current-index" && !isa<IntType>(bind.getInput().getType())) ||
       (name == "orientation" &&
        !isa<OrientationType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect swipe page or view property type");
  if (name == "auto-reveal-focus" &&
      (!isContentViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "auto-reveal-focus requires a boolean on ScrollView or Flickable");
  if (name == "reserve-scroll-bar-space" &&
      (kind != ItemKind::ScrollView ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "reserve-scroll-bar-space requires a boolean on ScrollView");
  if (name == "vertical-scroll-bar-policy" ||
      name == "horizontal-scroll-bar-policy") {
    const bool scrollable =
        name == "vertical-scroll-bar-policy"
            ? isVirtualView(kind) || kind == ItemKind::ScrollView ||
                  kind == ItemKind::TabBar
            : table || kind == ItemKind::ScrollView || kind == ItemKind::TabBar;
    if (!scrollable || !isa<ScrollBarPolicyType>(bind.getInput().getType()))
      return child.emitOpError(
          "requires a ScrollBarPolicy on a scrollable axis");
  }
  if ((name == "content-width" || name == "content-height") && !isPane(kind) &&
      (!isContentViewport(kind) ||
       !isa<LengthType, PercentType>(bind.getInput().getType())))
    return child.emitOpError("requires a scrollable content length");
  if (name == "flick-direction" &&
      (kind != ItemKind::Flickable ||
       !isa<FlickDirectionType>(bind.getInput().getType())))
    return child.emitOpError("requires a FlickDirection on Flickable");
  if (name == "bounds-behavior" &&
      (kind != ItemKind::Flickable ||
       !isa<FlickBoundsBehaviorType>(bind.getInput().getType())))
    return child.emitOpError("requires a FlickBoundsBehavior on Flickable");
  if (name == "bounds-movement" &&
      (kind != ItemKind::Flickable ||
       !isa<FlickBoundsMovementType>(bind.getInput().getType())))
    return child.emitOpError("requires a FlickBoundsMovement on Flickable");
  if (name == "rebound-duration" &&
      (kind != ItemKind::Flickable || !isa<IntType>(bind.getInput().getType())))
    return child.emitOpError(
        "requires an integer rebound duration on Flickable");
  if (kind == ItemKind::Flickable &&
      (name == "dragging" || name == "flicking" || name == "moving" ||
       name == "rebounding" || name == "horizontal-overshoot" ||
       name == "vertical-overshoot"))
    return child.emitOpError("Flickable motion properties are read-only");
  if (kind == ItemKind::Flickable && name == "interactive" &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("Flickable interactive requires a boolean");
  if ((isNavigationGroup(kind) && name == "count") ||
      (kind == ItemKind::StackLayout && name == "active-index"))
    return child.emitOpError(
        "navigation counts and active-index are read-only");
  if ((isNavigationGroup(kind) && name == "current-value") ||
      ((kind == ItemKind::TabButton || kind == ItemKind::Tab ||
        kind == ItemKind::SwipePage || kind == ItemKind::StackItem) &&
       name == "value"))
    if (!isa<StringType>(bind.getInput().getType()))
      return child.emitOpError("navigation values require string");
  if ((name == "tabs-closable" || name == "closable") &&
      (!isa<BoolType>(bind.getInput().getType()) ||
       (name == "tabs-closable"
            ? kind != ItemKind::TabBar && kind != ItemKind::TabWidget
            : kind != ItemKind::TabButton && kind != ItemKind::Tab)))
    return child.emitOpError(
        "tab close settings require bool on the matching tab or container");
  if ((kind == ItemKind::TabBar || kind == ItemKind::TabWidget) &&
      name == "reorderable" && !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("reorderable requires bool");
  if (kind == ItemKind::TabBar || kind == ItemKind::TabButton) {
    auto type = bind.getInput().getType();
    if (((name == "enabled" || name == "visible") && !isa<BoolType>(type)) ||
        (name == "text" && !isa<StringType>(type)) ||
        (name == "current-index" && !isa<IntType>(type)) ||
        (name == "orientation" && !isa<OrientationType>(type)) ||
        (name == "spacing" && !isa<LengthType>(type)))
      return child.emitOpError("incorrect tab bar or button property type");
  }
  if (kind == ItemKind::Page || pageSlot) {
    auto type = bind.getInput().getType();
    if ((name == "title" && (pageSlot || !isa<StringType>(type))) ||
        (name == "background" && !isa<BrushType>(type)) ||
        ((name == "enabled" || name == "visible") && !isa<BoolType>(type)) ||
        ((name == "spacing" || name == "padding" || name == "padding-left" ||
          name == "padding-right" || name == "padding-top" ||
          name == "padding-bottom") &&
         !isa<LengthType>(type)))
      return child.emitOpError("incorrect page property type");
  }
  if (kind == ItemKind::Dial) {
    auto name = bind.getName();
    auto type = bind.getInput().getType();
    if (((name == "value" || name == "minimum" || name == "maximum" ||
          name == "step" || name == "start-angle" || name == "end-angle") &&
         !isa<FloatType>(type)) ||
        ((name == "wrap" || name == "enabled") && !isa<BoolType>(type)) ||
        (name == "input-mode" && !isa<DialInputModeType>(type)))
      return child.emitOpError("incorrect Dial property type");
  }

  return success();
}

LogicalResult ElementVerifier::verifyPanelsAndTables(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  if (kind == ItemKind::Tooltip) {
    const auto name = bind.getName();
    const auto type = bind.getInput().getType();
    if ((name == "text" && !isa<StringType>(type)) ||
        ((name == "delay" || name == "timeout") && !isa<IntType>(type)) ||
        (name == "padding" && !isa<LengthType>(type)) ||
        (name == "color" && !isa<ColorType>(type)) ||
        (name == "background" && !isa<BrushType>(type)))
      return child.emitOpError("incorrect Tooltip property type");
    tooltipText |= name == "text";
  }
  if (kind == ItemKind::SplitView) {
    auto name = bind.getName();
    auto type = bind.getInput().getType();
    if (name == "resizing")
      return child.emitOpError("SplitView resizing is read-only");
    if ((name == "orientation" && !isa<OrientationType>(type)) ||
        ((name == "handle-size" || name == "handle-hit-size") &&
         !isa<LengthType>(type)) ||
        (name == "handle-color" && !isa<ColorType>(type)) ||
        (name == "enabled" && !isa<BoolType>(type)))
      return child.emitOpError("incorrect SplitView property type");
  }
  if (table && bind.getName() == "selection-target" &&
      !isa<SelectionTargetType>(bind.getInput().getType()))
    return child.emitOpError(
        "selection-target requires a SelectionTarget value");
  if (name == "auto-sort" &&
      (!standardTable || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("auto-sort requires a bool on StandardTableView");
  if (llvm::StringSwitch<bool>(name)
          .Cases({"edit-on-click", "edit-on-selected-click",
                  "edit-on-double-click", "edit-on-key", "edit-on-tab",
                  "edit-on-typing"},
                 true)
          .Default(false) &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("edit triggers require a bool on a table view");
  if (kind == ItemKind::TableColumn && name == "editable" &&
      (parentKind != ItemKind::StandardTableView ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "TableColumn.editable requires a bool on a StandardTableView column");
  if (kind == ItemKind::TableColumn && name == "visible" &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("TableColumn.visible requires a bool");
  if (standardTable && name == "model") {
    if (!isa<RecordListType>(bind.getInput().getType()))
      return child.emitOpError(
          "StandardTableView model requires a record list");
    ++tableModels;
  }
  if (standardTable && name == "follow-current" &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("follow-current requires a bool value");
  if (standardTable && name == "current-row" &&
      !isa<IntType>(bind.getInput().getType()))
    return child.emitOpError("current-row requires an int value");
  if (kind == ItemKind::TableColumn && name == "field") {
    if (parentKind != ItemKind::StandardTableView ||
        !isa<StringType>(bind.getInput().getType()) ||
        !bind.getInput().getDefiningOp<LiteralOp>())
      return child.emitOpError(
          "field requires a constant string on a StandardTableView column");
    ++columnFields;
  }
  if (textCell && bind.getName() == "text") {
    if (!isa<StringType>(bind.getInput().getType()))
      return child.emitOpError("cell text requires a string value");
    ++cellTextBindings;
  }
  if (table && (name == "can-undo" || name == "can-redo"))
    return child.emitOpError("table history state is read-only");
  if (table && (name == "current-sort-column" ||
                name == "current-sort-descending" || name == "current-column" ||
                name == "selection-count" || name == "has-selection" ||
                name == "selection-active" || name == "selection-dragging"))
    return child.emitOpError("table sorting state is read-only");
  if (isRowSelectionView(kind) &&
      (name == "selection-count" || name == "has-selection"))
    return child.emitOpError("list selection state is read-only");
  if ((isRowSelectionView(kind) || table) && name == "selected-keys")
    return child.emitOpError("selected-keys is read-only");
  if (name == "drag-select" &&
      (!table || !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError("drag-select requires a bool value on a table");
  if (name == "selection-gesture" &&
      (!table || !isa<SelectionGestureType>(bind.getInput().getType())))
    return child.emitOpError(
        "selection-gesture requires a SelectionGesture on a table");
  if (name == "selection-hold-interval" &&
      (!table || !isa<IntType>(bind.getInput().getType())))
    return child.emitOpError(
        "selection-hold-interval requires an int on a table");
  if (((table && (bind.getName() == "resizable-columns" ||
                  bind.getName() == "multi-select")) ||
       (kind == ItemKind::TableColumn &&
        (bind.getName() == "resizable" || bind.getName() == "sortable"))) &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("table interaction flags require a bool value");
  if ((tree || isSelectionList(kind)) && bind.getName() == "multi-select" &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("multi-select requires a bool value");
  if (kind == ItemKind::TreeView && name == "root-key" &&
      !isa<IntType>(bind.getInput().getType()))
    return child.emitOpError("TreeView root-key requires an integer");
  if (kind == ItemKind::DialogButton && bind.getName() == "role" &&
      !isa<DialogRoleType>(bind.getInput().getType()))
    return child.emitOpError("role requires a DialogRole value");
  if (kind == ItemKind::StandardButton && name == "kind" &&
      !isa<StandardButtonKindType>(bind.getInput().getType()))
    return child.emitOpError("kind requires a StandardButtonKind value");
  if ((pushButton || kind == ItemKind::DelayButton ||
       kind == ItemKind::StandardButton || kind == ItemKind::DialogButton) &&
      (name == "primary" || name == "flat") &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("button appearance flags require bool values");
  if (kind == ItemKind::DialogButtonBox &&
      (name == "enabled" || name == "wrap") &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("button box state requires a bool value");
  if (kind == ItemKind::SwipeDelegate &&
      ((name == "open-side" &&
        !isa<SwipeSideType>(bind.getInput().getType())) ||
       (name == "enabled" && !isa<BoolType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect SwipeDelegate property type");
  if ((name == "full-swipe-left" || name == "full-swipe-right") &&
      (kind != ItemKind::SwipeDelegate ||
       !isa<BoolType>(bind.getInput().getType())))
    return child.emitOpError(
        "full-swipe flags require bool values on SwipeDelegate");
  if (isWindowOverlay(kind) &&
      (bind.getName() == "open" || bind.getName() == "close-on-escape" ||
       bind.getName() == "close-on-outside") &&
      !isa<BoolType>(bind.getInput().getType()))
    return child.emitOpError("dialog state requires a bool value");
  if (kind == ItemKind::PopupWindow) {
    auto type = bind.getInput().getType();
    if ((name == "placement" && !isa<PopupPlacementType>(type)) ||
        (name == "anchor-gap" && !isa<LengthType>(type)) ||
        ((name == "modal" || name == "focus" || name == "dim" ||
          name == "enabled") &&
         !isa<BoolType>(type)))
      return child.emitOpError("incorrect PopupWindow property type");
  }
  if (kind == ItemKind::Drawer &&
      ((name == "edge" && !isa<DrawerEdgeType>(bind.getInput().getType())) ||
       (name == "drag-margin" && !isa<LengthType>(bind.getInput().getType()))))
    return child.emitOpError("incorrect Drawer property type");

  return success();
}
} // namespace xrack::dialect
