pub(crate) use xrack_parser::builtins::{
    BuiltinSignature as BuiltinFunction, POSITION_CHILD_METHOD, VIEWPORT_MOVE_METHODS,
    camera_2d_methods, camera_viewport_methods, media_methods, navigation_move_methods,
    scene_view_methods, scroll_bar_methods, spatial_pose_methods, text_editor_methods,
};

pub(crate) fn viewport_move_methods(kind: &str) -> &'static [BuiltinFunction] {
    if xrack_ir::semantic::viewport_kind(kind) {
        VIEWPORT_MOVE_METHODS
    } else {
        &[]
    }
}

pub(crate) fn window_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_ir::semantic::is_window(kind) {
        return &[];
    }
    const fn command(name: &'static str, documentation: &'static str) -> BuiltinFunction {
        BuiltinFunction {
            name,
            parameters: &[],
            result: None,
            documentation,
        }
    }
    const METHODS: &[BuiltinFunction] = &[
        command(
            "scroll-to-top",
            "Returns the main vertical viewport of the active page or dialog to the top after layout. Other pages keep their positions.",
        ),
        command(
            "minimize",
            "Asks the window manager to minimize this window.",
        ),
        command(
            "maximize",
            "Asks the window manager to maximize this window.",
        ),
        command(
            "restore",
            "Restores this window to its normal presentation.",
        ),
        command("toggle-maximized", "Toggles maximization of this window."),
        command("toggle-full-screen", "Toggles full-screen presentation."),
        BuiltinFunction {
            name: "set-full-screen",
            parameters: &["enabled: bool"],
            result: None,
            documentation: "Requests or exits full-screen presentation.",
        },
    ];
    METHODS
}

pub(crate) fn stack_methods(kind: &str) -> &'static [BuiltinFunction] {
    if kind != "StackView" {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "push",
            parameters: &["page: string"],
            result: None,
            documentation: "Opens a named StackPage above the current page.",
        },
        BuiltinFunction {
            name: "pop",
            parameters: &[],
            result: None,
            documentation: "Returns to the previous page if one is available.",
        },
        BuiltinFunction {
            name: "replace",
            parameters: &["page: string"],
            result: None,
            documentation: "Replaces the current page and keeps its predecessors.",
        },
        BuiltinFunction {
            name: "pop-to",
            parameters: &["page: string"],
            result: None,
            documentation: "Returns to a page already in the stack, removing the pages above it.",
        },
        BuiltinFunction {
            name: "reset",
            parameters: &["page: string"],
            result: None,
            documentation: "Makes the named page the only page in the stack.",
        },
        BuiltinFunction {
            name: "push-pages",
            parameters: &["path: [string]"],
            result: None,
            documentation: "Appends a nonempty sequence of page IDs in one navigation.",
        },
        BuiltinFunction {
            name: "reset-to",
            parameters: &["path: [string]"],
            result: None,
            documentation: "Restores a route-path snapshot, ordered from the first page to the active page.",
        },
    ]
}

pub(crate) fn child_position_methods(kind: &str) -> &'static [BuiltinFunction] {
    if xrack_ir::semantic::content_viewport(kind) {
        &[POSITION_CHILD_METHOD]
    } else {
        &[]
    }
}

