#include "mlir/xrack_passes.h"

#include "mlir/Interfaces/SideEffectInterfaces.h"
#include "mlir/Pass/Pass.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/xrack_dialect.h"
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
#define GEN_PASS_DEF_XRPLANSTATICZORDER
#define GEN_PASS_DEF_XRPLANREPEATROWS
#define GEN_PASS_DEF_XRCACHESTATICSUBTREES
#define GEN_PASS_DEF_XRSPECIALIZESTATICREPEATS
#define GEN_PASS_DEF_XRSHARESTATICSUBTREES
#define GEN_PASS_DEF_XRPRECOMPILESTATICPATHS
#define GEN_PASS_DEF_XRPLANSTATICGRID
#define GEN_PASS_DEF_XRCACHESTATICGRADIENTS
#include "mlir/XrackPasses.h.inc"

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
      auto kind = element.getItemKind();
      auto name = binding.getName();
      bool ordinaryButton =
          kind == ItemKind::Button || kind == ItemKind::ToolButton ||
          kind == ItemKind::RoundButton || kind == ItemKind::DelayButton;
      bool sceneViewport = kind == ItemKind::SceneView3D &&
                           llvm::StringSwitch<bool>(name)
                               .Cases({"model",
                                       "preload-model",
                                       "lod-fade-width",
                                       "lod-fade-distance",
                                       "texture-mipmaps",
                                       "render-format",
                                       "render-extensions",
                                       "render-extension-revision",
                                       "render-overrides",
                                       "render-models",
                                       "lights",
                                       "ambient-color",
                                       "ambient-intensity",
                                       "light-yaw",
                                       "light-elevation",
                                       "scene-background",
                                       "shadows",
                                       "imported-lights",
                                       "shadow-map-size",
                                       "shadow-map-precision",
                                       "material-debug",
                                       "oit-method",
                                       "scene-grid",
                                       "scene-grid-axes",
                                       "scene-grid-color",
                                       "scene-grid-height",
                                       "scene-grid-spacing",
                                       "render-stats-revision",
                                       "scissor-rect",
                                       "depth-test",
                                       "depth-prepass",
                                       "debug-wireframe",
                                       "shadow-debug-cascades",
                                       "shadow-debug-light-volumes",
                                       "shadow-debug-casters",
                                       "shadow-debug-receivers",
                                       "shadow-debug-intersections",
                                       "shadow-freeze-camera",
                                       "shadow-bias",
                                       "shadow-cascades",
                                       "shadow-distance",
                                       "shadow-cascade-blend",
                                       "shadow-split-balance",
                                       "camera",
                                       "auto-camera",
                                       "camera-yaw",
                                       "camera-pitch",
                                       "camera-distance",
                                       "camera-orthographic-height",
                                       "camera-orthographic-zoom",
                                       "camera-fit",
                                       "camera-fit-margin",
                                       "selected-object",
                                       "selected-nodes",
                                       "environment",
                                       "environment-sky",
                                       "reflection-probes",
                                       "environment-yaw",
                                       "environment-intensity",
                                       "environment-pitch",
                                       "environment-roll",
                                       "environment-horizon",
                                       "environment-skybox",
                                       "frustum-culling",
                                       "scene-exposure",
                                       "multisampling",
                                       "multisample-count",
                                       "supersampling",
                                       "skybox-source",
                                       "skybox-texture",
                                       "skybox-sky",
                                       "skybox-yaw",
                                       "skybox-pitch",
                                       "skybox-roll",
                                       "skybox-intensity",
                                       "skybox-blur",
                                       "progressive-aa",
                                       "temporal-aa",
                                       "temporal-aa-mode",
                                       "temporal-aa-strength",
                                       "fxaa",
                                       "fxaa-edge-threshold",
                                       "fxaa-min-threshold",
                                       "fxaa-subpixel",
                                       "fxaa-strength",
                                       "fxaa-search-steps",
                                       "reflection-faces-per-frame",
                                       "reflection-capture-texels-per-frame",
                                       "reflection-filter-passes-per-frame",
                                       "reflection-filter-texels-per-frame",
                                       "bake-denoise-passes",
                                       "bake-indirect-factor",
                                       "screen-space-reflections",
                                       "ssr-clip-depth",
                                       "ssr-strength",
                                       "ssr-distance",
                                       "ssr-thickness",
                                       "ssr-steps",
                                       "ssr-roughness-cutoff",
                                       "ssr-scale",
                                       "screen-space-global-illumination",
                                       "ssgi-indirect-light-enabled",
                                       "ssgi-simulated-bounce-enabled",
                                       "ssgi-simulated-bounce-factor",
                                       "ssgi-strength",
                                       "ssgi-occlusion",
                                       "ssgi-radius",
                                       "ssgi-thickness",
                                       "ssgi-scale",
                                       "ssgi-rays",
                                       "ssgi-steps",
                                       "texture-width",
                                       "texture-height",
                                       "render-scale",
                                       "layer-mask",
                                       "cache-rendering",
                                       "specular-aa",
                                       "order-independent-transparency",
                                       "fog-color",
                                       "fog-near",
                                       "fog-far",
                                       "fog-density",
                                       "particle-emitters",
                                       "particle-instance-models",
                                       "particle-affectors",
                                       "particle-time",
                                       "particle-budget",
                                       "fog-volumes",
                                       "fog-depth-enabled",
                                       "fog-depth-curve",
                                       "fog-height-enabled",
                                       "fog-height-start",
                                       "fog-height-end",
                                       "fog-height-curve",
                                       "fog-transmit-enabled",
                                       "fog-transmit-curve",
                                       "fog-volume-scattering",
                                       "fog-volume-anisotropy",
                                       "fog-volume-samples",
                                       "fog-volume-density-samples",
                                       "ambient-occlusion",
                                       "ao-strength",
                                       "ao-distance",
                                       "ao-bias",
                                       "ao-dither",
                                       "ao-sample-rate",
                                       "ao-softness",
                                       "scene-hdr",
                                       "bloom",
                                       "bloom-strength",
                                       "bloom-threshold",
                                       "bloom-levels",
                                       "bloom-blend-mode",
                                       "bloom-level-mask",
                                       "bloom-soft-knee",
                                       "bloom-hdr-scale",
                                       "bloom-bleed",
                                       "bloom-hdr-max",
                                       "bloom-high-quality",
                                       "bloom-bicubic-upscale",
                                       "lens-flare",
                                       "lens-flare-strength",
                                       "lens-flare-threshold",
                                       "lens-flare-bloom-bias",
                                       "lens-flare-bloom-scale",
                                       "lens-flare-blur-amount",
                                       "lens-flare-stretch-to-aspect",
                                       "lens-flare-apply-dirt-texture",
                                       "lens-flare-apply-starburst-texture",
                                       "lens-flare-ghost-count",
                                       "lens-flare-ghost-dispersal",
                                       "lens-flare-halo-width",
                                       "lens-flare-halo-strength",
                                       "lens-flare-distortion",
                                       "lens-flare-camera-direction",
                                       "lens-flare-rotation",
                                       "lens-flare-aspect-corrected",
                                       "lens-flare-blur-levels",
                                       "lens-flare-color-map",
                                       "lens-flare-dirt-map",
                                       "lens-flare-starburst-map",
                                       "depth-of-field",
                                       "dof-blur-radius",
                                       "dof-focus-distance",
                                       "dof-focus-range",
                                       "scene-tone-map",
                                       "scene-white-point",
                                       "scene-brightness",
                                       "scene-contrast",
                                       "scene-saturation",
                                       "scene-lut",
                                       "scene-lut-size",
                                       "scene-lut-strength",
                                       "scene-vignette-strength",
                                       "scene-vignette-radius",
                                       "scene-vignette-color",
                                       "scene-sharpness",
                                       "scene-dithering",
                                       "scene-effect",
                                       "scene-effect-strength",
                                       "scene-effect-depth",
                                       "scene-effects",
                                       "scene-captures",
                                       "scene-color-capture",
                                       "scene-depth-capture",
                                       "scene-effect-history-revision",
                                       "scene-effect-animate"},
                                      true)
                               .Default(false);
      if ((kind == ItemKind::Rectangle &&
           (name == "background" || name == "texture-source" ||
            name == "texture-mipmaps")) ||
          ((kind == ItemKind::Text || kind == ItemKind::Label ||
            kind == ItemKind::StyledText) &&
           name == "color") ||
          (kind == ItemKind::StyledText && name == "link-color") ||
          (kind == ItemKind::Image && name == "texture-input") ||
          (ordinaryButton && (name == "primary" || name == "flat")) ||
          ((kind == ItemKind::DialogButton ||
            kind == ItemKind::StandardButton) &&
           name == "flat") ||
          sceneViewport ||
          ((name == "preload-textures" || name == "preload-meshes") &&
           (kind == ItemKind::Window || kind == ItemKind::ApplicationWindow || kind == ItemKind::SceneView3D)) ||
          (kind == ItemKind::SceneView3D && name == "render-mode" &&
           knownWindowLayer(binding.getInput()).has_value()))
        paintOnly.insert(binding);
      if (name == "accessible-name" || name == "accessible-description" ||
          name == "accessible-heading-level" || name == "accessible-live")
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

