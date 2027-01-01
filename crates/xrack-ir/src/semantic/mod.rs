//! Resolve names, check types and bindings, and lower validated components to HIR.

use crate::model as ir;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use xrack_syntax::builtins::ItemKind;
use xrack_syntax::{
    ast::{self as ast, Diagnostic, ExprKind, Member, Span, Type},
    builtins::{self, FunctionKind, MathFunction},
};

mod animation;
mod callbacks;
mod calls;
mod coercion;
mod component;
mod controls;
mod dependencies;
mod incremental;
pub(crate) use incremental::AnalysisCache;
pub use incremental::CheckedComponent;
mod dynamic;
mod effects;
mod element;
mod enums;
mod events;
mod expressions;
mod functions;
mod geometry;
mod placement;
mod properties;
mod reads;
mod records;
mod registration;
mod resolution;
mod scene_records;
mod statements;
mod states;
mod table_clipboard;
mod templates;
mod validation;

use animation::lower_animation;
pub use animation::{
    animation_target_error, conflicts_with_binding, control_binding_conflict,
    item_animation_target_error, item_control_binding_conflict, item_relative_size, relative_size,
};
pub use callbacks::control_alias_type;
use callbacks::{
    as_property, event_relay, lower_callable, lower_local_callbacks, property, resolve_callbacks,
};
use coercion::{
    FONT_FIELDS, binary, coerce, default, dynamic_member_name, expression_as, gradient_stops,
    promote, string_literal_spelling, stringify,
};
use component::{
    CANVAS_RESOURCE_DIRECTORY, canvas_source_directory, component, has_canvas_resource_directory,
};
use controls::{
    box_shadow_type, focus_target_kind, has_scroll_target, item_scroll_control,
    item_viewport_property, keyed_row_view, picker_popup, playback_property, row_height_view,
    row_visibility_view, scroll_control, table_view, text_input, viewport_property,
    window_observed_property,
};
pub use controls::{
    button_checked_property, combo_popup_property, combo_state_property, content_viewport,
    control_part_parents, delegate_base, flick_motion_property, focus_property, hover_property,
    is_builtin, item_combo_popup_property, item_content_viewport, item_control_part_parents,
    item_delegate_base, item_flick_motion_property, item_focus_property, item_hover_property,
    item_is_builtin, item_list_selection_property, item_media_object_read_type,
    item_range_position_property, item_row_key_view, item_row_selection_view,
    item_scroll_state_property, item_scroll_view_bar_metric, item_scroll_visual_property,
    item_selection_list, item_table_history_property, item_table_selection_property,
    item_table_sort_property, item_text_command_property, item_text_selection_property,
    item_touch_area_property, item_view_count_property, item_viewport_kind,
    list_selection_property, media_object_read_type, media_read_type, navigation_active_property,
    numeric_control_property, radio_checked_property, range_position_property, row_key_view,
    row_selection_view, scale_rotate_property, scroll_state_property, scroll_view_bar_metric,
    scroll_visual_property, selection_list, swipe_property, table_history_property,
    table_selection_property, table_sort_property, text_command_property, text_selection_property,
    toggle_state_property, touch_area_property, view_count_property, viewport_kind,
    viewport_offset_property, window_status_property,
};
use dependencies::{Dependencies, binding_scope, check_composition, check_cycles};
pub use dependencies::{dependency_cycle, qualify_global_dependency};
use element::element;
use enums::{
    bind_enum_local, enum_case, enum_case_name, enum_definition, enum_parameter,
    enum_pattern_fields, enum_variant, match_enum,
};
pub use events::{
    builtin_event, event_parameters, event_return_type, item_builtin_event, item_event_parameters,
    item_event_return_type, linked_action_owns_handler, linked_action_owns_property,
    supports_linked_action,
};
use events::{control_event, scene_repeater_delegate};
use expressions::expression;
use functions::{
    builtin_arguments, format_call, math_call, model_call, physics_call, validate_canvas_commands,
    validate_canvas_snapshot_source,
};
pub use geometry::{
    anchor_placement_allowed, anchor_size_warnings, anchor_target_lines, geometry_owner,
    geometry_property, is_anchor_property, is_window, item_geometry_owner, item_is_window,
    layout_item_property, layout_item_property_names,
};
use geometry::{
    anchor_reference, content_geometry_owner, geometry_property_for, item_pane,
    spatial_pose_property_for,
};
use placement::{inherit, register_placed_scopes, specialize_filled_rows};
pub use properties::{
    BindingTarget, BuiltinProperty, binding_target, builtin_property, builtin_property_info,
    builtin_read_only_property, item_builtin_property, two_way_type,
};
use records::{record_field_type, validate_records};
use scene_records::{
    validate_animation_layers, validate_camera_projection, validate_capture_material,
    validate_capture_models, validate_capture_pipeline_state, validate_capture_shader_constants,
    validate_collision_shapes, validate_instance_channels, validate_model_selection,
    validate_random_instance_settings, validate_scene_effect_list, validate_scene_geometry_record,
    validate_scene_material, validate_scene_material_slots, validate_scene_model,
    validate_scene_record_fields, validate_scene_record_list_type, validate_scene_records,
    validate_shader_texture_inputs, validate_shader_uniform_record, validate_skin_joints,
};
use statements::{discarded_call, statement_block};
use states::lower_states;
pub use states::{
    item_state_property, item_visual_state_target, state_property, visual_state_target,
};
use table_clipboard::custom_clipboard_paste;
use templates::{
    check_standard_column, check_table_display_field, check_view_record_field,
    collect_table_column_fields, is_record_projection, lower_model_columns, record_combo,
    row_editor_type, standard_list_role, validate_template, validate_visual_template,
};
pub use templates::{
    combo_option_inputs, day_cell_inputs, item_visual_template_inputs, section_header_inputs,
    split_handle_inputs, tumbler_option_inputs, visual_template_inputs, visual_template_item,
};
use validation::{
    check_element_type, contains_element, exclusive_binding, key, named_binding, native_dialog,
    non_exclusive_group, swipe_slot, validate_swipe_delegate, validate_table,
};
pub use validation::{item_nonvisual_element, native_dialog_property, nonvisual_element};

