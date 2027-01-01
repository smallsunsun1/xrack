//! Canonical, process-local IDs for intrinsic property names. User-defined
//! properties are not interned. Persist names, never the index.
use crate::{builtins::ItemKind, item_schema::Access};
use std::{
    collections::{BTreeSet, HashMap},
    sync::LazyLock,
};

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Ord, PartialOrd)]
// This index only addresses the finite, compiled-in vocabulary. u32 also
// leaves space for the type tag next to a scene value on 64-bit targets.
pub struct PropertyId(u32);

/// Presence tracking in the layout engine. Margins alone never establish an anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutClass {
    Anchor,
    Transform,
}

// Only properties needed for specialized dispatch need a named constant.
// Ordinary properties get the same compact ID automatically at registration.
macro_rules! dispatch_keys {
    (public { $($key:ident => $name:literal $([$class:ident])?,)* } internal { $($private:ident => $hidden:literal,)* }) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms, reason="mirrors PropertyId associated constants")]
        enum Index { $($key,)* $($private,)* }
        impl PropertyId {
            pub const fn layout_class(self)->Option<LayoutClass>{
                match self{
                    $($(Self::$key=>Some(LayoutClass::$class),)?)*
                    _=>None,
                }
            }
            pub(crate) const fn index(self)->usize{self.0 as usize}
            $(pub const $key: Self = Self(Index::$key as u32);)*
            $(pub const $private: Self = Self(Index::$private as u32);)*
        }
        // AOT code refers to symbols. A process-local index must never be
        // embedded in generated Rust code or serialized into MLIR.
        const SYMBOLS: &[&str] = &[$(stringify!($key),)* $(stringify!($private),)*];
        const PUBLIC_KEYS: &[&str] = &[$($name,)*];
        const INTERNAL_KEYS: &[&str] = &[$($hidden,)*];
    };
}

