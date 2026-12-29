#include "xrack/Dialect/XR/Transforms/Passes.h"

#include "mlir/Interfaces/SideEffectInterfaces.h"
#include "mlir/Pass/Pass.h"
#include "mlir/Pass/PassManager.h"
#include "xrack/Dialect/XR/IR/ItemSchema.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include <algorithm>
#include <cmath>
#include <numeric>
#include <optional>
#include <utility>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRPLANUPDATEEFFECTS
#define GEN_PASS_DEF_XRSPECIALIZEEMPTYREPEATS
#define GEN_PASS_DEF_XRPLANFIXEDTEXTUPDATES
#define GEN_PASS_DEF_XRPLANFIXEDIMAGEUPDATES
#define GEN_PASS_DEF_XRPLANRENDERTREE
#define GEN_PASS_DEF_XRPLANSTATICZORDER
#define GEN_PASS_DEF_XRPLANREPEATROWS
#define GEN_PASS_DEF_XRCACHESTATICSUBTREES
#define GEN_PASS_DEF_XRSPECIALIZESTATICREPEATS
#define GEN_PASS_DEF_XRSHARESTATICSUBTREES
#define GEN_PASS_DEF_XRPRECOMPILESTATICPATHS
#define GEN_PASS_DEF_XRPLANSTATICGRID
#define GEN_PASS_DEF_XRCACHESTATICGRADIENTS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

bool isCacheableCallbackDefault(CallbackOp callback);
bool isInlineableCallbackDefault(CallbackOp callback);

namespace {
struct MarkerChanges {
  void clear(Operation *op, StringAttr name) {
    if (op->getDiscardableAttr(name)) {
      op->removeDiscardableAttr(name);
      changed = true;
    }
  }

  void set(Operation *op, StringAttr name, Attribute value) {
    if (op->getDiscardableAttr(name) != value) {
      op->setDiscardableAttr(name, value);
      changed = true;
    }
  }

  // An unchanged pass can keep cached analyses and avoid re-verifying the
  // same operations. Changing a discardable attribute still counts as an edit.
  bool unchanged() const { return !changed; }

private:
  bool changed = false;
};

bool nonvisualSceneComponent(ItemKind kind) {
  return kind == ItemKind::Loader3D || kind == ItemKind::Repeater3D;
}

bool passiveElement(ItemKind kind) {
  return llvm::is_contained(
      std::initializer_list<ItemKind>{
          ItemKind::Rectangle, ItemKind::Text, ItemKind::Label,
          ItemKind::StyledText, ItemKind::Image, ItemKind::Path,
          ItemKind::HorizontalBox, ItemKind::VerticalBox,
          ItemKind::HorizontalLayout, ItemKind::VerticalLayout,
          ItemKind::GridLayout, ItemKind::FlowLayout, ItemKind::FlexboxLayout,
          ItemKind::Row},
      kind);
}

bool ordinaryRepeatContainer(ItemKind kind) {
  return llvm::is_contained(
      std::initializer_list<ItemKind>{
          ItemKind::Window, ItemKind::ApplicationWindow, ItemKind::Rectangle,
          ItemKind::Pane, ItemKind::ControlFrame, ItemKind::HorizontalLayout,
          ItemKind::VerticalLayout, ItemKind::HorizontalBox,
          ItemKind::VerticalBox, ItemKind::GridLayout, ItemKind::FlowLayout,
          ItemKind::FlexboxLayout, ItemKind::ScrollView, ItemKind::Flickable},
      kind);
}

std::optional<int> literalWindowLayer(Value value) {
  auto literal = value.getDefiningOp<LiteralOp>();
  if (!literal || !isa<StringType>(value.getType()))
    return {};
  return llvm::StringSwitch<std::optional<int>>(literal.getValue())
      .Case("\"underlay\"", -1)
      .Case("\"overlay\"", 1)
      .Cases({"\"offscreen\"", "\"inline\""}, 0)
      .Default(std::nullopt);
}

std::optional<int> knownWindowLayer(Value value) {
  if (auto select = value.getDefiningOp<SelectOp>()) {
    auto yes = literalWindowLayer(select.getOnTrue());
    auto no = literalWindowLayer(select.getOnFalse());
    return yes == no ? yes : std::nullopt;
  }
  return literalWindowLayer(value);
}

/// Shared analysis of scene properties and row structure. The planning passes
/// only attach discardable hints, so each can preserve these facts.
struct SceneAnalysis {
  llvm::DenseSet<Operation *> paintOnly;
  llvm::DenseSet<Operation *> windowLayer;
  llvm::DenseSet<Operation *> accessibilityOnly;
  llvm::DenseSet<Operation *> cachedDefaults;
  llvm::DenseSet<Operation *> inlineDefaults;
  llvm::DenseMap<Operation *, llvm::SmallVector<int64_t>> zOrders;
  llvm::DenseMap<Operation *, bool> repeatRows;

