/// Candidate spellings shared by the editor and the generated reference.
/// Per-control types and binding access come from `semantic::builtin_property_info`.
pub fn builtin_property_names() -> impl Iterator<Item = &'static str> {
    NAMES.split_ascii_whitespace().chain(
        xrack_syntax::builtins::CHARACTER_STATE_PROPERTIES
            .iter()
            .chain(xrack_syntax::builtins::SPRITE_FRAME_PROPERTIES)
            .chain(xrack_syntax::builtins::SOUND_SPATIAL_FIELDS)
            .map(|&(name, _)| name),
    )
}

const NAMES: &str = "
    area-tag area-shape area-sweep-epoch monitoring monitorable collision-layer collision-mask overlap-count overlap-handles overlap-tags
    center zoom limit-min limit-max screen-center
    map-columns tiles tile-transforms tile-width tile-height
    game-actions game-enabled game-key-capture
    accent-color accept-files accept-text acceptable-input accepted-buttons accessible-description
    accessible-heading-level accessible-live accessible-name action active active-index
    active-touch-count affector-kind air-jump-speed air-jumps alignment allow-copy allow-link allow-move ambient-color
    ambient-intensity ambient-occlusion anchor-baseline anchor-bottom anchor-bottom-margin
    anchor-center-in anchor-fill anchor-gap anchor-horizontal-center anchor-left anchor-left-margin
    anchor-margin anchor-right anchor-right-margin anchor-top anchor-top-margin
    anchor-vertical-center angular-axis-lock angular-damping angular-speed animated animation animation-blend animation-layers
    animation-loop animation-node-overrides animation-time animation-to animation-to-loop
    animation-to-time ao-bias ao-distance ao-dither ao-sample-rate ao-softness ao-strength asset
    application-state asynchronous at-live-edge attractor-extents attractor-fill attractor-mesh attractor-mesh-scale
    attractor-pitch attractor-point-randomize attractor-point-scale attractor-point-source
    attractor-roll attractor-samples attractor-scene-center attractor-scene-exclude
    attractor-scene-extents attractor-scene-root attractor-shape attractor-yaw audio-error
    audio-track audio-tracks auto-camera auto-complete auto-correct auto-lod auto-repeat
    auto-repeat-delay auto-repeat-interval auto-reveal-focus auto-sort autoplay available-height
    available-width background bake-denoise-passes bake-indirect-factor bake-mode bake-role
    baseline-offset billboard-mode bitrate blocking bloom bloom-bicubic-upscale bloom-bleed
    bloom-blend-mode bloom-hdr-max bloom-hdr-scale bloom-high-quality bloom-level-mask bloom-levels
    bloom-soft-knee bloom-strength bloom-threshold body-kind border-bottom-left-radius
    border-bottom-right-radius border-color border-radius border-top-left-radius
    border-top-right-radius border-width bounds bounds-behavior bounds-movement box-offset box-size
    buffer-progress buttons cache-rendering cache-rendering-hint camera camera-bottom
    camera-clip-normal camera-clip-space camera-distance camera-fit camera-fit-margin
    camera-fov-axis camera-kind camera-left camera-lod-bias camera-orthographic-height
    camera-orthographic-zoom camera-pitch camera-projection camera-reverse-depth camera-right
    camera-top camera-yaw can-copy can-cut can-go-back can-redo can-undo cancel-text cap-color
    center-of-mass-orientation center-of-mass-position
    capture-revision capture-sections capture-size capture-skybox casts-reflections casts-shadow
    cell-height cell-width center-x center-y check-state checkable checked clear-color clip closable
    close-on-escape close-on-outside closed col collidable collision-debug color color-scheme
    color-table colorize colorize-icon colspan columns-model commands constant-fade contains-press
    content-height content-padding content-width content-x content-y context-menu-enabled
    controller-input copyable count cross-axis-alignment cross-axis-line-alignment
    cross-axis-self-alignment current-color current-column current-frame current-index current-key
    current-page current-row current-sort-column current-sort-descending current-text current-value
    current-x current-y cursor-offset cursor-shape data date debug-view debug-wireframe decal-target
    decimal-separator decimals default-font default-font-family default-font-italic
    default-font-size default-font-weight delay delegate-model-access density depth depth-bias
    depth-fade-distance depth-of-field depth-prepass depth-test dim direction
    directory disabled-dates disabled-weekdays dismiss-keyboard-on-drag display
    display-month dof-blur-radius dof-focus-distance dof-focus-range
    dot-size drag-auto-scroll drag-key drag-margin drag-select dragging drop-action drop-shadow-blur
    drop-shadow-color drop-shadow-offset-x drop-shadow-offset-y drop-shadow-spread duration
    duration-variation edge edit-on-click edit-on-double-click edit-on-key edit-on-selected-click
    edit-on-tab edit-on-typing edit-text editable effective-scroll-bar-height
    effective-scroll-bar-width effective-texture-height effective-texture-width emission-loop
    emitter-extents emitter-fill emitter-id emitter-mesh emitter-mesh-scale
    emitter-pitch emitter-point-randomize emitter-point-scale emitter-point-source emitter-roll
    emitter-scene-center emitter-scene-exclude emitter-scene-extents emitter-scene-root
    emitter-shape emitter-yaw enabled enabled-role end-angle end-size end-size-variation ended
    environment environment-horizon environment-intensity environment-pitch environment-roll
    environment-settings environment-sky environment-skybox environment-yaw error exclusive expanded export-source
    fade-in fade-in-duration fade-in-effect fade-out fade-out-duration fade-out-effect far-clip
    field field-of-view file-extensions file-name fill fill-even-odd filter-field filter-text first
    first-anchor first-rotation fit fixed-month flat flex-direction flex-wrap flick-deceleration
    flick-direction flicking focus focus-on-click focus-on-tab-navigation focus-within focusable
    fog-color fog-density fog-depth-curve fog-depth-enabled fog-far fog-height-curve
    fog-height-enabled fog-height-end fog-height-start fog-near fog-noise-amount fog-noise-offset
    fog-noise-scale fog-shape fog-transmit-curve fog-transmit-enabled fog-volume-anisotropy
    fog-volume-density-samples fog-volume-samples fog-volume-scattering fog-volumes follow-burst-at
    filter-group filter-ignore-groups follow-current follow-emitter font font-family font-italic font-size font-weight forward
    fragment-shader frame-count friction frozen-columns frustum-culling full-screen full-swipe-left full-swipe-right fxaa
    fxaa-edge-threshold fxaa-min-threshold fxaa-search-steps fxaa-strength fxaa-subpixel geometry
    global-amount global-pace global-pace-start gravity gravity-enabled gravity-scale group handle-color handle-hit-size
    handle-size handle-swipe-down handle-swipe-left handle-swipe-right handle-swipe-up has-audio
    has-focus has-hover has-selection has-video header-height height hide-at-end highlight-end
    highlight-start highlighted highlighted-index horizontal-alignment horizontal-overshoot
    horizontal-scroll-bar-policy horizontal-spacing horizontal-stretch horizontal-tile-mode hover-x
    hover-y hovered icon icon-only icon-size icon-template image-fit image-rendering implementation
    imported-camera-overrides imported-light-overrides imported-lights indentation indeterminate inherit-platform-velocity
    inertia-matrix inertia-tensor informative-text initial-focus initial-page inner-angle inner-shadow-blur inner-shadow-color is-kinematic
    inner-shadow-offset-x inner-shadow-offset-y inner-shadow-spread input-capture input-mask
    input-mode input-pattern input-purpose input-type input-validity instance-count-override
    instance-data instance-depth-sorting instance-has-transparency instance-of instance-root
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
    lightmap-v lightmap-width lights linear-axis-lock linear-damping linear-fade link-color live
    lod-bias lod-camera lod-fade-distance lod-fade-width lod-max-size lod-min-distance lod-of
    lod-switch look-at look-at-point look-at-up loops loops-remaining lower-position lower-value
    low-pass-cutoff lower-visual-position mass mass-mode material material-debug material-slots
    material-variant max max-height max-lines max-particles max-size max-slope max-width maximized
    maximum maximum-date maximum-length maximum-time maximum-value media-title mesh mesh-asset
    mid-air-control min min-height min-size min-width minimized minimized-known minimum minimum-date
    minimum-length minimum-size minimum-time minimum-value modal mode model
    model-blend-activation-node model-blend-activation-speed model-blend-arrival model-blend-axis
    model-blend-duration model-blend-end-node model-blend-gravity model-blend-mode
    model-blend-offset model-blend-order model-blend-orientation model-blend-origin
    model-blend-scale model-blend-seed model-blend-spin model-blend-spread model-blend-stagger
    model-blend-time model-blend-velocity morph-weights motion-vector-enabled motion-vector-scale
    mouse-drag-pan-enabled mouse-selection-mode mouse-x mouse-y movable-columns movable-rows
    movement moving multi-select multi-touch multisample-count multisampling muted name-filters
    near-clip network-bandwidth no-frame node-reference normal normal-angle oit-method
    opacity open open-side order-independent-transparency orient-to-path orientation
    orthographic-height orthographic-width outer-angle outer-radius overflow overwrite-mode padding
    padding-bottom padding-left padding-right padding-top panel-origin parallax-correction parent
    parent-key parent-node particle-affectors particle-align-mode particle-align-target
    particle-angular-velocity particle-angular-velocity-variation particle-blend-mode
    particle-budget particle-casts-reflections particle-casts-shadow particle-emitters
    particle-group particle-instance-models particle-instances-only particle-model
    particle-model-scene particle-receives-shadow particle-rotation particle-rotation-variation
    particle-sort-mode particle-time password-character password-mask-delay password-visible
    pasteable path path-points path-up paused pending persistent-selection physics-debug
    physics-debug-body physics-material physics-world pickable pivot placeholder-text placeholder-text-color
    placement playback-rate playing policy popup-open position-variation preferred-height
    preferred-width preload-meshes preload-model preload-ready preload-textures preserve-scroll-anchor
    press-and-hold-interval pressed pressed-x pressed-y preview-text primary progress progress-color
    progressive-aa pull-to-refresh push-mass quadratic-fade radius random-instances range rate
    read-only ready rebound-duration rebounding receive-contact-reports receive-trigger-reports receives-reflections receives-shadow
    reflection-capture-texels-per-frame reflection-clip-bias
    reflection-faces-per-frame reflection-filter-passes-per-frame reflection-filter-texels-per-frame
    reflection-probes refresh-mode refreshing render-extension-revision render-extensions
    render-format render-mode render-models render-overrides render-scale render-stats-revision
    renderer reorderable repeat report-hits request-revision reserve-scroll-bar-space resizable resizable-columns
    resizable-rows resize-border-width resizing restitution restore-focus return-key reversed
    revision right role root-key rotation route-path row row-count row-header-field row-header-text
    row-header-width row-height row-height-field row-key-field row-visible-field rowspan running
    safe-area-bottom safe-area-left safe-area-right safe-area-top
    scale scale-easing scale-mode scene-background scene-brightness scene-captures
    scene-color-capture scene-contrast scene-depth-capture scene-dithering scene-effect
    scene-effect-animate scene-effect-depth scene-effect-history-revision scene-effect-strength
    scene-effect-uniforms scene-effects scene-exposure scene-grid scene-grid-axes scene-grid-color
    scene-grid-height scene-grid-spacing scene-hdr scene-lut scene-lut-size scene-lut-strength
    scene-model scene-saturation scene-sharpness scene-tone-map scene-vignette-color
    scene-vignette-radius scene-vignette-strength scene-white-point scissor-rect scope
    screen-space-global-illumination screen-space-reflections scroll-indicator second second-anchor
    second-rotation section-cap-color section-field section-height section-normal section-planes
    section-point seed seek-end seek-start seekable segment-height selectable selected-file send-contact-reports send-trigger-reports simulation-enabled
    selected-files selected-keys selected-nodes selected-object selected-text selected-text-color
    selected-view-index selection-active selection-color selection-count selection-dragging
    selection-end-offset selection-gesture selection-hold-interval selection-start-offset
    selection-target sequence sequences shader-uniforms shadow-bias shadow-cascade-blend
    shadow-cascades shadow-debug-cascades shadow-debug-casters shadow-debug-intersections
    shadow-debug-light-volumes shadow-debug-receivers shadow-distance shadow-filter
    shadow-freeze-camera shadow-lock-texels shadow-map-far shadow-map-precision shadow-map-size
    shadow-radius shadow-sampling shadow-split-1 shadow-split-2 shadow-split-3 shadow-split-balance
    shadow-strength shadow-world-radius shadows shape shortcut show-alpha show-color-plane
    show-seconds size size-variation skin-joints skybox-blur skybox-intensity skybox-pitch
    skybox-roll skybox-sky skybox-source skybox-texture skybox-yaw snap-distance snap-mode sortable
    source source-clip-height source-clip-width source-clip-x source-clip-y source-row-count
    source-url spacing spacing-horizontal spacing-vertical spatial specular-aa speed spell-check
    sprite sprite-billboard sprite-duration sprite-duration-variation sprite-frame sprite-frames
    sprite-interpolate sprite-offset-x sprite-offset-y sprite-playback sprite-random-start
    ssgi-indirect-light-enabled ssgi-occlusion ssgi-radius ssgi-rays ssgi-scale
    ssgi-simulated-bounce-enabled ssgi-simulated-bounce-factor ssgi-steps ssgi-strength
    ssgi-thickness ssr-clip-depth ssr-distance ssr-roughness-cutoff ssr-scale ssr-steps ssr-strength
    steps-per-second max-steps-per-frame time-scale initial-tick tick
    ssr-thickness stack-index start-age start-angle start-time status step step-height step-size
    sticky-section-headers strength stroke stroke-dash-offset stroke-dashes stroke-line-cap
    stroke-line-join stroke-miter-limit stroke-width submit-when subtitle subtitle-error
    subtitle-file subtitle-track subtitle-tracks suggestions suggestions-for supersampling
    surface-offset sweep-capped sweep-profile sweep-sides sweep-up sweep-width swiping tabs-closable
    target-orientation target-pivot target-position temporal-aa temporal-aa-mode temporal-aa-strength text
    text-role texture texture-height texture-input texture-inputs texture-mipmaps texture-only
    texture-source texture-width time time-slicing timeout title today tooltip touch-drag-delay
    touch-points track-color trail-alpha-fade trail-duration trail-end-scale trail-eol-fade
    trail-fade trail-length trail-length-delta-min trail-length-variation trail-scale-multiplier
    trail-segments trail-texcoord-mode trail-texcoord-multiplier transform transform-origin-x
    transform-origin-y transform-rotation transform-scale transform-scale-x transform-scale-y
    transition-duration trigger triggered-on-start tristate typeahead-enabled typeahead-field
    undoable unified-color-variation unique-amount unique-amount-variation unique-pace
    unique-pace-variation units-per-pixel up upper-position upper-value upper-visual-position
    use-24-hour-format value value-role velocity velocity-cone-angle velocity-mode
    velocity-speed-variation velocity-spread velocity-target velocity-target-magnitude
    velocity-target-normalized velocity-target-spread vertical-alignment vertical-overshoot
    vertical-scroll-bar-policy vertical-spacing vertical-stretch vertical-tile-mode viewbox-height
    viewbox-width viewbox-x viewbox-y viewport-height visible visible-height visible-item-count
    visible-width visual-position visual-size volume wall-jump-lock-seconds wall-jump-speed wall-slide-speed week-start weekday-labels wheel-enabled width
    window-active window-bounds-height window-bounds-width window-bounds-x window-bounds-y
    world-basis-x world-basis-y world-basis-z world-bounds world-orientation world-pose-ready world-position
    world-scale world-transform wrap x y z
