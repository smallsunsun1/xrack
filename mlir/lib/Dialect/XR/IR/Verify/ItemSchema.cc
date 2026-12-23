#include "xrack/Dialect/XR/IR/ItemSchema.h"
#include "Controls.h"
#include "llvm/ADT/STLExtras.h"
#include <algorithm>
#include <cstdint>

namespace xrack::dialect::verification {
using namespace mlir;

namespace {
enum class Access { Binding, TwoWay, ReadOnly, Internal };
enum class Rule { Fixed, ChoiceModel, SceneModel, ValueRole, Reference };
enum class Parameters { Fixed, ChoiceValue, SceneDelegate };

struct Field {
  const char *name;
  const char *type;
  Access access;
  Rule rule;
  PropertyEffect effect;
  bool relative, record, list, material;
};

struct Event {
  const char *name;
  Parameters parameters;
  unsigned offset, minArgs, maxArgs;
  const char *result;
};

// Generated in xrack-tblgen/item_schema.rs from the declaration of each kind.
enum Feature : uint16_t {
  FixedChildren = 1 << 0,
  IndexedSelector = 1 << 1,
  FocusTarget = 1 << 2,
  PushButton = 1 << 3,
  Editor = 1 << 4,
  WindowItem = 1 << 5,
  Table = 1 << 6,
  RowSelection = 1 << 7,
  KeyedView = 1 << 8,
  VirtualView = 1 << 9,
};

struct Interface {
  const char *name;
  unsigned fieldStart, fields, eventStart, events;
  uint16_t features;
  const Field *property(llvm::StringRef name) const;
  const Event *event(llvm::StringRef name) const;
};

#include "xrack/Dialect/XR/IR/XrackItemSchema.inc"

const Field *Interface::property(llvm::StringRef name) const {
  auto first = kFieldIds + fieldStart;
  auto end = first + fields;
  auto it =
      std::lower_bound(first, end, name, [](uint16_t id, llvm::StringRef key) {
        return llvm::StringRef(kFields[id].name) < key;
      });
  return it != end && kFields[*it].name == name ? &kFields[*it] : nullptr;
}

const Event *Interface::event(llvm::StringRef name) const {
  auto first = kEvents + eventStart;
  auto end = first + events;
  auto it =
      std::find_if(first, end, [&](const Event &e) { return name == e.name; });
  return it == end ? nullptr : it;
}

llvm::StringRef mnemonic(Type type) {
  auto name = type.getAbstractType().getName();
  return name.consume_front("xr.") ? name : llvm::StringRef{};
}

// The structural verifiers still validate model projections, record fields,
// shader inputs and references. This table handles the intrinsic type domain.
bool accepts(const Field &field, Type type) {
  const llvm::StringRef expected(field.type);
  if (mnemonic(type) == expected)
    return true;
  if (field.relative && isa<PercentType>(type))
    return true;
  if (expected == "brush" && isa<ColorType>(type))
    return true;
  switch (field.rule) {
  case Rule::ValueRole:
    return !comboValueTypeName(type).empty();
  case Rule::ChoiceModel:
    return isa<RecordListType>(type);
  case Rule::SceneModel:
    return isa<RecordListType, SceneModel3DType>(type);
  default:
    break;
  }
  // Record-backed materials, uniforms and standard view models have
  // additional representations checked by their own structural verifiers.
  return (field.record && isa<RecordType>(type)) ||
         (field.list && isa<RecordListType>(type)) ||
         (field.material && isa<MeshMaterial3DType>(type));
}

// The C API diagnostic callback prints the message without its Location.
static InFlightDiagnostic errorAt(Operation *op) {
  auto diagnostic = op->emitOpError();
  if (auto loc = dyn_cast<FileLineColLoc>(op->getLoc()))
    diagnostic << loc.getFilename().getValue() << ":" << loc.getLine() << ":"
               << loc.getColumn() << ": ";
  return diagnostic;
}

void describeParameters(InFlightDiagnostic &diagnostic, const Event &event) {
  if (event.parameters == Parameters::Fixed) {
    for (unsigned i = 0; i < event.maxArgs; ++i) {
      if (i)
        diagnostic << ", ";
      diagnostic << kArguments[event.offset + i];
      if (i >= event.minArgs)
        diagnostic << "?";
    }
  } else {
    diagnostic << (event.parameters == Parameters::ChoiceValue
                       ? "value-role"
                       : "int, delegate handle");
  }
  diagnostic << ")";
  if (*event.result)
    diagnostic << " -> " << event.result;
  if (event.parameters == Parameters::Fixed && event.minArgs == 1 &&
      event.maxArgs == 1)
    diagnostic << " with one " << kArguments[event.offset] << " parameter";
}

// Keep domain-specific diagnostics separate from the generated constraints.
LogicalResult badSignature(HandlerOp handler, const Interface &item,
                           const Event *event) {
  auto kind = cast<ElementOp>(handler->getParentOp()).getItemKind();
  auto name = handler.getName();
  if (kind == ItemKind::FileDialog)
    return errorAt(handler) << "FileDialog requires accepted([string]), "
                               "exported(), canceled() or failed(string)";
  if (kind == ItemKind::Shortcut)
    return errorAt(handler)
           << "Shortcut requires an activation handler without parameters";
  if (kind == ItemKind::Drawer || kind == ItemKind::PopupWindow)
    return errorAt(handler)
           << "Drawer requires opened() or closed() without parameters";
  if (kind == ItemKind::RangeSlider)
    return errorAt(handler) << "RangeSlider requires two float parameters";
  if (name == "pointer-event")
    return errorAt(handler) << "TouchArea requires pointer-event(PointerEvent)";
  if (name == "scroll-event")
    return errorAt(handler)
           << "TouchArea requires scroll-event(WheelEvent) -> EventResult";
  if (name == "wheel")
    return errorAt(handler)
           << "WheelHandler requires wheel(WheelEvent) -> EventResult";
  if (name == "editing-finished")
    return errorAt(handler)
           << "editing-finished requires (string, bool) on a text editor";
  if ((!event || !*event->result) &&
      !handler.getBody().front().getOps<ReturnOp>().empty())
    return errorAt(handler)
           << (isWindow(kind)
                   ? "only close-requested may return a value on Window"
                   : "this event cannot return a value");
  if (kind == ItemKind::StackPage && !event)
    return errorAt(handler) << "invalid StackPage lifecycle event";
  if (kind == ItemKind::DropArea || kind == ItemKind::DragArea)
    return errorAt(handler) << "invalid drag-and-drop event or signature";
  if (kind == ItemKind::MessageDialog)
    return errorAt(handler)
           << "invalid MessageDialog result handler or signature";
  if (kind == ItemKind::TimePicker || isPickerPopup(kind))
    return errorAt(handler) << "invalid picker event or signature";
  if (name == "close-requested")
    return errorAt(handler)
           << "close-requested requires no parameters and a bool result";
  if (name == "scrolled")
    return errorAt(handler) << "requires scrolled() on a scrollable element";
  auto diagnostic = errorAt(handler);
  if (!event) {
    diagnostic << "unknown event `" << item.name << "." << name << "`";
    for (unsigned i = 0; i < item.events; ++i) {
      const auto &alternative = kEvents[item.eventStart + i];
      diagnostic << ". " << item.name << " requires " << alternative.name
                 << "(";
      describeParameters(diagnostic, alternative);
    }
    return failure();
  }
  if (event->maxArgs == 0)
    diagnostic << "event `" << item.name << "." << name << "` requires (";
  else
    diagnostic << item.name << " requires " << name << "(";
  describeParameters(diagnostic, *event);
  return failure();
}
} // namespace

llvm::StringRef partParents(ItemKind part) {
  // Use the short category name in diagnostics for the six virtual views.
  return part == ItemKind::EmptyState ? llvm::StringRef("virtual view")
                                      : ownerNames(part);
}
bool acceptsPart(ItemKind control, ItemKind part) {
  return acceptsOwner(part, control);
}

static bool hasFeature(ItemKind kind, Feature feature) {
  const auto *item = findInterface(kind, "");
  return item && (item->features & feature);
}

bool isIndexedSelector(ItemKind kind) { return hasFeature(kind, IndexedSelector); }
bool focusTargetKind(ItemKind kind) { return hasFeature(kind, FocusTarget); }
bool isPushButton(ItemKind kind) { return hasFeature(kind, PushButton); }
bool isTextEditor(ItemKind kind) { return hasFeature(kind, Editor); }
bool isWindow(ItemKind kind) { return hasFeature(kind, WindowItem); }
bool isTableView(ItemKind kind) { return hasFeature(kind, Table); }
bool isRowSelectionView(ItemKind kind) { return hasFeature(kind, RowSelection); }
bool isRowKeyView(ItemKind kind) { return hasFeature(kind, KeyedView); }
bool isVirtualView(ItemKind kind) { return hasFeature(kind, VirtualView); }
bool isSelectionList(ItemKind kind) {
  return isRowSelectionView(kind) && isRowKeyView(kind);
}

bool supportsFixedChildren(ElementOp element) {
  const auto *item =
      findInterface(element.getItemKind(), element.getDelegate().value_or(""));
  return item && (item->features & FixedChildren);
}

PropertyEffect intrinsicEffect(ElementOp element, llvm::StringRef name) {
  const auto *item =
      findInterface(element.getItemKind(), element.getDelegate().value_or(""));
  const auto *field = item ? item->property(name) : nullptr;
  return field ? field->effect : PropertyEffect::Layout;
}

bool validDelegate(ItemKind base, llvm::StringRef alias) {
  return !alias.empty() && findInterface(base, alias);
}

LogicalResult verifyIntrinsicBindings(ElementOp element) {
  const auto *item =
      findInterface(element.getItemKind(), element.getDelegate().value_or(""));
  if (!item)
    return element.emitOpError("invalid item delegate kind");
  for (auto bind : element.getBody().front().getOps<BindOp>()) {
    auto name = bind.getName();
    // Table-row clipboard transport is contextual, not an item member.
    if (name == "clipboard-text")
      continue;
    const auto *field = item->property(name);
    if ((!field || !accepts(*field, bind.getInput().getType())) &&
        (element.getItemKind() == ItemKind::Timer ||
         element.getItemKind() == ItemKind::GameClock ||
         element.getItemKind() == ItemKind::FrameAnimation))
      return errorAt(bind) << "incorrect property type or name for "
                           << item->name;
    if (!field || field->rule == Rule::Reference)
      return errorAt(bind) << "unknown property `" << item->name << "." << name
                           << "`";
    if (field->access == Access::ReadOnly)
      return errorAt(bind) << "property `" << item->name << "." << name
                           << "` is read-only";
    auto type = bind.getInput().getType();
    if (!accepts(*field, type))
      return errorAt(bind) << "incorrect " << item->name
                           << " property type. property `" << item->name << "."
                           << name << "` requires " << field->type << ", found "
                           << mnemonic(type);
  }
  return success();
}

LogicalResult verifyIntrinsicLink(ElementOp element, ControlLinkOp link) {
  auto *item =
      findInterface(element.getItemKind(), element.getDelegate().value_or(""));
  auto *field = item ? item->property(link.getName()) : nullptr;
  auto type = link.getInput().getType();
  if (!field || field->access != Access::TwoWay ||
      (field->rule == Rule::ValueRole ? comboValueTypeName(type).empty()
                                      : mnemonic(type) != field->type))
    return errorAt(link)
           << "requires a writable property reference for the control";
  return success();
}

LogicalResult verifyIntrinsicEvent(ElementOp element, HandlerOp handler,
                                   const llvm::json::Array &args) {
  auto *item =
      findInterface(element.getItemKind(), element.getDelegate().value_or(""));
  if (!item)
    return errorAt(handler) << "invalid item delegate kind";
  auto *event = item->event(handler.getName());
  if (!event || args.size() < event->minArgs || args.size() > event->maxArgs)
    return badSignature(handler, *item, event);
  if (isWindow(element.getItemKind()) &&
      !isa<ComponentOp>(element->getParentOp()))
    return handler.emitOpError()
           << handler.getName() << " requires the component's root Window";
  for (unsigned i = 0; i < args.size(); ++i) {
    auto *arg = args[i].getAsObject();
    if (!arg || !arg->getString("name") || !arg->getString("ty") ||
        (event->parameters == Parameters::Fixed &&
         arg->getString("ty") != kArguments[event->offset + i]))
      return badSignature(handler, *item, event);
  }
  auto results = handler.getBody().front().getOps<ReturnOp>();
  if (*event->result ? !llvm::hasSingleElement(results) ||
                           mnemonic((*results.begin()).getInput().getType()) !=
                               event->result
                     : !results.empty())
    return badSignature(handler, *item, event);
  return success();
}
} // namespace xrack::dialect::verification
