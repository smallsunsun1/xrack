//! Renderer-independent scene snapshots produced by generated components.

mod data;
pub use data::{
    AccessibleLive, Brush, ButtonDisplay, CODEGEN_ABI_VERSION, CheckState, CrossAxisAlignment,
    DrawerEdge, EmbeddedFonts, FlexboxLayoutDirection, FlexboxLayoutWrap, FlickBoundsBehavior,
    FlickBoundsMovement, FlickDirection, GradientStop, Image, ImageFit, ImageHorizontalAlignment,
    ImageRendering, ImageTileMode, ImageVerticalAlignment, InvalidNineSlice, LayoutAlignment,
    LayoutDirection, LoadedFonts, MouseSelectionMode, NineSlice, Orientation, RANGE_THUMBS,
    SceneViewRenderMode, ScrollBarPolicy, TextFragment, TextHorizontalAlignment, TextOverflow,
    TextVerticalAlignment, TextWrap, concat_text, is_multiline_text_input, is_text_input,
    is_toggle,
};
mod value;
pub use component::interface::Component;
pub use component::routing::{
    InputRoute, RoutedEvent, TableEditNavigation, TableQuery, TableQueryResult,
};
pub use value::{PropertyRef, PropertyValue, Value};

#[doc(hidden)]
pub use xrack_syntax::builtins::{
    CAPTURE_TEXTURE_PREFIX, NATIVE_TEXTURE_PREFIX, SHADER_EFFECT_TEXTURE_LIMIT,
};

pub mod items;
pub use items::{
    ItemViewState, ListViewState, SplitViewState, StackViewState, TableViewState, TreeViewState,
};
mod node;
pub use node::*;
pub use xrack_syntax::item_schema::{ControlBehavior, UpdatePlan};
pub use xrack_syntax::property::PropertyId;
mod component;
pub use capabilities::ComponentExt;
pub use component::capabilities;
mod controls;
mod diagnostics;
mod host;
mod input;
mod scene;
#[doc(hidden)]
pub use scene::canvas::canvas_drawing_start;
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub use scene::canvas::canvas_image_file_path;
#[doc(hidden)]
pub use scene::canvas::canvas_text_single_line;
#[doc(hidden)]
pub use scene::canvas::canvas_viewport_override;
#[doc(hidden)]
pub use scene::canvas::{
    CanvasCommandData, CanvasCommandInputs, CanvasExportTarget, CanvasFrameRegistration,
    CanvasFrameResult, CanvasImageRequest, CanvasPaintData, CanvasPixelCoordinates,
    CanvasPixelScope, CanvasPresentation, CanvasRenderStrategy, CanvasSnapshotSource,
    CanvasTextProvider, CanvasTextScope, append_canvas_commands, canvas_export, canvas_image_data,
    canvas_image_url, canvas_logical_length, canvas_logical_viewport_size,
    canvas_pin_source_viewport, canvas_put_image_region, canvas_read_pixels,
    canvas_read_viewport_pixels, canvas_snapshot_source_item_size, canvas_source_directory,
    canvas_text_outline, canvas_text_outline_styled, canvas_text_outline_with_small_caps,
    canvas_text_width, canvas_text_width_styled, canvas_text_width_with_small_caps,
    canvas_viewport_is_outside, canvas_viewport_size, rebase_canvas_content,
};
#[doc(hidden)]
pub use scene::canvas::{
    canvas_frame_delivery_cutoff, canvas_frame_timestamp_millis, canvas_next_frame_handle,
};
#[doc(hidden)]
pub use scene::canvas_path::{
    ProjectedCanvasDash, canvas_clip_intersection, canvas_clip_line, canvas_curve_length_mod,
    canvas_path_segments, canvas_transform_path_continuation,
};
pub use scene::canvas_path::{
    canvas_arc, canvas_path_contains, canvas_path_last_point, canvas_tangent_arc,
    canvas_transform_path,
};
pub mod native;
#[doc(hidden)]
pub mod scene3d;
#[doc(hidden)]
pub mod shader_uniforms;
mod views;
pub mod world;

