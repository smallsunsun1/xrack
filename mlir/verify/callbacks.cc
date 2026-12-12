#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/Support/JSON.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "mlir/verify/controls.h"
#include "mlir/xrack_dialect.h"

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

static LogicalResult verifyStatementBlock(Region &body, bool allowReturn) {
  for (Operation &child : body.front()) {
    if (isa<ReturnOp>(child) &&
        (!allowReturn || !isa_and_nonnull<EndOp>(child.getNextNode())))
      return child.emitOpError("must be immediately before xr.end in a callback");
    if (!isa<IfOp, ForOp, LocalOp, AssignOp, InvokeOp, EvaluateOp, LogOp, NavigateOp, TimerCommandOp, MediaCommandOp, PopupCommandOp,
             FileDialogOpenOp, NativeDialogOpenOp, WindowCloseOp, WindowCommandOp, CheckGroupCommandOp,
             SecondaryWindowCommandOp, FocusCommandOp, ButtonClickOp, ButtonToggleOp, SwipeCancelOp, TextCommandOp, ScrollCommandOp, SceneTouchOp, SceneHitTouchOp, PositionChildOp, SourceSelectionOp, TreeCommandOp, TableSortCommandOp, TableSelectionCommandOp, TableHistoryCommandOp, SplitRestoreOp, CancelFlickOp, ReturnToBoundsOp, MoveColumnOp, MoveRowOp, MoveNavigationItemOp, ModelEditOp,
             SetRowHeightOp, ReturnOp, EndOp>(child) &&
        !isExpression(child))
      return child.emitOpError("is not valid in a callback or event handler");
  }
  return success();
}

LogicalResult IfOp::verify() {
  if (failed(verifyStatementBlock(getThenBody(), false)))
    return failure();
  return verifyStatementBlock(getElseBody(), false);
}

LogicalResult ForOp::verify() {
  if (getItem().empty() || getItem() == getIndex())
    return emitOpError("requires a named item and a distinct optional index");
  return verifyStatementBlock(getBody(), false);
}

