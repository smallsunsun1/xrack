//! Rust token generation from the typed UI operations exported from MLIR.

use xrack_mlir::OperationKind;
use xrack_syntax::property::PropertyId as Prop;
mod assets;
pub use assets::generate_mesh_library;
mod button_groups;
mod captures;
mod choices;
mod component;
mod control_actions;
mod controls;
mod delegate_events;
mod delegates;
mod dispatch;
mod dynamic;
mod expressions;
mod globals;
mod image;
mod index;
mod input_events;
mod instances;
mod live;
mod names;
mod native;
mod native_assets;
pub use native_assets::generate_with_external_assets;
mod navigation;
mod particles;
mod ranges;
mod render;
mod repeat;
mod scene_effects;
mod scene_loaders;
mod scene_objects;
mod scene_plan;
mod selection;
mod statements;
mod states;
mod styled_text;
mod table_editing;
mod text_input;
mod types;
pub mod units;
mod view_models;
mod web;
pub use web::generate_web_bindings;
mod item_api;
pub use item_api::generate_item_api;
mod widgets;
pub use widgets::widget_extensions;

use assets::{
    AssetWriter, embed_environments, embed_particle_points, embed_scene_meshes,
    embed_scene_textures,
};
use captures::{
    project_buffer_inputs, project_model_selection, project_scene_captures,
    project_shader_uniform_record, project_texture_inputs,
};
use delegates::{
    GroupMembers, button_group_members, calendar_cells_field, child_slots, combo_option_method,
    day_cell_template, element_children, empty_state, has_list_visibility,
    has_repeated_check_state, has_virtual_rows, list_key_index_method, list_key_locator_method,
    list_multi_selection, list_renderer_field, list_replace_selection_method, list_rows_method,
    list_select_key_method, list_selected_index_method, list_selection_command_method,
    list_selection_field, list_selection_index_method, list_selection_info_method,
    list_selection_key_method, list_selection_keys_method, row_delegate_paths, row_editor_paths,
    section_header_method, section_renderer_field, source_selection_method, static_children,
    view_count_method, view_index_method, visible_list_model,
};
use names::{
    action_activate_method, action_checked_method, action_group_method, action_key_field,
    action_render_method, action_state_flag_method, area_2d_method, button_checked_method,
    button_press_handle, callback_input_field, callback_method, check_group_method,
    check_group_ref, combo_items_field, combo_popup_handle, combo_state_method,
    combo_value_variant, control_field, dynamic_children, external_loader_slot, focus_handle,
    geometry_handle, global_accessor, has_editing_finished, has_read_only_binding, hover_handle,
    instance_field, key_phase, loader_slot, media_slot, mesh_loader_slot, model_binding,
    native_dialog, native_dialog_member, navigation_choice_method, navigation_selects_by_value,
    numeric_value_method, observed_scroll_read, parameter_ident, picker_field, playback_slot,
    pointer_handle, popup_method, property_field, property_method, radio_choice_method,
    radio_group_ref, range_position_handle, range_position_method, repeat_field,
    repeated_navigation_page, row_button_binding, row_height_binding, row_height_projection_field,
    row_local, rust_key, scale_rotate_handle, scroll_control_getter, search_method,
    secondary_window_member, split_restore_method, split_save_method, split_state_field,
    stack_field, stack_navigate_method, stack_snapshot_method, state_selector_name, swipe_handle,
    swipe_preview_handle, table_columns, table_has_managed_columns, table_history_field,
    table_history_method, table_move_method, table_move_row_method, table_order_field,
    table_row_cache_field, table_row_height_method, table_row_heights_field, table_row_order_field,
    table_rows_model_method, table_selection_command_method, table_selection_field,
    table_selection_input_method, table_selection_method, table_selection_snapshot_method,
    table_sort_field, table_sort_method, table_widths_field, timer_member, toggle_state_method,
    tree_command_method, tree_input_method, tree_projection_method, tree_replace_selection_method,
    tree_selection_info_method, tree_selection_keys_method, tree_selection_method,
    tree_snapshot_method, tree_state_field, viewport_bindings, viewport_handle, visual_field,
};
use particles::{project_particle_affectors, project_particles};
use scene_effects::{
    project_fog_volumes, project_reflections, project_scene_effects, project_scene_lights,
};
use scene_objects::{
    embed_fresnel, physics_shape_fields, project_animation_layers,
    project_animation_node_overrides, project_imported_camera_overrides,
    project_imported_light_overrides, project_random_instances, project_scene_geometry,
    project_scene_material_slots, project_scene_material_value, project_scene_objects,
    project_skin_joints, scene_field, scene_schema,
};
use types::{
    binary_operator, enum_binding_ident, enum_variant_tokens, from_host, host_ty, literal,
    table_history_payload_size, to_host, ty, value_type,
};

pub use live::generate_live;

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{format_ident, quote};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
};
use xrack_ir::semantic::{day_cell_inputs, rust_name, section_header_inputs, split_handle_inputs};
use xrack_mlir::{
    AliasGraph, AliasGraphs, AnimationRef, BinaryOperator, CallbackForward, ComponentAnalysis,
    GradientRef, Module, OperationRef, PropertyEndpoint, RecordComboRef, RecordDeclRef,
    RecordUpdateRef, RepeatRef, RowSceneCache, StackRead, StandardTableRef, StateCaseRef,
    TableClipboardRef, TablePasteRef, TableRead, TranslationRef, TreeViewRef, UnaryOperator,
    ValueRef, VisualCacheGroup, has_button_check_state, repeat_is_positioned, scene_children,
    visual_cache_operand,
};
use xrack_resources::visual::{
    ControlDefault, ControlLiteral, action_ref, check_state_binding, check_state_control,
    combo_editor, control_default, control_link, controlled_properties, controlled_property,
    default_combo_edit_text, indexed_visual_bindings, non_exclusive_button_group,
    non_exclusive_group, operand_type, picker_value, scene_element, table_history_item,
    table_option_configured, text_item,
};
pub use xrack_resources::{EmbeddedImage, EmbeddedPath, EmbeddedTranslations, check_nine_slices};
use xrack_runtime::ItemKind;
use xrack_runtime::{is_multiline_text_input, is_toggle};
use xrack_syntax::{
    ast::{Parameter, Type},
    builtins::{
        ColorFunction, GAMEPAD_CHANGED, GeometryFunction, MathFunction, PhysicsFunction,
        SpatialBoundsProperty, StringFunction,
    },
};

fn ident(s: &str) -> Ident {
    let s = rust_name(s);
    if [
        "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern",
        "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "static", "struct", "trait", "true", "type", "unsafe",
        "use", "where", "while", "abstract", "become", "box", "do", "final", "macro", "override",
        "priv", "try", "typeof", "unsized", "virtual", "yield",
    ]
    .contains(&s.as_str())
    {
        Ident::new_raw(&s, Span::call_site())
    } else {
        Ident::new(&s, Span::call_site())
    }
}

