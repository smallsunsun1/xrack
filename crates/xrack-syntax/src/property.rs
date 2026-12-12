//! Canonical, process-local IDs for intrinsic property names. User-defined
//! properties are not interned. Persist names, never the index.
use crate::builtins::{self, ItemKind};
use std::{
    collections::{BTreeSet, HashMap},
    sync::LazyLock,
};

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct PropertyId(usize);

// Only properties needed for specialized dispatch need a named constant.
// Ordinary properties get the same compact ID automatically at registration.
macro_rules! dispatch_keys {
    (public { $($key:ident => $name:literal,)* } internal { $($private:ident => $hidden:literal,)* }) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms, reason="mirrors PropertyId associated constants")]
        enum Index { $($key,)* $($private,)* }
        impl PropertyId {
            $(pub const $key: Self = Self(Index::$key as usize);)*
            $(pub const $private: Self = Self(Index::$private as usize);)*
        }
        const PUBLIC_KEYS: &[&str] = &[$($name,)*];
        const INTERNAL_KEYS: &[&str] = &[$($hidden,)*];
    };
}

dispatch_keys! {
    public {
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
        COLUMN_RANK => "__column-rank",
        CANVAS_COMMANDS => "canvas-commands",
        CANVAS_IMAGE_REQUESTS => "canvas-image-requests",
        CANVAS_REQUEST_COMMANDS => "canvas-request-commands",
        CANVAS_REQUEST_SOURCES => "canvas-request-sources",
        CLIPBOARD_TEXT => "clipboard-text",
    }
}

struct Names {
    names: Vec<&'static str>,
    ids: HashMap<&'static str, PropertyId>,
    public: Vec<PropertyId>,
}

static VOCABULARY: LazyLock<Names> = LazyLock::new(|| {
    let mut public = NAMES
        .split_ascii_whitespace()
        .chain(PUBLIC_KEYS.iter().copied())
        .collect::<BTreeSet<_>>();
    public.extend(
        builtins::CHARACTER_STATE_PROPERTIES
            .iter()
            .chain(builtins::SPRITE_FRAME_PROPERTIES)
            .chain(builtins::SOUND_SPATIAL_FIELDS)
            .map(|&(name, _)| name),
    );
    for item in ItemKind::language_items() {
        public.extend(item.declaration().properties.iter().map(|p| p.name));
    }
    let internal = INTERNAL
        .split_ascii_whitespace()
        .chain(builtins::spatial_property_names())
        .chain(builtins::MESH_LOADER_INPUTS.iter().map(|(name, _)| *name))
        .filter(|name| !public.contains(name))
        .collect::<BTreeSet<_>>();

    let mut names = Vec::new();
    let mut ids = HashMap::new();
    for &name in PUBLIC_KEYS
        .iter()
        .chain(INTERNAL_KEYS)
        .chain(&public)
        .chain(&internal)
    {
        ids.entry(name).or_insert_with(|| {
            let id = PropertyId(names.len());
            names.push(name);
            id
        });
    }
    let public = public.into_iter().map(|name| ids[name]).collect();
    Names { names, ids, public }
});

impl PropertyId {
    pub fn parse(name: &str) -> Option<Self> {
        VOCABULARY.ids.get(name).copied()
    }
    pub fn name(self) -> &'static str {
        VOCABULARY.names[self.0]
    }
    pub fn public() -> impl Iterator<Item = Self> {
        VOCABULARY.public.iter().copied()
    }
}

// Extra transport names for canvas and lowered bindings, never ordinary member candidates.
const INTERNAL: &str = "
     canvas-content-h canvas-content-w canvas-context-idle canvas-cooperative
     canvas-item-h canvas-item-w canvas-no-antialias canvas-offscreen
    canvas-offset-x canvas-offset-y canvas-paint-serial canvas-request-background
    canvas-request-content-h canvas-request-content-w canvas-request-directory canvas-request-exact-size canvas-request-font
    canvas-request-h canvas-request-id canvas-request-kind canvas-request-no-antialias canvas-request-oblique
    canvas-request-output-h canvas-request-output-w canvas-request-radius canvas-request-scale canvas-request-small-caps
     canvas-request-text canvas-request-w canvas-request-window-scale canvas-request-x
    canvas-request-y canvas-resource-directory canvas-smooth canvas-threaded canvas-tile-height
    canvas-tile-size canvas-tile-width canvas-view-h canvas-view-w canvas-viewport-h
    canvas-viewport-w column-width letter-spacing line-height
    max-length position