static LogicalResult verifyCallback(Operation *op, Region &body,
                                    llvm::StringRef parameters) {
  auto parsed = llvm::json::parse(parameters);
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return op->emitOpError("parameters must be a JSON array");
  }
  auto *args = parsed->getAsArray();
  if (!args)
    return op->emitOpError("parameters must be a JSON array");
  if (auto handler = dyn_cast<HandlerOp>(op)) {
    auto element = cast<ElementOp>(op->getParentOp());
    auto kind = element.getItemKind();
    auto results = body.front().getOps<ReturnOp>();
    if (kind == ItemKind::SystemTrayIcon) {
      if (handler.getName() != "clicked" || !args->empty() || !results.empty())
        return handler.emitOpError("SystemTrayIcon requires clicked() with no parameters");
    } else if (kind == ItemKind::HoverHandler) {
      auto name = handler.getName();
      if ((name != "entered" && name != "moved" && name != "exited") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument hover event");
    } else if (kind == ItemKind::SwipeGestureHandler) {
      auto name = handler.getName();
      if ((name != "moved" && name != "swiped" && name != "cancelled") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument swipe gesture event");
    } else if (kind == ItemKind::ScaleRotateGestureHandler) {
      auto name = handler.getName();
      if ((name != "started" && name != "updated" && name != "ended" && name != "cancelled") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument scale/rotate gesture event");
    } else if (handler.getName() == "current-cell-changed") {
      if (!isTableView(kind) || args->size() != 2 || !results.empty() ||
          !llvm::all_of(*args, [](const llvm::json::Value &value) {
            auto *arg = value.getAsObject();
            return arg && arg->getString("ty") == "int" && arg->getString("name");
          }))
        return handler.emitOpError("requires current-cell-changed(int, int) on a table");
    } else if (handler.getName() == "tab-reselected") {
      auto *index = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((kind != ItemKind::TabBar && kind != ItemKind::TabWidget) ||
          !index || index->getString("ty") != "int" || !index->getString("name") ||
          !results.empty())
        return handler.emitOpError("requires tab-reselected(int) on a tab container");
    } else if (handler.getName() == "tab-close-requested") {
      if ((kind != ItemKind::TabBar && kind != ItemKind::TabWidget) ||
          args->size() != 2 || !results.empty())
        return handler.emitOpError("requires tab-close-requested(int, string) on a tab container");
      auto index = (*args)[0].getAsObject();
      auto value = (*args)[1].getAsObject();
      if (!index || index->getString("ty") != "int" || !index->getString("name") ||
          !value || value->getString("ty") != "string" || !value->getString("name"))
        return handler.emitOpError("requires tab-close-requested(int, string) on a tab container");
    } else if (handler.getName() == "tab-moved" ||
               handler.getName() == "page-moved") {
      bool matchingKind =
          handler.getName() == "tab-moved"
              ? kind == ItemKind::TabBar || kind == ItemKind::TabWidget
              : kind == ItemKind::SwipeView;
      if (!matchingKind || args->size() != 2 || !results.empty() ||
          llvm::any_of(*args, [](const llvm::json::Value &arg) {
            auto *item = arg.getAsObject();
            return !item || item->getString("ty") != "int" || !item->getString("name");
          }))
        return handler.emitOpError("requires tab-moved(int, int) on a tab control or page-moved(int, int) on SwipeView");
    } else if (handler.getName() == "column-moved" ||
               handler.getName() == "row-moved") {
      if (!isTableView(kind) || args->size() != (handler.getName() == "row-moved" ? 3 : 2) || !results.empty() ||
          !llvm::all_of(*args, [](const llvm::json::Value &value) {
            auto *arg = value.getAsObject();
            return arg && arg->getString("ty") == "int" && arg->getString("name");
          }))
        return handler.emitOpError(handler.getName() == "row-moved"
            ? "requires row-moved(int, int, int) on a table"
            : "requires column-moved(int, int) on a table");
    } else if (handler.getName() == "scrolled") {
      if (!isViewport(kind) || kind == ItemKind::Flickable || !args->empty() ||
          !results.empty())
        return handler.emitOpError("requires scrolled() on a scrollable element");
    } else if (handler.getName() == "flicked") {
      if (kind != ItemKind::Flickable || !args->empty() || !results.empty())
        return handler.emitOpError("requires flicked() on Flickable");
    } else if (handler.getName() == "refresh-requested") {
      if (!isViewport(kind) || !args->empty() || !results.empty())
        return handler.emitOpError("requires refresh-requested() on a viewport");
    } else if (handler.getName() == "close-requested") {
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()))
        return handler.emitOpError("close-requested requires the component's root Window");
      if (!args->empty() || !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("close-requested requires no parameters and a bool result");
    } else if (handler.getName() == "application-state-changed") {
      auto *state = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()) ||
          !state || state->getString("ty") != "ApplicationState" ||
          !state->getString("name") || !results.empty())
        return handler.emitOpError("requires application-state-changed(ApplicationState) on the root Window");
    } else if (handler.getName() == "leave-requested") {
      auto *destination = args->size() == 2 ? args->front().getAsObject() : nullptr;
      auto *removing = args->size() == 2 ? args->back().getAsObject() : nullptr;
      if (kind != ItemKind::StackPage || !destination || !removing ||
          destination->getString("ty") != "string" ||
          !destination->getString("name") ||
          removing->getString("ty") != "bool" || !removing->getString("name") ||
          !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("StackPage requires leave-requested(string, bool) -> bool");
    } else if (llvm::StringSwitch<bool>(handler.getName())
                   .Cases({"capture-key-pressed", "capture-key-released",
                           "key-pressed", "key-released"},
                          true)
                   .Default(false)) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((kind != ItemKind::FocusScope && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "KeyEvent" ||
          !arg->getString("name") || !llvm::hasSingleElement(results) ||
          !isa<EventResultType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("FocusScope key handlers require (KeyEvent) -> EventResult");
    } else if (handler.getName() == "pointer-event") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "PointerEvent" ||
          !arg->getString("name") || !results.empty())
        return handler.emitOpError("TouchArea requires pointer-event(PointerEvent)");
    } else if (handler.getName() == "hit-test") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (kind != ItemKind::TouchArea || !arg ||
          arg->getString("ty") != "point2d" || !arg->getString("name") ||
          !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("TouchArea requires hit-test(point2d) -> bool");
    } else if (isPushButton(kind) && (handler.getName() == "pressed" ||
                                      handler.getName() == "released" ||
                                      handler.getName() == "canceled" ||
                                      handler.getName() == "toggled")) {
      if (!args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument button event");
    } else if (handler.getName() == "press-and-hold") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
           !isPushButton(kind)) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires press-and-hold() on TouchArea or a push button");
    } else if (handler.getName() == "double-clicked") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
           !isPushButton(kind)) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires double-clicked() on TouchArea or a push button");
    } else if (handler.getName() == "moved") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument TouchArea event");
    } else if (handler.getName() == "wheel" ||
               handler.getName() == "scroll-event") {
      const bool wheel = handler.getName() == "wheel";
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((wheel
               ? kind != ItemKind::WheelHandler
               : kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "WheelEvent" ||
          !arg->getString("name") || !llvm::hasSingleElement(results) ||
          !isa<EventResultType>((*results.begin()).getInput().getType()))
        return handler.emitOpError(wheel
            ? "WheelHandler requires wheel(WheelEvent) -> EventResult"
            : "TouchArea requires scroll-event(WheelEvent) -> EventResult");
    } else if (!results.empty()) {
      return handler.emitOpError(isWindow(kind)
          ? "only close-requested may return a value on Window"
          : "this event cannot return a value");
    }
    auto argIs = [&](size_t index, llvm::StringRef type) {
      if (index >= args->size()) return false;
      auto *arg = (*args)[index].getAsObject();
      return arg && arg->getString("name") && arg->getString("ty") == type;
    };
    if (llvm::StringSwitch<bool>(handler.getName())
            .Cases({"focus-gained", "focus-lost", "focus-changed-event", "focus-within-changed"}, true)
            .Default(false)) {
      bool within = handler.getName() == "focus-within-changed";
      if ((kind != ItemKind::FocusScope && kind != ItemKind::CustomItem) ||
          args->size() != (within ? 2u : 1u) ||
          !argIs(within ? 1 : 0, "FocusReason") ||
          (within && !argIs(0, "bool")))
        return handler.emitOpError("incorrect FocusScope focus event signature");
    }
    if (kind == ItemKind::StyledText || handler.getName() == "link-activated") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (kind != ItemKind::StyledText ||
          handler.getName() != "link-activated" || !arg ||
          arg->getString("ty") != "string" || !arg->getString("name"))
        return handler.emitOpError("StyledText requires link-activated(string)");
    }
    if (kind == ItemKind::AnimatedImage &&
        (handler.getName() != "finished" || !args->empty()))
      return handler.emitOpError("AnimatedImage requires finished() without parameters");
    if (handler.getName() == "gamepad-changed") {
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()))
        return handler.emitOpError("gamepad-changed requires the component's root Window");
      if (args->size() != 7 || !results.empty() || !argIs(0, "int") ||
          !argIs(1, "bool") || !argIs(2, "vector3d") ||
          !argIs(3, "vector3d") || !argIs(4, "int") ||
          !argIs(5, "float") || !argIs(6, "float"))
        return handler.emitOpError("invalid gamepad-changed signature");
    }
    if (kind == ItemKind::Rectangle && handler.getName() == "canvas-frame-result" &&
        (args->size() != 6 || !argIs(0, "int") || !argIs(1, "texturedata2d") ||
         !argIs(2, "string") || !argIs(3, "length") || !argIs(4, "string") || !argIs(5, "image")))
      return handler.emitOpError("Canvas frame result has an invalid signature");
    const bool sensorTransition = handler.getName() == "trigger-entered" ||
                                  handler.getName() == "trigger-exited";
    const bool contactTransition = handler.getName() == "contact-entered" ||
                                   handler.getName() == "contact-exited" ||
                                   handler.getName() == "entered-trigger-body" ||
                                   handler.getName() == "exited-trigger-body";
    if ((sensorTransition || contactTransition) &&
        (args->size() != 1 || !argIs(0, "int") || !results.empty() ||
         (kind != ItemKind::RigidBody3D &&
          !(sensorTransition && kind == ItemKind::Trigger3D) &&
          !(contactTransition && kind == ItemKind::CharacterController3D))))
      return handler.emitOpError("physics transition requires one body handle on a compatible physics node");
    if (handler.getName() == "body-contact" &&
        ((kind != ItemKind::RigidBody3D && kind != ItemKind::CharacterController3D) ||
         args->size() != 2 || !argIs(0, "int") || !argIs(1, "[physicscontact3d]") || !results.empty()))
      return handler.emitOpError("body-contact requires a body handle and a list of contact points");
    if (handler.getName() == "area-entered" || handler.getName() == "area-exited" ||
        handler.getName() == "area-crossed") {
      const bool crossingFraction = handler.getName() == "area-crossed" &&
                                    args->size() == 3 && argIs(2, "float");
      if (kind != ItemKind::Area2D || (args->size() != 2 && !crossingFraction) ||
          !argIs(0, "string") || !argIs(1, "int") || !results.empty())
        return handler.emitOpError("Area2D event requires a tag, an instance handle and an optional crossing fraction");
    }
    if (handler.getName() == "shape-hit" &&
        (kind != ItemKind::CharacterController3D || args->size() != 4 || !argIs(0, "int") ||
         !argIs(1, "point3d") || !argIs(2, "vector3d") || !argIs(3, "vector3d") || !results.empty()))
      return handler.emitOpError("shape-hit requires a character body handle, point, impulse, and normal");
    if (kind == ItemKind::Timer &&
        (handler.getName() != "triggered" || !args->empty()))
      return handler.emitOpError("Timer requires triggered() without parameters");
    if (kind == ItemKind::GameClock &&
        (handler.getName() != "step" || args->size() != 3 || !argIs(0, "float") ||
         !argIs(1, "float") || !argIs(2, "int")))
      return handler.emitOpError("GameClock requires step(float, float, int)");
    if (kind == ItemKind::FrameAnimation &&
        (handler.getName() != "triggered" || args->size() != 3 ||
         !argIs(0, "float") || !argIs(1, "float") || !argIs(2, "int")))
      return handler.emitOpError("FrameAnimation requires triggered(float, float, int)");
    if (kind == ItemKind::SplitView &&
        (!args->empty() || handler.getName() != "resized"))
      return handler.emitOpError(
          "SplitView requires resized() without parameters");
    if (kind == ItemKind::Dialog &&
        (!args->empty() || !llvm::StringSwitch<bool>(handler.getName())
                                .Cases({"accepted", "rejected", "applied",
                                        "reset", "help-requested", "discarded"},
                                       true)
                                .Default(false)))
      return handler.emitOpError(
          "requires a dialog event without parameters");
    if ((kind == ItemKind::Drawer || kind == ItemKind::PopupWindow) &&
        (!args->empty() ||
         (handler.getName() != "opened" && handler.getName() != "closed")))
      return handler.emitOpError(
          "Drawer requires opened() or closed() without parameters");
    if ((kind == ItemKind::MenuItem || kind == ItemKind::Action ||
         kind == ItemKind::DelayButton) &&
        (!args->empty() || handler.getName() != "activated"))
      return handler.emitOpError("requires activated() without parameters");
    if (kind == ItemKind::ActionGroup) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "activated" || !arg || !arg->getString("name") ||
          arg->getString("ty") != "string" || !results.empty())
        return handler.emitOpError("requires activated(string) on an ActionGroup");
    }
    if (kind == ItemKind::Shortcut &&
        (!args->empty() || (handler.getName() != "activated" &&
                            handler.getName() != "activated-ambiguously")))
      return handler.emitOpError("Shortcut requires an activation handler without parameters");
    if (kind == ItemKind::FileDialog) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!((name == "canceled" || name == "exported") && args->empty()) &&
          !(arg && arg->getString("name") &&
            ((name == "accepted" && arg->getString("ty") == "[string]") ||
             (name == "failed" && arg->getString("ty") == "string"))))
        return handler.emitOpError("FileDialog requires accepted([string]), exported(), canceled() or failed(string)");
    }
    if (kind == ItemKind::MessageDialog) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!((name == "accepted" || name == "rejected") && args->empty()) &&
          !(arg && arg->getString("name") &&
            ((name == "finished" && arg->getString("ty") == "StandardButtonKind") ||
             (name == "failed" && arg->getString("ty") == "string"))))
        return handler.emitOpError("invalid MessageDialog result handler or signature");
    }
    if (kind == ItemKind::Expander) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "expanded-changed" || !arg ||
          arg->getString("ty") != "bool" || !arg->getString("name"))
        return handler.emitOpError("Expander requires expanded-changed(bool)");
    }
    if (kind == ItemKind::GroupBox) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "toggled" || !arg ||
          arg->getString("ty") != "bool" || !arg->getString("name"))
        return handler.emitOpError("GroupBox requires toggled(bool)");
    }
    if (kind == ItemKind::CheckBox) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!(name == "toggled" && args->empty()) &&
          !(name == "check-state-changed" && arg &&
            arg->getString("ty") == "CheckState" && arg->getString("name")))
        return handler.emitOpError("CheckBox requires toggled() or check-state-changed(CheckState)");
    }
    const bool multiline =
        kind == ItemKind::TextEdit || kind == ItemKind::TextArea;
    const bool table = isTableView(kind);
    const bool tree = kind == ItemKind::TreeView;
    if (kind == ItemKind::RangeSlider) {
      auto valid = [](const llvm::json::Value &value) {
        auto *arg = value.getAsObject();
        return arg && arg->getString("ty") == "float" && arg->getString("name");
      };
      if ((handler.getName() != "changed" && handler.getName() != "released") ||
          args->size() != 2 || !llvm::all_of(*args, valid))
        return handler.emitOpError("RangeSlider requires two float parameters");
    }
    if (kind == ItemKind::DynamicContainer &&
        (handler.getName() != "mounted" || !args->empty()))
      return handler.emitOpError("DynamicContainer requires mounted()");
    if ((kind == ItemKind::Loader || kind == ItemKind::Loader3D) &&
        ((handler.getName() != "loaded" && handler.getName() != "unloaded") ||
         !args->empty()))
      return handler.emitOpError("Loader requires loaded() or unloaded()");
    if (kind == ItemKind::StackPage && handler.getName() != "leave-requested" &&
        (!llvm::StringSwitch<bool>(handler.getName())
              .Cases({"activated", "deactivated", "removed"}, true)
              .Default(false) ||
         !args->empty()))
      return handler.emitOpError("invalid StackPage lifecycle event or signature");
    if (kind == ItemKind::StackView) {
      auto *page = args->size() == 2 ? args->front().getAsObject() : nullptr;
      auto *depth = args->size() == 2 ? args->back().getAsObject() : nullptr;
      if (handler.getName() != "changed" || !page || !depth ||
          page->getString("ty") != "string" ||
          depth->getString("ty") != "int" || !page->getString("name") ||
          !depth->getString("name"))
        return handler.emitOpError("StackView requires changed(string, int)");
    }
    if (kind == ItemKind::SwipeDelegate) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!(handler.getName() == "clicked" && args->empty()) &&
          !((handler.getName() == "changed" || handler.getName() == "full-swiped") &&
            arg && arg->getString("ty") == "SwipeSide" && arg->getString("name")))
        return handler.emitOpError("SwipeDelegate requires clicked(), changed(SwipeSide), or full-swiped(SwipeSide)");
    }
    if (handler.getName() == "full-swiped" && kind != ItemKind::SwipeDelegate)
      return handler.emitOpError("full-swiped requires a SwipeDelegate");
    if (handler.getName() == "files-failed" && kind != ItemKind::DropArea)
      return handler.emitOpError("files-failed requires a DropArea");
    if (kind == ItemKind::DragArea || kind == ItemKind::DropArea) {
      auto name = handler.getName();
      auto argIs = [&](size_t index, llvm::StringRef type) {
        if (index >= args->size())
          return false;
        auto *arg = (*args)[index].getAsObject();
        return arg && arg->getString("ty") == type && arg->getString("name");
      };
      bool valid =
          kind == ItemKind::DragArea
              ? (name == "drag-started" && args->empty()) ||
                    (name == "drag-finished" && args->size() == 1 &&
                     argIs(0, "DragAction"))
              : (name == "exited" && args->empty()) ||
                    ((name == "entered" || name == "dropped") &&
                     args->size() == 2 && argIs(0, "string") &&
                     argIs(1, "DragAction")) ||
                    ((name == "files-entered" || name == "files-dropped") &&
                     args->size() == 1 && argIs(0, "[string]")) ||
                    (name == "files-failed" && args->size() == 1 &&
                     argIs(0, "string")) ||
                    (name == "position-changed" && args->size() == 2 &&
                     argIs(0, "length") && argIs(1, "length"));
      if (!valid)
        return handler.emitOpError("invalid drag-and-drop event or signature");
    }
    if (kind == ItemKind::TimePicker || isPickerPopup(kind)) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      auto type = ([&]() -> llvm::StringRef {
        switch (kind) {
        case ItemKind::DatePickerPopup:
          return "Date";
        case ItemKind::ColorPickerPopup:
          return "color";
        case ItemKind::FontPickerPopup:
          return "Font";
        default:
          return "Time";
        }
      })();
      if (!(isPickerPopup(kind) && name == "canceled" && args->empty()) &&
          !((kind == ItemKind::TimePicker ? name == "changed"
                                          : name == "accepted") &&
            arg && arg->getString("ty") == type && arg->getString("name")))
        return handler.emitOpError("invalid picker event or signature");
    }
    if (handler.getName() == "editing-finished") {
      auto *text = args->size() == 2 ? (*args)[0].getAsObject() : nullptr;
      auto *acceptable = args->size() == 2 ? (*args)[1].getAsObject() : nullptr;
      if (!(kind == ItemKind::TextInput || kind == ItemKind::LineEdit ||
            kind == ItemKind::ComboBox || multiline) ||
          !text || text->getString("ty") != "string" ||
          !text->getString("name") || !acceptable ||
          acceptable->getString("ty") != "bool" ||
          !acceptable->getString("name"))
        return handler.emitOpError("editing-finished requires (string, bool) on a text editor");
    }
    const bool scalarRange = kind == ItemKind::Slider ||
                             kind == ItemKind::Dial ||
                             kind == ItemKind::ScrollBar;
    const bool calendar =
        kind == ItemKind::Calendar || kind == ItemKind::MonthGrid;
    const bool search = kind == ItemKind::SearchField;
    const bool spin =
        kind == ItemKind::SpinBox || kind == ItemKind::DoubleSpinBox;
    const bool indexView =
        kind == ItemKind::TabWidget || kind == ItemKind::TabBar ||
        kind == ItemKind::SwipeView || kind == ItemKind::PageIndicator ||
        usesListTemplate(kind) || kind == ItemKind::StandardListView ||
        kind == ItemKind::Tumbler || kind == ItemKind::PathView;
    if (handler.getName() != "scrolled" &&
        handler.getName() != "refresh-requested" &&
        handler.getName() != "editing-finished" &&
        handler.getName() != "column-moved" &&
        !((kind == ItemKind::Tumbler || kind == ItemKind::PathView) &&
          handler.getName() == "value-selected") &&
        handler.getName() != "tab-close-requested" &&
        handler.getName() != "tab-reselected" &&
        handler.getName() != "tab-moved" && handler.getName() != "page-moved" &&
        handler.getName() != "row-moved" &&
        handler.getName() != "current-cell-changed" &&
        (scalarRange || spin ||
         (kind == ItemKind::ComboBox &&
          handler.getName() != "value-selected") ||
         table || kind == ItemKind::RadioGroup ||
         kind == ItemKind::ButtonGroup || indexView || multiline || tree ||
         calendar || search)) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      auto name = handler.getName();
      auto type = calendar                                           ? "Date"
                  : (scalarRange || kind == ItemKind::DoubleSpinBox) ? "float"
                  : (kind == ItemKind::SpinBox || indexView || table || tree)
                      ? "int"
                      : "string";
      const bool known =
          calendar ? name == "changed" || name == "month-changed" ||
                         (kind == ItemKind::MonthGrid && name == "activated")
          : search ? name == "accepted" || name == "edited" ||
                         name == "selected" || name == "search-triggered"
          : scalarRange ? name == "changed" || (kind != ItemKind::ScrollBar &&
                                                name == "released")
          : (spin || multiline) ? name == "edited"
          : kind == ItemKind::ComboBox
              ? name == "selected" || name == "edited" || name == "accepted"
          : indexView ? name == "changed" || (isSelectionList(kind) &&
                                              name == "selection-changed")
          : tree      ? name == "changed" || name == "expanded" ||
                       name == "collapsed" || name == "selection-changed"
          : table
              ? name == "current-row-changed" || name == "selection-changed" ||
                    name == "sort-ascending" || name == "sort-descending"
              : name == "selected";
      if (!known || !arg || arg->getString("ty") != type ||
          !arg->getString("name"))
        return handler.emitOpError("control event requires one ")
               << type << " parameter";
    }
  }
  return verifyStatementBlock(body, true);
}