dispatch_keys! {
    public {
        ANCHOR_FILL => "anchor-fill" [Anchor],
        ANCHOR_CENTER_IN => "anchor-center-in" [Anchor],
        ANCHOR_LEFT => "anchor-left" [Anchor],
        ANCHOR_RIGHT => "anchor-right" [Anchor],
        ANCHOR_TOP => "anchor-top" [Anchor],
        ANCHOR_BASELINE => "anchor-baseline" [Anchor],
        ANCHOR_BOTTOM => "anchor-bottom" [Anchor],
        ANCHOR_HORIZONTAL_CENTER => "anchor-horizontal-center" [Anchor],
        ANCHOR_VERTICAL_CENTER => "anchor-vertical-center" [Anchor],
        TRANSFORM => "transform" [Transform],
        TRANSFORM_ORIGIN_X => "transform-origin-x" [Transform],
        TRANSFORM_ORIGIN_Y => "transform-origin-y" [Transform],
        TRANSFORM_ROTATION => "transform-rotation" [Transform],
        TRANSFORM_SCALE => "transform-scale" [Transform],
        TRANSFORM_SCALE_X => "transform-scale-x" [Transform],
        TRANSFORM_SCALE_Y => "transform-scale-y" [Transform],
        CACHE_RENDERING_HINT => "cache-rendering-hint",
        TEXTURE_SOURCE => "texture-source",
        TEXTURE_INPUT => "texture-input",
        TEXTURE_INPUTS => "texture-inputs",
        SCENE_MODEL => "scene-model",
        CENTER => "center",
        ZOOM => "zoom",
        ROTATION => "rotation",
        LIMIT_MIN => "limit-min",
        LIMIT_MAX => "limit-max",
        MOUSE_DRAG_PAN_ENABLED => "mouse-drag-pan-enabled",
        FLICK_DIRECTION => "flick-direction",
        PREFERRED_WIDTH => "preferred-width",
        PREFERRED_HEIGHT => "preferred-height",
        PRESERVE_SCROLL_ANCHOR => "preserve-scroll-anchor",
        RENDER_MODE => "render-mode",
        CURRENT_FRAME => "current-frame",
        DATA => "data",
        DROP_SHADOW_BLUR => "drop-shadow-blur",
        DROP_SHADOW_COLOR => "drop-shadow-color",
        DROP_SHADOW_OFFSET_X => "drop-shadow-offset-x",
        DROP_SHADOW_OFFSET_Y => "drop-shadow-offset-y",
        DROP_SHADOW_SPREAD => "drop-shadow-spread",
        FLIP_X => "flip-x",
        FLIP_Y => "flip-y",
        FOCUSABLE => "focusable",
        FRAME_INDEX => "frame-index",
        IMPLEMENTATION => "implementation",
        INNER_SHADOW_BLUR => "inner-shadow-blur",
        INNER_SHADOW_COLOR => "inner-shadow-color",
        INNER_SHADOW_OFFSET_X => "inner-shadow-offset-x",
        INNER_SHADOW_OFFSET_Y => "inner-shadow-offset-y",
        INNER_SHADOW_SPREAD => "inner-shadow-spread",
        PROGRESS => "progress",
        REVISION => "revision",
        SELECTED_TEXT_COLOR => "selected-text-color",
        SELECTION_COLOR => "selection-color",
        TEXTURE_ONLY => "texture-only",
        ACTIVE => "active",
        ALIGNMENT => "alignment",
        AUTO_REPEAT => "auto-repeat",
        BORDER_BOTTOM_LEFT_RADIUS => "border-bottom-left-radius",
        BORDER_BOTTOM_RIGHT_RADIUS => "border-bottom-right-radius",
        BORDER_TOP_LEFT_RADIUS => "border-top-left-radius",
        BORDER_TOP_RIGHT_RADIUS => "border-top-right-radius",
        CHECKED => "checked",
        COL => "col",
        COLORIZE => "colorize",
        COLSPAN => "colspan",
        CONTENT_HEIGHT => "content-height",
        CONTENT_WIDTH => "content-width",
        CROSS_AXIS_ALIGNMENT => "cross-axis-alignment",
        CROSS_AXIS_SELF_ALIGNMENT => "cross-axis-self-alignment",
        CURRENT_INDEX => "current-index",
        CURRENT_TEXT => "current-text",
        EDITABLE => "editable",
        EDIT_TEXT => "edit-text",
        ENABLED => "enabled",
        FILL => "fill",
        FOCUS => "focus",
        FONT_ITALIC => "font-italic",
        GROUP => "group",
        HAS_FOCUS => "has-focus",
        HORIZONTAL_STRETCH => "horizontal-stretch",
        ICON => "icon",
        ICON_SIZE => "icon-size",
        IMAGE_FIT => "image-fit",
        IMAGE_RENDERING => "image-rendering",
        INTERACTIVE => "interactive",
        CURRENT_COLOR => "current-color",
        LIVE => "live",
        LAYOUT_DIRECTION => "layout-direction",
        LAYOUT_ORDER => "layout-order",
        MAXIMUM => "maximum",
        MINIMUM => "minimum",
        OPEN => "open",
        ORIENTATION => "orientation",
        OVERFLOW => "overflow",
        PADDING => "padding",
        PADDING_BOTTOM => "padding-bottom",
        PADDING_LEFT => "padding-left",
        PADDING_RIGHT => "padding-right",
        PADDING_TOP => "padding-top",
        PRESSED => "pressed",
        ROW => "row",
        ROW_HEIGHT => "row-height",
        ROWSPAN => "rowspan",
        SCALE => "scale",
        SELECTION_END_OFFSET => "selection-end-offset",
        SELECTION_START_OFFSET => "selection-start-offset",
        SOURCE => "source",
        STROKE => "stroke",
        STROKE_LINE_CAP => "stroke-line-cap",
        STROKE_LINE_JOIN => "stroke-line-join",
        STROKE_WIDTH => "stroke-width",
        TITLE => "title",
        VERTICAL_STRETCH => "vertical-stretch",
        VISIBLE_HEIGHT => "visible-height",
        VISIBLE_WIDTH => "visible-width",
        ANIMATION_LAYERS => "animation-layers",
        ANIMATION_NODE_OVERRIDES => "animation-node-overrides",
        AUTO_SORT => "auto-sort",
        BACKGROUND => "background",
        BORDER_COLOR => "border-color",
        BORDER_RADIUS => "border-radius",
        BORDER_WIDTH => "border-width",
        BOUNDS_BEHAVIOR => "bounds-behavior",
        CAMERA_PROJECTION => "camera-projection",
        CHECK_STATE => "check-state",
        CHECKABLE => "checkable",
        CLIP => "clip",
        CLOSABLE => "closable",
        COLOR => "color",
        CONTENT_X => "content-x",
        CONTENT_Y => "content-y",
        CURRENT_VALUE => "current-value",
        DELAY => "delay",
        DISABLED_DATES => "disabled-dates",
        DISABLED_WEEKDAYS => "disabled-weekdays",
        DOCUMENT_REVISION => "document-revision",
        EDIT_ON_TAB => "edit-on-tab",
        ENABLED_ROLE => "enabled-role",
        ENVIRONMENT => "environment",
        ENVIRONMENT_SETTINGS => "environment-settings",
        ENVIRONMENT_SKY => "environment-sky",
        EXCLUSIVE => "exclusive",
        FIELD => "field",
        FOG_VOLUMES => "fog-volumes",
        FONT_FAMILY => "font-family",
        FONT_SIZE => "font-size",
        FONT_WEIGHT => "font-weight",
        GAME_ACTIONS => "game-actions",
        GEOMETRY => "geometry",
        HEIGHT => "height",
        HORIZONTAL_ALIGNMENT => "horizontal-alignment",
        IMPORTED_CAMERA_OVERRIDES => "imported-camera-overrides",
        IMPORTED_LIGHT_OVERRIDES => "imported-light-overrides",
        INERTIA_MATRIX => "inertia-matrix",
        INITIAL_PAGE => "initial-page",
        INSTANCE_DATA => "instance-data",
        LIGHTS => "lights",
        LOOPS => "loops",
        LOW_PASS_CUTOFF => "low-pass-cutoff",
        MATERIAL => "material",
        MATERIAL_SLOTS => "material-slots",
        MAX_HEIGHT => "max-height",
        MAX_WIDTH => "max-width",
        MIN_HEIGHT => "min-height",
        MIN_WIDTH => "min-width",
        MODEL => "model",
        MORPH_WEIGHTS => "morph-weights",
        MULTI_SELECT => "multi-select",
        OPACITY => "opacity",
        PARTICLE_AFFECTORS => "particle-affectors",
        PARTICLE_EMITTERS => "particle-emitters",
        PARTICLE_INSTANCE_MODELS => "particle-instance-models",
        PATH_POINTS => "path-points",
        PERSISTENT_SELECTION => "persistent-selection",
        PHYSICS_MATERIAL => "physics-material",
        PHYSICS_WORLD => "physics-world",
        PRELOAD_MESHES => "preload-meshes",
        PRELOAD_MODEL => "preload-model",
        PRELOAD_TEXTURES => "preload-textures",
        PULL_TO_REFRESH => "pull-to-refresh",
        RANDOM_INSTANCES => "random-instances",
        REFLECTION_PROBES => "reflection-probes",
        RENDER_MODELS => "render-models",
        REORDERABLE => "reorderable",
        ROW_HEADER_FIELD => "row-header-field",
        ROW_HEIGHT_FIELD => "row-height-field",
        ROW_KEY_FIELD => "row-key-field",
        ROW_VISIBLE_FIELD => "row-visible-field",
        SCENE_CAPTURES => "scene-captures",
        SCENE_EFFECT_UNIFORMS => "scene-effect-uniforms",
        SCENE_EFFECTS => "scene-effects",
        SCISSOR_RECT => "scissor-rect",
        SECTION_FIELD => "section-field",
        SECTION_PLANES => "section-planes",
        SHADER_UNIFORMS => "shader-uniforms",
        SKIN_JOINTS => "skin-joints",
        SKYBOX_SKY => "skybox-sky",
        SKYBOX_SOURCE => "skybox-source",
        SKYBOX_TEXTURE => "skybox-texture",
        SOURCE_URL => "source-url",
        SPACING => "spacing",
        SPATIAL => "spatial",
        STEP_SIZE => "step-size",
        TEXT => "text",
        STYLED_CONTENT => "styled-content",
        INPUT_TYPE => "input-type",
        TEXT_ROLE => "text-role",
        TRISTATE => "tristate",
        TYPEAHEAD_ENABLED => "typeahead-enabled",
        TYPEAHEAD_FIELD => "typeahead-field",
        VALUE => "value",
        VALUE_ROLE => "value-role",
        VERTICAL_ALIGNMENT => "vertical-alignment",
        VISIBLE => "visible",
        WIDTH => "width",
        WRAP => "wrap",
        X => "x",
        Y => "y",
        Z => "z",
    }
    internal {
        PICKER_VIEWPORT => "__picker-viewport",
        TREE_HAS_CHILDREN => "tree-has-children",
        SATURATION => "saturation",
        BRIGHTNESS => "brightness",
        COLUMN_RANK => "__column-rank",
        FONT_PICKER_FIELD => "__font-picker-field",
        CANVAS_LAYOUT => "__canvas-layout",
        CANVAS_CONTENT => "__canvas-content",
        SAFE_AREA_LEFT => "__safe-area-left",
        SAFE_AREA_TOP => "__safe-area-top",
        SAFE_AREA_RIGHT => "__safe-area-right",
        SAFE_AREA_BOTTOM => "__safe-area-bottom",
        CANVAS_COMMANDS => "canvas-commands",
        CANVAS_IMAGE_REQUESTS => "canvas-image-requests",
        CANVAS_REQUEST_COMMANDS => "canvas-request-commands",
        CANVAS_REQUEST_SOURCES => "canvas-request-sources",
        CLIPBOARD_TEXT => "clipboard-text",
        COLUMN_WIDTH => "column-width",
        LETTER_SPACING => "letter-spacing",
        LINE_HEIGHT => "line-height",
        MAX_LENGTH => "max-length",
        MAX_LINES => "max-lines",
    }
}