// Enumerate candidate spellings. The compiler decides whether each is available in context.
pub(crate) const ELEMENTS: &str = "DynamicContainer Action ActionGroup AnimatedImage Sprite2D TileMap2D Area2D ApplicationWindow MediaPlayer BusyIndicator Button ButtonGroup Calendar CheckBox CheckDelegate ColorPickerPopup CustomRender CustomItem SceneView3D Node3D Model3D Camera2D Camera3D Item2D Light3D ReflectionProbe3D RigidBody3D CollisionShape3D PhysicsJoint3D CharacterController3D Trigger3D FogVolume3D SectionPlane3D Path3D PathFollower3D Decal3D PlanarReflection3D ParticleSystem3D ParticleEmitter3D ParticleAffector3D MeshLoader3D Loader3D Repeater3D ComboBox ComboContent ComboIndicator ComboOption ComboPopup ContextMenuArea DatePickerPopup DelayButton Dial Dialog ControlFrame Pane EmptyState
    ButtonContent SliderHandle RangeLowerHandle RangeUpperHandle ToggleIndicator SwitchThumb SpinUpIndicator SpinDownIndicator DayCell DayOfWeekRow DialogButton DialogButtonBox DoubleSpinBox DragArea Drawer DropArea Expander FileDialog FontPickerPopup Flickable FlexboxLayout FlowLayout FocusScope GridLayout GridView GroupBox HorizontalBox HorizontalLayout Image Label LineEdit
    HoverHandler ItemDelegate ListView Loader Menu MenuBar MenuItem MenuSeparator MessageDialog MonthGrid Page PageFooter PageHeader PageIndicator Path PathView PathViewOption PopupWindow ProgressFill ProgressIndicator ProgressTrack RadioButton RadioDelegate
    RadioGroup RangeSlider Rectangle RoundButton Row ScaleRotateGestureHandler ScrollBar ScrollIndicator ScrollTrack ScrollThumb ScrollView SearchField SecondaryWindow SectionHeader SelectionStartHandle SelectionEndHandle Shortcut Slider SpinBox Spinner SplitView StackItem StackLayout StackPage StackView
    StyledText StandardButton StandardListView StandardTableView SwipeContent SwipeDelegate SwipeGestureHandler SwipeLeft SwipePage SwipeRight SwipeView Switch SwitchDelegate Tab TabBar TabButton TabWidget TableCell TableColumn TableRow TableView Text TextArea
    SystemTrayIcon TextEdit TextInput TimePicker TimePickerPopup Timer FrameAnimation GameClock ToolBar ToolButton ToolSeparator Tooltip TouchArea TreeCell TreeDisclosure TreeRow TreeView VerticalBox
    Tumbler TumblerOption VerticalLayout WeekNumberColumn WheelHandler Window WindowMoveArea";

pub(crate) const EVENTS: &str = "trigger-entered trigger-exited contact-entered contact-exited body-contact entered-trigger-body exited-trigger-body shape-hit area-entered area-exited area-crossed object-added object-removed step mounted loaded accepted activated activated-ambiguously applied canceled cancelled capture-key-pressed capture-key-released changed check-state-changed clicked close-requested gamepad-changed closed collapsed deactivated wheel pointer-event hit-test
    column-moved current-cell-changed current-row-changed discarded drag-finished drag-started dropped edited editing-finished entered exited expanded failed files-dropped files-entered files-failed finished focus-changed-event focus-gained focus-lost focus-within-changed help-requested key-pressed key-released leave-requested link-activated month-changed opened position-changed pressed rejected released refresh-requested removed reset resized row-moved search-triggered selected selection-changed
    application-state-changed double-clicked ended exported flicked full-swiped moved press-and-hold scroll-event scrolled sort-ascending sort-descending started swiped tab-close-requested tab-moved tab-reselected page-moved toggled triggered updated value-selected expanded-changed";

pub(crate) use xrack_ir::builtin_properties::builtin_property_names as property_names;

pub(crate) const TYPES: &str = "int float bool string styled-text length point2d point3d vector2d vector3d quaternion3d rotationtrack3d hit3d [hit3d] instance3d instancetable3d texturedata2d texturedata3d meshasset3d meshnode3d meshmaterial3d bounds3d bounds2d viewray3d projectedpoint3d surfaceanchor3d walkresult3d physicsworld3d scenemodel3d physicscontact3d [physicscontact3d] physicshit3d [physicshit3d] transform2d transform3d percent color brush image [string] WheelEvent CursorShape PointerEvent PointerEventKind PointerButton PointerButtons TouchPoint TouchPoints [TouchPoint]
    ImageFit ImageTileMode ImageHorizontalAlignment ImageVerticalAlignment ImageRendering ButtonDisplay LayoutAlignment CrossAxisAlignment Orientation FlickDirection FlickBoundsBehavior FlickBoundsMovement LayoutDirection FlexboxLayoutDirection FlexboxLayoutWrap DialInputMode ScrollBarPolicy ScrollSnapMode ScrollAlignment TextWrap MouseSelectionMode InputValidity TextHorizontalAlignment TextVerticalAlignment TextOverflow InputType InputPurpose KeyboardCapitalization ReturnKey AccessibleLive
    ApplicationState CheckState ColorScheme SceneToneMap Date DialogRole DragAction DrawerEdge EventResult FocusReason Font KeyEvent KeyModifiers FileDialogMode LogLevel MessageButtons MessageLevel PopupPlacement SelectionTarget SelectionGesture StandardButtonKind SwipeSide Time";