use component::{
    animation, arithmetic, callback, delegate, dynamic_children, localization, localized_number,
    model, property, record, repeat,
};
use controls::{
    button_group, calendar, color_picker, combo, double_spin, font_picker, picker, range, split,
    stack, time_picker, tumbler,
};
use diagnostics::{inspection, ui_log};
use host::{
    child_window, event_loop, external_loader, image_animation, image_asset, loader, media,
    native_dialog, system_appearance, timer, window_geometry, window_status,
};
use input::{
    drag, focus, hover, input_mask, input_pattern, keyboard, pointer, scale_rotate, styled_text,
    swipe_gesture, text_input,
};
use scene::{geometry, scene_plan, scene_tracking, visual_transform};
use views::{
    list, list_keys, list_sections, row_heights, table_clipboard, table_history, table_rows,
    table_selection, tree, viewport,
};

pub use animation::{Animation, Easing, SceneTransition, StateTiming};
#[doc(hidden)]
pub use arithmetic::{
    ceil_to_int, character_count, clamp_float, clamp_int, floor_to_int, format_fixed_float,
    format_fixed_int, max_float, min_float, modulo_int, number_sign, parse_float, parse_int,
    same_float_bits, split_string,
};
#[doc(hidden)]
pub use arithmetic::{int_divide, int_remainder, round_to_int, try_int_divide, try_int_remainder};
#[doc(hidden)]
pub use button_group::{
    ButtonGroup, ButtonGroupMembership, ButtonGroupOptions, ButtonGroupSelection, RadioMembership,
    bind_button_group, bind_button_group_options, bind_check_group, bind_dynamic_button_group,
    is_exclusive_push_option, prepare_button_group_option, prepare_radio_selection, radio_value,
    summarize_checks, toggled_button_group_index, toggled_button_group_value,
    try_prepare_button_group_option, try_prepare_radio_selection, try_summarize_checks,
};
pub use calendar::{CalendarAction, CalendarState, Date, is_calendar_control};
#[doc(hidden)]
pub use calendar::{
    CalendarCell, CalendarCells, CalendarHighlight, CalendarHighlightDay, CalendarUpdate,
    DateBounds, DatePopupState, apply_calendar_action, calendar_input_is_current,
    calendar_weekday_mask, try_apply_calendar_action, try_calendar_input_is_current,
};
#[doc(hidden)]
pub use callback::{CallbackAlreadyRunning, CallbackSlot, EffectfulCallback};
#[doc(hidden)]
pub use child_window::{SecondaryWindowCommand, SecondaryWindowRegistration, SecondaryWindowSlot};
#[doc(hidden)]
pub use color_picker::ColorPopupState;
pub use combo::{
    ChoiceIdentity, choice_enabled, choice_identity, combo_count, combo_find_enabled_label,
    combo_find_label, combo_index, combo_label, combo_labels, combo_row_index, combo_row_key,
    combo_text,
};
#[doc(hidden)]
pub use combo::{
    ChoiceSnapshot, ComboEditor, ComboInput, ComboItems, ComboOptionInput, ComboOptionParameter,
    ComboOptionRenderer, ComboPopupHandle, ComboSelection, ComboStateModel, ComboSubmission,
    ComboUpdate, combo_model_is_current, combo_submission, combo_value, prepare_combo_input,
    prepare_combo_input_with_draft, prepare_combo_input_with_live_draft,
    resolve_combo_after_accept, try_prepare_combo_input, try_prepare_combo_input_with_draft,
    try_prepare_combo_input_with_live_draft, try_resolve_combo_after_accept,
};
#[doc(hidden)]
pub use component::observation::ComponentObservers;
pub use component::signal::{
    Connection, SceneScope, SceneToken, Signal, SignalError, SignalReceiver,
};
pub use controls::behavior::{
    ActionKey, ControlAction, DialogCommand, DialogRole, PopupPlacement, SpinAction, SpinRange,
    StandardButtonKind, SwipeSide, TabClose, TabMove, TableColumnOrder, TableColumnWidths,
    TableHeader, TableOrder, TableOrderAction, TableOrderEvent, TableSort, button_text,
    combo_editable, delay_millis, dialog_button_action, group_index, group_item, is_button,
    is_modal_overlay, is_pane, is_spin_box, is_window_overlay, page_indicator_count,
    page_indicator_index, resizable_table_column, resolve_swipe_index, search_suggestion,
    search_suggestions, spin_editable, spin_text, spin_value_after, text_input_value,
};
#[doc(hidden)]
pub use controls::behavior::{
    DialogEvent, TableHeaderAction, page_indicator_step, prepare_swipe_side,
    resolve_navigation_value, set_overlay_open, try_prepare_swipe_side,
    try_resolve_navigation_value, try_resolve_swipe_index, try_set_overlay_open,
};
#[doc(hidden)]
pub use controls::behavior::{PageIdentity, SwipePreview, SwipePreviewHandle};
#[doc(hidden)]
pub use controls::behavior::{
    SPIN_VIEW_PROPERTIES, prepare_spin_view, spin_view_is_current, try_prepare_spin_view,
    try_spin_view_is_current,
};
#[doc(hidden)]
pub use controls::behavior::{
    apply_index_selection, prepare_action_activation, prepare_action_view, prepare_expander_change,
    prepare_group_box_toggle, prepare_index_selection, prepare_row_toggle,
    prepare_row_toggle_matching, prepare_source_selection, try_apply_index_selection,
    try_prepare_action_activation, try_prepare_action_view, try_prepare_expander_change,
    try_prepare_group_box_toggle, try_prepare_index_selection, try_prepare_row_toggle,
    try_prepare_row_toggle_matching, try_prepare_source_selection,
};
#[doc(hidden)]
pub use controls::behavior::{
    delay_button_transition_is_current, group_selection_item, moved_navigation_index,
    prepare_group_selection, prepare_group_selection_with_model, prepare_tab_close,
    prepare_tab_move, resize_table_column, tab_is_closable, table_drag_available,
    try_delay_button_transition_is_current, try_prepare_group_selection,
    try_prepare_group_selection_with_model, try_prepare_tab_close, try_prepare_tab_move,
    try_table_drag_available,
};
#[doc(hidden)]
pub use delegate::{ComponentRepeater, RowContext};
pub use diagnostics::action_trace;
#[doc(hidden)]
pub use diagnostics::frame_profile;
#[doc(hidden)]
pub use diagnostics::frame_timing::{
    FrameCadence, FrameCadenceSample, PresentationCadenceFeedback, PresentationTiming,
    WindowFrameTiming,
};
#[doc(hidden)]
pub use diagnostics::text_inspection::{InspectedText, InspectedTextLine, TextInspectionRequest};
#[doc(hidden)]
pub use diagnostics::ui_trace;
#[doc(hidden)]
pub use diagnostics::update_profile;
pub use double_spin::{
    DecimalSpinRange, SpinDecimal, decimal_separator, decimal_spin_value_after, spin_text_is_valid,
};
#[doc(hidden)]
pub use drag::DragArguments;
pub use drag::{DragAction, DragEvent, is_drag_area};
#[doc(hidden)]
pub use dynamic_children::DynamicChildren;
pub use event_loop::{EventLoopError, WeakComponent, invoke_from_event_loop};
#[doc(hidden)]
pub use event_loop::{EventLoopRegistration, event_loop_is_current_thread};
#[doc(hidden)]
pub use external_loader::{
    ExternalComponent, ExternalFactory, ExternalLoader, ExternalSource, LoadedExternal,
    register_external_loader,
};
#[doc(hidden)]
pub use focus::{ButtonAnimationDelivery, ButtonAnimations};
#[doc(hidden)]
pub use focus::{
    ButtonPressHandle, FocusCommandMethod, FocusHandler, FocusTarget, FocusTargetId,
    PendingFocusRequest, QueuedFocusRequest, RichTextCommand, TextReplacement, is_focus_handler,
};
pub use focus::{
    FocusAction, FocusContext, FocusEvent, FocusHandle, FocusReason, FocusRequest, FocusRequests,
    TextCommand, TextCommandAvailability,
};
pub use font_picker::Font;
#[doc(hidden)]
pub use font_picker::{FontPopupState, is_font_family_choice, set_font_family_choices};
#[doc(hidden)]
pub use geometry::{
    CustomItemUpdater, GeometryHandle, GeometryMetric, GeometryTarget, SceneTouchKind,
    SceneTouchRequest,
};
#[doc(hidden)]
pub use host::image_playback::{ImagePlaybackQueue, ImagePlaybackRegistration, ImagePlaybackSlot};
pub use hover::{CursorShape, HoverHandle};
pub use image_animation::{ImageAnimation, ImageAnimationFrame};
#[doc(hidden)]
pub use image_asset::WeakLoadedImage;
pub use image_asset::{ImageAsset, ImageIdentity, ImagePixels, LoadedAnimation, LoadedImage};
pub use input::document::{
    DocumentBlock, DocumentBlockId, DocumentBlockKind, DocumentChange, DocumentError,
    DocumentImageRequest, DocumentImages, DocumentImport, DocumentMark, DocumentMarkup,
    DocumentModel, DocumentPosition, DocumentResources, DocumentSection, DocumentSelection,
    FloatSide, FontFamilyName, FontVariations, HeadingLevel, INLINE_OBJECT, InlineFontSize,
    InlineFontWeight, InlineImage, LineScale, ListItem, ListKind, ListMarker, ListStyle,
    OpenTypeFeatures, PageBreaks, ParagraphFormat, ParagraphLineHeight, ParagraphSpace,
    ParagraphStyle, RichDocument, RichTextFormat, SelectionAttribute, StyledImage, StyledParagraph,
    TableBorder, TableBorderStyle, TableCell, TableCellFormat, TableFormat, TableOperation,
    TableUpdate, TableWidth, TextBaseline, TextDistance, TextDocument, TextTransform,
};
pub use input::gamepad::GamepadEvent;
pub use input_mask::{InputMask, MaskDelete, MaskEdit};
pub use input_pattern::InputValidity;
#[doc(hidden)]
pub use input_pattern::input_pattern_accepts;
#[doc(hidden)]
pub use inspection::{
    DeviceAllocatorStats, InspectionInput, PresentationFeedback, PresentedFrame, RecordedAction,
    SceneResourceStats, ViewportAssetUse, ViewportCommandStats, ViewportGpuFrame, ViewportGpuPass,
    ViewportGpuStats, ViewportMeshUse, ViewportParticleEmitterStats, ViewportParticleStats,
    ViewportPassCommandStats, ViewportPassKind, ViewportRenderStats, ViewportRenderWork,
    ViewportStatistics, ViewportTextureUse, WindowInspector,
};
pub use keyboard::{EventResult, KeyEvent, KeyModifiers, KeyPhase, WheelEvent};
pub use list::{ListMetrics, RowKey};
#[doc(hidden)]
pub use list::{
    ListModel, ListRowLocator, ListRowRenderer, ListTextSearch, RowLifetime, StandardTableRowCache,
    TableCellEditor, TableColumnWindow, TableField, ViewRowWindow, project_standard_table_rows,
    render_standard_table_rows, standard_list_rows, standard_list_rows_in_view,
    standard_table_rows, standard_table_rows_in_order, standard_table_rows_with_editors_in_order,
    standard_table_rows_with_header, try_project_standard_table_rows, try_render_rows_from_source,
    try_render_standard_table_rows,
};
#[doc(hidden)]
pub use list::{ListRowSource, ViewIndex};
#[doc(hidden)]
pub use list_keys::ListSelectionKeys;
pub use list_sections::{
    ListSection, ListSectionInput, ListSectionParameter, ListSectionProjection, ListSectionRenderer,
};
pub use loader::LoaderItem;
#[doc(hidden)]
pub use loader::{
    LoaderBuild, LoaderChild, LoaderFrame, LoaderLifecycle, LoaderMount, LoaderSlot,
    SceneLoaderRegistration, dispatch_loader_events, finish_loader_frame, loader_candidate_scene,
};
pub use localization::LocaleContext;
#[doc(hidden)]
pub use localization::{LocaleBinding, LocaleId, TranslationCatalog, TranslationValue};
pub use media::{
    MediaCommand, MediaFrame, MediaOptions, MediaQueue, MediaRegistration, MediaSession, MediaSlot,
    MediaState, MediaStatus, SoundDistanceModel, SoundSpatial, SoundSpatialMode,
    open_media_session, register_media_backend, register_sound_backend,
};
#[doc(hidden)]
pub use model::ModelEdit;
pub use model::{ReadOnlyRecord, VecModel};
pub use native_dialog::{
    FileDialogMode, FileDialogOptions, FileDialogSelection, MessageButtons, MessageDialogOptions,
    MessageLevel,
};
#[doc(hidden)]
pub use native_dialog::{
    NativeDialogEvent, NativeDialogOptions, NativeDialogPresentation, NativeDialogQueue,
    NativeDialogRegistration, NativeDialogResult, NativeDialogSlot,
};
#[doc(hidden)]
pub use pointer::FIRST_SCENE_TOUCH_FINGER_ID;
pub use pointer::{
    PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerHandle, PointerHitTest,
    TouchPoint, TouchPoints,
};
pub use property::ComponentLifetime;
pub use property::{ChangeSignal, InputProperty, Property, PropertyTracker, RenderReadScope};
pub use property::{ItemMounts, MountedItem, MountedItemId};
pub use range::{
    DialInputMode, IndicatorState, ProgressRange, RangeAction, ScrollBarRange, ScrollSnapMode,
    SliderInterval, SliderRange, indicator_state, progress_value,
};
#[doc(hidden)]
pub use range::{
    RANGE_VIEW_PROPERTIES, RangePositionHandle, prepare_range_view, range_view_properties,
    try_prepare_range_view,
};
#[doc(hidden)]
pub use record::RecordLayout;
pub use record::{RecordList, RecordRowValidator, RecordValue};
#[doc(hidden)]
pub use repeat::RowWindow;
pub use repeat::{Repeater, repeat_scene, static_repeat_scene};
#[doc(hidden)]
pub use row_heights::{RowHeightOverrides, RowHeightProjection, RowHeights};
pub use scale_rotate::{ScaleRotateHandle, ScaleRotateSample};
pub use scene::area_2d::{Area2DContact, Area2DSignal};
pub use scene::camera2d::Camera2DMapping;
pub use scene::custom_item::{
    CustomItem, CustomItemChange, CustomItemContext, CustomItemData, CustomItemDrawing,
    CustomItemEvent, CustomItemId, CustomItemPlacement, CustomItemRect, CustomItemRegistration,
    CustomItemRole, CustomItemUpdate, CustomPaintLifetime, TextClient, TextClientEvent,
    register_custom_item, register_custom_item_factory,
};
pub use scene::custom_item::{register_item, register_typed_item};
pub use scene::paint_geometry::{
    PaintGeometry, PaintGeometryEdits, PaintGeometryError, PaintMaterial, PaintVertex,
};
pub use scene::paint_node::{
    PaintBorder, PaintNode, PaintNodeContext, PaintPart, PaintPartError, PaintPartList,
    PaintPartStats, PaintParts, RectPaint,
};
pub use scene::scene_delta::{SceneDelta, SceneUpdate};
#[doc(hidden)]
pub use scene::text_view::{TextPositionMap, TextView, TextViewLink, TextViewMetrics};
pub use scene::tiles::{
    DEFAULT_TRAFFIC_BUDGET, TileCells, TileEdits, TileGrid, TileSurfaces, TileTerrain,
    check_stage_route, find_linked_tile_path, find_stage_route, find_tile_path,
    find_tile_path_with_costs, move_tile_box, move_tile_box_with_surfaces, move_tile_terrain_box,
    plan_tile_traffic, tile_box_clear, tile_cell, tile_cell_index, tile_contact_cell,
    tile_contact_cell_with_surfaces, tile_flow_field, tile_fog_texture, tile_line_of_sight,
    tile_map_cell_size, tile_reach_costs, tile_terrain_contact_cell, tile_visibility_path,
    tile_visible_cells,
};
pub use scene::widget::{
    ItemBindings, ItemDescriptor, ItemProperty, ItemPropertyInfo, ItemSignalInfo, ItemValueType,
    WidgetInputs, WidgetOutput, WidgetRecord, WidgetRequest, WidgetRoute, WidgetValue, XRackItem,
};
#[doc(hidden)]
pub use scene_plan::{
    GridCellPosition, GridCellSlot, GridPlanner, GridTrackInput, LayoutDependencies,
    LoadedVectorPath, RenderPlan, ScenePlanSlice, StaticVectorPath, VectorSegment,
};
pub use scene_tracking::{SceneChanges, SceneIndex, SceneNodeId};
pub use scene3d::Transform3D;
pub use scene3d::ViewRay3D;
pub use scene3d::bounds::{Bounds2D, SceneBounds3D as Bounds3D};
#[doc(hidden)]
pub use scene3d::hierarchy::delegate_events::{SceneDelegateCommit, SceneDelegateEvent};
pub use scene3d::mesh::loader::{
    MeshLoader3D, mesh_loader_deadline, poll_mesh_loaders, register_mesh_importer,
};
pub use scene3d::mesh::material_snapshot::{MeshMaterial3D, MeshMaterial3DData};
pub use scene3d::mesh::nodes::MeshNode3D;
pub use scene3d::physics::{
    CharacterExecutor, CharacterJob, CharacterState3D, MAX_BUOYANCY_SAMPLES,
    MAX_PHYSICS_FORCE_FIELDS, MAX_PHYSICS_SIGHT_SAMPLES, PhysicsBodyDrive3D, PhysicsBodyMotion3D,
    PhysicsBodySpec, PhysicsBuoyancySample3D, PhysicsCharacterInput3D, PhysicsCollider3D,
    PhysicsFluid3D, PhysicsForceField3D, PhysicsJointSpec, PhysicsOverlaps3D, PhysicsQueryFilter3D,
    PhysicsShape3D, PhysicsShapeSpec, PhysicsSightSample3D, PhysicsTranslations3D, PhysicsWorld3D,
    QueuedJump3D,
};
#[doc(hidden)]
pub use scene3d::physics_data::{
    PhysicsContact3D, PhysicsDebugLines, PhysicsDebugVertex, PhysicsHit3D,
};
pub use scene3d::render_stats::RenderStats3D;
#[doc(hidden)]
pub use scene3d::render_stats::RenderStats3DData;
pub use scene3d::rotation::{Quaternion3D, RotationTrack3D};
pub use scene3d::{
    Hit3D, Instance3D, InstanceTable3D, MeshAsset3D, Point3D, ProjectedPoint3D, SurfaceAnchor3D,
    TextureData2D, TextureData3D, Vector3D, WalkResult3D,
};
#[doc(hidden)]
pub use scene3d::{effect as scene_effect, material_shader};
#[doc(hidden)]
pub use split::{
    SplitHandleInput, SplitResizeHandle, SplitState, decode_split_sizes, decode_split_state,
    encode_split_sizes, encode_split_state,
};
#[doc(hidden)]
pub use stack::{StackChange, StackEvent, StackNavigationArgument, StackNavigationMethod};
pub use stack::{StackNavigation, StackSnapshot, StackState};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};
#[doc(hidden)]
pub use styled_text::{CompiledStyledText, floor_grapheme_boundary};
pub use styled_text::{
    MarkdownStream, StyledAnchor, StyledLink, StyledLinkRewriter, StyledRun, StyledText,
    StyledTextError, TextStyle,
};
pub use swipe_gesture::{SwipeHandle, SwipeSample};
#[doc(hidden)]
pub use system_appearance::SystemAppearanceBinding;
pub use system_appearance::{SystemAppearance, SystemAppearanceContext};
#[doc(hidden)]
pub use table_clipboard::{
    TableCellBlock, TableFill, TablePaste, TablePasteInput, paste_table_text, prepare_table_paste,
    table_paste_bool, table_paste_check_state, table_paste_number, try_table_paste_number,
    try_with_table_paste_target, with_table_paste_target,
};
#[doc(hidden)]
pub use table_history::{TableEditHistory, TableHistoryPayload, TablePasteHistory, TableRowPatch};
pub use table_rows::{
    TableCellEditTarget, TableEditPosition, TableRowOrder, TableRowPositions, TableRows,
    next_table_edit_cell, next_table_edit_cell_in_view, next_table_edit_cell_in_view_if,
    next_table_edit_cell_while_current, table_cell_edit_target, table_cell_edit_target_if,
    table_cell_edit_target_matching, try_history_replay_source, try_next_table_edit_cell,
    try_next_table_edit_cell_in_view, try_next_table_edit_cell_while_current,
    try_prepare_history_replay, try_table_cell_edit_target, try_table_cell_edit_target_matching,
};
#[doc(hidden)]
pub use table_selection::{
    ListSelectionCommand, TableSelectionChange, TableSelectionCommand, TableSelectionDrag,
    TableSelectionDragHandle, TableSelectionEvent, TableSelectionMethod, TableSelectionOptions,
};
pub use table_selection::{
    RowSelection, SelectionGesture, SelectionTarget, TableSelection, TableSelectionAction,
    TableSelectionSnapshot,
};
pub use table_selection::{
    copy_table_text, copy_table_text_in_order, copy_table_text_in_view, copy_table_text_in_view_if,
    copy_table_text_while_current, try_copy_table_text_in_order, try_copy_table_text_in_view,
    try_copy_table_text_while_current,
};
pub use text_input::{InputPurpose, InputType, KeyboardCapitalization, ReturnKey};
#[doc(hidden)]
pub use text_input::{
    KeyboardAssistance, NumericTextLimits, SearchInput, SearchUpdate, text_input_validity,
    text_submission_is_valid, text_submission_with, text_submission_with_mask,
    try_text_input_validity, try_text_submission_is_valid, try_text_submission_with,
    try_text_submission_with_mask,
};
pub use time_picker::Time;
#[doc(hidden)]
pub use time_picker::{TimePickerOptions, TimePopupState};
#[doc(hidden)]
pub use timer::{
    FrameTick, TimerCommand, TimerConfig, TimerDelivery, TimerQueue, TimerRegistration, TimerSlot,
    TimerTick,
};
pub use timer::{coalesce_frame_presentation, current_step_interpolation};
pub use tree::{TreeAction, TreeCommand, TreeItem, TreeSelectionAction, TreeSnapshot, TreeState};
#[doc(hidden)]
pub use tree::{
    TreeCommandMethod, TreeControlChange, TreeControlEvent, TreeExpansionChange,
    TreeSelectionChange, TreeSelectionCommand, TreeSelectionLookup,
};
pub use tumbler::{Tumbler, TumblerItems};
pub use ui_log::LogLevel;
#[doc(hidden)]
pub use ui_log::log_ui;
pub use viewport::{
    QueuedScrollRequest, ScrollAction, ScrollAlignment, ScrollContext, ScrollRequest,
    ScrollRequests, ViewportHandle, ViewportMotion,
};
#[doc(hidden)]
pub use viewport::{
    ScrollBarStep, ScrollCommand, ScrollCommandMethod, SourceScroll, ViewportTarget,
};
pub use views::models::{
    FilterModel, ModelSource, PageRequest, PagedModel, SelectionModel, SortModel, TreeModel,
    TreeRowModel,
};
pub use visual_transform::{Point2D, Transform2D, Vector2D};
pub use window_geometry::WindowGeometry;
pub use window_status::{ApplicationState, WindowCommand, WindowStatus};
#[doc(hidden)]
pub use window_status::{WindowCommandMethod, WindowLifecycle, WindowMetric, WindowStatusBinding};
pub use xrack_syntax::builtins::ItemKind;
#[doc(hidden)]
pub use xrack_syntax::builtins::WindowGeometryProperty;
#[doc(hidden)]
pub use xrack_syntax::text_query;

pub use xrack_core::{Color, ColorScheme, ImageFormat, Length, Percent, SceneToneMap};