static bool canPlanCallbackDefault(CallbackOp callback, bool withParameters) {
  auto component = dyn_cast_or_null<ComponentOp>(callback->getParentOp());
  if (!component || callback.getPure().value_or("") != "true" ||
      (callback.getParameters() != "[]") != withParameters || callback.getAliasOwner())
    return false;
  bool hasReturn = false;
  for (auto &op : callback.getBody().front()) {
    if (auto result = dyn_cast<ReturnOp>(op)) {
      hasReturn = isa<IntType, FloatType, BoolType, StringType, LengthType>(
          result.getInput().getType());
      if (!hasReturn)
        return false;
    } else if (auto read = dyn_cast<ReadOp>(op)) {
      if (read.getOwner().value_or("root") != "root")
        return false;
      bool privateLiteral = llvm::any_of(component.getBody().front().getOps<PropertyOp>(),
          [&](PropertyOp property) {
            return property.getName() == read.getValue() &&
                   property.getVisibility() == "private" &&
                   property.getInitial().getDefiningOp<LiteralOp>();
          });
      if (!privateLiteral)
        return false;
    } else if (!isa<LiteralOp, ParamOp, UnaryOp, BinaryOp, ConcatOp, SelectOp, CastOp, EndOp>(op)) {
      return false;
    }
  }
  return hasReturn;
}