  explicit SceneAnalysis(Operation *module) {
    module->walk([&](BindOp binding) {
      auto element = dyn_cast_or_null<ElementOp>(binding->getParentOp());
      if (!element)
        return;
      using verification::PropertyEffect;
      auto effect = verification::intrinsicEffect(element, binding.getName());
      if (effect == PropertyEffect::Paint)
        paintOnly.insert(binding);
      if (effect == PropertyEffect::WindowLayer &&
          knownWindowLayer(binding.getInput()).has_value())
        windowLayer.insert(binding);
      if (effect == PropertyEffect::Accessibility)
        accessibilityOnly.insert(binding);
    });
    module->walk([&](CallbackOp callback) {
      if (isCacheableCallbackDefault(callback))
        cachedDefaults.insert(callback);
      if (isInlineableCallbackDefault(callback))
        inlineDefaults.insert(callback);
    });
    module->walk([&](ElementOp element) {
      if (auto order = staticZOrder(element))
        zOrders.try_emplace(element, std::move(*order));
      auto kind = element.getItemKind();
      if (kind != ItemKind::ListView && kind != ItemKind::GridView &&
          kind != ItemKind::TableView && kind != ItemKind::TreeView)
        return;
      for (auto &child : element.getBody().front())
        if (isa<ElementOp, InstanceOp>(child))
          if (auto index = cacheableRow(&child))
            repeatRows.try_emplace(&child, *index);
    });
    module->walk([&](Operation *row) {
      if (!isa<ElementOp, InstanceOp>(row))
        return;
      auto parent = dyn_cast_or_null<ElementOp>(row->getParentOp());
      if (parent && ordinaryRepeatContainer(parent.getItemKind()))
        if (auto index = cacheableOrdinaryRow(row))
          repeatRows.try_emplace(row, *index);
    });
  }

private:

  static std::optional<llvm::SmallVector<int64_t>> staticZOrder(ElementOp parent) {
    if (!passiveElement(parent.getItemKind()) &&
        parent.getItemKind() != ItemKind::Window)
      return {};
    bool window = parent.getItemKind() == ItemKind::Window;
    llvm::SmallVector<std::pair<int, double>> stacking;
    for (auto &op : parent.getBody().front()) {
      if (isa<InstanceOp>(op))
        return {};
      auto child = dyn_cast<ElementOp>(op);
      if (!child || nonvisualSceneComponent(child.getItemKind()))
        continue;
      bool layeredViewport =
          window && child.getItemKind() == ItemKind::SceneView3D;
      if (!passiveElement(child.getItemKind()) &&
          child.getItemKind() != ItemKind::Button && !layeredViewport)
        return {};
      double value = 0;
      int layer = 0;
      for (auto &member : child.getBody().front()) {
        if (isa<RepeatOp, ShowIfOp>(member))
          return {};
        if (auto binding = dyn_cast<BindOp>(member)) {
          auto name = binding.getName();
          if (name == "z") {
            auto literal = binding.getInput().getDefiningOp<LiteralOp>();
            if (!literal || literal.getValue().getAsDouble(value) ||
                !std::isfinite(value))
              return {};
          } else if (layeredViewport && name == "render-mode") {
            auto planned = knownWindowLayer(binding.getInput());
            if (!planned)
              return {};
            layer = *planned;
          }
        }
        if (isa<StateSetOp, AnimateOp>(member)) {
          auto name = member.getAttrOfType<StringAttr>("name").getValue();
          if (name == "z" || (layeredViewport && name == "render-mode"))
            return {};
        }
      }
      stacking.emplace_back(layer, value);
    }
    if (stacking.size() < 2)
      return {};
    if (std::is_sorted(stacking.begin(), stacking.end()))
      return llvm::SmallVector<int64_t>{};
    llvm::SmallVector<int64_t> order(stacking.size());
    std::iota(order.begin(), order.end(), 0);
    std::stable_sort(order.begin(), order.end(),
                     [&](int64_t a, int64_t b) { return stacking[a] < stacking[b]; });
    return order;
  }

  static std::optional<bool> cacheableRow(Operation *row) {
    auto repeats = row->getRegion(0).front().getOps<RepeatOp>();
    if (repeats.empty())
      return std::nullopt;
    auto repeat = *repeats.begin();
    bool hasInstance = false;
    bool usesIndex = false;
    auto result = row->walk([&](Operation *op) -> WalkResult {
      if (isa<InstanceOp>(op))
        hasInstance = true;
      if (auto element = dyn_cast<ElementOp>(op);
          element && !passiveElement(element.getItemKind()) &&
          !llvm::is_contained(
              std::initializer_list<ItemKind>{ItemKind::TableRow, ItemKind::TableCell,
                                    ItemKind::TreeRow, ItemKind::TreeCell},
              element.getItemKind()))
        return WalkResult::interrupt();
      if (isa<CallOp, AnimateOp, ShowIfOp, StateSelectOp>(op) ||
          (isa<RepeatOp>(op) && op != repeat.getOperation()))
        return WalkResult::interrupt();
      if (auto param = dyn_cast<ParamOp>(op);
          param && !repeat.getIndex().empty() &&
          param.getValue() == repeat.getIndex())
        usesIndex = true;
      return WalkResult::advance();
    });
    if (!hasInstance || result.wasInterrupted())
      return std::nullopt;
    return usesIndex;
  }