pub(crate) fn builtin_function(name: &str) -> Option<&'static BuiltinFunction> {
    FUNCTIONS.iter().find(|function| function.name == name)
}

pub(crate) const FUNCTIONS: &[BuiltinFunction] = &[
    BuiltinFunction {
        name: "@tr",
        parameters: &["id: string literal", "named arguments..."],
        result: Some("string"),
        documentation: "Looks up a Fluent message in the current locale. Supply arguments as `name: value`.",
    },
    BuiltinFunction {
        name: "@image-url",
        parameters: &["path: string literal", "nine-slice(...) (optional)"],
        result: Some("image"),
        documentation: "Loads an image relative to the source file. An optional `nine-slice(...)` argument defines the image's slice margins.",
    },
    BuiltinFunction {
        name: "@mesh-url",
        parameters: &[
            "path: string literal",
            "auto-lod (optional)",
            "lightmap-uv (optional)",
        ],
        result: Some("string"),
        documentation: "Loads glTF with materials and animations, imports a Wavefront OBJ with MTL materials, or builds terrain from an 8-bit or 16-bit grayscale PNG. Paths are relative to the source file. Returns a SceneView3D mesh key. The auto-lod option generates simpler variants within a mesh error budget, including sampled skinning and morph positions. The lightmap-uv option unwraps static geometry into an independent UV channel before optional LOD generation.",
    },
    BuiltinFunction {
        name: "@texture-url",
        parameters: &["path: string literal", "generate-mipmaps (optional)"],
        result: Some("string"),
        documentation: "Prepares a PNG, JPEG, still WebP, or 2D KTX2 with GPU blocks or Basis Universal for a 3D material or post-effect input. KTX/KTX2 cubemaps can be used in shader inputs, as a reflection probe texture, or in SceneView3D.skybox-texture. Use generate-mipmaps to build linear-light mip levels for a cubemap with only a base level. Existing authored mips are retained. The path is relative to the source file. A cubemap can also use a %p face pattern or six paths separated by semicolons in +X, -X, +Y, -Y, +Z, -Z order. Materials and effects can share the uploaded texture.",
    },
    BuiltinFunction {
        name: "@shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates an XRack WGSL post-effect relative to the source file for SceneView3D.scene-effect or a pass in scene-effects. Define scene_effect(uv: vec2<f32>) -> vec4<f32> for a fullscreen pass, or define scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex and scene_effect(vertex: XrEffectVertex) for custom positions and interpolated fields. Built-in helpers expose color, named buffers, depth, texture sizes and parameters. scene_effect_frame(), scene_effect_time(), and scene_effect_delta_time() read the viewport effect clock. Set scene-effect-animate for continuous frames. Declare struct EffectUniforms and call effect_uniforms() to read the record bound to SceneView3D.scene-effect-uniforms or a pass's uniforms field. scene_buffer_color_lod(index, uv, lod) samples a 2D mip level. scene_buffer_cubemap_lod(index, direction, lod) samples a KTX cubemap in a 3D direction. scene_buffer_volume(index, uvw) samples a TextureData3D buffer in normalized coordinates. scene_buffer_color_grad(index, uv, dx, dy) selects the level from UV gradients and supports max-anisotropy from the buffer record. scene_uv_dx() and scene_uv_dy() provide the fullscreen gradients. A capture buffer can read a named scene-captures target with attachment color, depth, normal-roughness, base-color-metalness or emissive-occlusion. Use scene_surface(uv) for the viewport surface and scene_buffer_world_position(index, uv) for a named depth attachment and its capture camera. scene_has_camera(), scene_view_matrix(), scene_projection_matrix(), and scene_inverse_projection_matrix() expose the active viewport or capture camera to the shader.",
    },
    BuiltinFunction {
        name: "@material-shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates a WGSL material shader relative to the source file. Use the returned key in a model material or a scene-captures override-material. For a scene capture or subpass in augment mode, define scene_capture_augment(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> in a separate WGSL file. capture_augment_parameters() reads the capture record's augment-parameters vector. Declare CaptureAugmentUniforms in WGSL and use capture_augment_uniforms() to read the capture or subpass augment-uniforms record by name. capture_augment_texture(index, uv), capture_augment_texture_lod(index, uv, lod) and capture_augment_texture_world_position(index, uv) read its augment-textures. Material inputs can use material_texture_lod(index, uv, lod) for 2D textures and material_cubemap_lod(index, direction, lod) for KTX cubemaps. Use material_volume(index, uvw) for TextureData3D. The material_texture_grad and capture_augment_texture_grad helpers accept explicit UV gradients and respect max-anisotropy. UV gradients are available as input.uv0_dx, input.uv0_dy, input.uv1_dx and input.uv1_dy. Optional hooks are scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface, scene_vertex(input: XrVertexInput) -> vec3<f32>, scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse and scene_ambient(input: XrAmbientInput, diffuse: vec3<f32>) -> vec3<f32>. Lighting hooks apply to lit materials. A vertex program uses a positive shader-displacement bound. Both inputs expose instance_data, instance_index and instance_color. XrVertexInput.instance_transform is the instance world matrix. In a fragment hook, material_texture_world_position(index, uv) reconstructs position from a named depth attachment.",
    },
    BuiltinFunction {
        name: "@sky-shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates a WGSL sky shader relative to the source. Set the sky record's shader field to this key, and implement scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32>. The direction is normalized and the result is scene-linear HDR radiance. shader-parameters supplies the second argument. Declare struct SkyUniforms and call sky_uniforms() to read the shader-uniforms record by name. shader-textures supplies image, cubemap and volume slots for sky_texture, sky_cubemap and sky_volume. Each helper has a _lod form for explicit mip level sampling.",
    },
    BuiltinFunction {
        name: "@instance-table-url",
        parameters: &["path: string literal"],
        result: Some("instancetable3d"),
        documentation: "Loads a Qt Quick 3D XML InstanceTable or QtIR .bin file relative to the source. Negative scale can mirror an instance. Bind the result to a model row's instance-table field. The value exposes loaded and count, and the row may limit rendering with instance-count-override. The same table can drive a read-only ListView or for loop.",
    },
    BuiltinFunction {
        name: "@text-file",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Embeds a UTF-8 text asset relative to the declaring .xr file, including its line endings. Declare the file in xr_ui_library(assets = [...]). The compiled UI can use it after the original file is moved.",
    },
    BuiltinFunction {
        name: "@particle-shape-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Loads a QQ3D_SHAPE version 1 CBOR point cloud relative to the source. Bind it to emitter-point-source or attractor-point-source with shape set to points.",
    },
    BuiltinFunction {
        name: "@environment-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Loads a Radiance .hdr environment or a .ktx/.ktx2 color cubemap relative to the source. Bind the filtered resource to environment, skybox-source, or a reflection probe.",
    },
    BuiltinFunction {
        name: "@markdown",
        parameters: &["source: string literal"],
        result: Some("styled-text"),
        documentation: "Parses Markdown into styled text at compile time.",
    },
    BuiltinFunction {
        name: "@linear-gradient",
        parameters: &["angle: degrees", "color stops..."],
        result: Some("brush"),
        documentation: "Creates a linear gradient. Specify the angle with `deg` and optionally give each color stop a percentage position.",
    },
    BuiltinFunction {
        name: "@radial-gradient",
        parameters: &["shape: circle", "color stops..."],
        result: Some("brush"),
        documentation: "Creates a circular gradient. Each color stop can have a percentage position.",
    },
];