struct PlanUpdateEffects : impl::XrPlanUpdateEffectsBase<PlanUpdateEffects> {
  void runOnOperation() override {
    MarkerChanges markers;
    const auto &analysis = getAnalysis<SceneAnalysis>();
    auto name = StringAttr::get(&getContext(), "xr.update_effect");
    auto paint = StringAttr::get(&getContext(), "paint");
    getOperation()->walk([&](BindOp binding) {
      markers.clear(binding, name);
      if (analysis.paintOnly.contains(binding))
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
  if (!parent ||
      !llvm::is_contained(
          std::initializer_list<ItemKind>{
              ItemKind::Window, ItemKind::ApplicationWindow,
              ItemKind::Rectangle, ItemKind::Pane, ItemKind::ControlFrame,
              ItemKind::HorizontalLayout, ItemKind::VerticalLayout,
              ItemKind::HorizontalBox, ItemKind::VerticalBox,
              ItemKind::GridLayout, ItemKind::FlexboxLayout,
              ItemKind::FlowLayout, ItemKind::Row},
          parent.getItemKind()))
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
    auto paint = StringAttr::get(&getContext(), "paint");
    getOperation()->walk([&](ElementOp element) {
      auto kind = element.getItemKind();
      if (kind != ItemKind::Text && kind != ItemKind::Label)
        return;
      for (auto binding : element.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "text")
          continue;
        markers.clear(binding, name);
        if (!binding.getInput().getDefiningOp<LiteralOp>() && fixedVisualBox(element))
          markers.set(binding, name, paint);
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
    auto paint = StringAttr::get(&getContext(), "paint");
    getOperation()->walk([&](BindOp binding) {
      auto element = dyn_cast_or_null<ElementOp>(binding->getParentOp());
      if (!element || element.getItemKind() != ItemKind::Image ||
          binding.getName() != "source")
        return;
      markers.clear(binding, name);
      if (!binding.getInput().getDefiningOp<ImageUrlOp>() && fixedVisualBox(element))
        markers.set(binding, name, paint);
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
    for (auto name : {"xr.static_grid", "xr.static_z_order"})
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

void addScenePlanPasses(OpPassManager &passes) {
  passes.addPass(std::make_unique<SpecializeEmptyRepeats>());
  passes.addPass(std::make_unique<PrecompileStaticPaths>());
  passes.addPass(std::make_unique<PlanStaticGrid>());
  passes.addPass(std::make_unique<CacheStaticGradients>());
  passes.addPass(std::make_unique<PlanUpdateEffects>());
  passes.addPass(std::make_unique<PlanFixedTextUpdates>());
  passes.addPass(std::make_unique<PlanFixedImageUpdates>());
  passes.addPass(std::make_unique<PlanStaticZOrder>());
  passes.addPass(std::make_unique<PlanRepeatRows>());
  passes.addPass(std::make_unique<CacheStaticSubtrees>());
  passes.addPass(std::make_unique<SpecializeStaticRepeats>());
  passes.addPass(std::make_unique<ShareStaticSubtrees>());
}
} // namespace xrack::dialect
