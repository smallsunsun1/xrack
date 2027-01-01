use crate::{
    BTreeMap, BTreeSet, Error, Expr, Expression, Function, ImageAsset, LoadedFonts,
    LoadedVectorPath, Member, Node, Program, PropertyDef, Rc, RecordField, RecordSchema,
    RecordSchemas, RecordVariant, Result, SpatialBoundsProperty, StateSelector, StaticCache,
    TranslationCatalog, Value, ValueType, debugger, viewport,
    visual_cache::{VisualBindings, repeat_scope},
};
use std::{cell::RefCell, collections::HashMap};
use xrack_mlir::OperationKind;
use xrack_mlir::{
    AliasGraphs, AnimationRef, ComponentAnalysis, GradientRef, Module, OperationRef,
    RecordComboRef, RecordDeclRef, RecordUpdateRef, RepeatRef, StackRead, StandardTableRef,
    StateCaseRef, TableClipboardRef, TablePasteRef, TranslationRef, TreeViewRef, ValueRef,
};
use xrack_resources::visual::{
    ControlDefault, ControlLiteral, control_default, controlled_properties,
    default_combo_edit_text, table_history_item, table_option_configured,
};
use xrack_runtime::ItemKind;
use xrack_runtime::{self as runtime, Percent};
use xrack_syntax::{
    ast::{Parameter, Type},
    builtins::{ColorFunction, GeometryFunction, MathFunction, PhysicsFunction, StringFunction},
};

mod assets;
mod definition;
mod element;
mod expressions;
mod field;
pub(crate) use field::FieldReader;
mod functions;
mod literal;
mod parameters;
mod properties;
mod reads;
mod records;
mod statements;
mod values;

use properties::property_id;
pub(super) use values::default_value;
use values::{kind, literal, load_control, prepare_literal_properties};
/// Load XR dialect text without consulting the filesystem.
pub fn load_mlir(source: &str) -> Result<Program> {
    let module = Module::parse(source).map_err(Error::Invalid)?;
    // Match the file-backed pipeline, which validates translations before
    // the optimizer can remove calls in unused branches.
    xrack_resources::check_missing_translation_catalog(&module).map_err(Error::Invalid)?;
    Program::from_module(&module.optimize().map_err(Error::Invalid)?)
}

pub(crate) struct SourceContext<'a> {
    pub interface: Option<xrack_mlir::HostInterface>,
    pub filename: &'a str,
    pub debugger: Option<Rc<debugger::Debugger>>,
}