";
#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::builtin_property_info;
    use std::collections::BTreeSet;
    use xrack_syntax::builtins::ItemKind;

    #[test]
    fn catalog_covers_the_compilers_builtin_property_spellings() {
        // Include every module so moving a property to a new file preserves coverage.
        let directory =
            std::env::var_os("XRACK_SEMANTIC_DIR").unwrap_or_else(|| "src/semantic".into());
        let mut source = String::from(include_str!("semantic.rs"));
        source.push_str(include_str!("../../xrack-syntax/src/builtins.rs"));
        let mut directories = vec![std::path::PathBuf::from(directory)];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    directories.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    source.push('\n');
                    source.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let candidates: BTreeSet<_> = source
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .filter(|name| name.starts_with(|c: char| c.is_ascii_lowercase()))
            .collect();
        let expected: BTreeSet<_> = candidates
            .into_iter()
            .filter(|name| {
                ItemKind::BUILTINS
                    .iter()
                    .chain(&[
                        ItemKind::ItemDelegate,
                        ItemKind::CheckDelegate,
                        ItemKind::RadioDelegate,
                        ItemKind::SwitchDelegate,
                    ])
                    .any(|kind| builtin_property_info(kind.name(), name).is_some())
            })
            .collect();
        let catalog: BTreeSet<_> = builtin_property_names().collect();
        let missing: Vec<_> = expected.difference(&catalog).copied().collect();
        let obsolete: Vec<_> = catalog.difference(&expected).copied().collect();
        assert!(
            missing.is_empty() && obsolete.is_empty(),
            "missing: {}; obsolete: {}",
            missing.join(" "),
            obsolete.join(" "),
        );
    }
}