pub use crate::debug_hir::analyze;

type Result<T> = std::result::Result<T, Diagnostic>;

/// Reserved repeat parameter used for the single row of a Loader candidate.
pub const LOADER_REPEAT_ITEM: &str = "_";
pub const LOADER_SELECTED: &str = "__loader_selected";
pub const LOADER_SOURCE: &str = "__loader_source";
pub const LOADER_ASYNC: &str = "__loader_async";
pub(crate) const LOADER3D_SCENE_CALL: &str = "$loader-3d-scene";
pub(crate) const LOADER3D_EXTERNAL_SCENE_CALL: &str = "$loader-3d-external-scene";
pub(crate) const LOADER3D_PROGRESS_CALL: &str = "$loader-3d-progress";
pub(crate) const LOADER_MOUNTED_CALL: &str = "$loader-mounted";
pub(crate) const LOADER_EXTERNAL_STATUS_CALL: &str = "$loader-external-status";
pub(crate) const REPEATER_3D_COUNT_CALL: &str = "$repeater-3d-count";
pub(crate) const REPEATER_3D_SCENE_CALL: &str = "$repeater-3d-scene";
pub(crate) const LOADER_SCENE_CALL: &str = "$loader-scene";
pub(crate) const LOADER_EXTERNAL_SCENE_CALL: &str = "$loader-external-scene";

fn fail<T>(span: Span, message: impl Into<String>) -> Result<T> {
    Err(Diagnostic::new(span, message.into()))
}

pub fn rust_name(name: &str) -> String {
    name.replace('-', "_")
}