pub(crate) const CHILDREN_DOC: &str = "Places the caller's child elements at this point in a component. Their bindings still use the caller's scope.";

pub(crate) fn row_key_methods(kind: &str) -> &'static [BuiltinFunction] {
    if xrack_ir::semantic::row_key_view(kind) {
        &[
            BuiltinFunction {
                name: "view-index-for-key",
                parameters: &["key: int"],
                result: Some("int"),
                documentation: "Returns the displayed index for a unique row key, or -1 if it is hidden or unavailable. Requires row-key-field.",
            },
            BuiltinFunction {
                name: "select-key",
                parameters: &["key: int"],
                result: None,
                documentation: "Selects a visible record by business key. Requires row-key-field.",
            },
            BuiltinFunction {
                name: "position-view-at-key",
                parameters: &["key: int", "alignment: ScrollAlignment"],
                result: None,
                documentation: "Positions a visible record by business key in the current model. Requires row-key-field.",
            },
        ]
    } else {
        &[]
    }
}

pub(crate) fn row_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_ir::semantic::row_selection_view(kind) {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "is-row-selected",
            parameters: &["row: int"],
            result: Some("bool"),
            documentation: "Tests selection at a displayed row index, including rows outside the viewport.",
        },
        BuiltinFunction {
            name: "select-row",
            parameters: &["row: int"],
            result: None,
            documentation: "Replaces the selection with the record at this displayed index and moves the cursor.",
        },
        BuiltinFunction {
            name: "toggle-row",
            parameters: &["row: int"],
            result: None,
            documentation: "Toggles the record at this displayed index when multi-select is enabled.",
        },
        BuiltinFunction {
            name: "select-all",
            parameters: &[],
            result: None,
            documentation: "Selects the current filtered projection when multi-select is enabled.",
        },
        BuiltinFunction {
            name: "clear-selection",
            parameters: &[],
            result: None,
            documentation: "Clears the multi-selection and preserves the cursor.",
        },
    ]
}