bool isCacheableCallbackDefault(CallbackOp callback) {
  return canPlanCallbackDefault(callback, false);
}

bool isInlineableCallbackDefault(CallbackOp callback) {
  return canPlanCallbackDefault(callback, true);
}

LogicalResult CallbackOp::verify() {
  if ((*this)->hasAttr("xr.inline_callback_default")) {
    auto plan = (*this)->getAttrOfType<StringAttr>("xr.inline_callback_default");
    if (!plan || plan.getValue() != "true" || !isInlineableCallbackDefault(*this))
      return emitOpError("invalid inline default callback plan");
  }
  if ((*this)->hasAttr("xr.cache_callback_default")) {
    auto cache = (*this)->getAttrOfType<StringAttr>("xr.cache_callback_default");
    if (!cache || cache.getValue() != "true" || !isCacheableCallbackDefault(*this))
      return emitOpError("invalid cached default callback plan");
  }
  if (getPure() && *getPure() != "true")
    return emitOpError("pure marker must be true");
  if (getAliasOwner().has_value() != getAliasName().has_value() ||
      (getAliasOwner() && (getAliasOwner()->empty() || getAliasName()->empty() ||
                           isa<InstanceOp>((*this)->getParentOp()))))
    return emitOpError("requires a named alias target on a callback declaration");
  if (getImplementation() && *getImplementation() != "true")
    return emitOpError("implementation marker must be true");
  if (getPure() && (*this)->walk([](AssignOp assign) {
        assign.emitOpError("assignment is not allowed in a pure callback");
        return WalkResult::interrupt();
      }).wasInterrupted())
    return failure();
  return verifyCallback(*this, getBody(), getParameters());
}

LogicalResult HandlerOp::verify() {
  return verifyCallback(*this, getBody(), getParameters());
}
} // namespace xrack::dialect