  static std::optional<bool> cacheableOrdinaryRow(Operation *row) {
    auto repeats = row->getRegion(0).front().getOps<RepeatOp>();
    if (repeats.empty())
      return std::nullopt;

    auto result = row->walk<WalkOrder::PreOrder>([](Operation *op) -> WalkResult {
      // Event bodies are dispatched separately and can still read the model
      // and run side effects against the live row.
      if (isa<HandlerOp, CallbackOp>(op))
        return WalkResult::skip();
      if (auto element = dyn_cast<ElementOp>(op)) {
        if (passiveElement(element.getItemKind()) ||
            llvm::is_contained(std::initializer_list<ItemKind>{ItemKind::Button,
                                                     ItemKind::ButtonContent,
                                                     ItemKind::Pane},
                               element.getItemKind()))
          return WalkResult::advance();
        return WalkResult::interrupt();
      }
      // Bindings and guards track their reads in the row's Property. A pure
      // call reaching an installed host handler opts out at runtime.
      if (isa<InstanceOp, BindOp, LayoutBindOp, ShowIfOp, RepeatOp, EndOp,
              ReadOp, ParamOp, CallOp, UnaryOp, BinaryOp, SelectOp, TranslateOp,
              StringifyOp, ModelAtOp, ModelCountOp, ModelIsEmptyOp>(op) ||
          isMemoryEffectFree(op))
        return WalkResult::advance();
      return WalkResult::interrupt();
    });
    if (result.wasInterrupted())
      return std::nullopt;
    return !(*repeats.begin()).getIndex().empty();
  }
};

bool emptyModel(Value model) {
  if (auto array = model.getDefiningOp<ArrayOp>())
    return array.getItems().empty();
  if (auto array = model.getDefiningOp<DateArrayOp>())
    return array.getItems().empty();
  if (auto array = model.getDefiningOp<Hit3DArrayOp>())
    return array.getItems().empty();
  if (auto array = model.getDefiningOp<RecordArrayOp>())
    return array.getItems().empty();
  auto literal = model.getDefiningOp<LiteralOp>();
  int64_t count;
  return literal && isa<IntType>(model.getType()) &&
         !literal.getValue().getAsInteger(10, count) && count <= 0;
}

bool ordinaryPassiveRepeat(ElementOp element) {
  auto parent = dyn_cast_or_null<ElementOp>(element->getParentOp());
  if (!parent || !llvm::is_contained(
                     std::initializer_list<ItemKind>{
                         ItemKind::Window, ItemKind::ApplicationWindow,
                         ItemKind::Rectangle, ItemKind::Pane,
                         ItemKind::ControlFrame, ItemKind::HorizontalLayout,
                         ItemKind::VerticalLayout, ItemKind::HorizontalBox,
                         ItemKind::VerticalBox, ItemKind::GridLayout,
                         ItemKind::FlowLayout, ItemKind::FlexboxLayout},
                     parent.getItemKind()))
    return false;

  // The subtree must have no external addressing or state registration.
  // Keep the operations in the IR for validation and the interpreter.
  auto valid = element->walk([&](Operation *op) -> WalkResult {
    if (auto child = dyn_cast<ElementOp>(op)) {
      if (!child.getId().empty() || child.getDelegateAttr() ||
          !(passiveElement(child.getItemKind()) ||
            child.getItemKind() == ItemKind::Label))
        return WalkResult::interrupt();
    } else if (!isa<RepeatOp, BindOp, ShowIfOp, EndOp>(op) &&
               op->getNumResults() != 1) {
      return WalkResult::interrupt();
    }
    return WalkResult::advance();
  });
  return !valid.wasInterrupted();
}

struct SpecializeEmptyRepeats
    : impl::XrSpecializeEmptyRepeatsBase<SpecializeEmptyRepeats> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.empty_repeat");
    auto marker = StringAttr::get(&getContext(), "true");
    getOperation()->walk([&](RepeatOp repeat) {
      markers.clear(repeat, name);
      auto element = dyn_cast_or_null<ElementOp>(repeat->getParentOp());
      if (element && emptyModel(repeat.getInput()) && ordinaryPassiveRepeat(element))
        markers.set(repeat, name, marker);
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

// Prove the paint vocabulary once. Layout, clipping, blend and runtime
// material eligibility remain checked against the current frame.
bool repeatFill(ElementOp element) {
  if (element.getItemKind() != ItemKind::Rectangle || !element.getId().empty() ||
      element.getDelegateAttr() || element.getBody().front().getOps<RepeatOp>().empty() ||
      !ordinaryPassiveRepeat(element))
    return false;
  bool background = false;
  for (auto &op : element.getBody().front()) {
    if (auto bind = dyn_cast<BindOp>(op)) {
      auto key = bind.getName();
      if (key == "background")
        background = true;
      else if (key != "x" && key != "y" && key != "width" &&
               key != "height" && key != "visible")
        return false;
    } else if (!isa<RepeatOp, EndOp>(op) && op.getNumResults() != 1) {
      return false;
    }
  }
  return background;
}

struct PlanUpdateEffects : impl::XrPlanUpdateEffectsBase<PlanUpdateEffects> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<SceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.update_effect");
    auto guard = StringAttr::get(&getContext(), "xr.layout_guard");
    auto paint = StringAttr::get(&getContext(), "paint");
    auto instances = StringAttr::get(&getContext(), "xr.repeat_instances");
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, instances);
      if (repeatFill(element))
        markers.set(element, instances, StringAttr::get(&getContext(), "fill"));
    });
    getOperation()->walk([&](BindOp binding) {
      markers.clear(binding, name);
      markers.clear(binding, guard);
      if (analysis.windowLayer.contains(binding)) {
        markers.set(binding, name, paint);
        markers.set(binding, guard, StringAttr::get(&getContext(), "window-layer"));
      } else if (analysis.paintOnly.contains(binding))
        markers.set(binding, name, paint);
      else if (analysis.accessibilityOnly.contains(binding))
        markers.set(binding, name,
                    StringAttr::get(&getContext(), "accessibility"));
    });
    auto cache = StringAttr::get(&getContext(), "xr.cache_callback_default");
    auto inlineDefault = StringAttr::get(&getContext(), "xr.inline_callback_default");
    getOperation()->walk([&](CallbackOp callback) {
      markers.clear(callback, cache);
      markers.clear(callback, inlineDefault);
      if (analysis.cachedDefaults.contains(callback))
        markers.set(callback, cache, StringAttr::get(&getContext(), "true"));
      if (analysis.inlineDefaults.contains(callback))
        markers.set(callback, inlineDefault,
                    StringAttr::get(&getContext(), "true"));
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
    else
      markAnalysesPreserved<SceneAnalysis>();
  }
};