";

// Spelling pool for the existing rule-based controls. New declarations above
// register their property names automatically.
const NAMES: &str = "
    fill-pane target
    area-tag area-shape area-sweep-epoch monitoring monitorable collision-layer collision-mask overlap-count overlap-handles overlap-tags
    center zoom limit-min limit-max screen-center
    map-columns tiles tile-transforms tile-width tile-height
     game-enabled game-key-capture
    accent-color accept-files accept-text acceptable-input accepted-buttons accessible-description
    accessible-heading-level accessible-live accessible-name action active active-index
    active-touch-count affector-kind air-jump-speed air-jumps alignment allow-copy allow-link allow-move ambient-color
    ambient-intensity ambient-occlusion anchor-baseline anchor-bottom anchor-bottom-margin
    anchor-center-in anchor-fill anchor-gap anchor-horizontal-center anchor-left anchor-left-margin
    anchor-margin anchor-right anchor-right-margin anchor-top anchor-top-margin
    anchor-vertical-center angular-axis-lock angular-damping angular-speed animated animation animation-blend
    animation-loop animation-time animation-to animation-to-loop
    animation-to-time ao-bias ao-distance ao-dither ao-sample-rate ao-softness ao-strength asset
    application-state asynchronous at-live-edge attractor-extents attractor-fill attractor-mesh attractor-mesh-scale
    attractor-pitch attractor-point-randomize attractor-point-scale attractor-point-source
    attractor-roll attractor-samples attractor-scene-center attractor-scene-exclude
    attractor-scene-extents attractor-scene-root attractor-shape attractor-yaw audio-error
    audio-track audio-tracks auto-camera auto-complete auto-correct auto-lod auto-repeat
    auto-repeat-delay auto-repeat-interval auto-reveal-focus autoplay available-height
    available-width bake-denoise-passes bake-indirect-factor bake-mode bake-role
    baseline-offset billboard-mode bitrate blocking bloom bloom-bicubic-upscale bloom-bleed
    bloom-blend-mode bloom-hdr-max bloom-hdr-scale bloom-high-quality bloom-level-mask bloom-levels
    bloom-soft-knee bloom-strength bloom-threshold body-kind border-bottom-left-radius
    border-bottom-right-radius border-top-left-radius
    border-top-right-radius bounds bounds-movement box-offset box-size
    buffer-progress buttons cache-rendering cache-rendering-hint camera camera-bottom
    camera-clip-normal camera-clip-space camera-distance camera-fit camera-fit-margin
    camera-fov-axis camera-kind camera-left camera-lod-bias camera-orthographic-height
    camera-orthographic-zoom camera-pitch camera-reverse-depth camera-right
    camera-top camera-yaw can-copy can-cut can-go-back can-redo can-undo cancel-text cap-color
    center-of-mass-orientation center-of-mass-position
    capture-revision capture-sections capture-size capture-skybox casts-reflections casts-shadow
    cell-height cell-width center-x center-y checked clear-color
    close-on-escape close-on-outside closed col collidable collision-debug color-scheme
    color-table colorize colorize-icon colspan columns-model commands constant-fade contains-press
    content-height content-padding content-width context-menu-enabled
    controller-input copyable count cross-axis-alignment cross-axis-line-alignment
    cross-axis-self-alignment current-column current-frame current-index current-key
    current-page current-row current-sort-column current-sort-descending current-text
    current-x current-y cursor-offset cursor-shape data date debug-view debug-wireframe decal-target
    decimal-separator decimals default-font default-font-family default-font-italic
    default-font-size default-font-weight delegate-model-access density depth depth-bias
    depth-fade-distance depth-of-field depth-prepass depth-test dim direction
    directory dismiss-keyboard-on-drag display
    display-month dof-blur-radius dof-focus-distance dof-focus-range
     drag-auto-scroll drag-key drag-margin drag-select dragging drop-action drop-shadow-blur
    drop-shadow-color drop-shadow-offset-x drop-shadow-offset-y drop-shadow-spread duration
    duration-variation edge edit-on-click edit-on-double-click edit-on-key edit-on-selected-click
     edit-on-typing edit-text editable effective-scroll-bar-height
    effective-scroll-bar-width effective-texture-height effective-texture-width emission-loop
    emitter-extents emitter-fill emitter-id emitter-mesh emitter-mesh-scale
    emitter-pitch emitter-point-randomize emitter-point-scale emitter-point-source emitter-roll
    emitter-scene-center emitter-scene-exclude emitter-scene-extents emitter-scene-root
    emitter-shape emitter-yaw enabled end-angle end-size end-size-variation ended
     environment-horizon environment-intensity environment-pitch environment-roll
      environment-skybox environment-yaw error expanded export-source
    fade-in fade-in-duration fade-in-effect fade-out fade-out-duration fade-out-effect far-clip
     field-of-view file-extensions file-name fill fill-even-odd filter-field filter-text first
    first-anchor first-rotation fit fixed-month flat flex-direction flex-wrap flick-deceleration
    flick-direction flicking focus focus-on-click focus-on-tab-navigation focus-within focusable
    fog-color fog-density fog-depth-curve fog-depth-enabled fog-far fog-height-curve
    fog-height-enabled fog-height-end fog-height-start fog-near fog-noise-amount fog-noise-offset
    fog-noise-scale fog-shape fog-transmit-curve fog-transmit-enabled fog-volume-anisotropy
    fog-volume-density-samples fog-volume-samples fog-volume-scattering follow-burst-at
    filter-group filter-ignore-groups follow-current follow-emitter font font-italic forward
    fragment-shader frame-count friction frozen-columns frustum-culling full-screen full-swipe-left full-swipe-right fxaa
    fxaa-edge-threshold fxaa-min-threshold fxaa-search-steps fxaa-strength fxaa-subpixel
    global-amount global-pace global-pace-start gravity gravity-enabled gravity-scale group handle-color handle-hit-size
    handle-size handle-swipe-down handle-swipe-left handle-swipe-right handle-swipe-up has-audio
    has-focus has-hover has-selection has-video header-height hide-at-end highlight-end
    highlight-start highlighted highlighted-index horizontal-overshoot
    horizontal-scroll-bar-policy horizontal-spacing horizontal-stretch horizontal-tile-mode hover-x
    hover-y hovered icon icon-only icon-size icon-template image-fit image-rendering implementation
      imported-lights indentation indeterminate inherit-platform-velocity
     inertia-tensor informative-text initial-focus inner-angle inner-shadow-blur inner-shadow-color is-kinematic
    inner-shadow-offset-x inner-shadow-offset-y inner-shadow-spread input-capture input-mask
    input-mode input-pattern input-purpose input-type input-validity instance-count-override
     instance-depth-sorting instance-has-transparency instance-of instance-root
    instance-shadow-bounds-max instance-shadow-bounds-min instance-start-index instance-table
    instance-template instancing-lod-factor instancing-lod-max instancing-lod-min intensity
    interactive interpolation interval item-height item-width joint-kind key keyboard-capitalization
    keyboard-height keyboard-navigation keyboard-visible keyboard-width keyboard-x keyboard-y
    keys kind layer-mask layers layout-direction layout-height layout-order
    layout-ready layout-width layout-x layout-y lens-flare lens-flare-apply-dirt-texture
    lens-flare-apply-starburst-texture lens-flare-aspect-corrected lens-flare-bloom-bias
    lens-flare-bloom-scale lens-flare-blur-amount lens-flare-blur-levels lens-flare-camera-direction
    lens-flare-color-map lens-flare-dirt-map lens-flare-distortion lens-flare-ghost-count
    lens-flare-ghost-dispersal lens-flare-halo-strength lens-flare-halo-width lens-flare-rotation
    lens-flare-starburst-map lens-flare-strength lens-flare-stretch-to-aspect lens-flare-threshold
    level lifetime lifetime-variation light-elevation light-yaw lightmap lightmap-height
    lightmap-intensity lightmap-mode lightmap-size lightmap-texels-per-unit lightmap-u lightmap-uv
    lightmap-v lightmap-width linear-axis-lock linear-damping linear-fade link-color live
    lod-bias lod-camera lod-fade-distance lod-fade-width lod-max-size lod-min-distance lod-of
    lod-switch look-at look-at-point look-at-up loops-remaining lower-position lower-value
     lower-visual-position mass mass-mode material-debug
    material-variant max max-lines max-particles max-size max-slope maximized
    maximum maximum-date maximum-length maximum-time maximum-value media-title mesh mesh-asset
    mid-air-control min min-size minimized minimized-known minimum minimum-date
    minimum-length minimum-size minimum-time minimum-value modal mode
    model-blend-activation-node model-blend-activation-speed model-blend-arrival model-blend-axis
    model-blend-duration model-blend-end-node model-blend-gravity model-blend-mode
    model-blend-offset model-blend-order model-blend-orientation model-blend-origin
    model-blend-scale model-blend-seed model-blend-spin model-blend-spread model-blend-stagger
    model-blend-time model-blend-velocity motion-vector-enabled motion-vector-scale
    mouse-drag-pan-enabled mouse-selection-mode mouse-x mouse-y movable-columns movable-rows
    movement moving multi-touch multisample-count multisampling muted name-filters
    near-clip network-bandwidth no-frame node-reference normal normal-angle oit-method
     open open-side order-independent-transparency orient-to-path orientation
    orthographic-height orthographic-width outer-angle outer-radius overflow overwrite-mode padding
    padding-bottom padding-left padding-right padding-top panel-origin parallax-correction parent
    parent-key parent-node particle-align-mode particle-align-target
    particle-angular-velocity particle-angular-velocity-variation particle-blend-mode
    particle-budget particle-casts-reflections particle-casts-shadow
    particle-group particle-instances-only particle-model
    particle-model-scene particle-receives-shadow particle-rotation particle-rotation-variation
    particle-sort-mode particle-time password-character password-mask-delay password-visible
    pasteable path path-up paused pending physics-debug
    physics-debug-body pickable pivot placeholder-text placeholder-text-color
    placement playback-rate playing policy popup-open position-variation preferred-height
    preferred-width preload-ready preserve-scroll-anchor
    press-and-hold-interval pressed pressed-x pressed-y preview-text primary progress progress-color
    progressive-aa push-mass quadratic-fade radius range rate
    read-only ready rebound-duration rebounding receive-contact-reports receive-trigger-reports receives-reflections receives-shadow
    reflection-capture-texels-per-frame reflection-clip-bias
    reflection-faces-per-frame reflection-filter-passes-per-frame reflection-filter-texels-per-frame
     refresh-mode refreshing render-extension-revision render-extensions
    render-format render-mode render-overrides render-scale render-stats-revision
    renderer repeat report-hits request-revision reserve-scroll-bar-space resizable resizable-columns
    resizable-rows resize-border-width resizing restitution restore-focus return-key reversed
    revision right role root-key rotation route-path row row-count row-header-text
    row-header-width row-height rowspan running
    safe-area-bottom safe-area-left safe-area-right safe-area-top
    scale scale-easing scale-mode scene-background scene-brightness
    scene-color-capture scene-contrast scene-depth-capture scene-dithering scene-effect
    scene-effect-animate scene-effect-depth scene-effect-history-revision scene-effect-strength
      scene-exposure scene-grid scene-grid-axes scene-grid-color
    scene-grid-height scene-grid-spacing scene-hdr scene-lut scene-lut-size scene-lut-strength
    scene-model scene-saturation scene-sharpness scene-tone-map scene-vignette-color
    scene-vignette-radius scene-vignette-strength scene-white-point scope
    screen-space-global-illumination screen-space-reflections scroll-indicator second second-anchor
    second-rotation section-cap-color section-height section-normal
    section-point seed seek-end seek-start seekable segment-height selectable selected-file send-contact-reports send-trigger-reports simulation-enabled
    selected-files selected-keys selected-nodes selected-object selected-text selected-text-color
    selected-view-index selection-active selection-color selection-count selection-dragging
    selection-end-offset selection-gesture selection-hold-interval selection-start-offset
    selection-target sequence sequences shadow-bias shadow-cascade-blend
    shadow-cascades shadow-debug-cascades shadow-debug-casters shadow-debug-intersections
    shadow-debug-light-volumes shadow-debug-receivers shadow-distance shadow-filter
    shadow-freeze-camera shadow-lock-texels shadow-map-far shadow-map-precision shadow-map-size
    shadow-radius shadow-sampling shadow-split-1 shadow-split-2 shadow-split-3 shadow-split-balance
    shadow-strength shadow-world-radius shadows shape shortcut show-alpha show-color-plane
    show-seconds size size-variation skybox-blur skybox-intensity skybox-pitch
    skybox-roll skybox-yaw snap-distance snap-mode sortable
    source source-clip-height source-clip-width source-clip-x source-clip-y source-row-count
      spacing-horizontal spacing-vertical specular-aa speed spell-check
    sprite sprite-billboard sprite-duration sprite-duration-variation sprite-frame sprite-frames
    sprite-interpolate sprite-offset-x sprite-offset-y sprite-playback sprite-random-start
    ssgi-indirect-light-enabled ssgi-occlusion ssgi-radius ssgi-rays ssgi-scale
    ssgi-simulated-bounce-enabled ssgi-simulated-bounce-factor ssgi-steps ssgi-strength
    ssgi-thickness ssr-clip-depth ssr-distance ssr-roughness-cutoff ssr-scale ssr-steps ssr-strength
      time-scale
    ssr-thickness stack-index start-age start-angle start-time status step step-height
    sticky-section-headers strength stroke stroke-dash-offset stroke-dashes stroke-line-cap
    stroke-line-join stroke-miter-limit stroke-width submit-when subtitle subtitle-error
    subtitle-file subtitle-track subtitle-tracks suggestions suggestions-for supersampling
    surface-offset sweep-capped sweep-profile sweep-sides sweep-up sweep-width swiping tabs-closable
    target-orientation target-pivot target-position temporal-aa temporal-aa-mode temporal-aa-strength
     texture texture-height texture-input texture-inputs texture-mipmaps texture-only
    texture-source texture-width time time-slicing timeout title today tooltip touch-drag-delay
    touch-points track-color trail-alpha-fade trail-duration trail-end-scale trail-eol-fade
    trail-fade trail-length trail-length-delta-min trail-length-variation trail-scale-multiplier
    trail-segments trail-texcoord-mode trail-texcoord-multiplier transform transform-origin-x
    transform-origin-y transform-rotation transform-scale transform-scale-x transform-scale-y
    transition-duration trigger
    undoable unified-color-variation unique-amount unique-amount-variation unique-pace
    unique-pace-variation units-per-pixel up upper-position upper-value upper-visual-position
    use-24-hour-format velocity velocity-cone-angle velocity-mode
    velocity-speed-variation velocity-spread velocity-target velocity-target-magnitude
    velocity-target-normalized velocity-target-spread vertical-overshoot
    vertical-scroll-bar-policy vertical-spacing vertical-stretch vertical-tile-mode viewbox-height
    viewbox-width viewbox-x viewbox-y viewport-height visible-height visible-item-count
    visible-width visual-position visual-size volume wall-jump-lock-seconds wall-jump-speed wall-slide-speed week-start weekday-labels wheel-enabled
    window-active window-bounds-height window-bounds-width window-bounds-x window-bounds-y
    world-basis-x world-basis-y world-basis-z world-bounds world-orientation world-pose-ready world-position
    world-scale world-transform
";