pub fn is_reserved_identifier(name: &str) -> bool {
    matches!(name, "_" | "self" | "Self" | "super" | "crate" | "root") || name.starts_with("__")
}

pub(crate) fn check_name(name: &str, span: Span) -> Result<()> {
    if is_reserved_identifier(&rust_name(name)) {
        return fail(span, format!("reserved identifier `{name}`"));
    }
    Ok(())
}

/// The resolved target of a visual element declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoweredElementKind {
    Builtin(ItemKind),
    Component(String),
}

impl LoweredElementKind {
    pub fn name(&self) -> &str {
        match self {
            Self::Builtin(kind) => kind.name(),
            Self::Component(symbol) => symbol,
        }
    }

    fn builtin(&self) -> Option<ItemKind> {
        match self {
            Self::Builtin(kind) => Some(*kind),
            Self::Component(_) => None,
        }
    }
}

/// Validated members of one source component, in lowering order.
#[derive(Clone)]
pub enum LoweredMember {
    Property(ir::Property),
    Callback(ir::Callback),
    InstanceHandler(ir::Callback),
    ClipboardPaste(ir::ClipboardPaste),
    BeginElement {
        kind: LoweredElementKind,
        layout_target: Option<String>,
        nonvisual: bool,
        delegate: Option<String>,
        id: Option<String>,
        key: String,
        span: Span,
    },
    Binding(ir::Binding),
    ActionRef {
        owner: String,
        span: Span,
    },
    ActionGroupRef {
        membership: ir::ActionGroupRef,
        span: Span,
    },
    ScrollTarget {
        target: String,
        span: Span,
    },
    SplitFill {
        target: String,
        span: Span,
    },
    RadioGroupRef {
        group: String,
        span: Span,
    },
    CheckGroupRef {
        group: String,
        property: &'static str,
        span: Span,
    },
    InstanceLayout(ir::Binding),
    Condition(ir::Expr),
    ControlLink(ir::Binding),
    InstanceLink(ir::Binding),
    RowLink(ir::Binding),
    Animation(ir::Animation),
    StateSelection(ir::StateSelection),
    StateBinding(ir::StateBinding),
    StateTiming(ir::StateTiming),
    AccessibleLabel {
        target: String,
        span: Span,
    },
    InitialFocus {
        target: String,
        span: Span,
    },
    Repeat {
        model: ir::Expr,
        item: String,
        index: Option<String>,
    },
    Handler(ir::Callback),
    EndElement,
}

/// A source reference resolved by the same rules that lower the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolReference {
    pub usage: Span,
    pub spelling: String,
    /// Index of the referenced identifier in a dotted name.
    pub segment: usize,
    pub declaration: Span,
    pub name: String,
}

type SymbolReferences = std::rc::Rc<std::cell::RefCell<Vec<SymbolReference>>>;

pub fn resolve_symbols(
    doc: &ast::Document,
) -> std::result::Result<Vec<SymbolReference>, Vec<Diagnostic>> {
    let references = SymbolReferences::default();
    let doc = crate::declare_handles(doc);
    analyze_components(&doc, Some(references.clone()), None)?;
    Ok(std::rc::Rc::unwrap_or_clone(references).into_inner())
}

/// Hand off each component only after its names, types and bindings are valid.
pub fn for_each_component(
    doc: &ast::Document,
    mut emit: impl FnMut(&ast::Component, Vec<LoweredMember>),
) -> std::result::Result<(), Vec<Diagnostic>> {
    for checked in analyze_components(doc, None, None)? {
        let (component, members) = checked.into_parts();
        emit(&component, members);
    }
    Ok(())
}

/// Keep lowered bodies immutable until all composition checks have passed.
pub(crate) fn check_components(
    doc: &ast::Document,
    cache: Option<&mut AnalysisCache>,
) -> std::result::Result<Vec<CheckedComponent>, Vec<Diagnostic>> {
    analyze_components(doc, None, cache)
}