bool fixedVisualBox(ElementOp element) {
  auto parent = dyn_cast_or_null<ElementOp>(element->getParentOp());
  if (!parent || !verification::supportsFixedChildren(parent))
    return false;

  bool width = false, height = false;
  auto dimension = [](llvm::StringRef name) {
    return name == "width" || name == "height";
  };
  for (auto &op : element.getBody().front()) {
    if (auto binding = dyn_cast<BindOp>(op); binding && dimension(binding.getName())) {
      auto value = binding.getInput();
      if (!isa<LengthType>(value.getType()) || !value.getDefiningOp<LiteralOp>())
        return false;
      (binding.getName() == "width" ? width : height) = true;
    }
    if (isa<StateSetOp, StateTimingOp, AnimateOp, ControlLinkOp>(op)) {
      auto name = op.getAttrOfType<StringAttr>("name").getValue();
      if (dimension(name))
        return false;
    }
  }
  return width && height;
}

struct PlanFixedTextUpdates
    : impl::XrPlanFixedTextUpdatesBase<PlanFixedTextUpdates> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.update_effect");
    auto guard = StringAttr::get(&getContext(), "xr.layout_guard");
    auto paint = StringAttr::get(&getContext(), "paint");
    getOperation()->walk([&](ElementOp element) {
      for (auto binding : element.getBody().front().getOps<BindOp>()) {
        if (verification::intrinsicEffect(element, binding.getName()) !=
            verification::PropertyEffect::FixedText)
          continue;
        markers.clear(binding, name);
        markers.clear(binding, guard);
        if (!binding.getInput().getDefiningOp<LiteralOp>() && fixedVisualBox(element)) {
          markers.set(binding, name, paint);
          markers.set(binding, guard, StringAttr::get(&getContext(), "fixed-text"));
        }
      }
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

struct PlanFixedImageUpdates
    : impl::XrPlanFixedImageUpdatesBase<PlanFixedImageUpdates> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.update_effect");
    auto guard = StringAttr::get(&getContext(), "xr.layout_guard");
    auto paint = StringAttr::get(&getContext(), "paint");
    getOperation()->walk([&](BindOp binding) {
      auto element = dyn_cast_or_null<ElementOp>(binding->getParentOp());
      if (!element ||
          verification::intrinsicEffect(element, binding.getName()) !=
              verification::PropertyEffect::FixedImage)
        return;
      markers.clear(binding, name);
      markers.clear(binding, guard);
      if (!binding.getInput().getDefiningOp<ImageUrlOp>() && fixedVisualBox(element)) {
        markers.set(binding, name, paint);
        markers.set(binding, guard, StringAttr::get(&getContext(), "fixed-image"));
      }
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

struct PlanStaticZOrder : impl::XrPlanStaticZOrderBase<PlanStaticZOrder> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<SceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.static_z_order");
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, name);
      if (auto order = analysis.zOrders.find(element);
          order != analysis.zOrders.end())
        markers.set(element, name,
                    DenseI64ArrayAttr::get(&getContext(), order->second));
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
    else
      markAnalysesPreserved<SceneAnalysis>();
  }
};

struct PlanRepeatRows : impl::XrPlanRepeatRowsBase<PlanRepeatRows> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<SceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.row_scene_cache");
    getOperation()->walk([&](Operation *row) {
      if (!isa<ElementOp, InstanceOp>(row))
        return;
      markers.clear(row, name);
      if (auto index = analysis.repeatRows.find(row);
          index != analysis.repeatRows.end())
        markers.set(row, name,
                    StringAttr::get(&getContext(),
                                    index->second ? "indexed" : "keyed"));
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
    else
      markAnalysesPreserved<SceneAnalysis>();
  }
};

struct PrecompileStaticPaths
    : impl::XrPrecompileStaticPathsBase<PrecompileStaticPaths> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.precompiled_path");
    auto marker = StringAttr::get(&getContext(), "true");
    getOperation()->walk([&](BindOp binding) {
      markers.clear(binding, name);
      auto element = dyn_cast_or_null<ElementOp>(binding->getParentOp());
      if (element &&
          ((element.getItemKind() == ItemKind::Path &&
            binding.getName() == "commands") ||
           (element.getItemKind() == ItemKind::PathView &&
            binding.getName() == "path")) &&
          isa<StringType>(binding.getInput().getType()) &&
          binding.getInput().getDefiningOp<LiteralOp>())
        markers.set(binding, name, marker);
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

bool gridTrack(llvm::StringRef name) {
  return name == "row" || name == "col" || name == "rowspan" ||
         name == "colspan" || name == "visible";
}

bool fixedGridChild(ElementOp element, bool allowRow) {
  auto kind = element.getItemKind();
  if ((kind == ItemKind::Row && !allowRow) ||
      (!passiveElement(kind) && kind != ItemKind::Button &&
       kind != ItemKind::CheckBox && kind != ItemKind::TextInput &&
       kind != ItemKind::LineEdit && kind != ItemKind::Slider))
    return false;
  for (auto &op : element.getBody().front()) {
    if (isa<ShowIfOp, RepeatOp>(op))
      return false;
    if (auto binding = dyn_cast<BindOp>(op);
        binding && gridTrack(binding.getName())) {
      auto value = binding.getInput();
      if (!value.getDefiningOp<LiteralOp>() ||
          (binding.getName() == "visible" ? !isa<BoolType>(value.getType())
                                          : !isa<IntType>(value.getType())))
        return false;
    }
    if (auto animation = dyn_cast<AnimateOp>(op);
        animation && gridTrack(animation.getName()))
      return false;
    if (auto binding = dyn_cast<StateSetOp>(op);
        binding && gridTrack(binding.getName()))
      return false;
    if (kind == ItemKind::Row && isa<ElementOp, InstanceOp>(op)) {
      auto child = dyn_cast<ElementOp>(op);
      if (!child ||
          (!nonvisualSceneComponent(child.getItemKind()) && !fixedGridChild(child, false)))
        return false;
    }
  }
  return true;
}

struct PlanStaticGrid : impl::XrPlanStaticGridBase<PlanStaticGrid> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.static_grid");
    auto marker = StringAttr::get(&getContext(), "true");
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, name);
      if (element.getItemKind() != ItemKind::GridLayout)
        return;
      auto &body = element.getBody().front();
      auto children = llvm::make_filter_range(body.getOps<ElementOp>(), [](ElementOp child) {
        return !nonvisualSceneComponent(child.getItemKind());
      });
      if (children.begin() != children.end() && body.getOps<InstanceOp>().empty() &&
          llvm::all_of(children, [](ElementOp child) {
            return fixedGridChild(child, true);
          }))
        markers.set(element, name, marker);
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

bool staticValue(Value value, llvm::DenseMap<Value, bool> &known) {
  if (auto found = known.find(value); found != known.end())
    return found->second;
  auto *definition = value.getDefiningOp();
  bool result =
      isa_and_nonnull<LiteralOp, ImageUrlOp, MeshUrlOp, MeshLodUrlOp, MeshLightmapUrlOp, MeshLodLightmapUrlOp, TextureUrlOp, TextureMipUrlOp, ShaderUrlOp, MaterialShaderUrlOp, SkyShaderUrlOp, EnvironmentUrlOp, ImageDimensionOp, NineSliceOp,
                      MarkdownOp, SolidBrushOp, GradientStopOp, LinearGradientOp,
                      RadialGradientOp, MakeFontOp, MakeDateOp, MakeTimeOp,
                      MakeRecordOp>(definition) &&
      llvm::all_of(definition->getOperands(),
                   [&](Value operand) { return staticValue(operand, known); });
  known.try_emplace(value, result);
  return result;
}

// Conservative dependencies of the measurement, separate from dirty paint
// effects. Keep these bits in sync with xrack_runtime::LayoutDependencies.
enum LayoutDependency : int64_t {
  ParentWidth = 1,
  ParentHeight = 2,
  HeightForWidth = 4,
  ChildMetrics = 8,
  SiblingPlacement = 16,
  DynamicLayout = 32,
};

static int64_t layoutDependencies(ElementOp element) {
  const auto kind = element.getItemKind();
  int64_t result = 0;
  switch (kind) {
  case ItemKind::HorizontalLayout:
  case ItemKind::VerticalLayout:
  case ItemKind::HorizontalBox:
  case ItemKind::VerticalBox:
  case ItemKind::GridLayout:
  case ItemKind::Row:
    result |= ChildMetrics | SiblingPlacement;
    break;
  case ItemKind::FlowLayout:
  case ItemKind::FlexboxLayout:
    result |= ChildMetrics | SiblingPlacement | HeightForWidth;
    break;
  case ItemKind::Label:
  case ItemKind::Text:
  case ItemKind::StyledText:
    result |= HeightForWidth;
    break;
  case ItemKind::Pane:
    result |= ChildMetrics;
    break;
  case ItemKind::LayoutItemProxy:
  case ItemKind::Loader:
  case ItemKind::CustomItem:
    result |= DynamicLayout;
    break;
  default:
    break;
  }
  for (auto &member : element.getBody().front()) {
    if (auto binding = dyn_cast<BindOp>(member)) {
      auto name = binding.getName();
      if (isa<PercentType>(binding.getInput().getType())) {
        if (name == "x" || name == "width" || name.ends_with("-width"))
          result |= ParentWidth;
        else if (name == "y" || name == "height" || name.ends_with("-height"))
          result |= ParentHeight;
        else
          result |= ParentWidth | ParentHeight;
      }
      if (name.starts_with("anchor-")) {
        result |= SiblingPlacement;
        if (name == "anchor-fill" || name == "anchor-center-in")
          result |= ParentWidth | ParentHeight;
        else if (name.contains("left") || name.contains("right") ||
                 name.contains("horizontal"))
          result |= ParentWidth;
        else if (name.contains("top") || name.contains("bottom") ||
                 name.contains("vertical") || name == "anchor-baseline")
          result |= ParentHeight;
      }
    } else if (isa<ShowIfOp, RepeatOp, InstanceOp, LayoutBindOp, StateSetOp>(member)) {
      result |= DynamicLayout;
    }
  }
  return result;
}

// These are declaration spans, not live object identities. A repeat can mount
// the same span many times. Keep the wire format in sync with RenderPlan.
struct RenderTreeAnalysis {
  enum Dependency : int64_t {
    Transform = 1, Paint = 2, Layout = 4, Text = 8, Clip = 16, Structure = 32
  };
  // Bound the cost of unioning large expressions. An opaque input or
  // unknown render side effect keeps this branch on the ordinary path.
  struct Inputs {
    llvm::SmallVector<StringRef, 4> names;
    bool opaque = false;

    void merge(const Inputs &other) {
      opaque |= other.opaque;
      for (auto name : other.names) {
        if (llvm::is_contained(names, name))
          continue;
        if (names.size() == 16) {
          opaque = true;
          break;
        }
        names.push_back(name);
      }
    }
  };

  struct Span {
    int64_t begin, end, local, subtree;
    Inputs inputs;
    int64_t slot = -1;
    int64_t layout = 0, layoutSubtree = 0;
  };
  llvm::DenseMap<Operation *, int64_t> counts;

  // Follow SSA producers, including shared operands outside the element.
  // Never schedule a call, an untracked owner or a row/template parameter.
  static Inputs sources(Value value, llvm::DenseMap<Value, Inputs> &memo) {
    if (auto previous = memo.find(value); previous != memo.end())
      return previous->second;
    Inputs result;
    auto *op = value.getDefiningOp();
    if (auto read = dyn_cast_or_null<ReadOp>(op)) {
      if (read.getOwner().value_or("root") == "root")
        result.names.push_back(read.getValue());
      else
        result.opaque = true;
    } else if (isa_and_nonnull<LiteralOp, UnaryOp, BinaryOp, CastOp, ToRatioOp,
                              StringifyOp, SelectOp, GetFieldOp, SolidBrushOp,
                              GradientStopOp, LinearGradientOp, RadialGradientOp,
                              ConcatOp>(op)) {
      for (auto operand : op->getOperands())
        result.merge(sources(operand, memo));
    } else {
      result.opaque = true;
    }
    memo.try_emplace(value, result);
    return result;
  }

  void schedule(ElementOp element, const Inputs *outer, int64_t &next,
                bool cachedAncestor = false) {
    auto &span = spans.find(element)->second;
    if (next >= 256)
      return;
    if (span.local & Structure) {
      // An instance is its own mount. Keep visiting fixed siblings in
      // this scope, but never enter a dynamically instantiated template.
      for (auto &member : element.getBody().front())
        if (isa<RepeatOp, ShowIfOp>(member))
          return;
      if (element.getItemKind() == ItemKind::Loader)
        return;
    }
    const auto &inputs = span.inputs;
    // Cache independent leaves too. Both backends track the actual reads
    // of the selected branch. Avoid paying for another property per leaf
    // when a scheduled subtree already shields it from unrelated edits.
    if (outer && !inputs.opaque && !inputs.names.empty() &&
        (span.end - span.begin >= 2 || !cachedAncestor) &&
        (outer->opaque || inputs.names.size() < outer->names.size())) {
      span.slot = next++;
      outer = &inputs;
    }
    auto kind = element.getItemKind();
    if (!passiveElement(kind) && kind != ItemKind::Window &&
        kind != ItemKind::ApplicationWindow && kind != ItemKind::Pane &&
        kind != ItemKind::ControlFrame)
      return;
    for (auto child : element.getBody().front().getOps<ElementOp>())
      schedule(child, outer ? outer : &inputs, next,
               cachedAncestor || span.slot >= 0);
  }
  llvm::DenseMap<Operation *, Span> spans;

  explicit RenderTreeAnalysis(Operation *module) {
    llvm::DenseMap<Value, bool> known;
    llvm::DenseMap<Value, Inputs> sourcesByValue;
    int64_t next = 0;
    module->walk<WalkOrder::PreOrder>([&](ElementOp element) {
      auto slot = next++;
      auto kind = element.getItemKind();
      int64_t local = kind == ItemKind::Loader ? Structure : 0;
      Inputs inputs;
      inputs.opaque = !passiveElement(kind) && kind != ItemKind::Button &&
                      kind != ItemKind::Slider && kind != ItemKind::Window &&
                      kind != ItemKind::BusyIndicator && kind != ItemKind::Spinner &&
                      kind != ItemKind::ProgressIndicator && kind != ItemKind::Switch &&
                      kind != ItemKind::ApplicationWindow;
      for (auto &member : element.getBody().front()) {
        if (!isa<ElementOp, BindOp, ControlLinkOp, EndOp>(member) &&
            (member.getNumResults() != 1 || member.getNumRegions() != 0))
          inputs.opaque = true;
        if (auto binding = dyn_cast<BindOp>(member)) {
          if (!staticValue(binding.getInput(), known)) {
            local |= dependency(element, binding.getName());
            inputs.merge(sources(binding.getInput(), sourcesByValue));
          }
        } else if (auto animation = dyn_cast<AnimateOp>(member)) {
          local |= dependency(element, animation.getName());
        } else if (isa<InstanceOp, ShowIfOp, RepeatOp>(member)) {
          local |= Structure;
        } else if (auto link = dyn_cast<ControlLinkOp>(member)) {
          local |= Layout | Paint;
          inputs.merge(sources(link.getInput(), sourcesByValue));
        } else if (isa<StateSetOp, LayoutBindOp>(member)) {
          local |= Layout | Paint;
        }
      }
      const auto layout = layoutDependencies(element);
      spans.try_emplace(element, Span{slot, next, local, local, std::move(inputs),
                                      -1, layout, layout});
    });
    module->walk<WalkOrder::PostOrder>([&](ElementOp element) {
      if (auto parent = element->getParentOfType<ElementOp>()) {
        auto &outer = spans.find(parent)->second;
        auto &inner = spans.find(element)->second;
        outer.end = std::max(outer.end, inner.end);
        outer.subtree |= inner.subtree;
        outer.layoutSubtree |= inner.layoutSubtree;
        outer.inputs.merge(inner.inputs);
      }
    });
    module->walk([&](ComponentOp component) {
      int64_t count = 0;
      for (auto root : component.getBody().front().getOps<ElementOp>())
        schedule(root, nullptr, count);
      counts.try_emplace(component, count);
    });
  }

  static int64_t dependency(ElementOp element, StringRef name) {
    if (name == "x" || name == "y" || name == "transform" ||
        name == "rotation" || name == "scale" || name == "rotation-angle")
      return Transform;
    if (name == "clip")
      return Clip;
    using verification::PropertyEffect;
    auto effect = verification::intrinsicEffect(element, name);
    if (effect == PropertyEffect::Accessibility)
      return 0;
    return (name == "text" ? Text : 0) |
           (effect == PropertyEffect::Layout ? Layout : Paint);
  }
};

struct PlanRenderTree : impl::XrPlanRenderTreeBase<PlanRenderTree> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.render_plan");
    auto dependencies = StringAttr::get(&getContext(), "xr.layout_dependencies");
    auto slot = StringAttr::get(&getContext(), "xr.render_slot");
    auto inputs = StringAttr::get(&getContext(), "xr.render_inputs");
    auto count = StringAttr::get(&getContext(), "xr.render_slots");
    auto &analysis = getAnalysis<RenderTreeAnalysis>();
    auto type = IntegerType::get(&getContext(), 64);
    for (auto &entry : analysis.counts) {
      if (entry.second)
        markers.set(entry.first, count, IntegerAttr::get(type, entry.second));
      else
        markers.clear(entry.first, count);
    }
    for (auto &entry : analysis.spans) {
      const auto &s = entry.second;
      markers.set(entry.first, name,
                  DenseI64ArrayAttr::get(&getContext(),
                                         {s.begin, s.end, s.local, s.subtree}));
      if (s.layoutSubtree != 0)
        markers.set(entry.first, dependencies,
                    DenseI64ArrayAttr::get(&getContext(), {s.layout, s.layoutSubtree}));
      else
        markers.clear(entry.first, dependencies);
      if (s.slot < 0) {
        markers.clear(entry.first, slot);
        markers.clear(entry.first, inputs);
        continue;
      }
      llvm::SmallVector<Attribute> names;
      for (auto source : s.inputs.names)
        names.push_back(StringAttr::get(&getContext(), source));
      markers.set(entry.first, slot, IntegerAttr::get(type, s.slot));
      markers.set(entry.first, inputs, ArrayAttr::get(&getContext(), names));
    }
    if (markers.unchanged())
      markAllAnalysesPreserved();
    else
      markAnalysesPreserved<RenderTreeAnalysis>();
  }
};