pub(crate) fn batch_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_ir::semantic::row_key_view(kind) && kind != "TreeView" {
        return &[];
    }
    &[BuiltinFunction {
        name: "select-keys",
        parameters: &["keys: [int]"],
        result: None,
        documentation: "Atomically replaces the multi-selection by model key, including hidden rows, and preserves the current item. Lists, grids, and tables require row-key-field. Tables require row selection.",
    }]
}

pub(crate) fn tree_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if kind != "TreeView" {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "is-key-selected",
            parameters: &["key: int"],
            result: Some("bool"),
            documentation: "Checks whether the record with this key is selected, including retained selections in collapsed or filtered branches.",
        },
        BuiltinFunction {
            name: "select-key",
            parameters: &["key: int"],
            result: None,
            documentation: "Selects the displayed node with this key and replaces any existing multi-selection.",
        },
    ]
}

pub(crate) fn dynamic_methods(kind: &str) -> &'static [BuiltinFunction] {
    xrack_parser::builtins::dynamic_component_methods(kind)
}

pub(crate) fn focus_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_ir::semantic::focus_property(kind, "has-focus") {
        return &[];
    }
    const METHODS: &[BuiltinFunction] = &[
        BuiltinFunction {
            name: "focus",
            parameters: &[],
            result: None,
            documentation: "Requests keyboard focus. RadioGroup targets its selected available option, or its first available option.",
        },
        BuiltinFunction {
            name: "clear-focus",
            parameters: &[],
            result: None,
            documentation: "Clears keyboard focus held by the receiver. On a RadioGroup, clears focus held by any of its options.",
        },
        BuiltinFunction {
            name: "open-popup",
            parameters: &[],
            result: None,
            documentation: "Requests the window to open this ComboBox popup and focus the control.",
        },
        BuiltinFunction {
            name: "close-popup",
            parameters: &[],
            result: None,
            documentation: "Requests the window to dismiss this ComboBox popup.",
        },
    ];
    if kind == "ComboBox" {
        METHODS
    } else {
        &METHODS[..2]
    }
}

pub(crate) use xrack_parser::builtins::{game_action_methods, timer_methods};

pub(crate) fn button_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_parser::builtins::push_button(kind) {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "click",
            parameters: &[],
            result: None,
            documentation: "Synchronously presses, releases, and activates a mounted, enabled button.",
        },
        BuiltinFunction {
            name: "animate-click",
            parameters: &[],
            result: None,
            documentation: "Presses the button and schedules activation after 100 ms. Calling again restarts the release timer.",
        },
        BuiltinFunction {
            name: "toggle",
            parameters: &[],
            result: None,
            documentation: "Changes checked state without activating the command. A repeated button uses the state of its current model row.",
        },
    ]
}