fn analyze_components(
    doc: &ast::Document,
    references: Option<SymbolReferences>,
    cache: Option<&mut AnalysisCache>,
) -> std::result::Result<Vec<CheckedComponent>, Vec<Diagnostic>> {
    if !doc.imports.is_empty() {
        return Err(vec![Diagnostic::new(
            doc.imports[0].span,
            "resolve imports before semantic analysis".into(),
        )]);
    }
    let records = validate_records(doc).map_err(|error| vec![error])?;
    let definitions: BTreeMap<_, _> = doc
        .components
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    if let Some(references) = &references {
        for record in &doc.records {
            for field in &record.fields {
                if let Type::Record(name) = &field.ty
                    && let Some(target) = records.get(name.as_ref())
                {
                    references.borrow_mut().push(SymbolReference {
                        usage: field.type_span,
                        spelling: String::new(),
                        segment: 0,
                        declaration: target.span,
                        name: target.name.clone(),
                    });
                }
            }
        }
        for component in &doc.components {
            if let Some(base) = definitions.get(component.base.as_str()) {
                references.borrow_mut().push(SymbolReference {
                    usage: component.base_span,
                    spelling: String::new(),
                    segment: 0,
                    declaration: base.span,
                    name: base.name.clone(),
                });
            }
        }
    }
    let mut inherited = BTreeMap::new();
    let mut active = BTreeSet::new();
    let mut components = doc
        .components
        .iter()
        .map(|c| {
            inherit(
                c,
                &definitions,
                &mut inherited,
                &mut active,
                references.as_ref(),
            )
        })
        .collect::<Result<Vec<_>>>()
        .map_err(|error| vec![error])?;
    let mut names = BTreeSet::new();
    let mut definitions = BTreeMap::new();
    let mut errors = Vec::new();
    for c in &mut components {
        callbacks::place_signal_listeners(c).map_err(|error| vec![error])?;
        callbacks::declare_observers(c).map_err(|error| vec![error])?;
    }
    for c in &components {
        if !names.insert(rust_name(&c.name)) {
            errors.push(Diagnostic::new(
                c.span,
                format!("duplicate component `{}`", c.name),
            ));
        } else {
            definitions.insert(c.name.as_str(), c);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    for component in &components {
        crate::spatial::verify(component, &definitions).map_err(|error| vec![error])?;
        crate::loader::verify_scene_components(component, &definitions)
            .map_err(|error| vec![error])?;
    }
    for component in &mut components {
        crate::loader::elaborate(component).map_err(|error| vec![error])?;
    }
    let row_content = specialize_filled_rows(&mut components, &records)?;
    let placed = crate::slots::place(components, row_content).map_err(|error| vec![error])?;
    let definitions: BTreeMap<_, _> = placed
        .iter()
        .map(|placed| (placed.component.name.as_str(), &placed.component))
        .collect();
    let mut scopes = register_placed_scopes(&placed, &definitions, &records, references)?;
    let callbacks = std::rc::Rc::new(resolve_callbacks(&scopes).map_err(|error| vec![error])?);
    let reusable = cache
        .as_ref()
        .map(|memo| memo.candidates(doc, &placed, &scopes))
        .unwrap_or_default();
    enum Body {
        Fresh(Vec<LoweredMember>),
        Reused(CheckedComponent),
    }
    let mut bodies = Vec::with_capacity(placed.len());
    for placed in &placed {
        let c = &placed.component;
        let Some(mut scope) = scopes.remove(c.name.as_str()) else {
            errors.push(Diagnostic::new(
                c.span,
                format!("missing scope for component {}", c.name),
            ));
            continue;
        };
        if let Some(memo) = &cache
            && reusable.contains(&c.name)
            && let Some(checked) = memo.get(&c.name)
        {
            bodies.push(Body::Reused(checked));
            continue;
        }
        scope.callback_catalog = Some(callbacks.clone());
        match ActionGroups::resolve(&scope.owners) {
            Ok(groups) => scope.action_groups = std::rc::Rc::new(groups),
            Err(error) => {
                errors.push(error);
                continue;
            }
        }
        match component(c, scope) {
            Ok(members) => bodies.push(Body::Fresh(members)),
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    drop(scopes);
    let validated: Vec<_> = placed
        .into_iter()
        .zip(bodies)
        .map(|(syntax, body)| match body {
            Body::Fresh(members) => CheckedComponent::new(syntax, members),
            Body::Reused(checked) => checked,
        })
        .collect();
    check_composition(&validated, &doc.source_files).map_err(|error| vec![error])?;
    if let Some(memo) = cache {
        memo.publish(doc, &validated, reusable);
    }
    Ok(validated)
}

#[derive(Clone)]
struct Owner<'a> {
    properties: BTreeMap<&'a str, &'a ast::Property>,
    callbacks: BTreeMap<&'a str, &'a ast::Callback>,
    parent: Option<String>,
    instance: bool,
    nonvisual: bool,
    placement: Option<&'a ast::PlacementScope>,
    kind: String,
    members: &'a [Member],
    repeated: bool,
    span: Span,
}

#[derive(Clone, Default)]
struct StateTarget {
    bindings: Vec<ir::StateBinding>,
    timings: Vec<ir::StateTiming>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowTemplate {
    Table,
    Tree,
    List,
}

#[derive(Clone, Default)]
struct Scope<'a> {
    // Each nested expression or handler forks a scope. The component-wide
    // indices are read-only after registration except for local filters.
    // Keep lexical bindings independent and copy the indices only on write.
    owners: Rc<BTreeMap<String, Owner<'a>>>,
    parameters: BTreeMap<String, Type>,
    parameter_sites: BTreeMap<String, Span>,
    loop_locals: BTreeSet<String>,
    let_locals: BTreeMap<String, String>,
    mutable_locals: BTreeSet<String>,
    in_loop: bool,
    return_type: Option<Type>,
    enum_locals: BTreeMap<String, ir::Expr>,
    slot_aliases: BTreeMap<String, String>,
    effects_allowed: bool,
    writable_row: Option<String>,
    row_template: Option<RowTemplate>,
    repeat_source: Option<RepeatSource>,
    records: Rc<BTreeMap<&'a str, &'a ast::RecordDef>>,
    definitions: Option<&'a BTreeMap<&'a str, &'a ast::Component>>,
    state_targets: Rc<BTreeMap<String, StateTarget>>,
    component_name: &'a str,
    global: bool,
    placement_names: &'a [crate::slots::Names],
    caller_scope: Option<(&'a ast::PlacementCaller, String)>,
    callback_catalog: Option<std::rc::Rc<CallbackCatalog>>,
    action_groups: std::rc::Rc<ActionGroups>,
    combo_type_stack: std::rc::Rc<std::cell::RefCell<BTreeSet<String>>>,
    references: Option<SymbolReferences>,
}

#[derive(Default)]
struct ActionGroups {
    members: BTreeMap<String, ir::ActionGroupRef>,
    initial: BTreeMap<String, String>,
}

impl ActionGroups {
    fn resolve(owners: &BTreeMap<String, Owner<'_>>) -> Result<Self> {
        let mut groups = Self::default();
        let mut values = BTreeMap::<&str, BTreeSet<String>>::new();
        for (id, action) in owners.iter().filter(|(_, action)| action.kind == "Action") {
            let attachment = named_binding(action.members, "group");
            let inline = action
                .parent
                .as_deref()
                .filter(|parent| owners[*parent].kind == "ActionGroup");
            let group = if let Some(binding) = attachment {
                if inline.is_some() {
                    return fail(
                        binding.span,
                        "Action already belongs to its enclosing ActionGroup",
                    );
                }
                let ExprKind::Reference(group) = &binding.value.kind else {
                    return fail(binding.span, "group requires the id of an ActionGroup");
                };
                if binding.two_way
                    || !owners
                        .get(group)
                        .is_some_and(|owner| owner.kind == "ActionGroup")
                {
                    return fail(binding.span, "group requires the id of an ActionGroup");
                }
                group.as_str()
            } else if let Some(group) = inline {
                group
            } else {
                continue;
            };
            let value_binding = named_binding(action.members, "value");
            let value = if let Some(binding) = value_binding {
                let ExprKind::Literal {
                    value,
                    ty: Type::String,
                } = &binding.value.kind
                else {
                    return fail(
                        binding.span,
                        "Action value requires a nonempty string literal",
                    );
                };
                let value: String = serde_json::from_str(value)
                    .map_err(|error| Diagnostic::new(binding.span, error.to_string()))?;
                if binding.two_way || value.is_empty() {
                    return fail(
                        binding.span,
                        "Action value requires a nonempty string literal",
                    );
                }
                value
            } else {
                id.clone()
            };
            if !values.entry(group).or_default().insert(value.clone()) {
                return fail(
                    value_binding.map_or(action.span, |binding| binding.span),
                    format!("duplicate ActionGroup value `{value}`"),
                );
            }
            let group_members = owners[group].members;
            if !non_exclusive_group(group_members)
                && let Some(binding) = named_binding(action.members, "checked")
            {
                let ExprKind::Literal {
                    value: checked,
                    ty: Type::Bool,
                } = &binding.value.kind
                else {
                    return fail(
                        binding.span,
                        "exclusive Action checked requires a literal; bind ActionGroup current-value for shared state",
                    );
                };
                if binding.two_way {
                    return fail(
                        binding.span,
                        "bind ActionGroup current-value for shared state",
                    );
                }
                if checked == "true"
                    && (named_binding(group_members, "current-value").is_some()
                        || groups.initial.insert(group.into(), value.clone()).is_some())
                {
                    return fail(
                        binding.span,
                        "exclusive ActionGroup requires a single initial selection",
                    );
                }
            }
            groups.members.insert(
                id.clone(),
                ir::ActionGroupRef {
                    group: group.into(),
                    value,
                },
            );
        }
        Ok(groups)
    }
}

#[derive(Clone)]
struct RepeatSource {
    item: String,
    owner: String,
    property: Option<(String, Span)>,
}

type CallbackKey = (String, String, String);
type CallbackCatalog = BTreeMap<CallbackKey, ResolvedCallback>;

fn callback_key(component: &str, owner: &str, name: &str) -> CallbackKey {
    (component.into(), owner.into(), name.into())
}

#[derive(Clone)]
struct ResolvedCallback {
    signature: ast::Callback,
    target: Option<ir::CallbackRef>,
    builtin: bool,
}

struct RecordCombo {
    model: ir::Expr,
    value_type: Type,
}

#[test]
fn nested_scope_registration_preserves_sibling_owners() {
    let mut parent = Scope::default();
    let definitions = BTreeMap::new();
    parent
        .register(
            &definitions,
            &[],
            "Rectangle",
            "root",
            None,
            Span::default(),
            None,
        )
        .unwrap();
    let mut nested = parent.clone();
    let sibling = parent.clone();
    assert!(Rc::ptr_eq(&nested.owners, &sibling.owners));
    assert!(Rc::ptr_eq(&nested.records, &sibling.records));
    nested
        .register(
            &definitions,
            &[],
            "Text",
            "label",
            Some("root"),
            Span::default(),
            None,
        )
        .unwrap();
    assert!(nested.owners.contains_key("label"));
    assert!(!sibling.owners.contains_key("label"));
    assert!(Rc::ptr_eq(&sibling.owners, &parent.owners));
    assert!(Rc::ptr_eq(&nested.records, &parent.records));
    assert!(!Rc::ptr_eq(&nested.owners, &parent.owners));
}