// Binary expressions are grouped for use as operands. An if condition
// already has its own boundary. Retain groups around struct literals.
fn condition_tokens(expr: TokenStream) -> TokenStream {
    use proc_macro2::{Delimiter, TokenTree};
    let mut iter = expr.clone().into_iter();
    if let (Some(TokenTree::Group(group)), None) = (iter.next(), iter.next())
        && group.delimiter() == Delimiter::Parenthesis
        && !group.stream().into_iter().any(
            |token| matches!(token, TokenTree::Group(ref g) if g.delimiter() == Delimiter::Brace),
        )
    {
        return group.stream();
    }
    expr
}

fn field_access<'a>(path: impl IntoIterator<Item = &'a str>) -> TokenStream {
    let fields = path.into_iter().map(ident);
    quote!(#(.#fields)*)
}

fn property_equality(ty: Option<&Type>) -> Option<TokenStream> {
    match ty {
        Some(Type::Float) => Some(quote!(::xrack_runtime::same_float_bits)),
        Some(Type::Length | Type::Percent) => {
            Some(quote!(|left, right| ::xrack_runtime::same_float_bits(
                &left.0, &right.0
            )))
        }
        _ => None,
    }
}

fn write_cached_property(field: &Ident, value: &TokenStream, ty: Option<&Type>) -> TokenStream {
    if let Some(same) = property_equality(ty) {
        quote!(self.__state.#field.set_if_changed_by(#value, #same);)
    } else {
        quote!(self.__state.#field.set_if_changed(#value);)
    }
}

fn owner<'m>(op: OperationRef<'m>) -> &'m str {
    op.attribute("owner").unwrap_or("root")
}

fn element_key<'m>(op: OperationRef<'m>) -> Result<&'m str, String> {
    match op.attribute("key") {
        Some(key) => Ok(key),
        None => op.attr("id"),
    }
}

fn getter(owner: &str, name: &str, value_type: &Type) -> Ident {
    if owner == "root" {
        let prefix = if value_type.list_item().is_some() {
            "__xr_model"
        } else if matches!(value_type, Type::Record(_)) {
            "__xr_record"
        } else {
            "get"
        };
        format_ident!("{prefix}_{}", rust_name(name))
    } else {
        format_ident!(
            "__get_{}_{}_{}",
            owner.len(),
            rust_key(owner),
            names::private_property_key(name)
        )
    }
}