struct Names {
    names: Vec<&'static str>,
    ids: HashMap<&'static str, PropertyId>,
    public: Vec<PropertyId>,
}

static VOCABULARY: LazyLock<Names> = LazyLock::new(|| {
    let mut public = BTreeSet::new();
    let mut internal = BTreeSet::new();
    for decl in ItemKind::language_items().flat_map(|item| item.declaration().properties()) {
        if decl.access == Access::Internal {
            internal.insert(decl.name);
        } else {
            public.insert(decl.name);
        }
    }
    let mut names = Vec::new();
    let mut ids = HashMap::new();
    for &name in PUBLIC_KEYS
        .iter()
        .chain(INTERNAL_KEYS)
        .chain(&public)
        .chain(&internal)
    {
        ids.entry(name).or_insert_with(|| {
            let id = PropertyId(names.len() as u32);
            names.push(name);
            id
        });
    }
    let public = public.into_iter().map(|name| ids[name]).collect();
    Names { names, ids, public }
});

impl PropertyId {
    /// Undeclared fields and custom properties get no layout reuse guarantee.
    pub fn effect(self, kind: ItemKind) -> crate::item_schema::PropertyEffect {
        kind.declaration()
            .property_by_id(self)
            .map_or_else(Default::default, |decl| decl.effect(kind))
    }
    /// A negative membership test for sparse fields. Matching bits must
    /// still be checked against the full, process-local identity.
    #[doc(hidden)]
    #[inline]
    pub const fn presence_bit(self) -> u32 {
        1u32.rotate_left(self.0)
    }
    pub fn parse(name: &str) -> Option<Self> {
        VOCABULARY.ids.get(name).copied()
    }
    #[inline]
    pub fn symbol(self) -> Option<&'static str> {
        SYMBOLS.get(self.index()).copied()
    }
    pub fn name(self) -> &'static str {
        VOCABULARY.names[self.index()]
    }
    pub fn public() -> impl Iterator<Item = Self> {
        VOCABULARY.public.iter().copied()
    }
}