pub(crate) fn program(
    module: &Module,
    translations: Option<TranslationCatalog>,
    fonts: Option<LoadedFonts>,
    images: BTreeMap<String, ImageAsset>,
    paths: BTreeMap<String, xrack_resources::EmbeddedPath>,
    scene_assets: xrack_resources::SceneAssets,
    source: SourceContext<'_>,
) -> Result<Program> {
    xrack_resources::install_mesh_importer();
    xrack_resources::require_scene_assets(module, &scene_assets).map_err(Error::Invalid)?;
    let records = Rc::new(
        module
            .operations()
            .filter(|op| op.kind() == OperationKind::RecordDecl)
            .map(|op| {
                let record =
                    RecordDeclRef::from_operation(op).map_err(|error| invalid(op, error))?;
                let fields = record
                    .fields
                    .into_iter()
                    .map(|field| {
                        Ok(RecordField {
                            name: field.name,
                            ty: kind(op, &field.ty)?,
                        })
                    })
                    .collect::<Result<_>>()?;
                let variants = record
                    .variants
                    .into_iter()
                    .map(|variant| {
                        let fields = variant
                            .fields
                            .into_iter()
                            .map(|field| {
                                Ok(RecordField {
                                    name: field.name,
                                    ty: kind(op, &field.ty)?,
                                })
                            })
                            .collect::<Result<_>>()?;
                        Ok(RecordVariant {
                            name: variant.name,
                            fields,
                        })
                    })
                    .collect::<Result<_>>()?;
                Ok((
                    record.name.to_owned(),
                    RecordSchema {
                        fields,
                        variants,
                        declaration_name: op.attribute("xr.declaration_name").map(str::to_owned),
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>>>()?,
    );
    let aliases = AliasGraphs::from_module(module).map_err(Error::Invalid)?;
    let assets = Rc::new(AssetValues {
        images,
        effects: scene_assets.effects.clone(),
        instance_tables: scene_assets.instance_tables.clone(),
        entry_file: source.filename.to_owned(),
        markdown: xrack_resources::collect_markdown(module).map_err(Error::Invalid)?,
        paths: paths
            .into_iter()
            .map(|(commands, path)| {
                let value = LoadedVectorPath::new(commands.clone(), path.bounds, path.segments);
                (commands, value)
            })
            .collect(),
        ..AssetValues::default()
    });
    let mut components = BTreeMap::new();
    let mut exports = BTreeSet::new();
    let mut globals = BTreeMap::new();
    for op in module.operations() {
        match op.kind() {
            OperationKind::Component => {
                let name = attribute(op, "sym_name")?.to_owned();
                let exported = op.attribute("exported") == Some("true");
                if op.attribute("global") == Some("true") {
                    globals.insert(name.clone(), exported);
                } else if exported {
                    exports.insert(name.clone());
                }
                components.insert(
                    name,
                    Loader::definition(
                        op,
                        module.has_visual_cache_plan(),
                        records.clone(),
                        assets.clone(),
                        &aliases,
                        source.debugger.clone(),
                    ),
                );
            }
            OperationKind::RecordDecl | OperationKind::TranslationCatalog | OperationKind::Font => {
            }
            _ => return Err(unsupported(op, op.name())),
        }
    }
    let initialize_once = components
        .values()
        .filter_map(|component| component.as_ref().ok())
        .any(|component| {
            component
                .properties
                .values()
                .any(|property| property.mode == xrack_syntax::ast::PropertyMode::Once)
        })
        || module.operations().any(|component| {
            let mut pending = vec![component];
            std::iter::from_fn(|| {
                let op = pending.pop()?;
                pending.extend(op.children());
                Some(op)
            })
            .any(|op| op.kind() == OperationKind::Bind && op.attribute("initial") == Some("true"))
        });
    Ok(Program {
        interface: Rc::new(match source.interface {
            Some(interface) => interface,
            None => xrack_mlir::HostInterface::from_module(module).map_err(Error::Invalid)?,
        }),
        debugger: source.debugger,
        initialize_once,
        #[cfg(all(feature = "live-reload", any(unix, windows)))]
        update_plan: Rc::new(module.update_plan()),
        components: Rc::new(components),
        exports: Rc::new(exports),
        globals: Rc::new(globals),
        record_validator: crate::host::record_validator(records.clone()),
        records,
        translations: translations.map(Rc::new),
        fonts,
        scene_assets: Rc::new(scene_assets),
        scene_projections: Rc::default(),
    })
}

type Op<'m> = OperationRef<'m>;

fn trace_location(op: Op<'_>) -> Option<runtime::action_trace::SourceLocation> {
    let (file, line, column) = op.source_location()?;
    Some(runtime::action_trace::SourceLocation {
        file: file.to_owned().into(),
        line,
        column,
    })
}

fn location(op: Op<'_>) -> String {
    let span = op.span();
    format!(
        "{}:{}:{}",
        op.source_file().unwrap_or("<MLIR>"),
        span.line,
        span.column
    )
}

fn unsupported(op: Op<'_>, feature: &str) -> Error {
    Error::Unsupported(format!(
        "{}: interpreter does not support {feature}",
        location(op)
    ))
}

fn invalid(op: Op<'_>, message: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{}: {message}", location(op)))
}

fn attribute<'m>(op: Op<'m>, name: &str) -> Result<&'m str> {
    op.attr(name).map_err(|error| invalid(op, error))
}

fn operand(op: Op<'_>, index: usize) -> Result<ValueRef<'_>> {
    op.operand(index)
        .ok_or_else(|| invalid(op, format_args!("{} missing operand {index}", op.name())))
}

fn value_type(op: Op<'_>, value: ValueRef<'_>) -> Result<Type> {
    value.xr_type().map_err(|error| unsupported(op, &error))
}

fn value_kind(op: Op<'_>, value: ValueRef<'_>) -> Result<ValueType> {
    kind(op, &value_type(op, value)?)
}

fn member(op: Op<'_>, name: &str) -> Result<Member> {
    Ok(Member::new(
        op.attribute("owner").unwrap_or("root"),
        attribute(op, name)?,
    ))
}

fn reference(op: Op<'_>, value: ValueRef<'_>) -> Result<Member> {
    let target = value
        .defining_operation()
        .ok_or_else(|| invalid(op, "missing link endpoint"))?;
    match target.kind() {
        OperationKind::Read | OperationKind::ControlRead => member(target, "value"),
        OperationKind::CheckGroupRead => {
            Ok(Member::new(attribute(target, "owner")?, "check-state"))
        }
        _ => Err(unsupported(target, target.name())),
    }
}

#[derive(Default)]
struct AssetValues<'m> {
    effects: BTreeMap<String, std::sync::Arc<str>>,
    instance_tables: BTreeMap<String, runtime::InstanceTable3D>,
    images: BTreeMap<String, ImageAsset>,
    entry_file: String,
    markdown: BTreeMap<&'m str, runtime::StyledText>,
    paths: BTreeMap<String, LoadedVectorPath>,
    subtrees: RefCell<BTreeMap<i64, StaticCache<Node>>>,
    gradients: RefCell<BTreeMap<i64, StaticCache<Value>>>,
}

fn static_cache<T>(
    group: Option<i64>,
    groups: &RefCell<BTreeMap<i64, StaticCache<T>>>,
) -> StaticCache<T> {
    group.map_or_else(Rc::default, |group| {
        groups.borrow_mut().entry(group).or_default().clone()
    })
}

#[derive(Default)]
struct Loader<'m> {
    component_name: &'m str,
    debugger: Option<Rc<debugger::Debugger>>,
    local_source_names: HashMap<String, String>,
    properties: BTreeMap<Member, PropertyDef>,
    root_reads: BTreeMap<String, usize>,
    callbacks: BTreeMap<Member, Function>,
    expressions: HashMap<(ValueRef<'m>, bool), Expr>,
    hoist_visual_subexpressions: bool,
    visual_bindings: VisualBindings<'m>,
    visual_scope: Option<&'m str>,
    use_visual_plan: bool,
    selectors: Vec<StateSelector>,
    analysis: ComponentAnalysis<'m>,
    geometry_targets: BTreeSet<String>,
    area_2d_targets: BTreeSet<String>,
    scene_view_targets: BTreeSet<String>,
    scene_item_targets: BTreeSet<String>,
    scene_texture_size_targets: BTreeSet<String>,
    text_view_targets: BTreeMap<String, xrack_syntax::text_query::Requirements>,
    spatial_pose_targets: BTreeSet<String>,
    camera_2d_targets: BTreeSet<String>,
    physics_body_targets: BTreeSet<String>,
    spatial_bounds_targets: BTreeMap<String, BTreeSet<SpatialBoundsProperty>>,
    render_stats_targets: BTreeSet<String>,
    viewport_targets: BTreeSet<String>,
    source_scroll_targets: BTreeSet<String>,
    key_scroll_targets: BTreeSet<String>,
    focus_targets: BTreeSet<String>,
    button_press_targets: BTreeSet<String>,
    combo_popup_targets: BTreeSet<String>,
    range_position_targets: BTreeSet<String>,
    button_animation_targets: BTreeSet<String>,
    text_selection_targets: BTreeSet<String>,
    text_command_targets: BTreeSet<String>,
    row_parameters: Vec<(String, Option<String>)>,
    enum_bindings: Vec<String>,
    in_split_handle: bool,
    in_day_cell: bool,
    in_section_header: bool,
    in_combo_option: bool,
    timer_order: Vec<(String, bool)>,
    action_keys: BTreeSet<String>,
    native_dialog_keys: BTreeSet<String>,
    records: Rc<RecordSchemas>,
    assets: Rc<AssetValues<'m>>,
}

impl<'m> Loader<'m> {
    pub(super) fn record_fields(&self, op: Op<'m>, name: &str) -> Result<&[RecordField]> {
        self.records
            .get(name)
            .map(|schema| schema.fields.as_slice())
            .ok_or_else(|| invalid(op, format_args!("unknown record {name}")))
    }

    pub(super) fn default_record(&self, op: Op<'m>, name: Rc<str>) -> Result<Value> {
        default_value(&self.records, &ValueType::Record(name)).map_err(|error| invalid(op, error))
    }

    pub(super) fn visual_binding(&mut self, binding: Op<'m>) -> Result<Expr> {
        let value = operand(binding, 0)?;
        let slot = self.visual_bindings.slot(binding, self.visual_scope);
        let hoist = self.use_visual_plan
            && !self.row_parameters.is_empty()
            && !slot.is_some_and(|slot| slot.uses_component_scope());
        let previous = std::mem::replace(&mut self.hoist_visual_subexpressions, hoist);
        let expression = self.expression(value, &[]);
        self.hoist_visual_subexpressions = previous;
        let expression = expression?;
        Ok(match slot {
            Some(slot) if binding.attribute("initial") == Some("true") => {
                Rc::new(Expression::CachedInitializer(slot, expression))
            }
            Some(slot) => Rc::new(Expression::CachedVisual(slot, expression)),
            None => expression,
        })
    }
}