class StaticSignatures {
public:
  explicit StaticSignatures(MLIRContext *context)
      : context(context), indexType(IntegerType::get(context, 64)) {}

  unsigned value(Value input) {
    if (auto found = values.find(input); found != values.end())
      return found->second;
    auto *op = input.getDefiningOp();
    llvm::SmallVector<Attribute> key{
        StringAttr::get(context, op->getName().getStringRef()),
        TypeAttr::get(input.getType()), op->getAttrDictionary()};
    for (auto operand : op->getOperands())
      key.push_back(IntegerAttr::get(indexType, value(operand)));
    auto id = intern(key);
    values.try_emplace(input, id);
    return id;
  }

  unsigned subtree(ElementOp element) {
    if (!element.getId().empty() || element.getDelegateAttr())
      return 0;
    llvm::SmallVector<Attribute> key{
        StringAttr::get(context, "xr.element"), element.getKindAttr()};
    for (auto name : {"xr.static_grid", "xr.static_z_order", "xr.layout_dependencies"})
      if (auto attribute = element->getDiscardableAttr(name))
        key.push_back(attribute);
    if (auto count = element->getDiscardableAttr("xr.static_repeat_count"))
      key.push_back(ArrayAttr::get(context, {count}));
    for (auto &op : element.getBody().front()) {
      if (auto bind = dyn_cast<BindOp>(op)) {
        key.push_back(bind.getNameAttr());
        key.push_back(IntegerAttr::get(indexType, value(bind.getInput())));
      } else if (auto child = dyn_cast<ElementOp>(op)) {
        auto id = subtree(child);
        if (!id)
          return 0;
        key.push_back(IntegerAttr::get(indexType, id));
      }
    }
    return intern(key);
  }

private:
  unsigned intern(llvm::ArrayRef<Attribute> key) {
    auto id = classes.size() + 1;
    return classes.try_emplace(ArrayAttr::get(context, key), id).first->second;
  }