fn trace_file(entry: &str, file: &str) -> TokenStream {
    // Trace paths are literal .xr strings, outside rustc's path remapping.
    // Desktop tools need the physical file. A browser needs a portable label.
    let path = std::path::Path::new(file);
    if path.is_absolute() {
        let label = std::path::Path::new(entry)
            .parent()
            .filter(|base| base.is_absolute() && base.parent().is_some())
            .and_then(|base| path.strip_prefix(base).ok())
            .and_then(std::path::Path::to_str)
            .or_else(|| path.file_name()?.to_str())
            .unwrap_or("<source>");
        quote!({
            #[cfg(target_arch = "wasm32")]
            let source = #label;
            #[cfg(not(target_arch = "wasm32"))]
            let source = #file;
            source
        })
    } else {
        quote!(#file)
    }
}

fn trace_location(entry: &str, (file, line, column): (&str, usize, usize)) -> TokenStream {
    let file = trace_file(entry, file);
    quote!(::xrack_runtime::action_trace::SourceLocation {
        file: ::std::borrow::Cow::Borrowed(#file),
        line: #line,
        column: #column,
    })
}

type VisualCacheKey<'a> = xrack_mlir::VisualCacheKey<ValueRef<'a>>;

#[derive(Default, Clone)]
struct VisualScope<'a> {
    static_scene: bool,
    mounted_row: bool,
    projected_item: Option<&'a str>,
    row_index: Option<usize>,
    combo_option: bool,
    bindings: HashMap<VisualCacheKey<'a>, usize>,
    binding_types: Vec<Type>,
    repeats: BTreeMap<&'a str, RepeatScope<'a>>,
    loaders: BTreeSet<&'a str>,
    external_loaders: BTreeSet<&'a str>,
    row_delegates: BTreeMap<&'a str, usize>,
    row_checks: BTreeMap<&'a str, OperationRef<'a>>,
}

#[derive(Clone)]
struct RepeatScope<'a> {
    model: Type,
    row: VisualScope<'a>,
    delegates: Vec<(Vec<usize>, OperationRef<'a>)>,
    table: bool,
    uses_row_identity: bool,
    loader: Option<(&'a str, usize)>,
}

impl RepeatScope<'_> {
    #[expect(
        clippy::expect_used,
        reason = "a RepeatScope is constructed with a row index"
    )]
    fn index(&self) -> usize {
        self.row.row_index.expect("repeat row index")
    }

    fn projects_fields(&self) -> bool {
        !self.uses_row_identity() && matches!(self.model, Type::RecordList(_))
    }

    fn uses_row_identity(&self) -> bool {
        self.uses_row_identity
    }

    fn storage_type(&self, component: &str) -> TokenStream {
        let row_type = self.row.state_name(component);
        let model_type = ty(&self.model);
        if self.uses_row_identity() {
            let types = self.delegates.iter().map(|(_, delegate)| {
                #[expect(clippy::expect_used, reason = "MLIR verification requires a component on each row delegate")]
                let component = ident(delegate.attr("component").expect("verified component"));
                if self.table {
                    quote!(::std::cell::LazyCell<#component, ::std::boxed::Box<dyn FnOnce() -> #component>>)
                } else {
                    quote!(#component)
                }
            });
            quote!(::xrack_runtime::ComponentRepeater<#model_type, #row_type, (#(#types,)*)>)
        } else {
            quote!(::xrack_runtime::Repeater<#model_type, #row_type>)
        }
    }
}

#[derive(Clone, Copy)]
struct ExpressionContext<'a> {
    receiver: &'a TokenStream,
    repeat_parameters: bool,
    projected_row: Option<(&'a str, usize)>,
    hoist_repeat_subexpressions: bool,
    row_toggle_owner: Option<&'a str>,
    row_delegates: Option<&'a BTreeMap<&'a str, usize>>,
    row_context: bool,
    combo_option: bool,
}

impl<'a> ExpressionContext<'a> {
    fn new(receiver: &'a TokenStream) -> Self {
        Self {
            receiver,
            repeat_parameters: false,
            projected_row: None,
            hoist_repeat_subexpressions: false,
            row_toggle_owner: None,
            row_delegates: None,
            row_context: false,
            combo_option: false,
        }
    }

    fn row_index(self) -> TokenStream {
        if self.row_context {
            quote!(__context.index() as usize)
        } else {
            quote!(__xr_index)
        }
    }
}

#[derive(Clone, Copy)]
enum GroupOptionRead {
    Select(bool),
    Close,
}

struct TableProjection<'context, 'module> {
    expression: ExpressionContext<'context>,
    routed_input: bool,
    selectors: RefCell<BTreeMap<&'module str, OperationRef<'module>>>,
}

impl<'context> TableProjection<'context, '_> {
    fn new(expression: ExpressionContext<'context>) -> Self {
        Self {
            expression,
            routed_input: false,
            selectors: RefCell::default(),
        }
    }

    fn for_input(receiver: &'context TokenStream) -> Self {
        Self {
            routed_input: true,
            ..Self::new(ExpressionContext::new(receiver))
        }
    }
}

impl<'a> VisualScope<'a> {
    fn index_value(
        &mut self,
        key: VisualCacheKey<'a>,
        definition: OperationRef<'a>,
    ) -> Result<(), String> {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.bindings.entry(key) {
            entry.insert(self.binding_types.len());
            self.binding_types.push(value_type(definition)?);
        }
        Ok(())
    }

    fn receiver(&self) -> TokenStream {
        self.receiver_in(&quote!(self))
    }

    fn receiver_in(&self, component: &TokenStream) -> TokenStream {
        if let Some(index) = self.row_index {
            let row = row_local(index);
            quote!(#row)
        } else {
            quote!(#component.__state.__visuals)
        }
    }

    fn state_name(&self, component: &str) -> Ident {
        if let Some(index) = self.row_index {
            format_ident!("__RepeatRow_{component}_{index}")
        } else {
            format_ident!("__Visuals_{component}")
        }
    }

    // Box::default can still construct its whole value on the stack in
    // unoptimized builds. Bound that temporary independently of the number
    // of bindings, especially while nested Loader children are being built.
    const BLOCK_SIZE: usize = 128;
    fn split_visuals(&self) -> bool {
        self.row_index.is_none() && self.binding_types.len() >= 512
    }
    fn binding_owner(&self, component: &TokenStream, id: usize) -> TokenStream {
        let owner = self.receiver_in(component);
        if self.split_visuals() {
            let block = format_ident!("__cache_{}", id / Self::BLOCK_SIZE);
            quote!(#owner.#block)
        } else {
            owner
        }
    }

    fn declare(&self, component: &str, declarations: &mut TokenStream) {
        let name = self.state_name(component);
        let mut fields = TokenStream::new();
        if self.mounted_row {
            fields.extend(quote!(__item_mounts: ::xrack_runtime::ItemMounts,));
        }
        for (i, chunk) in self.binding_types.chunks(Self::BLOCK_SIZE).enumerate() {
            let mut members = TokenStream::new();
            for (offset, value_type) in chunk.iter().enumerate() {
                let field = visual_field(i * Self::BLOCK_SIZE + offset);
                let rust_type = ty(value_type);
                members.extend(quote!(#field: ::xrack_runtime::Property<#rust_type>,));
            }
            if self.split_visuals() {
                let block = format_ident!("__cache_{i}");
                let storage = format_ident!("__VisualBlock_{component}_{i}");
                declarations.extend(quote! {
                    #[allow(non_camel_case_types, non_snake_case)]
                    #[derive(::core::default::Default)]
                    struct #storage { #members }
                });
                fields.extend(quote!(#block: ::std::boxed::Box<#storage>,));
            } else {
                fields.extend(members);
            }
        }
        for (&key, &element) in &self.row_checks {
            if control_link(element, "checked").is_some() {
                continue;
            }
            let field = control_field(key, "checked");
            fields.extend(quote!(#field: ::xrack_runtime::Property<::core::primitive::bool>,));
        }
        for &owner in &self.external_loaders {
            let field = external_loader_slot(owner);
            fields.extend(quote!(#field: ::xrack_runtime::ExternalLoader,));
        }
        for &owner in &self.loaders {
            let field = loader_slot(owner);
            fields.extend(quote!(#field: ::xrack_runtime::LoaderSlot,));
        }
        for repeat in self.repeats.values() {
            repeat.row.declare(component, declarations);
            if repeat.loader.is_none() {
                let field = repeat_field(repeat.index());
                let storage = repeat.storage_type(component);
                fields.extend(quote!(#field: #storage,));
            }
        }
        declarations.extend(quote! {
            #[allow(non_camel_case_types, non_snake_case)]
            #[derive(::core::default::Default)]
            struct #name { #fields }
        });
    }
}

struct Generator<'a> {
    bank: Option<units::Bank<'a>>,
    root_bindings: BTreeMap<(bool, &'a str), (OperationRef<'a>, Ident)>,
    panel_plan: Option<&'a units::CompilationPlan>,
    link: TokenStream,
    initialize_once: bool,
    component_name: &'a str,
    root_key: &'a str,
    alias_graphs: &'a BTreeMap<&'a str, AliasGraph<'a>>,
    alias_graph: &'a AliasGraph<'a>,
    elements: BTreeMap<&'a str, OperationRef<'a>>,
    callback_graphs: &'a BTreeMap<&'a str, AliasGraph<'a>>,
    callback_graph: &'a AliasGraph<'a>,
    instance_handlers: Vec<(OperationRef<'a>, Option<OperationRef<'a>>)>,
    records: &'a BTreeMap<&'a str, Vec<Parameter>>,
    enums: &'a BTreeMap<&'a str, Vec<xrack_syntax::ast::EnumVariantSchema>>,
    instances: BTreeMap<&'a str, OperationRef<'a>>,
    analysis: ComponentAnalysis<'a>,
    element_properties: Vec<(&'a str, OperationRef<'a>)>,
    unlinked_controls: Vec<(&'a str, &'static str, Type)>,
    record_combos: BTreeMap<&'a str, RecordComboRef<'a>>,
    picker_popups: Vec<(&'a str, Type)>,
    tables: Vec<OperationRef<'a>>,
    standard_tables: BTreeMap<&'a str, StandardTableRef<'a>>,
    row_height_views: BTreeSet<&'a str>,
    sectioned_lists: BTreeSet<&'a str>,
    section_headers: BTreeMap<&'a str, OperationRef<'a>>,
    combo_options: BTreeMap<&'a str, OperationRef<'a>>,
    splits: Vec<&'a str>,
    trees: BTreeMap<&'a str, TreeViewRef<'a>>,
    stacks: BTreeMap<&'a str, OperationRef<'a>>,
    actions: BTreeMap<&'a str, OperationRef<'a>>,
    timers: Vec<OperationRef<'a>>,
    animated_images: Vec<OperationRef<'a>>,
    media_players: Vec<OperationRef<'a>>,
    native_dialogs: Vec<OperationRef<'a>>,
    mesh_loaders: Vec<OperationRef<'a>>,
    focus_targets: BTreeSet<&'a str>,
    button_press_targets: BTreeSet<&'a str>,
    button_checked_targets: BTreeSet<&'a str>,
    toggle_state_targets: BTreeSet<&'a str>,
    numeric_read_targets: BTreeSet<(&'a str, &'a str)>,
    combo_state_targets: BTreeSet<(&'a str, &'a str)>,
    combo_popup_targets: BTreeSet<&'a str>,
    range_position_targets: BTreeMap<&'a str, BTreeSet<&'a str>>,
    radio_read_groups: BTreeSet<&'a str>,
    navigation_read_groups: BTreeSet<&'a str>,
    repeated_buttons: BTreeSet<&'a str>,
    button_animation_targets: BTreeSet<&'a str>,
    text_selection_targets: BTreeSet<&'a str>,
    text_command_targets: BTreeSet<&'a str>,
    text_validation_targets: BTreeSet<(&'a str, bool)>,
    pointer_targets: BTreeSet<&'a str>,
    viewport_targets: BTreeSet<&'a str>,
    view_count_targets: BTreeSet<&'a str>,
    list_selection_info_targets: BTreeSet<&'a str>,
    list_selection_command_targets: BTreeSet<&'a str>,
    list_selection_targets: BTreeSet<&'a str>,
    key_scroll_targets: BTreeSet<&'a str>,
    view_empty_state_owners: BTreeMap<&'a str, &'a str>,
    source_scroll_targets: BTreeSet<&'a str>,
    geometry_targets: BTreeSet<&'a str>,
    area_2d_targets: BTreeSet<&'a str>,
    scene_view_targets: BTreeSet<&'a str>,
    scene_item_targets: BTreeSet<&'a str>,
    scene_texture_size_targets: BTreeSet<&'a str>,
    text_view_targets: BTreeMap<&'a str, xrack_syntax::text_query::Requirements>,
    spatial_pose_targets: BTreeSet<&'a str>,
    camera_2d_targets: BTreeSet<&'a str>,
    physics_body_targets: BTreeSet<&'a str>,
    spatial_bounds_targets: BTreeMap<&'a str, BTreeSet<SpatialBoundsProperty>>,
    render_stats_targets: BTreeSet<&'a str>,
    bound_viewports: Vec<OperationRef<'a>>,
    scroll_observers: BTreeSet<&'a str>,
    secondary_windows: Vec<OperationRef<'a>>,
    popups: Vec<OperationRef<'a>>,
    visuals: VisualScope<'a>,
    repeat_invariants: Vec<OperationRef<'a>>,
    repeat_subexpressions: Vec<(VisualCacheGroup, OperationRef<'a>)>,
    use_visual_plan: bool,
    images: &'a BTreeMap<&'a str, Ident>,
    markdown: &'a BTreeMap<&'a str, Ident>,
    paths: &'a BTreeMap<&'a str, Ident>,
    entry_file: &'a str,
    // Relative trace labels follow the original component, even when the
    // optimized module is loaded from another directory.
    trace_entry: &'a str,
    statement_files: RefCell<BTreeMap<String, Ident>>,
    with_fonts: bool,
    with_locale: bool,
    with_appearance: bool,
    globals: &'a [OperationRef<'a>],
    global_uses: ::std::cell::RefCell<BTreeSet<String>>,
    has_translation_catalog: bool,
}

#[derive(Default)]
struct TableClipboardArms {
    copies: TokenStream,
    pastes: TokenStream,
    paste_stamps: TokenStream,
    replays: TokenStream,
    fields: TokenStream,
    defaults: TokenStream,
    methods: TokenStream,
}

struct StandardTableEditor {
    column: usize,
    field: String,
    ty: Type,
    enabled: TokenStream,
}

enum RenderContent {
    Inline,
    Active(TokenStream),
    Deferred(Ident),
}

/// Instantiate a generated component by its source name for the editor preview host.
pub fn preview_factory<'a>(names: impl Iterator<Item = &'a str>) -> TokenStream {
    let arms = names.map(|name| {
        let component = ident(name);
        quote!(#name => ::core::option::Option::Some(::std::boxed::Box::new(#component::new())),)
    });
    quote! {
        pub(crate) fn __xrack_preview_component(
            name: &str,
        ) -> ::core::option::Option<::std::boxed::Box<dyn ::xrack_runtime::Component>> {
            match name {
                #(#arms)*
                _ => ::core::option::Option::None,
            }
        }
    }
}

/// Generate Rust tokens directly from verified MLIR operations and their SSA uses.
pub fn generate(module: &Module) -> Result<TokenStream, String> {
    generate_with_images(module, &BTreeMap::new())
}

pub fn generate_with_images(
    module: &Module,
    images: &BTreeMap<String, EmbeddedImage>,
) -> Result<TokenStream, String> {
    generate_with_assets(module, images, &[])
}

pub fn generate_with_assets(
    module: &Module,
    images: &BTreeMap<String, EmbeddedImage>,
    fonts: &[Vec<u8>],
) -> Result<TokenStream, String> {
    generate_with_resource_plans(module, images, fonts, &BTreeMap::new())
}

pub fn check_markdown(module: &Module) -> Result<(), String> {
    xrack_resources::collect_markdown(module).map(|_| ())
}

pub fn generate_with_resource_plans(
    module: &Module,
    images: &BTreeMap<String, EmbeddedImage>,
    fonts: &[Vec<u8>],
    paths: &BTreeMap<String, EmbeddedPath>,
) -> Result<TokenStream, String> {
    generate_with_locale(module, images, fonts, paths, None)
}

fn collect_static_groups(
    op: OperationRef<'_>,
    gradients: &mut BTreeSet<i64>,
    scenes: &mut BTreeSet<i64>,
) {
    if let Some(group) = GradientRef::static_group(op) {
        gradients.insert(group);
    }
    if op.kind() == OperationKind::Element
        && op.is_static_subtree()
        && let Some(group) = op.static_subtree_group()
    {
        scenes.insert(group);
    }
    for child in op.children() {
        collect_static_groups(child, gradients, scenes);
    }
}

pub fn generate_with_locale(
    module: &Module,
    images: &BTreeMap<String, EmbeddedImage>,
    fonts: &[Vec<u8>],
    paths: &BTreeMap<String, EmbeddedPath>,
    translations: Option<&EmbeddedTranslations>,
) -> Result<TokenStream, String> {
    generate_with_resources(
        module,
        images,
        fonts,
        paths,
        &xrack_resources::SceneAssets::default(),
        translations,
        true,
        "",
        &mut AssetWriter::default(),
        None,
    )
}

pub use generate_with_locale as generate_with_translations;

/// Generate from the files already decoded and checked by the resource resolver.
#[doc(hidden)]
pub fn generate_with_resolved_assets(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
) -> Result<TokenStream, String> {
    generate_with_resolved_assets_at(module, assets, translations, "")
}

/// Generate file-backed UI using the entry file as a fallback for media paths
/// when an operation has no declaration location.
#[doc(hidden)]
pub fn generate_with_resolved_assets_at(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &str,
) -> Result<TokenStream, String> {
    generate_with_resources(
        module,
        &assets.images,
        &assets.fonts,
        &assets.paths,
        &assets.scene,
        translations,
        false,
        entry_file,
        &mut AssetWriter::default(),
        None,
    )
}

/// As above, but store binary literals in a sibling file included by rustc.
/// The caller must write the returned bytes next to the generated Rust file.
#[doc(hidden)]
pub fn generate_with_asset_pack(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &str,
    pack_name: &str,
) -> Result<(TokenStream, Vec<u8>), String> {
    let mut buffers = AssetWriter::packed();
    if let Some(plan) = &assets.mesh_plan {
        buffers.external_meshes.extend(plan.keys().cloned());
    }
    let rust = generate_with_resources(
        module,
        &assets.images,
        &assets.fonts,
        &assets.paths,
        &assets.scene,
        translations,
        false,
        entry_file,
        &mut buffers,
        None,
    )?;
    Ok(buffers.finish(pack_name, rust))
}

fn world_operands(
    op: OperationRef<'_>,
    typed: &mut BTreeSet<(String, String)>,
) -> Result<(), String> {
    if op.kind() == OperationKind::GeometryFunction
        && let Some(kind) = op.attribute("value").and_then(GeometryFunction::parse)
        && let Some((layouts, _)) = kind.world_layouts()
    {
        native::collect(op, layouts, typed)?;
    }
    for child in op.children() {
        world_operands(child, typed)?;
    }
    Ok(())
}

fn uses_locale(op: OperationRef<'_>) -> bool {
    matches!(
        op.kind(),
        OperationKind::Locale | OperationKind::FormatNumber | OperationKind::ParseNumber
    ) || op.children().any(uses_locale)
}

fn uses_system_appearance(op: OperationRef<'_>) -> bool {
    xrack_syntax::builtins::SystemAppearanceProperty::from_operation_kind(op.kind()).is_some()
        || op.kind() == OperationKind::Element
            && op.item_kind().is_some_and(|kind| {
                kind == ItemKind::DynamicContainer
                    || kind.is_component_loader()
                        && op
                            .children_of(OperationKind::Bind)
                            .any(|bind| bind.property_id() == Some(Prop::SOURCE_URL))
            })
        || op.children().any(uses_system_appearance)
}

fn uses_scene_meshes(op: OperationRef<'_>) -> bool {
    op.kind() == OperationKind::Element && op.item_kind() == Some(ItemKind::SceneView3D)
        || op.kind() == OperationKind::Bind && op.attribute("name") == Some("preload-meshes")
        || op.kind() == OperationKind::GeometryFunction
            && op
                .attribute("value")
                .and_then(xrack_syntax::builtins::GeometryFunction::parse)
                .is_some_and(|kind| {
                    kind.uses_scene_model()
                        || kind.uses_mesh_asset()
                        || kind.uses_material_record()
                        || matches!(
                            kind,
                            GeometryFunction::PrepareInstanceTable3D
                                | GeometryFunction::QuaternionTrack
                        )
                })
        || op.kind() == OperationKind::SpatialBatch
        || op.kind() == OperationKind::PhysicsFunction
            && op
                .attribute("value")
                .and_then(PhysicsFunction::parse)
                .is_some_and(|kind| kind.uses_shape_list() || kind.syncs_body_declarations())
        || op.children().any(uses_scene_meshes)
}

fn binds_scene_environment(op: OperationRef<'_>) -> bool {
    op.kind() == OperationKind::Element
        && op.item_kind() == Some(ItemKind::SceneView3D)
        && op.children().any(|child| {
            child.kind() == OperationKind::Bind
                && matches!(
                    child.attribute("name"),
                    Some("environment" | "skybox-source" | "reflection-probes")
                )
        })
        || op.children().any(binds_scene_environment)
}

fn generate_with_resources(
    module: &Module,
    images: &BTreeMap<String, EmbeddedImage>,
    fonts: &[Vec<u8>],
    paths: &BTreeMap<String, EmbeddedPath>,
    scene_assets: &xrack_resources::SceneAssets,
    translations: Option<&EmbeddedTranslations>,
    validate_asset_data: bool,
    entry_file: &str,
    buffers: &mut AssetWriter,
    mut outputs: Option<&mut units::GeneratedUnits>,
) -> Result<TokenStream, String> {
    module.verify()?;
    let shared = units::link_visibility(outputs.is_some());
    xrack_resources::require_scene_assets_with_meshes(module, scene_assets, |key| {
        buffers.external_meshes.contains(key)
    })?;
    xrack_resources::validate_module_resources(
        module,
        xrack_resources::ResourceImages::Embedded(images),
        fonts.iter().map(Vec::as_slice),
        translations.map(EmbeddedTranslations::sources),
        validate_asset_data,
    )?;
    let missing_paths = xrack_resources::collect_missing_vector_paths(module, |commands| {
        paths.contains_key(commands)
    })?;
    let globals: Vec<_> = module
        .operations()
        .filter(|op| op.attribute("global") == Some("true"))
        .collect();
    let with_locale = translations.is_some() || module.operations().any(uses_locale);
    let with_appearance = module.operations().any(uses_system_appearance);
    let codegen_abi = xrack_runtime::CODEGEN_ABI_VERSION;
    let mut out = quote! {
        const _: () = assert!(
            ::xrack_runtime::CODEGEN_ABI_VERSION == #codegen_abi,
            "xrackc and xrack-runtime have incompatible code generation interfaces"
        );
    };
    if let Some(lookups) = &buffers.runtime_pack {
        out.extend(lookups.clone());
    } else {
        if !scene_assets.instance_tables.is_empty() {
            let mut declarations = TokenStream::new();
            let mut embedded = BTreeMap::<Vec<u8>, Ident>::new();
            let tables: Vec<_> = scene_assets.instance_tables.iter().enumerate().map(|(index, (key, table))| {
            let bytes: Vec<_> = table.packed_words().flat_map(f32::to_le_bytes).collect();
            let name = match embedded.entry(bytes) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let name = format_ident!("__XR_INSTANCE_TABLE_{index}");
                    let bytes = buffers.bytes(entry.key());
                    declarations.extend(quote! {
                        static #name: ::std::sync::LazyLock<::xrack_runtime::InstanceTable3D> =
                            ::std::sync::LazyLock::new(|| ::xrack_runtime::InstanceTable3D::from_packed(#bytes).unwrap_or_default());
                    });
                    entry.insert(name)
                }
            };
            let name = &*name;
            quote!(#key => (*#name).clone(),)
        }).collect();
            out.extend(declarations);
            out.extend(quote! {
            #shared fn __xr_instance_table(key: &::core::primitive::str) -> ::xrack_runtime::InstanceTable3D {
                match key { #(#tables)* _ => ::xrack_runtime::InstanceTable3D::default() }
            }
        });
        }
        let uses_scene = module.operations().any(uses_scene_meshes);
        if !scene_assets.point_clouds.is_empty() || uses_scene {
            out.extend(embed_particle_points(scene_assets, buffers));
        }
        if !scene_assets.meshes.is_empty() || uses_scene {
            out.extend(embed_scene_meshes(&scene_assets.meshes, buffers)?);
        }
        if !scene_assets.textures.is_empty() || uses_scene {
            out.extend(embed_scene_textures(scene_assets, buffers)?);
        }
        if !scene_assets.material_shaders.is_empty() || uses_scene {
            let mut items = TokenStream::new();
            let shaders = scene_assets
                .material_shaders
                .iter()
                .enumerate()
                .map(|(index, (key, source))| {
                    let name = format_ident!("__XR_MATERIAL_SHADER_{index}");
                    let source = source.as_ref();
                    items.extend(quote! {
                    static #name: ::std::sync::LazyLock<::std::sync::Arc<::core::primitive::str>> =
                        ::std::sync::LazyLock::new(|| ::std::sync::Arc::from(#source));
                });
                    quote!(#key => ::core::option::Option::Some((*#name).clone()),)
                })
                .collect::<Vec<_>>();
            out.extend(items);
            out.extend(quote! {
                #shared fn __xr_material_shader(key: &::core::primitive::str)
                    -> ::core::option::Option<::std::sync::Arc<::core::primitive::str>> {
                    match key { #(#shaders)* _ => ::core::option::Option::None }
                }
            });
        }
        if !scene_assets.environments.is_empty()
            || uses_scene
            || module.operations().any(binds_scene_environment)
        {
            out.extend(embed_environments(scene_assets, buffers)?);
        }
        if !scene_assets.sky_shaders.is_empty() || uses_scene {
            let sources = scene_assets.sky_shaders.iter().map(|(url, shader)| {
            use xrack_runtime::scene3d::SkyUniformType;
            let source = shader.source.as_ref();
            let fields = shader.fields.iter().map(|field| {
                let name = &field.name;
                let kind = ident(match field.kind {
                    SkyUniformType::Bool => "Bool",
                    SkyUniformType::Int => "Int",
                    SkyUniformType::Uint => "Uint",
                    SkyUniformType::Float => "Float",
                    SkyUniformType::Vec2 => "Vec2",
                    SkyUniformType::Vec3 => "Vec3",
                    SkyUniformType::Vec4 => "Vec4",
                    SkyUniformType::Mat3 => "Mat3",
                });
                quote!(::xrack_runtime::scene3d::SkyUniformField {
                    name: ::std::string::String::from(#name),
                    kind: ::xrack_runtime::scene3d::SkyUniformType::#kind,
                })
            });
            quote!(#url => {
                static SOURCE: ::std::sync::LazyLock<::std::sync::Arc<::xrack_runtime::scene3d::SkyShader>> =
                    ::std::sync::LazyLock::new(|| ::std::sync::Arc::new(
                        ::xrack_runtime::scene3d::SkyShader::new(
                            ::std::sync::Arc::from(#source), ::std::vec![#(#fields),*]
                        )
                    ));
                ::core::option::Option::Some((*SOURCE).clone())
            },)
        });
            out.extend(quote! {
            #shared fn __xr_sky_shader(url: &::core::primitive::str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SkyShader>> {
                match url { #(#sources)* _ => ::core::option::Option::None }
            }
        });
        }
        if !scene_assets.effects.is_empty() {
            let shaders = scene_assets.effects.iter().map(|(url, source)| {
                let source = source.as_ref();
                quote!(#url => #source,)
            });
            out.extend(quote! {
            #shared fn __xr_scene_effect(url: &::core::primitive::str) -> &'static ::core::primitive::str {
                match url {
                    #(#shaders)*
                    _ => "",
                }
            }
        });
        }
    }
    if module.has_visual_cache_plan() {
        let mut gradients = BTreeSet::new();
        let mut scenes = BTreeSet::new();
        for op in module.operations() {
            collect_static_groups(op, &mut gradients, &mut scenes);
        }
        for group in gradients {
            let name = format_ident!("__XR_GRADIENT_{group}");
            out.extend(quote! {
                #shared static #name: ::std::sync::OnceLock<::xrack_runtime::Brush> =
                    ::std::sync::OnceLock::new();
            });
        }
        for group in scenes {
            let name = format_ident!("__XR_STATIC_SCENE_{group}");
            out.extend(quote! {
                ::std::thread_local! {
                    #shared static #name: ::std::cell::OnceCell<::xrack_runtime::Node> =
                        const { ::std::cell::OnceCell::new() };
                }
            });
        }
    }
    if buffers.runtime_pack.is_none() {
        if let Some(translations) = translations {
            let default = &translations.default;
            let entries = translations
                .locales
                .iter()
                .map(|(locale, text)| quote!((#locale, #text)));
            out.extend(quote! {
                ::std::thread_local! {
                    #shared static __XR_TRANSLATIONS: ::xrack_runtime::TranslationCatalog =
                        ::xrack_runtime::TranslationCatalog::new(#default, &[#(#entries),*]);
                }
            });
        }
        let bytes = fonts.iter().map(|font| buffers.bytes(font));
        out.extend(quote! {
            #[allow(dead_code)]
            #shared static __XR_FONTS: ::xrack_runtime::EmbeddedFonts =
                ::xrack_runtime::EmbeddedFonts::new(&[#(#bytes),*]);
        });
    }
    let mut markdown = BTreeMap::new();
    for (index, (source, text)) in xrack_resources::collect_markdown(module)?
        .into_iter()
        .enumerate()
    {
        let name = format_ident!("__XR_MARKDOWN_{index}");
        out.extend(styled_text::declaration(&name, &text, &shared));
        markdown.insert(source, name);
    }
    let mut image_names = BTreeMap::new();
    // In runtime-value builds each occurrence reads a logical name from
    // its unit's bank. Validate the image against the resolved set, without
    // emitting a shared static whose name depends on the sorted inventory.
    let runtime_values = outputs.as_ref().is_some_and(|u| u.runtime_values);
    for (index, (path, image)) in images.iter().enumerate() {
        let name = format_ident!("__XR_IMAGE_{index}");
        if runtime_values {
            image_names.insert(path.as_str(), name);
            continue;
        }
        if buffers.runtime_pack.is_some() {
            out.extend(quote!{
                #shared static #name: ::std::sync::LazyLock<::xrack_runtime::Image> =
                    ::std::sync::LazyLock::new(||xrack_assets().ok().and_then(|p|p.image(#path)).unwrap_or_default());
            });
        } else {
            out.extend(image::declaration(&name, image, buffers, &shared));
        }
        image_names.insert(path.as_str(), name);
    }
    let mut path_names = BTreeMap::new();
    for (index, (commands, path)) in paths.iter().chain(&missing_paths).enumerate() {
        let name = format_ident!("__XR_PATH_{index}");
        out.extend(scene_plan::path_declaration(&name, commands, path, &shared));
        path_names.insert(commands.as_str(), name);
    }
    let mut typed = BTreeSet::new();
    for op in module.operations() {
        world_operands(op, &mut typed)?;
    }
    let mut records = BTreeMap::new();
    let mut enum_types = BTreeMap::new();
    for op in module
        .operations()
        .filter(|op| op.kind() == OperationKind::RecordDecl)
    {
        let RecordDeclRef {
            name,
            fields,
            variants,
        } = RecordDeclRef::from_operation(op)?;
        emit_record_type(&mut out, name, &fields, &variants)?;
        if let Some(units) = &mut outputs {
            units.export_record(ident(name));
        }
        if !variants.is_empty() {
            enum_types.insert(name, variants);
        }
        records.insert(name, fields);
    }
    out.extend(item_api::record_codecs(module, false)?);
    native::adapters(&mut out, typed, &records, &enum_types)?;
    let AliasGraphs {
        properties: alias_graphs,
        callbacks: callback_graphs,
    } = AliasGraphs::from_module(module)?;
    let mut pending: Vec<_> = module.operations().collect();
    let initialize_once = std::iter::from_fn(|| {
        let op = pending.pop()?;
        pending.extend(op.children());
        Some(op)
    })
    .any(|op| {
        op.kind() == OperationKind::Property && op.attribute("mode") == Some("once")
            || op.kind() == OperationKind::Bind && op.attribute("initial") == Some("true")
    });
    out.extend(globals::registry(
        &globals,
        &shared,
        with_locale,
        with_appearance,
        initialize_once,
    )?);
    if let Some(units) = &mut outputs
        && let Some(cache) = &mut units.cache
    {
        let names = |map: &BTreeMap<&str, Ident>| {
            map.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        cache.begin(
            module,
            units::Environment {
                entry: entry_file.into(),
                common: units.common.to_string(),
                plan: units.plan.clone(),
                records: module
                    .operations()
                    .filter(|op| op.kind() == OperationKind::RecordDecl)
                    .map(|op| op.definition_bytes())
                    .collect(),
                images: names(&image_names),
                runtime_values,
                paths: names(&path_names),
                markdown: names(&markdown),
                initialize_once,
                visual_cache: module.has_visual_cache_plan(),
                fonts: !fonts.is_empty(),
                locale: with_locale,
                appearance: with_appearance,
                translations: translations.is_some(),
            },
            &alias_graphs,
            &callback_graphs,
        )?;
    }
    for op in module.operations().filter(|op| {
        !matches!(
            op.kind(),
            OperationKind::RecordDecl | OperationKind::Font | OperationKind::TranslationCatalog
        )
    }) {
        let alias_graph = alias_graphs
            .get(op.attr("sym_name")?)
            .ok_or("missing component alias graph")?;
        let callback_graph = callback_graphs
            .get(op.attr("sym_name")?)
            .ok_or("missing callback alias graph")?;
        let root = op
            .children_of(OperationKind::Element)
            .next()
            .ok_or("component has no root element")?;
        let symbol = op.attr("sym_name")?;
        let cache_key = if let Some(units) = &mut outputs {
            let key = units.key(symbol, op)?;
            if let Some(key) = &key
                && units.replay(symbol, key)?
            {
                continue;
            }
            key
        } else {
            None
        };
        let external = outputs
            .as_ref()
            .map(|u| u.external(symbol))
            .transpose()?
            .unwrap_or(false);
        let mut generator = Generator {
            panel_plan: outputs
                .as_deref()
                .map(|u| &u.plan)
                .filter(|plan| !plan.panels().is_empty()),
            root_bindings: BTreeMap::new(),
            bank: outputs
                .as_ref()
                .map(|u| u.bank(symbol))
                .transpose()?
                .flatten(),
            link: units::link_visibility(external),
            initialize_once,
            component_name: symbol,
            root_key: element_key(root)?,
            alias_graphs: &alias_graphs,
            alias_graph,
            elements: BTreeMap::new(),
            callback_graphs: &callback_graphs,
            callback_graph,
            instance_handlers: Vec::new(),
            records: &records,
            enums: &enum_types,
            instances: BTreeMap::new(),
            analysis: ComponentAnalysis::from_component(
                op,
                &alias_graphs,
                &callback_graphs,
                module.has_visual_cache_plan(),
            )?,
            element_properties: Vec::new(),
            unlinked_controls: Vec::new(),
            record_combos: BTreeMap::new(),
            picker_popups: Vec::new(),
            tables: Vec::new(),
            standard_tables: BTreeMap::new(),
            row_height_views: BTreeSet::new(),
            sectioned_lists: BTreeSet::new(),
            section_headers: BTreeMap::new(),
            combo_options: BTreeMap::new(),
            splits: Vec::new(),
            trees: BTreeMap::new(),
            stacks: BTreeMap::new(),
            actions: BTreeMap::new(),
            timers: Vec::new(),
            animated_images: Vec::new(),
            media_players: Vec::new(),
            native_dialogs: Vec::new(),
            mesh_loaders: Vec::new(),
            focus_targets: BTreeSet::new(),
            button_press_targets: BTreeSet::new(),
            button_checked_targets: BTreeSet::new(),
            toggle_state_targets: BTreeSet::new(),
            numeric_read_targets: BTreeSet::new(),
            combo_state_targets: BTreeSet::new(),
            combo_popup_targets: BTreeSet::new(),
            range_position_targets: BTreeMap::new(),
            radio_read_groups: BTreeSet::new(),
            navigation_read_groups: BTreeSet::new(),
            repeated_buttons: BTreeSet::new(),
            button_animation_targets: BTreeSet::new(),
            text_selection_targets: BTreeSet::new(),
            text_command_targets: BTreeSet::new(),
            text_validation_targets: BTreeSet::new(),
            pointer_targets: BTreeSet::new(),
            viewport_targets: BTreeSet::new(),
            view_count_targets: BTreeSet::new(),
            list_selection_info_targets: BTreeSet::new(),
            list_selection_command_targets: BTreeSet::new(),
            list_selection_targets: BTreeSet::new(),
            key_scroll_targets: BTreeSet::new(),
            view_empty_state_owners: BTreeMap::new(),
            source_scroll_targets: BTreeSet::new(),
            geometry_targets: BTreeSet::new(),
            area_2d_targets: BTreeSet::new(),
            scene_view_targets: BTreeSet::new(),
            scene_item_targets: BTreeSet::new(),
            scene_texture_size_targets: BTreeSet::new(),
            text_view_targets: BTreeMap::new(),
            spatial_pose_targets: BTreeSet::new(),
            camera_2d_targets: BTreeSet::new(),
            physics_body_targets: BTreeSet::new(),
            spatial_bounds_targets: BTreeMap::new(),
            render_stats_targets: BTreeSet::new(),
            bound_viewports: Vec::new(),
            scroll_observers: BTreeSet::new(),
            secondary_windows: Vec::new(),
            popups: Vec::new(),
            visuals: VisualScope::default(),
            repeat_invariants: Vec::new(),
            repeat_subexpressions: Vec::new(),
            use_visual_plan: module.has_visual_cache_plan(),
            images: &image_names,
            markdown: &markdown,
            paths: &path_names,
            entry_file,
            trace_entry: op.source_file().unwrap_or(entry_file),
            statement_files: RefCell::default(),
            with_fonts: !fonts.is_empty(),
            with_locale,
            with_appearance,
            globals: &globals,
            global_uses: Default::default(),
            has_translation_catalog: translations.is_some(),
        };
        generator.index(op, None)?;
        if let Some(root) = op.children_of(OperationKind::Element).next() {
            let mut visuals = VisualScope::default();
            generator.index_visual_bindings(root, &mut visuals, &mut 0, None)?;
            for &action in generator.actions.values() {
                generator.index_visual_bindings(action, &mut visuals, &mut 0, None)?;
            }
            for &timer in &generator.timers {
                generator.index_visual_bindings(timer, &mut visuals, &mut 0, None)?;
            }
            for &effect in generator
                .media_players
                .iter()
                .filter(|effect| effect.require_item_kind() == Ok(ItemKind::SoundEffect))
            {
                generator.index_visual_bindings(effect, &mut visuals, &mut 0, None)?;
            }
            for &binding in &generator.repeat_invariants {
                generator.index_visual_binding(binding, &mut visuals)?;
            }
            for &(group, definition) in &generator.repeat_subexpressions {
                visuals.index_value(VisualCacheKey::Planned(group), definition)?;
            }
            generator.visuals = visuals;
        }
        if !external && generator.panel_plan.is_some_and(|plan| plan.split_root) {
            generator.plan_root_bindings(op, root)?;
        }
        let mut api = TokenStream::new();
        let mut tokens = generator.component(op, &mut api)?;
        let registration = generator.emit_root_bindings(op, &mut api, &mut tokens)?;
        tokens.extend(generator.global_accessors(op)?);
        let mut component = generator.statement_macros();
        component.extend(tokens);
        let tokens = component;
        if let Some(units) = &mut outputs {
            if let Some(key) = cache_key {
                units.remember(symbol, key, &tokens, &api, &registration)?;
            }
            units.registration.extend(registration);
            units.contracts.extend(api);
            units.component(symbol, tokens)?;
        } else {
            out.extend(tokens);
        }
    }
    Ok(out)
}

/// AOT and live bindings expose the same Rust structs and enum variants.
fn emit_record_type(
    out: &mut TokenStream,
    name: &str,
    fields: &[Parameter],
    variants: &[xrack_syntax::ast::EnumVariantSchema],
) -> Result<(), String> {
    let rust_name = ident(name);
    // A selected SDK component can import an entire family of record types.
    // Some are public solely as schema dependencies in a private user module.
    let imported = name
        .starts_with("XrImport")
        .then(|| quote!(#[allow(dead_code)]));
    let restrict = |field: TokenStream, ty: &Type| match ty {
        Type::Record(_) => quote!(::xrack_runtime::ReadOnlyRecord::make_read_only(#field);),
        Type::RecordList(_) => quote!(*#field = (#field).read_only_records();),
        Type::TouchPoints => TokenStream::new(),
        ty if ty.list_item().is_some() => quote!(*#field = (#field).read_only();),
        _ => TokenStream::new(),
    };
    if let Some(first) = variants.first() {
        use xrack_syntax::ast::EnumShape;
        let declarations = variants.iter().map(|variant| {
            let name = ident(&variant.name);
            let types = variant.fields.iter().map(|field| ty(&field.ty));
            match variant.shape {
                EnumShape::Unit => quote!(#name),
                EnumShape::Tuple => quote!(#name(#(#types),*)),
                EnumShape::Named => {
                    let names = variant.fields.iter().map(|field| ident(&field.name));
                    quote!(#name { #(#names: #types),* })
                }
            }
        });
        let tags = variants.iter().enumerate().map(|(index, variant)| {
            let name = ident(&variant.name);
            let index = Literal::i64_unsuffixed(index as i64);
            let pattern = match variant.shape {
                EnumShape::Unit => quote!(Self::#name),
                EnumShape::Tuple => quote!(Self::#name(..)),
                EnumShape::Named => quote!(Self::#name { .. }),
            };
            quote!(#pattern => #index)
        });
        let values = first
            .fields
            .iter()
            .map(|field| {
                (
                    ident(&field.name),
                    quote!(::core::default::Default::default()),
                )
            })
            .collect::<Vec<_>>();
        let default = enum_variant_tokens(&format_ident!("Self"), first, &values)?;
        let mut read_only = Vec::new();
        let sizes = variants
            .iter()
            .map(|variant| {
                let bindings: Vec<_> = variant
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(index, field)| {
                        let binding = format_ident!("__xr_field_{index}");
                        (ident(&field.name), quote!(#binding))
                    })
                    .collect();
                let pattern = enum_variant_tokens(&format_ident!("Self"), variant, &bindings)?;
                let guards = variant
                    .fields
                    .iter()
                    .zip(&bindings)
                    .map(|(field, (_, binding))| restrict(binding.clone(), &field.ty));
                read_only.push(quote!(#pattern => { #(#guards)* }));
                let sizes =
                    variant
                        .fields
                        .iter()
                        .zip(bindings)
                        .filter_map(|(field, (_, binding))| {
                            table_history_payload_size(binding, &field.ty)
                        });
                Ok(quote!(#pattern => 0usize #(.saturating_add(#sizes))*))
            })
            .collect::<Result<Vec<_>, String>>()?;
        out.extend(quote! {
            #imported
            #[allow(non_camel_case_types, non_snake_case)]
            #[derive(Clone, Debug, PartialEq)]
            pub enum #rust_name { #(#declarations),* }

            impl ::xrack_runtime::ReadOnlyRecord for #rust_name {
                fn make_read_only(&mut self) {
                    match self { #(#read_only),* }
                }
            }

            impl ::core::default::Default for #rust_name {
                fn default() -> Self { #default }
            }

            impl ::xrack_runtime::TableHistoryPayload for #rust_name {
                fn history_payload_bytes(&self) -> ::core::primitive::usize {
                    match self { #(#sizes),* }
                }
            }

            impl #rust_name {
                #[allow(dead_code)]
                fn __xr_discriminant(&self) -> ::core::primitive::i64 {
                    match self { #(#tags),* }
                }
            }
        });
    } else {
        let names = fields.iter().map(|field| ident(&field.name));
        let types = fields.iter().map(|field| ty(&field.ty));
        let guards = fields.iter().map(|field| {
            let name = ident(&field.name);
            restrict(quote!(&mut self.#name), &field.ty)
        });
        let sizes = fields.iter().filter_map(|field| {
            let name = ident(&field.name);
            table_history_payload_size(quote!(&self.#name), &field.ty)
        });
        out.extend(quote! {
            #imported
            #[allow(non_camel_case_types)]
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct #rust_name { #(pub #names: #types),* }

            impl ::xrack_runtime::ReadOnlyRecord for #rust_name {
                fn make_read_only(&mut self) { #(#guards)* }
            }

            impl ::xrack_runtime::TableHistoryPayload for #rust_name {
                fn history_payload_bytes(&self) -> ::core::primitive::usize {
                    0usize #(.saturating_add(#sizes))*
                }
            }
        });
    }
    Ok(())
}