  MLIRContext *context;
  IntegerType indexType;
  llvm::DenseMap<Value, unsigned> values;
  llvm::DenseMap<ArrayAttr, unsigned> classes;
};

class SharedStaticGroups {
public:
  SharedStaticGroups(MLIRContext *context, llvm::StringRef name)
      : name(StringAttr::get(context, name)),
        indexType(IntegerType::get(context, 64)) {}

  void add(Operation *op, unsigned signature, MarkerChanges &markers) {
    auto [first, inserted] = representatives.try_emplace(signature, op);
    if (inserted)
      return;
    auto group = dyn_cast_or_null<IntegerAttr>(
        first->second->getDiscardableAttr(name));
    if (!group) {
      group = IntegerAttr::get(indexType, nextGroup++);
      markers.set(first->second, name, group);
    }
    markers.set(op, name, group);
  }

private:
  StringAttr name;
  IntegerType indexType;
  unsigned nextGroup = 0;
  llvm::DenseMap<unsigned, Operation *> representatives;
};

struct CacheStaticGradients
    : impl::XrCacheStaticGradientsBase<CacheStaticGradients> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto name = StringAttr::get(&getContext(), "xr.static_gradient");
    auto group = StringAttr::get(&getContext(), "xr.static_gradient_group");
    auto marker = StringAttr::get(&getContext(), "true");
    llvm::DenseMap<Value, bool> values;
    StaticSignatures signatures(&getContext());
    auto indexType = IntegerType::get(&getContext(), 64);
    getOperation()->walk([&](Operation *op) {
      if (!isa<LinearGradientOp, RadialGradientOp>(op))
        return;
      markers.clear(op, name);
      markers.clear(op, group);
      if (staticValue(op->getResult(0), values)) {
        auto signature = signatures.value(op->getResult(0));
        markers.set(op, name, marker);
        markers.set(op, group, IntegerAttr::get(indexType, signature));
      }
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

struct StaticSceneAnalysis {
  llvm::DenseSet<Operation *> subtrees;
  llvm::DenseMap<Operation *, int64_t> repeats;

  explicit StaticSceneAnalysis(Operation *module) {
    llvm::DenseMap<Value, bool> values;
    llvm::DenseMap<Operation *, llvm::StringSet<>> observed;
    auto observe = [&](Operation *op, llvm::StringRef key) {
      if (auto component = op->getParentOfType<ComponentOp>())
        observed[component].insert(key);
    };
    module->walk([&](Operation *op) {
      if (auto geometry = dyn_cast<GeometryReadOp>(op))
        observe(op, geometry.getOwner());
      if (auto text = dyn_cast<TextQueryOp>(op))
        observe(op, text.getOwner());
      if (auto camera = dyn_cast<Camera2DQueryOp>(op))
        observe(op, camera.getOwner());
      if (auto pose = dyn_cast<SpatialPoseQueryOp>(op))
        observe(op, pose.getOwner());
      if (auto focus = dyn_cast<FocusReadOp>(op))
        observe(op, focus.getOwner());
      if (auto area = dyn_cast<Area2DReadOp>(op))
        observe(op, area.getOwner());
      if (auto trigger = dyn_cast<Trigger3DReadOp>(op))
        observe(op, trigger.getOwner());
      if (auto action = dyn_cast<GameActionReadOp>(op))
        observe(op, action.getOwner());
      if (auto selection = dyn_cast<TextSelectionReadOp>(op))
        observe(op, selection.getOwner());
      if (auto command = dyn_cast<TextCommandAvailableOp>(op))
        observe(op, command.getOwner());
      if (auto command = dyn_cast<FocusCommandOp>(op))
        observe(op, command.getTarget());
      if (auto target = dyn_cast<AccessibleLabelOp>(op))
        observe(op, target.getTarget());
      if (auto target = dyn_cast<FocusTargetOp>(op))
        observe(op, target.getTarget());
    });
    module->walk<WalkOrder::PostOrder>([&](ElementOp element) {
      // TableColumn is immutable header metadata when all bindings are
      // constant. Both backends can then share it across table snapshots.
      if (!passiveElement(element.getItemKind()) &&
          element.getItemKind() != ItemKind::TableColumn)
        return;
      auto component = observed.find(element->getParentOfType<ComponentOp>());
      auto key = element.getKey().value_or(element.getId());
      if (component != observed.end() && component->second.contains(key))
        return;
      RepeatOp repeat;
      for (auto &child : element.getBody().front()) {
        if (auto binding = dyn_cast<BindOp>(child)) {
          if (!staticValue(binding.getInput(), values))
            return;
        } else if (auto model = dyn_cast<RepeatOp>(child); model && !repeat) {
          repeat = model;
        } else if (!subtrees.contains(&child) && !isa<EndOp>(child) &&
                   (child.getNumResults() != 1 ||
                    !staticValue(child.getResult(0), values))) {
          // Events, properties, conditional children, repeats and controls
          // are left to the normal renderer and state machinery.
          return;
        }
      }
      if (!repeat) {
        subtrees.insert(element);
        return;
      }
      // Bound the size retained by each lazily built snapshot. Large and
      // virtualized repeats continue to use their usual row machinery.
      constexpr int64_t maxStaticRows = 128;
      auto count = repeat.getInput().getDefiningOp<LiteralOp>();
      int64_t rows;
      if (count && isa<IntType>(repeat.getInput().getType()) &&
          !count.getValue().getAsInteger(10, rows) && rows > 0 &&
          rows <= maxStaticRows && ordinaryPassiveRepeat(element))
        repeats.try_emplace(element, rows);
    });
  }
};

struct CacheStaticSubtrees
    : impl::XrCacheStaticSubtreesBase<CacheStaticSubtrees> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<StaticSceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.static_subtree");
    auto marker = StringAttr::get(&getContext(), "true");
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, name);
      auto *parent = element->getParentOp();
      if (analysis.subtrees.contains(element) &&
          isa_and_nonnull<ElementOp, InstanceOp>(parent) &&
          !analysis.subtrees.contains(parent) && !analysis.repeats.contains(parent))
        markers.set(element, name, marker);
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
    else
      markAnalysesPreserved<StaticSceneAnalysis>();
  }
};

struct SpecializeStaticRepeats
    : impl::XrSpecializeStaticRepeatsBase<SpecializeStaticRepeats> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<StaticSceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.static_repeat_count");
    auto subtree = StringAttr::get(&getContext(), "xr.static_subtree");
    auto marker = StringAttr::get(&getContext(), "true");
    auto indexType = IntegerType::get(&getContext(), 64);
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, name);
      if (auto rows = analysis.repeats.lookup(element)) {
        markers.set(element, name, IntegerAttr::get(indexType, rows));
        markers.set(element, subtree, marker);
      }
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};

struct ShareStaticSubtrees
    : impl::XrShareStaticSubtreesBase<ShareStaticSubtrees> {
  void runOnOperation() override {
    MarkerChanges markers;
    auto group = StringAttr::get(&getContext(), "xr.static_subtree_group");
    StaticSignatures signatures(&getContext());
    SharedStaticGroups groups(&getContext(), group.getValue());
    getOperation()->walk([&](ElementOp element) {
      markers.clear(element, group);
      if (!element->getDiscardableAttr("xr.static_subtree"))
        return;
      if (auto signature = signatures.subtree(element))
        groups.add(element, signature, markers);
    });
    if (markers.unchanged())
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
