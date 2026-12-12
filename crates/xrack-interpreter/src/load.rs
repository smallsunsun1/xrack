use crate::{
    viewport,
    visual_cache::{VisualBindings, repeat_scope},
    *,
};
use std::{cell::RefCell, collections::HashMap};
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

/// Load XR dialect text without consulting the filesystem.
pub fn load_mlir(source: &str) -> Result<Program> {
    let module = Module::parse(source).map_err(Error::Invalid)?;
    // Match the file-backed pipeline, which validates translations before
    // the optimizer can remove calls in unused branches.
    xrack_resources::check_missing_translation_catalog(&module).map_err(Error::Invalid)?;
    Program::from_module(&module.optimize().map_err(Error::Invalid)?)
}

pub(crate) struct SourceContext<'a> {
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
            .filter(|op| op.name() == "xr.record_decl")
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
                        variant
                            .fields
                            .into_iter()
                            .map(|field| {
                                Ok(RecordField {
                                    name: field.name,
                                    ty: kind(op, &field.ty)?,
                                })
                            })
                            .collect::<Result<Vec<_>>>()
                    })
                    .collect::<Result<_>>()?;
                Ok((record.name.to_owned(), RecordSchema { fields, variants }))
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
        match op.name() {
            "xr.component" => {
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
            "xr.record_decl" | "xr.translation_catalog" | "xr.font" => {}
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
            .any(|op| op.name() == "xr.bind" && op.attribute("initial") == Some("true"))
        });
    Ok(Program {
        debugger: source.debugger,
        initialize_once,
        #[cfg(all(feature = "live-reload", unix))]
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

fn kind(op: Op<'_>, ty: &Type) -> Result<ValueType> {
    Ok(match ty {
        Type::EventResult => ValueType::EventResult,
        Type::FocusReason => ValueType::FocusReason,
        Type::DialogRole => ValueType::DialogRole,
        Type::StandardButtonKind => ValueType::StandardButtonKind,
        Type::DrawerEdge => ValueType::DrawerEdge,
        Type::FileDialogMode => ValueType::FileDialogMode,
        Type::MessageLevel => ValueType::MessageLevel,
        Type::MessageButtons => ValueType::MessageButtons,
        Type::KeyEvent => ValueType::KeyEvent,
        Type::WheelEvent => ValueType::WheelEvent,
        Type::PointerEvent => ValueType::PointerEvent,
        Type::PointerEventKind => ValueType::PointerEventKind,
        Type::PointerButton => ValueType::PointerButton,
        Type::PointerButtons => ValueType::PointerButtons,
        Type::CursorShape => ValueType::CursorShape,
        Type::TouchPoint => ValueType::TouchPoint,
        Type::TouchPoints => ValueType::TouchPoints,
        Type::KeyModifiers => ValueType::KeyModifiers,
        Type::Bool => ValueType::Bool,
        Type::Int => ValueType::Int,
        Type::Float => ValueType::Float,
        Type::Length => ValueType::Length,
        Type::Point2D => ValueType::Point2D,
        Type::Point3D => ValueType::Point3D,
        Type::Vector3D => ValueType::Vector3D,
        Type::Quaternion3D => ValueType::Quaternion3D,
        Type::RotationTrack3D => ValueType::RotationTrack3D,
        Type::Hit3D => ValueType::Hit3D,
        Type::Hit3DList => ValueType::Hit3DList,
        Type::PhysicsContact3D => ValueType::PhysicsContact3D,
        Type::PhysicsHit3D => ValueType::PhysicsHit3D,
        Type::PhysicsContact3DList => ValueType::PhysicsContact3DList,
        Type::PhysicsHit3DList => ValueType::PhysicsHit3DList,
        Type::Bounds2D => ValueType::Bounds2D,
        Type::ViewRay3D => ValueType::ViewRay3D,
        Type::ProjectedPoint3D => ValueType::ProjectedPoint3D,
        Type::SurfaceAnchor3D => ValueType::SurfaceAnchor3D,
        Type::RenderStats3D => ValueType::RenderStats3D,
        Type::Instance3D => ValueType::Instance3D,
        Type::InstanceTable3D => ValueType::InstanceTable3D,
        Type::TextureData2D => ValueType::TextureData2D,
        Type::TextureData3D => ValueType::TextureData3D,
        Type::MeshAsset3D => ValueType::MeshAsset3D,
        Type::MeshNode3D => ValueType::MeshNode3D,
        Type::MeshMaterial3D => ValueType::MeshMaterial3D,
        Type::Bounds3D => ValueType::Bounds3D,
        Type::WalkResult3D => ValueType::WalkResult3D,
        Type::PhysicsWorld3D => ValueType::PhysicsWorld3D,
        Type::SceneModel3D => ValueType::SceneModel3D,
        Type::Vector2D => ValueType::Vector2D,
        Type::Transform2D => ValueType::Transform2D,
        Type::Transform3D => ValueType::Transform3D,
        Type::Percent => ValueType::Percent,
        Type::Color => ValueType::Color,
        Type::Brush => ValueType::Brush,
        Type::String => ValueType::String,
        Type::StringList => ValueType::StringList,
        Type::IntList => ValueType::IntList,
        Type::DateList => ValueType::DateList,
        Type::Record(name) => ValueType::Record(Rc::from(name.as_ref())),
        Type::RecordList(name) => ValueType::RecordList(Rc::from(name.as_ref())),
        Type::Date => ValueType::Date,
        Type::Time => ValueType::Time,
        Type::Font => ValueType::Font,
        Type::CheckState => ValueType::CheckState,
        Type::StyledText => ValueType::StyledText,
        Type::LayoutAlignment => ValueType::LayoutAlignment,
        Type::Orientation => ValueType::Orientation,
        Type::ScrollSnapMode => ValueType::ScrollSnapMode,
        Type::ScrollAlignment => ValueType::ScrollAlignment,
        Type::SelectionTarget => ValueType::SelectionTarget,
        Type::SelectionGesture => ValueType::SelectionGesture,
        Type::ScrollBarPolicy => ValueType::ScrollBarPolicy,
        Type::FlickDirection => ValueType::FlickDirection,
        Type::FlickBoundsBehavior => ValueType::FlickBoundsBehavior,
        Type::FlickBoundsMovement => ValueType::FlickBoundsMovement,
        Type::PopupPlacement => ValueType::PopupPlacement,
        Type::LayoutDirection => ValueType::LayoutDirection,
        Type::FlexboxLayoutDirection => ValueType::FlexboxLayoutDirection,
        Type::FlexboxLayoutWrap => ValueType::FlexboxLayoutWrap,
        Type::CrossAxisAlignment => ValueType::CrossAxisAlignment,
        Type::TextWrap => ValueType::TextWrap,
        Type::MouseSelectionMode => ValueType::MouseSelectionMode,
        Type::InputValidity => ValueType::InputValidity,
        Type::TextHorizontalAlignment => ValueType::TextHorizontalAlignment,
        Type::TextVerticalAlignment => ValueType::TextVerticalAlignment,
        Type::TextOverflow => ValueType::TextOverflow,
        Type::ColorScheme => ValueType::ColorScheme,
        Type::ApplicationState => ValueType::ApplicationState,
        Type::SceneToneMap => ValueType::SceneToneMap,
        Type::InputType => ValueType::InputType,
        Type::InputPurpose => ValueType::InputPurpose,
        Type::KeyboardCapitalization => ValueType::KeyboardCapitalization,
        Type::ReturnKey => ValueType::ReturnKey,
        Type::AccessibleLive => ValueType::AccessibleLive,
        Type::DialInputMode => ValueType::DialInputMode,
        Type::SwipeSide => ValueType::SwipeSide,
        Type::DragAction => ValueType::DragAction,
        Type::Image => ValueType::Image,
        Type::LogLevel => ValueType::LogLevel,
        Type::ImageFit => ValueType::ImageFit,
        Type::ImageTileMode => ValueType::ImageTileMode,
        Type::ImageHorizontalAlignment => ValueType::ImageHorizontalAlignment,
        Type::ImageVerticalAlignment => ValueType::ImageVerticalAlignment,
        Type::ImageRendering => ValueType::ImageRendering,
        Type::ButtonDisplay => ValueType::ButtonDisplay,
        _ => return Err(unsupported(op, &format!("type {}", ty.name()))),
    })
}

fn value_type(op: Op<'_>, value: ValueRef<'_>) -> Result<Type> {
    value.xr_type().map_err(|error| unsupported(op, &error))
}

fn value_kind(op: Op<'_>, value: ValueRef<'_>) -> Result<ValueType> {
    kind(op, &value_type(op, value)?)
}

fn prepare_literal_properties(
    visual: &Visual,
    bindings: &mut [Binding],
) -> Option<Box<LiteralProperties>> {
    let Visual::Builtin(
        ItemKind::Window
        | ItemKind::ApplicationWindow
        | ItemKind::Rectangle
        | ItemKind::Text
        | ItemKind::Label
        | ItemKind::HorizontalLayout
        | ItemKind::VerticalLayout,
    ) = visual
    else {
        return None;
    };
    let values: BTreeMap<_, _> = bindings
        .iter()
        .enumerate()
        .filter_map(|(index, binding)| {
            if binding.vector_path.is_some()
                || !matches!(
                    binding.name,
                    "x" | "y"
                        | "z"
                        | "width"
                        | "height"
                        | "min-width"
                        | "max-width"
                        | "min-height"
                        | "max-height"
                        | "background"
                        | "border-color"
                        | "border-width"
                        | "border-radius"
                        | "opacity"
                        | "clip"
                        | "visible"
                        | "color"
                        | "text"
                        | "font-size"
                        | "font-family"
                        | "font-weight"
                        | "horizontal-alignment"
                        | "vertical-alignment"
                        | "wrap"
                        | "spacing"
                )
                || bindings
                    .iter()
                    .enumerate()
                    .any(|(other, candidate)| other != index && candidate.name == binding.name)
            {
                return None;
            }
            let value = binding.expression.fixed_literal()?;
            Some((binding.name, crate::evaluate::scene_value(value.clone())))
        })
        .collect();
    if values.len() < 2 {
        return None;
    }
    // Keep the original bindings available for property reads and inspection.
    let mut paint_only = Vec::new();
    for binding in bindings {
        if values.contains_key(binding.name) {
            binding.prepared_literal = true;
            if binding.paint_only {
                paint_only.push(binding.name);
            }
        }
    }
    Some(Box::new(LiteralProperties {
        values,
        paint_only: paint_only.into_boxed_slice(),
    }))
}

fn literal(op: Op<'_>, ty: &Type, spelling: &str) -> Result<Value> {
    xrack_resources::literal::decode(ty, spelling)
        .map(xrack_resources::literal::Literal::into_value)
        .map_err(|error| invalid(op, error))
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
    match target.name() {
        "xr.read" | "xr.control_read" => member(target, "value"),
        "xr.check_group_read" => Ok(Member::new(attribute(target, "owner")?, "check-state")),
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
    fn definition(
        op: Op<'m>,
        use_visual_plan: bool,
        records: Rc<RecordSchemas>,
        assets: Rc<AssetValues<'m>>,
        aliases: &AliasGraphs<'m>,
        debugger: Option<Rc<debugger::Debugger>>,
    ) -> Result<Definition> {
        let visual_bindings = op
            .children()
            .find(|child| child.name() == "xr.element")
            .map(|root| VisualBindings::new(root, use_visual_plan))
            .unwrap_or_default();
        let root_reads = op
            .children()
            .filter(|child| child.name() == "xr.property")
            .filter_map(|child| child.attribute("name"))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .enumerate()
            .map(|(index, name)| (name.to_owned(), index))
            .collect();
        let component = attribute(op, "sym_name")?;
        let mut loader = Self {
            component_name: component,
            debugger,
            use_visual_plan,
            visual_bindings,
            root_reads,
            analysis: ComponentAnalysis::from_component(
                op,
                &aliases.properties,
                &aliases.callbacks,
                use_visual_plan,
            )
            .map_err(|error| invalid(op, error))?,
            records,
            assets,
            ..Self::default()
        };
        let mut root = None;
        for child in op.children() {
            match child.name() {
                "xr.property" => loader.property("root", child)?,
                "xr.callback" => loader.callback("root", child)?,
                "xr.element" => root = Some(loader.element(child)?),
                "xr.end" => {}
                _ if child.result_count() != 0 => {}
                _ => return Err(unsupported(child, child.name())),
            }
        }
        for (member, property) in &mut loader.properties {
            if let PropertySource::Alias(target) = &mut property.source {
                let (owner, name) = aliases.properties[component]
                    .resolve(&aliases.properties, (&member.owner, &member.name))
                    .map_err(|error| invalid(op, error))?;
                *target = Member::new(owner, name);
            }
        }
        for (member, callback) in &mut loader.callbacks {
            if callback.alias.is_some() {
                let (owner, name) = aliases.callbacks[component]
                    .resolve(&aliases.callbacks, (&member.owner, &member.name))
                    .map_err(|error| invalid(op, error))?;
                callback.alias = Some(Member::new(owner, name));
            }
        }
        let root = root.ok_or_else(|| invalid(op, "component has no root element"))?;
        let button_groups = group::members(&root);
        Ok(Definition {
            #[cfg(all(feature = "live-reload", unix))]
            source: crate::live_inspect::Source::from_operation(op),
            properties: loader
                .properties
                .into_iter()
                .map(|(member, property)| (member, Rc::new(property)))
                .collect(),
            callbacks: loader.callbacks,
            callback_defaults: loader
                .analysis
                .callback_forwards
                .iter()
                .filter_map(|(path, forward)| {
                    let ((owner, name), _) = forward.implementation?;
                    Some((Member::path(path.clone()), Member::new(owner, name)))
                })
                .collect(),
            root,
            button_groups,
            selectors: loader.selectors,
            geometry_targets: loader.geometry_targets,
            area_2d_targets: loader.area_2d_targets,
            scene_view_targets: loader.scene_view_targets,
            scene_item_targets: loader.scene_item_targets,
            scene_texture_size_targets: loader.scene_texture_size_targets,
            spatial_pose_targets: loader.spatial_pose_targets,
            camera_2d_targets: loader.camera_2d_targets,
            physics_body_targets: loader.physics_body_targets,
            spatial_bounds_targets: loader.spatial_bounds_targets,
            render_stats_targets: loader.render_stats_targets,
            viewport_targets: loader.viewport_targets,
            source_scroll_targets: loader.source_scroll_targets,
            key_scroll_targets: loader.key_scroll_targets,
            focus_targets: loader.focus_targets,
            button_press_targets: loader.button_press_targets,
            combo_popup_targets: loader.combo_popup_targets,
            range_position_targets: loader.range_position_targets,
            button_animation_targets: loader.button_animation_targets,
            text_selection_targets: loader.text_selection_targets,
            text_command_targets: loader.text_command_targets,
            timer_order: loader.timer_order,
            action_keys: loader.action_keys,
            native_dialog_keys: loader.native_dialog_keys,
        })
    }

    fn property(&mut self, owner: &str, op: Op<'m>) -> Result<()> {
        let name = attribute(op, "name")?;
        let visibility = attribute(op, "visibility")?;
        let input = operand(op, 0)?;
        let source = if op.attribute("alias") == Some("true") {
            PropertySource::Alias(reference(op, input)?)
        } else {
            PropertySource::Initial(self.expression(input, &[])?)
        };
        use xrack_syntax::ast::PropertyMode;
        let mode = match op.attribute("mode") {
            Some("stored") => PropertyMode::Stored,
            Some("formula") => PropertyMode::Formula,
            Some("once") => PropertyMode::Once,
            Some("bound-input") => PropertyMode::BoundInput,
            _ => PropertyMode::Stored,
        };
        let property = PropertyDef {
            mode,
            #[cfg(all(feature = "live-reload", unix))]
            location: crate::live_inspect::Source::from_operation(op),
            #[cfg(all(feature = "live-reload", unix))]
            visibility: visibility.into(),
            ty: value_kind(op, input)?,
            source,
            public: owner == "root" && visibility != "private",
            writable: !matches!(mode, PropertyMode::Formula | PropertyMode::BoundInput)
                && matches!(visibility, "in" | "in-out"),
        };
        self.properties.insert(Member::new(owner, name), property);
        Ok(())
    }

    fn callback(&mut self, owner: &str, op: Op<'m>) -> Result<()> {
        let mut callback = self.function(op)?;
        if let Some(target) = op.attribute("alias_owner") {
            callback.alias = Some(Member::new(target, attribute(op, "alias_name")?));
        }
        self.callbacks
            .insert(Member::new(owner, attribute(op, "name")?), callback);
        Ok(())
    }

    fn function(&mut self, op: Op<'m>) -> Result<Function> {
        let parameters = op.parameters().map_err(|error| invalid(op, error))?;
        let parameter_types = parameters
            .iter()
            .map(|param| kind(op, &param.ty))
            .collect::<Result<_>>()?;
        let result = op
            .children()
            .find(|statement| statement.name() == "xr.return")
            .map(|statement| value_kind(statement, operand(statement, 0)?))
            .transpose()?;
        let body = self.statement_block(&mut op.children(), &parameters)?;
        Ok(Function {
            debug_name: self
                .debugger
                .as_ref()
                .map(|_| op.attribute("name").unwrap_or(op.name()).into()),
            #[cfg(all(feature = "live-reload", unix))]
            name: op.attribute("name").unwrap_or(op.name()).into(),
            #[cfg(all(feature = "live-reload", unix))]
            location: crate::live_inspect::Source::from_operation(op),
            #[cfg(all(feature = "live-reload", unix))]
            parameter_names: parameters
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect(),
            parameters: parameter_types,
            result,
            body,
            pure: op.attribute("pure") == Some("true"),
            cache_default: op.attribute("xr.cache_callback_default") == Some("true"),
            inline_default: op.attribute("xr.inline_callback_default") == Some("true"),
            alias: None,
        })
    }

    fn statement_block(
        &mut self,
        operations: &mut dyn Iterator<Item = Op<'m>>,
        parameters: &[Parameter],
    ) -> Result<Vec<Statement>> {
        let mut body = Vec::new();
        let mut locals = parameters.to_vec();
        for statement in operations {
            let statement_count = body.len();
            let parameters = locals.as_slice();
            let expression =
                |this: &mut Self, index| this.expression(operand(statement, index)?, parameters);
            match statement.name() {
                "xr.local" => {
                    body.push(Statement::Local(expression(self, 0)?));
                    let name = attribute(statement, "name")?;
                    if self.debugger.is_some()
                        && let Some(source) = statement.attribute("xr.source_name")
                        && !source.is_empty()
                    {
                        self.local_source_names.insert(name.into(), source.into());
                    }
                    locals.push(Parameter {
                        name: name.into(),
                        ty: value_type(statement, operand(statement, 0)?)?,
                    });
                }
                "xr.if" => {
                    let condition = expression(self, 0)?;
                    let mut branches = statement.regions().map(|region| {
                        self.statement_block(
                            &mut region.blocks().flat_map(|block| block.operations()),
                            parameters,
                        )
                    });
                    let yes = branches
                        .next()
                        .ok_or_else(|| invalid(statement, "missing if body"))??;
                    let no = branches
                        .next()
                        .ok_or_else(|| invalid(statement, "missing else body"))??;
                    body.push(Statement::If { condition, yes, no });
                }
                "xr.for" => {
                    let model = expression(self, 0)?;
                    let model_type = value_type(statement, operand(statement, 0)?)?;
                    let mut locals = parameters.to_vec();
                    locals.push(Parameter {
                        name: attribute(statement, "item")?.into(),
                        ty: model_type.list_item().unwrap_or(Type::Int),
                    });
                    let index = attribute(statement, "index")?;
                    let indexed = !index.is_empty();
                    if indexed {
                        locals.push(Parameter {
                            name: index.into(),
                            ty: Type::Int,
                        });
                    }
                    body.push(Statement::For {
                        model,
                        indexed,
                        body: self.statement_block(&mut statement.children(), &locals)?,
                    });
                }
                "xr.assign" => body.push(Statement::Assign(
                    member(statement, "name")?,
                    expression(self, 0)?,
                )),
                "xr.evaluate" => body.push(Statement::Evaluate(expression(self, 0)?)),
                "xr.invoke" => {
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    body.push(Statement::Call(
                        member(statement, "name")?,
                        arguments,
                        CallSite::from_operation(statement),
                    ));
                }
                "xr.log" => {
                    body.push(Statement::Log {
                        level: expression(self, 0)?,
                        message: expression(self, 1)?,
                        file: statement.source_file().unwrap_or("<MLIR>").to_owned(),
                        span: statement.span(),
                    });
                }
                "xr.position_child" => {
                    let view = attribute(statement, "owner")?.to_owned();
                    self.viewport_targets.insert(view.clone());
                    let target = attribute(statement, "target")?.to_owned();
                    self.geometry_targets.insert(target.clone());
                    body.push(Statement::PositionChild {
                        view,
                        target,
                        alignments: [expression(self, 0)?, expression(self, 1)?],
                    });
                }
                "xr.scroll_command" | "xr.cancel_flick" | "xr.return_to_bounds" => {
                    let target = attribute(statement, "owner")?.to_owned();
                    let method = match statement.name() {
                        "xr.cancel_flick" => "cancel-flick",
                        "xr.return_to_bounds" => "return-to-bounds",
                        _ => attribute(statement, "method")?,
                    };
                    let command = runtime::ScrollCommandMethod::parse(method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    if command.bar_step().is_none() {
                        self.viewport_targets.insert(target.clone());
                    }
                    if command.uses_source_row() {
                        self.source_scroll_targets.insert(target.clone());
                    }
                    if command.uses_business_key() {
                        self.key_scroll_targets.insert(target.clone());
                    }
                    body.push(Statement::Scroll(target, command, arguments));
                }
                "xr.source_selection" => {
                    let method = attribute(statement, "method")?;
                    let target = attribute(statement, "owner")?.into();
                    let argument = expression(self, 0)?;
                    if method == "select-key" {
                        body.push(Statement::SelectKey(target, argument));
                    } else if method == "select-keys" {
                        body.push(Statement::SelectViewKeys(target, argument));
                    } else {
                        let column = (method == "select-source-cell")
                            .then(|| expression(self, 1))
                            .transpose()?;
                        body.push(Statement::SelectSource(target, argument, column));
                    }
                }
                "xr.model_edit" => {
                    let method = attribute(statement, "method")?;
                    let method = xrack_syntax::builtins::ModelEditKind::parse(method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let args = (1..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    body.push(Statement::ModelEdit(expression(self, 0)?, method, args));
                }
                "xr.move_navigation_item" => {
                    body.push(Statement::MoveNavigationItem(
                        attribute(statement, "owner")?.into(),
                        [expression(self, 0)?, expression(self, 1)?],
                    ));
                }
                "xr.set_row_height"
                | "xr.move_column"
                | "xr.move_row"
                | "xr.table_sort_command"
                | "xr.table_selection_command"
                | "xr.table_history_command" => {
                    let method = statement.attribute("method").unwrap_or(statement.name());
                    let command = table::Command::parse(method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    let owner = attribute(statement, "owner")?.to_owned();
                    body.push(Statement::Table(owner, command, arguments));
                }
                "xr.focus_command" | "xr.text_command" => {
                    let (owner, method) = if statement.name() == "xr.focus_command" {
                        (
                            attribute(statement, "target")?,
                            attribute(statement, "action")?,
                        )
                    } else {
                        (
                            attribute(statement, "owner")?,
                            attribute(statement, "method")?,
                        )
                    };
                    let command = runtime::FocusCommandMethod::parse(method).ok_or_else(|| {
                        invalid(statement, format_args!("unknown focus command {method}"))
                    })?;
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<Vec<_>>>()?;
                    self.focus_targets.insert(owner.into());
                    body.push(Statement::Focus(owner.into(), command, arguments));
                }
                "xr.scene_touch" => {
                    let owner = attribute(statement, "owner")?.to_owned();
                    self.geometry_targets.insert(owner.clone());
                    body.push(Statement::SceneTouch(
                        owner,
                        [
                            expression(self, 0)?,
                            expression(self, 1)?,
                            expression(self, 2)?,
                            expression(self, 3)?,
                        ],
                    ));
                }
                "xr.scene_hit_touch" => {
                    let owner = attribute(statement, "owner")?.to_owned();
                    self.geometry_targets.insert(owner.clone());
                    body.push(Statement::SceneHitTouch(
                        owner,
                        [
                            expression(self, 0)?,
                            expression(self, 1)?,
                            expression(self, 2)?,
                        ],
                    ));
                }
                "xr.button_click" => {
                    let owner = attribute(statement, "owner")?;
                    self.focus_targets.insert(owner.into());
                    self.button_press_targets.insert(owner.into());
                    let animated = statement.attribute("animated") == Some("true");
                    if animated {
                        self.button_animation_targets.insert(owner.into());
                    }
                    body.push(Statement::ButtonClick(owner.into(), animated));
                }
                "xr.button_toggle" => {
                    body.push(Statement::ButtonToggle(
                        attribute(statement, "owner")?.into(),
                    ));
                }
                "xr.tree_command" => {
                    let method = attribute(statement, "method")?;
                    let command = runtime::TreeCommandMethod::parse(method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let key = expression(self, 0)?;
                    let depth = command
                        .requires_depth()
                        .then(|| expression(self, 1))
                        .transpose()?;
                    body.push(Statement::Tree(
                        attribute(statement, "owner")?.into(),
                        command,
                        key,
                        depth,
                    ));
                }
                "xr.media_command" => {
                    let command = xrack_resources::visual::MediaEffect::from_operation(statement)
                        .map_err(|error| invalid(statement, error))?;
                    body.push(Statement::Media(
                        attribute(statement, "owner")?.into(),
                        command
                            .try_map_position(|position| self.expression(position, parameters))?,
                    ));
                }
                "xr.timer_command" => {
                    let name = attribute(statement, "command")?;
                    let command = runtime::TimerCommand::parse(name)
                        .ok_or_else(|| unsupported(statement, name))?;
                    body.push(Statement::Timer(
                        attribute(statement, "owner")?.into(),
                        command,
                    ));
                }
                "xr.check_group_command" => body.push(Statement::SetCheckGroup(
                    attribute(statement, "owner")?.into(),
                    expression(self, 0)?,
                )),
                "xr.navigate" => {
                    let method = attribute(statement, "method")?;
                    let command =
                        runtime::StackNavigationMethod::parse(method).ok_or_else(|| {
                            invalid(statement, format_args!("unknown stack command {method}"))
                        })?;
                    let argument = (command != runtime::StackNavigationMethod::Pop)
                        .then(|| expression(self, 0))
                        .transpose()?;
                    body.push(Statement::StackNavigate(
                        attribute(statement, "owner")?.into(),
                        command,
                        argument,
                    ));
                }
                "xr.swipe_cancel" => body.push(Statement::SwipeCancel(
                    attribute(statement, "owner")?.into(),
                )),
                "xr.split_restore" => body.push(Statement::SplitRestore(
                    attribute(statement, "owner")?.into(),
                    expression(self, 0)?,
                )),
                "xr.popup_command" => body.push(Statement::Popup(
                    attribute(statement, "owner")?.into(),
                    attribute(statement, "open")? == "true",
                )),
                "xr.file_dialog_open" | "xr.native_dialog_open" => {
                    body.push(Statement::NativeDialogOpen(
                        attribute(statement, "owner")?.into(),
                    ));
                }
                "xr.window_close" => body.push(Statement::WindowClose),
                "xr.secondary_window_command" => {
                    let command = attribute(statement, "command")?;
                    let command =
                        runtime::SecondaryWindowCommand::parse(command).ok_or_else(|| {
                            invalid(
                                statement,
                                format_args!("unknown secondary window command {command}"),
                            )
                        })?;
                    body.push(Statement::SecondaryWindow(
                        attribute(statement, "owner")?.into(),
                        command,
                    ));
                }
                "xr.window_command" => {
                    let name = attribute(statement, "command")?;
                    let command = runtime::WindowCommandMethod::parse(name).ok_or_else(|| {
                        invalid(statement, format_args!("unknown window command {name}"))
                    })?;
                    let enabled = (command == runtime::WindowCommandMethod::SetFullScreen)
                        .then(|| expression(self, 0))
                        .transpose()?;
                    body.push(Statement::WindowCommand(command, enabled));
                }
                "xr.return" => body.push(Statement::Return(expression(self, 0)?)),
                "xr.end" => {}
                _ if statement.result_count() != 0 => {}
                _ => return Err(unsupported(statement, statement.name())),
            }
            if body.len() > statement_count
                && let Some(debugger) = &self.debugger
                && let Some(location) = debugger::Location::from_operation(statement)
                && let Some(operation) = body.pop()
            {
                debugger.register_location(&location);
                // A declared local enters scope after the declaration has run.
                let scope = &locals[..locals.len() - usize::from(statement.name() == "xr.local")];
                let names = scope
                    .iter()
                    .map(|local| {
                        self.local_source_names
                            .get(&local.name)
                            .unwrap_or(&local.name)
                            .clone()
                    })
                    .collect();
                body.push(Statement::Located(Box::new(
                    debugger::LocatedStatement::new(operation, location, names),
                )));
            }
        }
        Ok(body)
    }

    fn element(&mut self, op: Op<'m>) -> Result<Element> {
        self.load_element(op, false)
    }

    fn load_element(&mut self, op: Op<'m>, table_cell: bool) -> Result<Element> {
        let repeat = op
            .children()
            .find(|child| child.name() == "xr.repeat")
            .map(|child| {
                let repeat =
                    RepeatRef::from_operation(child).map_err(|error| invalid(child, error))?;
                let model_type = value_kind(child, repeat.model)?;
                if !matches!(
                    model_type,
                    ValueType::Int
                        | ValueType::StringList
                        | ValueType::IntList
                        | ValueType::DateList
                        | ValueType::Hit3DList
                        | ValueType::PhysicsContact3DList
                        | ValueType::PhysicsHit3DList
                        | ValueType::RecordList(_)
                        | ValueType::TouchPoints
                        | ValueType::InstanceTable3D
                ) {
                    return Err(unsupported(child, "repeat model"));
                }
                Ok(Repeat {
                    loader: None,
                    scene_repeater: None,
                    model: self.expression(repeat.model, &[])?,
                    item: repeat.item.to_owned(),
                    index: repeat.index.map(str::to_owned),
                    positioned: xrack_mlir::repeat_is_positioned(op),
                    empty: self.use_visual_plan
                        && child.attribute("xr.empty_repeat") == Some("true"),
                    static_count: self
                        .use_visual_plan
                        .then(|| op.integer_attribute("xr.static_repeat_count"))
                        .flatten(),
                    scene_cache: self
                        .use_visual_plan
                        .then(|| RowSceneCache::from_operation(op))
                        .flatten(),
                    uses_row_identity: xrack_mlir::repeat_uses_row_identity(
                        op,
                        self.use_visual_plan,
                    ),
                })
            })
            .transpose()?;
        if let Some(repeat) = &repeat {
            self.row_parameters
                .push((repeat.item.clone(), repeat.index.clone()));
        }
        let nested = repeat.is_some();
        let previous_scope = self.visual_scope;
        if nested {
            self.visual_scope = Some(repeat_scope(op));
        } else if matches!(
            op.item_kind(),
            Some(
                ItemKind::Action | ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock
            )
        ) {
            self.visual_scope = None;
        }
        let in_split_handle = self.in_split_handle;
        let in_day_cell = self.in_day_cell;
        let in_section_header = self.in_section_header;
        let in_combo_option = self.in_combo_option;
        self.in_split_handle |= op.item_kind() == Some(ItemKind::SplitHandle);
        self.in_day_cell |= op.item_kind() == Some(ItemKind::DayCell);
        self.in_section_header |= op.item_kind() == Some(ItemKind::SectionHeader);
        self.in_combo_option |= matches!(
            op.item_kind(),
            Some(ItemKind::ComboOption | ItemKind::TumblerOption | ItemKind::PathViewOption)
        );
        let result = self.element_body(op, repeat, table_cell);
        self.visual_scope = previous_scope;
        self.in_split_handle = in_split_handle;
        self.in_day_cell = in_day_cell;
        self.in_section_header = in_section_header;
        self.in_combo_option = in_combo_option;
        if nested {
            self.row_parameters.pop();
        }
        result
    }

    fn element_body(
        &mut self,
        op: Op<'m>,
        repeat: Option<Repeat>,
        table_cell: bool,
    ) -> Result<Element> {
        let id = attribute(op, "id")?;
        let key = op
            .attribute("key")
            .unwrap_or(if id.is_empty() { "root" } else { id });
        let is_instance = op.name() == "xr.instance";
        match op.item_kind() {
            Some(kind @ (ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)) => {
                self.timer_order.push((key.into(), kind.is_frame_clock()));
            }
            Some(ItemKind::Action) => {
                self.action_keys.insert(key.into());
            }
            Some(ItemKind::FileDialog | ItemKind::MessageDialog) => {
                self.native_dialog_keys.insert(key.into());
            }
            _ => {}
        }
        let record_combo = self.record_combo(op)?;
        let standard_list = self.standard_list(op)?;
        let field = |name| {
            xrack_mlir::record_role(op, name)
                .map(|path| {
                    path.map(|path| path.split('.').map(str::to_owned).collect::<Rc<[_]>>())
                })
                .map_err(|error| invalid(op, error))
        };
        let history = table_history_item(op)
            .map_err(|error| invalid(op, error))?
            .is_some();
        let paste = history && table_option_configured(op, "pasteable");
        let table = match op.item_kind() {
            Some(ItemKind::StandardTableView) => {
                let table =
                    StandardTableRef::from_operation(op).map_err(|error| invalid(op, error))?;
                let columns = table
                    .columns
                    .into_iter()
                    .map(|column| {
                        let path: Box<[_]> = column.field.split('.').map(str::to_owned).collect();
                        let editor = column
                            .editable
                            .map(|binding| {
                                Ok((
                                    self.table_editor(binding, &table.record, &path)?,
                                    self.visual_binding(binding)?,
                                ))
                            })
                            .transpose()?;
                        Ok(table::StandardColumn { path, editor })
                    })
                    .collect::<Result<Rc<[_]>>>()?;
                Some(table::Definition {
                    model: Some(self.visual_binding(table.model)?),
                    columns,
                    history,
                    paste,
                    filter_field: field("filter-field")?,
                    row_header: table
                        .row_header
                        .map(|name| name.split('.').map(str::to_owned).collect()),
                })
            }
            Some(ItemKind::TableView) => Some(table::Definition {
                model: None,
                columns: Rc::from([]),
                history,
                paste,
                filter_field: None,
                row_header: None,
            }),
            _ => None,
        };
        let (tree, tree_visible_field) = if op.item_kind() == Some(ItemKind::TreeView) {
            let tree = TreeViewRef::from_operation(op).map_err(|error| invalid(op, error))?;
            let path = |name: String| name.split('.').map(str::to_owned).collect::<Rc<[_]>>();
            (
                Some(tree::Definition {
                    key: tree.key.into_iter().map(str::to_owned).collect(),
                    parent: tree.parent.into_iter().map(str::to_owned).collect(),
                    filter_field: tree.filter_field.map(path),
                }),
                tree.visible_field.map(path),
            )
        } else {
            (None, None)
        };
        let (visible_field, height_field) = if matches!(
            op.item_kind(),
            Some(
                ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
                    | ItemKind::TableView
                    | ItemKind::StandardTableView
                    | ItemKind::TreeView
            )
        ) {
            let visible = if tree.is_some() {
                tree_visible_field
            } else {
                field("row-visible-field")?
            };
            (visible, field("row-height-field")?)
        } else {
            (None, None)
        };
        let section_field = field("section-field")?;
        let typeahead_field = field("typeahead-field")?;
        let mut instance_handlers = BTreeMap::new();
        let instance_bindings = self.analysis.instances.remove(key).unwrap_or_default();
        for handler in instance_bindings.callbacks {
            let callback = handler.operation;
            if callback.attribute("alias_owner").is_some() {
                return Err(unsupported(callback, "instance callback aliases"));
            }
            instance_handlers.insert(Member::path(handler.endpoint), self.function(callback)?);
        }
        let clipboard_paste = if table_cell {
            TablePasteRef::from_cell(op)
                .map_err(|error| invalid(op, error))?
                .map(|paste| {
                    let parser = paste
                        .parser
                        .map(|parser| {
                            let parameter = Parameter {
                                name: parser.parameter.into(),
                                ty: Type::String,
                            };
                            Ok(table_edit::ClipboardParser {
                                path: parser.path,
                                expression: self.expression(parser.result, &[parameter])?,
                            })
                        })
                        .transpose()?;
                    Ok(table_edit::ClipboardPaste {
                        field: self.row_field(op, paste.target)?,
                        parser,
                    })
                })
                .transpose()?
        } else {
            None
        };
        let clipboard_text = if table_cell {
            match TableClipboardRef::from_cell(op, instance_bindings.clipboard_text) {
                Some(TableClipboardRef::Value(binding)) => Some(table::ClipboardText::Expression(
                    self.expression(operand(binding, 0)?, &[])?,
                )),
                Some(TableClipboardRef::Text(binding)) => {
                    let base = binding
                        .map(|binding| self.expression(operand(binding, 0)?, &[]))
                        .transpose()?;
                    Some(table::ClipboardText::Text(base))
                }
                None => None,
            }
        } else {
            None
        };
        let mut bindings = Vec::new();
        let mut read_only_bindings = BTreeSet::new();
        let mut offsets = Vec::new();
        let mut scroll_target = None;
        let mut initial_focus = None;
        let mut action = None;
        let mut action_group = None;
        let mut button_group = None;
        let mut non_exclusive = false;
        let mut inputs = BTreeMap::<String, Input>::new();
        for input in instance_bindings.inputs {
            let binding = input.operation;
            let value = operand(binding, 0)?;
            let source = if binding.name() == "xr.bind" {
                InputSource::Binding {
                    expression: self.expression(value, &[])?,
                    initial: binding.attribute("initial") == Some("true"),
                }
            } else if value
                .defining_operation()
                .is_some_and(|op| op.name() == "xr.read")
            {
                InputSource::Linked(reference(binding, value)?)
            } else {
                InputSource::RowLink(self.row_field(binding, value)?)
            };
            let mut decoded = Input::new(input.endpoint);
            decoded.source = Some(source);
            inputs.insert(attribute(binding, "name")?.into(), decoded);
        }
        for input in instance_bindings.state_inputs {
            inputs
                .entry(input.name.into())
                .or_insert_with(|| Input::new(input.endpoint))
                .cases = input
                .cases
                .into_iter()
                .map(|case| self.state_case(case))
                .collect::<Result<_>>()?;
        }
        let mut render_selector = None;
        let mut state_bindings = BTreeMap::<_, Vec<_>>::new();
        let mut conditions = Vec::new();
        let mut static_hidden = false;
        let mut animations = Vec::new();
        let mut state_timings = BTreeMap::<_, Vec<_>>::new();
        let mut handlers = BTreeMap::new();
        let mut links = BTreeMap::new();
        let mut row_links = BTreeMap::new();
        let mut children = Vec::new();
        let mut timers = Vec::new();
        let mut sound_effects = Vec::new();
        let mut commands = Vec::new();
        let mut native_dialogs = Vec::new();
        let mut mesh_loaders = Vec::new();
        let mut scene_repeaters = Vec::new();
        let mut scene_loaders = Vec::new();
        let mut secondary_windows = Vec::new();
        let mut split_handle = None;
        let mut section_header = None;
        let mut combo_option = None;
        let mut day_cell = None;
        if op.children().any(|child| {
            child.name() == "xr.bind"
                && matches!(
                    child.attribute("name"),
                    Some("persistent-selection" | "game-actions")
                )
        }) {
            self.focus_targets.insert(key.into());
        }
        if op.children().any(|child| {
            child.name() == "xr.bind" && child.attribute("name") == Some("pull-to-refresh")
        }) {
            self.viewport_targets.insert(key.into());
        }
        for child in op.children() {
            match child.name() {
                "xr.property" => self.property(key, child)?,
                "xr.callback" if is_instance => {}
                "xr.callback" => self.callback(key, child)?,
                "xr.clipboard_paste" => {}
                "xr.handler" => {
                    let name = attribute(child, "name")?;
                    if runtime::is_focus_handler(name) || name == "editing-finished" {
                        self.focus_targets.insert(key.into());
                    }
                    if matches!(
                        op.item_kind(),
                        Some(ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton)
                    ) && matches!(name, "pressed" | "released" | "canceled")
                    {
                        self.button_press_targets.insert(key.into());
                    }
                    if matches!(name, "scrolled" | "flicked" | "refresh-requested") {
                        self.viewport_targets.insert(key.into());
                    }
                    handlers.insert(name.into(), self.function(child)?);
                }
                "xr.element" if child.item_kind() == Some(ItemKind::DayCell) => {
                    day_cell = Some(Box::new(self.element(child)?));
                }
                "xr.element" if child.item_kind() == Some(ItemKind::SplitHandle) => {
                    split_handle = Some(Box::new(self.element(child)?));
                }
                "xr.element" if child.item_kind() == Some(ItemKind::SectionHeader) => {
                    section_header = Some(Box::new(self.element(child)?));
                }
                "xr.element"
                    if matches!(
                        child.item_kind(),
                        Some(
                            ItemKind::ComboOption
                                | ItemKind::TumblerOption
                                | ItemKind::PathViewOption
                        )
                    ) =>
                {
                    combo_option = Some(Box::new(self.element(child)?));
                }
                "xr.element"
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)
                    ) =>
                {
                    timers.push(self.element(child)?)
                }
                "xr.element" if child.item_kind() == Some(ItemKind::SoundEffect) => {
                    sound_effects.push(self.element(child)?);
                }
                "xr.element"
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::Action | ItemKind::ActionGroup | ItemKind::ButtonGroup)
                    ) =>
                {
                    commands.push(self.element(child)?);
                }
                "xr.element"
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::FileDialog | ItemKind::MessageDialog)
                    ) =>
                {
                    native_dialogs.push(self.element(child)?);
                }
                "xr.element" if child.item_kind() == Some(ItemKind::Loader3D) => {
                    scene_loaders.push(self.element(child)?);
                }
                "xr.element" if child.item_kind() == Some(ItemKind::Repeater3D) => {
                    scene_repeaters.push(self.element(child)?);
                }
                "xr.element" if child.item_kind() == Some(ItemKind::MeshLoader3D) => {
                    mesh_loaders.push(self.element(child)?);
                }
                "xr.element" if child.item_kind() == Some(ItemKind::SecondaryWindow) => {
                    secondary_windows.push(self.element(child)?);
                }
                "xr.element" | "xr.instance" => {
                    let mut element =
                        self.load_element(child, op.item_kind() == Some(ItemKind::TableRow))?;
                    if op.item_kind().is_some_and(ItemKind::is_component_loader)
                        && let Some(repeat) = &mut element.repeat
                    {
                        repeat.loader = Some((key.into(), children.len()));
                    }
                    if op.item_kind() == Some(ItemKind::Repeater3D)
                        && let Some(repeat) = &mut element.repeat
                    {
                        repeat.scene_repeater = Some(key.into());
                    }
                    children.push(element);
                }
                "xr.action_ref" => action = Some(attribute(child, "owner")?.into()),
                "xr.radio_group_ref" | "xr.check_group_ref" => {
                    button_group = Some(group::Membership {
                        key: attribute(child, "group")?.into(),
                        check_property: child.attribute("property").map(str::to_owned),
                    });
                }
                "xr.action_group_ref" => {
                    action_group = Some(action::Membership {
                        group: attribute(child, "group")?.into(),
                        value: attribute(child, "value")?.into(),
                    });
                }
                "xr.focus_target" => {
                    let target = attribute(child, "target")?;
                    self.focus_targets.insert(target.into());
                    initial_focus = Some(target.into());
                }
                "xr.split_fill" => {}
                "xr.bind" | "xr.instance_link" if is_instance => {}
                "xr.bind" if child.attribute("name") == Some("clipboard-text") => {}
                "xr.state_select" => {
                    if self
                        .analysis
                        .visual_state_selectors
                        .contains(attribute(child, "owner")?)
                    {
                        let result = child
                            .result(0)
                            .ok_or_else(|| invalid(child, "missing selector result"))?;
                        render_selector = Some(self.state_selector(child, result)?);
                    }
                }
                "xr.state_set" => {
                    let name = property_name(child)?;
                    read_only_bindings.insert(name);
                    state_bindings
                        .entry(name)
                        .or_default()
                        .push(self.state_case(child)?);
                }
                "xr.instance_state" => {}
                "xr.scroll_target" => {
                    let target = attribute(child, "target")?.to_owned();
                    self.viewport_targets.insert(target.clone());
                    scroll_target = Some(target);
                }
                "xr.bind" | "xr.control_link"
                    if child
                        .attribute("name")
                        .and_then(viewport::offset_axis)
                        .is_some() =>
                {
                    let axis = viewport::offset_axis(attribute(child, "name")?)
                        .ok_or_else(|| invalid(child, "invalid viewport axis"))?;
                    let input = operand(child, 0)?;
                    let offset = if child.name() == "xr.bind" {
                        viewport::Offset::Binding {
                            expression: self.visual_binding(child)?,
                            initial: child.attribute("initial") == Some("true"),
                        }
                    } else {
                        viewport::Offset::Linked(reference(child, input)?)
                    };
                    self.viewport_targets.insert(key.into());
                    offsets.push((axis, offset));
                }
                "xr.bind" if child.attribute("name") == Some("row-key-field") => {}
                "xr.bind"
                    if child.attribute("name") == Some("row-visible-field")
                        && visible_field.is_some() => {}
                "xr.bind"
                    if child.attribute("name") == Some("row-height-field")
                        && height_field.is_some() => {}
                "xr.bind" if child.attribute("name") == Some("section-field") => {}
                "xr.bind" if child.attribute("name") == Some("typeahead-field") => {}
                "xr.bind"
                    if table.is_some()
                        && matches!(
                            child.attribute("name"),
                            Some("model" | "row-header-field")
                        ) => {}
                "xr.bind"
                    if op.item_kind() == Some(ItemKind::TableColumn)
                        && child.attribute("name") == Some("field") => {}
                "xr.bind" | "xr.layout_bind" => {
                    let name = property_name(child)?;
                    if name == "exclusive"
                        && matches!(
                            op.item_kind(),
                            Some(ItemKind::ActionGroup | ItemKind::ButtonGroup)
                        )
                    {
                        non_exclusive =
                            operand(child, 0)?
                                .defining_operation()
                                .is_some_and(|literal| {
                                    literal.name() == "xr.literal"
                                        && literal.attribute("value") == Some("false")
                                });
                    }
                    if name == "bounds-behavior" && op.item_kind() == Some(ItemKind::Flickable) {
                        self.viewport_targets.insert(key.into());
                    }
                    if (record_combo.is_some()
                        && matches!(name, "model" | "text-role" | "value-role" | "enabled-role"))
                        || standard_list.is_some() && matches!(name, "model" | "text-role")
                    {
                        continue;
                    }
                    let expression = self.visual_binding(child)?;
                    let vector_path = match expression.as_ref() {
                        Expression::Literal(Value::String(commands))
                            if self.use_visual_plan
                                && child.attribute("xr.precompiled_path") == Some("true") =>
                        {
                            self.assets.paths.get(commands).cloned()
                        }
                        _ => None,
                    };
                    if child.attribute("initial") != Some("true") {
                        read_only_bindings.insert(name);
                    }
                    bindings.push(Binding {
                        name,
                        expression,
                        prepared_literal: false,
                        paint_only: self.use_visual_plan
                            && matches!(
                                child.attribute("xr.update_effect"),
                                Some("paint" | "accessibility")
                            ),
                        vector_path,
                    });
                }
                "xr.control_link" => {
                    let name = property_name(child)?;
                    links.insert(name, reference(child, operand(child, 0)?)?);
                }
                "xr.row_link" => {
                    let name = property_name(child)?;
                    row_links.insert(name, self.row_field(child, operand(child, 0)?)?);
                }
                "xr.animate" => {
                    animations.push((property_name(child)?, self.animation(child)?));
                }
                "xr.state_timing" => {
                    let case = StateCaseRef::from_operation(child)
                        .map_err(|error| invalid(child, error))?;
                    state_timings
                        .entry(property_name(child)?)
                        .or_default()
                        .push(StateTimingSpec {
                            selector: self.state_selector(child, case.selector)?,
                            index: case.index,
                            enter: attribute(child, "direction")? == "in",
                            animation: self.animation(child)?,
                        });
                }
                "xr.show_if" => {
                    static_hidden |=
                        self.use_visual_plan && child.attribute("xr.static_hidden") == Some("true");
                    conditions.push(self.visual_binding(child)?);
                }
                "xr.end" | "xr.repeat" => {}
                _ if child.result_count() != 0 => {}
                _ => return Err(unsupported(child, child.name())),
            }
        }
        let visual = if is_instance {
            Visual::Instance {
                component: attribute(op, "component")?.into(),
                inputs,
            }
        } else {
            let kind = op
                .require_item_kind()
                .map_err(|message| unsupported(op, &message))?;
            if kind == ItemKind::CustomItem {
                self.geometry_targets.insert(key.to_owned());
                self.focus_targets.insert(key.to_owned());
            }
            Visual::Builtin(kind)
        };
        if matches!(
            visual,
            Visual::Builtin(
                ItemKind::ListView | ItemKind::GridView | ItemKind::TableView | ItemKind::TreeView
            )
        ) && children
            .iter()
            .filter(|child| child.repeat.is_some())
            .count()
            != 1
        {
            return Err(unsupported(
                op,
                "virtual view without one repeated template",
            ));
        }
        if table.is_some()
            && (bindings.iter().any(|binding| binding.name == "edit-on-tab")
                || state_bindings.contains_key("edit-on-tab"))
        {
            self.viewport_targets.insert(key.into());
        }
        let split = if matches!(visual, Visual::Builtin(ItemKind::SplitView)) {
            Some(split::Definition {
                fill: xrack_mlir::split_fill_slot(op).map_err(|error| invalid(op, error))?,
                panes: xrack_mlir::split_pane_names(op)
                    .map_err(|error| invalid(op, error))?
                    .into_boxed_slice(),
                handle: split_handle,
            })
        } else {
            None
        };
        let stack_routes = matches!(visual, Visual::Builtin(ItemKind::StackView))
            .then(|| children.iter().map(|page| page.id.to_string()).collect());
        let scene_plan = self
            .use_visual_plan
            .then(|| xrack_resources::ScenePlan::from_operation(op))
            .transpose()
            .map_err(|error| invalid(op, error))?
            .unwrap_or_default();
        let controls: Box<[Control]> = controlled_properties(op)
            .map(|(name, ty)| load_control(op, name, ty))
            .collect::<Result<_>>()?;
        // Only literal placement is independent of the parent's input context.
        let fixed_instance_placement = is_instance
            && repeat.is_none()
            && scroll_target.is_none()
            && initial_focus.is_none()
            && action.is_none()
            && render_selector.is_none()
            && record_combo.is_none()
            && combo_option.is_none()
            && row_links.is_empty()
            && state_bindings.is_empty()
            && state_timings.is_empty()
            && animations.is_empty()
            && controls.is_empty()
            && bindings.iter().all(|binding| {
                matches!(
                    binding.name,
                    "x" | "y" | "width" | "height" | "z" | "visible" | "opacity"
                ) && binding.expression.fixed_literal().is_some()
            });
        let static_subtree =
            self.use_visual_plan && op.attribute("xr.static_subtree") == Some("true");
        let literal_properties =
            if state_bindings.is_empty() && controls.is_empty() && !static_subtree {
                prepare_literal_properties(&visual, &mut bindings)
            } else {
                None
            };
        let has_scene_loaders = !scene_loaders.is_empty()
            || children.iter().any(|child| {
                child.repeat.is_none()
                    && matches!(child.visual, Visual::Builtin(_))
                    && child.has_scene_loaders
            });
        let click_handler = op.children().find(|child| {
            child.name() == "xr.handler" && child.attribute("name") == Some("clicked")
        });
        let action_source = if op.item_kind() == Some(ItemKind::Button) || click_handler.is_some() {
            trace_location(op).map(|element| {
                runtime::action_trace::ActionSourceRef::Loaded(Rc::new(
                    runtime::action_trace::ActionSource {
                        component: self.component_name.to_owned().into(),
                        element,
                        handler: click_handler.and_then(trace_location),
                    },
                ))
            })
        } else {
            None
        };
        Ok(Element {
            key: key.into(),
            action_source,
            #[cfg(all(feature = "live-reload", unix))]
            source: crate::live_inspect::Source::from_operation(op),
            spatial_editor_source: op
                .source_file()
                .filter(|file| {
                    let path = std::path::Path::new(file);
                    path.is_absolute() && path.extension().is_some_and(|ext| ext == "xr")
                })
                .map(|file| {
                    let span = op.span();
                    (Arc::from(file), span.line, span.column)
                }),
            media_source_file: matches!(
                visual,
                Visual::Builtin(
                    ItemKind::MediaPlayer | ItemKind::SoundEffect | ItemKind::MeshLoader3D
                )
            )
            .then(|| {
                xrack_resources::visual::runtime_asset_source_file(op, &self.assets.entry_file)
                    .into_owned()
            }),
            id: id.into(),
            repeat,
            delegate: op.attribute("delegate").is_some(),
            record_combo,
            standard_list,
            table,
            tree,
            split,
            stack_routes,
            day_cell,
            section_header,
            combo_option,
            clipboard_paste,
            clipboard_text,
            contains_delegate: is_instance
                || children
                    .iter()
                    .any(|child| child.repeat.is_none() && child.contains_delegate),
            visible_field,
            height_field,
            section_field,
            typeahead_field,
            row_key_field: field("row-key-field")?,
            instance_handlers,
            visual,
            grid_plan: scene_plan.grid.map(Arc::from),
            paint_plan: scene_plan.paint_order.map(Arc::from),
            static_subtree: static_subtree.then(|| {
                static_cache(
                    op.integer_attribute("xr.static_subtree_group"),
                    &self.assets.subtrees,
                )
            }),
            fixed_instance_placement,
            literal_properties,
            static_hidden,
            bindings,
            read_only_bindings,
            controls,
            offsets,
            scroll_target,
            initial_focus,
            action,
            action_group,
            button_group,
            non_exclusive,
            render_selector,
            state_bindings,
            animations,
            state_timings,
            conditions,
            handlers,
            links,
            row_links,
            children,
            timers,
            sound_effects,
            commands,
            native_dialogs,
            mesh_loaders,
            scene_repeaters,
            scene_loaders,
            has_scene_loaders,
            secondary_windows,
        })
    }

    fn standard_list(&mut self, op: Op<'m>) -> Result<Option<StandardList>> {
        if op.item_kind() != Some(ItemKind::StandardListView) {
            return Ok(None);
        }
        let model = op
            .children()
            .find(|child| child.name() == "xr.bind" && child.attribute("name") == Some("model"))
            .map(|binding| self.visual_binding(binding))
            .transpose()?;
        let label = xrack_mlir::record_role(op, "text-role")
            .map_err(|error| invalid(op, error))?
            .unwrap_or_else(|| "text".into())
            .split('.')
            .map(str::to_owned)
            .collect();
        Ok(Some(StandardList { model, label }))
    }

    fn record_combo(&mut self, op: Op<'m>) -> Result<Option<RecordCombo>> {
        let Some(combo) = RecordComboRef::from_operation(op).map_err(|error| invalid(op, error))?
        else {
            return Ok(None);
        };
        let path = |role: String| role.split('.').map(str::to_owned).collect();
        Ok(Some(RecordCombo {
            model: self.visual_binding(combo.model)?,
            label: path(combo.label),
            value: path(combo.value),
            enabled: combo.enabled.map(path),
        }))
    }

    fn row_field(&self, op: Op<'m>, value: ValueRef<'m>) -> Result<RowField> {
        let (base, path) =
            xrack_mlir::record_field_path(value).map_err(|error| invalid(op, error))?;
        let parameter = base
            .defining_operation()
            .filter(|operation| operation.name() == "xr.param")
            .ok_or_else(|| unsupported(op, "row link target"))?;
        if !matches!(
            value_kind(op, base)?,
            ValueType::Record(_) | ValueType::String
        ) {
            return Err(unsupported(op, "row link outside a record model"));
        }
        let item = attribute(parameter, "value")?.to_owned();
        if !self.row_parameters.iter().any(|(name, _)| *name == item) {
            return Err(invalid(op, "row link missing its repeated item"));
        }
        Ok(RowField {
            item,
            path: path.into_iter().map(str::to_owned).collect(),
        })
    }

    fn state_selector(&mut self, op: Op<'m>, value: ValueRef<'m>) -> Result<usize> {
        match self.expression(value, &[])?.as_ref() {
            Expression::StateSelect(index) => Ok(*index),
            _ => Err(invalid(op, "expected a state selector")),
        }
    }

    fn state_case(&mut self, op: Op<'m>) -> Result<StateCase> {
        let case = StateCaseRef::from_operation(op).map_err(|error| invalid(op, error))?;
        Ok(StateCase {
            selector: self.state_selector(op, case.selector)?,
            index: case.index,
            value: self.expression(case.value, &[])?,
        })
    }

    fn animation(&mut self, op: Op<'m>) -> Result<AnimationSpec> {
        use xrack_runtime::Easing;

        let timing = AnimationRef::from_operation(op).map_err(|error| invalid(op, error))?;
        let easing = match timing.curve {
            Some([x1, y1, x2, y2]) => Easing::cubic_bezier(x1, y1, x2, y2)
                .ok_or_else(|| invalid(op, "invalid animation easing"))?,
            None => Easing::LINEAR,
        };
        Ok(AnimationSpec {
            timing: Animation::new(timing.duration_ms, timing.delay_ms, easing),
            enabled: timing
                .enabled
                .map(|value| self.expression(value, &[]))
                .transpose()?,
        })
    }

    fn record_fields(&self, op: Op<'m>, name: &str) -> Result<&[RecordField]> {
        self.records
            .get(name)
            .map(|schema| schema.fields.as_slice())
            .ok_or_else(|| invalid(op, format_args!("unknown record {name}")))
    }

    fn table_editor(
        &self,
        op: Op<'m>,
        record: &str,
        path: &[String],
    ) -> Result<runtime::TableCellEditor> {
        use runtime::TableField;
        let missing = || invalid(op, format_args!("unknown table field {}", path.join(".")));
        let mut fields = self.record_fields(op, record)?;
        let (last, parents) = path.split_last().ok_or_else(missing)?;
        for name in parents {
            let Some(RecordField {
                ty: ValueType::Record(record),
                ..
            }) = fields.iter().find(|field| field.name == *name)
            else {
                return Err(missing());
            };
            fields = self.record_fields(op, record)?;
        }
        let field = fields
            .iter()
            .find(|field| field.name == *last)
            .ok_or_else(missing)?;
        Ok(match field.ty {
            ValueType::String => String::EDITOR,
            ValueType::Int => i64::EDITOR,
            ValueType::Float => f64::EDITOR,
            ValueType::Bool => bool::EDITOR,
            ValueType::Date => runtime::Date::EDITOR,
            ValueType::Time => runtime::Time::EDITOR,
            _ => {
                return Err(invalid(
                    op,
                    format_args!("unsupported editable table field {}", path.join(".")),
                ));
            }
        })
    }

    fn default_record(&self, op: Op<'m>, name: Rc<str>) -> Result<Value> {
        default_value(&self.records, &ValueType::Record(name)).map_err(|error| invalid(op, error))
    }

    fn visual_binding(&mut self, binding: Op<'m>) -> Result<Expr> {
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

    fn expression(&mut self, value: ValueRef<'m>, parameters: &[Parameter]) -> Result<Expr> {
        let key = (value, self.hoist_visual_subexpressions);
        if let Some(expression) = self.expressions.get(&key) {
            return Ok(expression.clone());
        }
        let op = value
            .defining_operation()
            .ok_or_else(|| Error::Invalid("value has no XR defining operation".into()))?;
        if self.hoist_visual_subexpressions
            && let Some(group) = VisualCacheGroup::for_subexpression(op)
        {
            // A planned subexpression already owns the full invariant graph.
            // Decode its operands without applying a second level of hoisting.
            self.hoist_visual_subexpressions = false;
            let expression = self.expression(value, parameters);
            self.hoist_visual_subexpressions = true;
            let expression = Rc::new(Expression::CachedVisual(
                self.visual_bindings.planned_slot(group),
                expression?,
            ));
            self.expressions.insert(key, expression.clone());
            return Ok(expression);
        }
        let ty = value_type(op, value)?;
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let scene_mount = |this: &mut Self, index| -> Result<_> {
            let transform = [
                argument(this, index)?,
                argument(this, index + 1)?,
                argument(this, index + 2)?,
                argument(this, index + 3)?,
            ];
            let appearance = if op.operand_count() > index + 4 {
                Some([argument(this, index + 4)?, argument(this, index + 5)?])
            } else {
                None
            };
            Ok(Box::new(SceneMountArguments {
                transform,
                appearance,
            }))
        };
        let arguments = |this: &mut Self| {
            (0..op.operand_count())
                .map(|index| argument(this, index))
                .collect::<Result<_>>()
        };
        let spelling = || attribute(op, "value");
        let expression = match op.name() {
            "xr.literal" => Expression::Literal(literal(op, &ty, spelling()?)?),
            "xr.read" => {
                let member = member(op, "value")?;
                if member.owner == "root"
                    && member.name != "check-state"
                    && let Some(&index) = self.root_reads.get(&member.name)
                {
                    Expression::ReadRoot(member, index)
                } else {
                    Expression::Read(member)
                }
            }
            "xr.scene_view_query" => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                let method = spelling()?;
                if method == "render-stats" {
                    self.render_stats_targets.insert(target.clone());
                } else {
                    self.scene_view_targets.insert(target.clone());
                    if xrack_syntax::builtins::scene_view_reads_item_sources(method) {
                        self.scene_item_targets.insert(target.clone());
                    }
                }
                Expression::SceneViewQuery(target, method.into(), arguments(self)?)
            }
            "xr.camera_2d_query" => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.camera_2d_targets.insert(target.clone());
                Expression::Camera2DQuery(target, spelling()? == "map-to-world", arguments(self)?)
            }
            "xr.trigger_3d_read" => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.physics_body_targets.insert(target.clone());
                Expression::Trigger3DRead(target, spelling()?.into())
            }
            "xr.spatial_pose_query" => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.spatial_pose_targets.insert(target.clone());
                Expression::SpatialPoseQuery(target, spelling()?.into(), arguments(self)?)
            }
            "xr.geometry_read" => {
                let target = attribute(op, "owner")?.to_owned();
                let name = spelling()?;
                self.geometry_targets.insert(target.clone());
                if name == "screen-center" {
                    self.camera_2d_targets.insert(target.clone());
                    Expression::Camera2DCenter(target)
                } else if let Some(axis) = xrack_syntax::builtins::scene_texture_size_axis(name) {
                    self.scene_texture_size_targets.insert(target.clone());
                    Expression::SceneTextureSize(target, axis)
                } else if let Some(bounds) = SpatialBoundsProperty::from_name(name) {
                    self.spatial_bounds_targets
                        .entry(target.clone())
                        .or_default()
                        .insert(bounds);
                    Expression::SpatialBoundsRead(target, bounds)
                } else if xrack_syntax::builtins::scene_node_pose_property(name).is_some() {
                    self.spatial_pose_targets.insert(target.clone());
                    Expression::SpatialPoseRead(target, name.into())
                } else if xrack_syntax::builtins::character_state_property(name).is_some() {
                    self.physics_body_targets.insert(target.clone());
                    Expression::CharacterStateRead(target, name.into())
                } else if name == "preload-ready" {
                    Expression::ScenePreloadReady(target)
                } else {
                    let metric = match name {
                        "layout-ready" => None,
                        name => {
                            Some(runtime::GeometryMetric::from_name(name).ok_or_else(|| {
                                invalid(op, format_args!("unknown geometry metric {name}"))
                            })?)
                        }
                    };
                    Expression::GeometryRead(target, metric)
                }
            }
            "xr.viewport_read" | "xr.flick_motion_read" => {
                let target = attribute(op, "owner")?.to_owned();
                let name = spelling()?;
                let metric = viewport::Metric::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown viewport metric {name}")))?;
                self.viewport_targets.insert(target.clone());
                Expression::ViewportRead(target, metric)
            }
            "xr.check_group_read" => {
                Expression::Read(Member::new(attribute(op, "owner")?, "check-state"))
            }
            "xr.action_group_read" => Expression::ActionGroupRead(attribute(op, "owner")?.into()),
            "xr.mesh_loader_read" => Expression::MeshLoaderRead(
                attribute(op, "owner")?.into(),
                spelling()?.into(),
                if op.operand_count() == 0 {
                    None
                } else {
                    Some(scene_mount(self, 0)?)
                },
            ),
            "xr.native_dialog_read" => {
                let name = spelling()?;
                let field = native_dialog::Read::parse(name).ok_or_else(|| {
                    invalid(op, format_args!("unknown native dialog field {name}"))
                })?;
                Expression::NativeDialogRead(attribute(op, "owner")?.into(), field)
            }
            "xr.window_read" => {
                let name = spelling()?;
                let metric = runtime::WindowMetric::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown window metric {name}")))?;
                Expression::WindowRead(metric)
            }
            "xr.window_geometry_read" => Expression::WindowGeometryRead(
                runtime::WindowGeometryProperty::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown native window geometry property"))?,
            ),
            "xr.window_application_state" => Expression::WindowApplicationState,
            "xr.swipe_read" | "xr.scale_rotate_read" => {
                let name = spelling()?;
                let read = gesture::Metric::parse(op.name(), name)
                    .ok_or_else(|| invalid(op, format_args!("unknown gesture metric {name}")))?;
                Expression::GestureRead(attribute(op, "owner")?.into(), read)
            }
            "xr.hover_read" => {
                let name = spelling()?;
                let read = pointer::HoverRead::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown hover property {name}")))?;
                Expression::HoverRead(attribute(op, "owner")?.into(), read)
            }
            "xr.touch_area_read" => {
                let name = spelling()?;
                let read = pointer::Read::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown pointer property {name}")))?;
                Expression::PointerRead(attribute(op, "owner")?.into(), read)
            }
            "xr.text_command_available" => {
                let member = member(op, "value")?;
                self.focus_targets.insert(member.owner.clone());
                self.text_command_targets.insert(member.owner.clone());
                Expression::TextCommandAvailable(member)
            }
            "xr.text_selection_read" => {
                let member = member(op, "value")?;
                self.focus_targets.insert(member.owner.clone());
                self.text_selection_targets.insert(member.owner.clone());
                Expression::TextSelectionRead(member)
            }
            "xr.focus_read" => {
                let owner = attribute(op, "owner")?;
                self.focus_targets.insert(owner.into());
                Expression::FocusRead(owner.into(), spelling()? == "focus-within")
            }
            "xr.area_2d_read" => {
                let target = attribute(op, "owner")?;
                self.area_2d_targets.insert(target.into());
                Expression::Area2DRead(target.into(), spelling()?.into())
            }
            "xr.game_action_read" => {
                let owner = attribute(op, "owner")?;
                self.focus_targets.insert(owner.into());
                Expression::GameActionRead(owner.into(), spelling()?.into(), arguments(self)?)
            }
            "xr.game_clock_read" => Expression::GameClockTick(attribute(op, "owner")?.to_owned()),
            "xr.combo_popup_read" => {
                let owner = attribute(op, "owner")?;
                self.combo_popup_targets.insert(owner.into());
                Expression::ComboPopupRead(owner.into(), spelling()? == "popup-open")
            }
            "xr.button_pressed" => {
                let owner = attribute(op, "owner")?;
                self.button_press_targets.insert(owner.into());
                Expression::ButtonPressed(owner.into())
            }
            "xr.button_checked" => Expression::ButtonChecked(attribute(op, "owner")?.into()),
            "xr.radio_checked" => Expression::RadioChecked {
                target: attribute(op, "owner")?.into(),
                group: spelling()?.into(),
            },
            "xr.navigation_count" => Expression::NavigationCount(attribute(op, "owner")?.into()),
            "xr.navigation_index" => Expression::NavigationIndex(attribute(op, "owner")?.into()),
            "xr.navigation_active" => Expression::NavigationActive {
                target: attribute(op, "owner")?.into(),
                group: spelling()?.into(),
            },
            "xr.toggle_state_read" => Expression::ToggleStateRead(member(op, "value")?),
            "xr.numeric_value_read" => Expression::NumericValueRead(member(op, "value")?),
            "xr.combo_state_read" => {
                let fallback = default_value(&self.records, &value_kind(op, value)?)
                    .map_err(|error| invalid(op, error))?;
                Expression::ComboStateRead(member(op, "value")?, fallback)
            }
            "xr.range_position_read" => {
                let member = member(op, "value")?;
                self.range_position_targets.insert(member.owner.clone());
                Expression::RangePositionRead(member)
            }
            "xr.dynamic_action" | "xr.dynamic_read" => Expression::Dynamic(
                attribute(op, "owner")?.into(),
                attribute(op, "value")?
                    .split(':')
                    .map(str::to_owned)
                    .collect(),
                (0..op.operand_count())
                    .map(|index| argument(self, index))
                    .collect::<Result<_>>()?,
            ),
            "xr.loader_external_status" => {
                Expression::LoaderExternalStatus(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            "xr.loader_mounted" => {
                Expression::LoaderMounted(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            "xr.loader_external_scene"
            | "xr.loader_scene"
            | "xr.loader_3d_external_scene"
            | "xr.loader_3d_scene" => {
                let owner = attribute(op, "owner")?.into();
                let source = argument(self, 0)?;
                let placement = if matches!(
                    op.name(),
                    "xr.loader_3d_external_scene" | "xr.loader_3d_scene"
                ) {
                    Some(scene_mount(self, 1)?)
                } else {
                    None
                };
                match op.name() {
                    "xr.loader_external_scene" | "xr.loader_3d_external_scene" => {
                        Expression::LoaderExternalScene(owner, source, placement)
                    }
                    _ => Expression::LoaderScene(owner, source, placement),
                }
            }
            "xr.loader_3d_progress" => {
                Expression::Loader3DProgress(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            "xr.repeater_3d_scene" => Expression::Repeater3DScene(
                attribute(op, "owner")?.into(),
                if op.operand_count() == 0 {
                    None
                } else {
                    Some(scene_mount(self, 0)?)
                },
            ),
            "xr.stack_read" => Expression::StackRead(
                attribute(op, "owner")?.into(),
                StackRead::from_operation(op).map_err(|error| invalid(op, error))?,
            ),
            "xr.split_state_read" => Expression::SplitSave(attribute(op, "owner")?.into()),
            "xr.split_resizing" => Expression::SplitResizing(attribute(op, "owner")?.into()),
            "xr.tree_query" => {
                let method = spelling()?;
                let query = tree::Query::parse(method).ok_or_else(|| unsupported(op, method))?;
                Expression::TreeQuery(attribute(op, "owner")?.into(), query, argument(self, 0)?)
            }
            "xr.tree_selection_keys" | "xr.list_selection_keys" => {
                Expression::SelectionKeys(attribute(op, "owner")?.into())
            }
            "xr.list_selection_read" => {
                Expression::ListSelectionRead(attribute(op, "owner")?.into())
            }
            "xr.list_row_selected" => {
                Expression::ListRowSelected(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            "xr.view_count" => Expression::ViewCount {
                owner: attribute(op, "owner")?.into(),
                source: spelling()? == "source-row-count",
            },
            "xr.view_index" if spelling()? == "view-index-for-key" => {
                Expression::ViewIndexForKey(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            "xr.view_index" => {
                let method = spelling()?;
                let direction = runtime::ViewIndex::parse(method).ok_or_else(|| {
                    invalid(op, format_args!("unknown view index query {method}"))
                })?;
                Expression::ViewIndex(
                    attribute(op, "owner")?.into(),
                    argument(self, 0)?,
                    direction,
                )
            }
            "xr.table_selection_read" | "xr.table_sort_read" | "xr.table_history_read" => {
                Expression::TableRead(
                    attribute(op, "owner")?.into(),
                    xrack_mlir::TableRead::from_operation(op)
                        .map_err(|error| invalid(op, error))?,
                )
            }
            "xr.scroll_control_read" => {
                let member = member(op, "value")?;
                if matches!(
                    member.name.as_str(),
                    "visual-position" | "visual-size" | "active" | "pressed" | "hovered"
                ) {
                    self.geometry_targets.insert(member.owner.clone());
                }
                Expression::ScrollControlRead(member)
            }
            "xr.instance_table_url" => Expression::Literal(Value::InstanceTable3D(
                self.assets
                    .instance_tables
                    .get(spelling()?)
                    .cloned()
                    .ok_or_else(|| invalid(op, "unresolved instance table"))?,
            )),
            "xr.particle_shape_url" => Expression::Literal(Value::String(spelling()?.to_owned())),
            "xr.text_file" => Expression::Literal(Value::String(attribute(op, "contents")?.into())),
            "xr.material_shader_url" => Expression::Literal(Value::String(
                runtime::material_shader::resource_key(spelling()?),
            )),
            "xr.sky_shader_url" => Expression::Literal(Value::String(spelling()?.to_owned())),
            "xr.shader_url" => Expression::Literal(Value::String(
                self.assets
                    .effects
                    .get(spelling()?)
                    .ok_or_else(|| invalid(op, "unresolved scene effect shader"))?
                    .to_string(),
            )),
            "xr.texture_url" | "xr.texture_mip_url" => {
                let mipmaps =
                    xrack_syntax::texture_source::TextureMipmaps::from_operation(op.name())
                        .ok_or_else(|| invalid(op, "invalid texture URL operation"))?;
                Expression::Literal(Value::String(runtime::scene3d::texture_resource_key(
                    spelling()?,
                    mipmaps,
                )))
            }
            "xr.environment_url" => Expression::Literal(Value::String(
                runtime::scene3d::environment_resource_key(spelling()?),
            )),
            "xr.mesh_url"
            | "xr.mesh_lod_url"
            | "xr.mesh_lightmap_url"
            | "xr.mesh_lod_lightmap_url" => {
                let options = runtime::scene3d::MeshImportOptions::from_operation(op.name())
                    .ok_or_else(|| invalid(op, format_args!("invalid mesh import operation")))?;
                Expression::Literal(Value::String(runtime::scene3d::mesh_resource_key(
                    spelling()?,
                    options,
                )))
            }
            "xr.image_url" => {
                let url = spelling()?;
                let image = if url.is_empty() {
                    ImageAsset::default()
                } else {
                    self.assets
                        .images
                        .get(url)
                        .cloned()
                        .ok_or_else(|| invalid(op, format_args!("unresolved image {url:?}")))?
                };
                Expression::Literal(Value::ImageAsset(image))
            }
            "xr.image_dimension" => {
                let axis = match spelling()? {
                    "width" => 0,
                    "height" => 1,
                    _ => return Err(invalid(op, "invalid image dimension")),
                };
                Expression::ImageDimension(argument(self, 0)?, axis)
            }
            "xr.media_read" => Expression::MediaRead(member(op, "value")?),
            "xr.text_accepts" => Expression::TextAccepts(attribute(op, "owner")?.into()),
            "xr.text_validity" => Expression::TextValidity(attribute(op, "owner")?.into()),
            "xr.image_playback_read" => Expression::ImagePlaybackRead(member(op, "value")?),
            "xr.nine_slice" => {
                let edges =
                    xrack_resources::nine_slice_edges(op).map_err(|error| invalid(op, error))?;
                Expression::NineSlice(argument(self, 0)?, edges)
            }
            "xr.local" | "xr.loop_param" => {
                let name = if op.name() == "xr.local" {
                    attribute(op, "name")?
                } else {
                    spelling()?
                };
                Expression::Param(
                    parameters
                        .iter()
                        .rposition(|parameter| parameter.name == name)
                        .ok_or_else(|| invalid(op, format_args!("unknown loop binding {name}")))?,
                )
            }
            "xr.param" => {
                let name = spelling()?;
                if let Some(index) = parameters
                    .iter()
                    .position(|parameter| parameter.name == name)
                {
                    Expression::Param(index)
                } else if self
                    .row_parameters
                    .iter()
                    .any(|(item, index)| item == name || index.as_deref() == Some(name))
                {
                    Expression::RowParam(name.to_owned())
                } else if self.in_split_handle
                    && let Some(parameter) = split::Parameter::parse(name)
                {
                    Expression::SplitHandleParam(parameter)
                } else if self.in_day_cell
                    && let Some(parameter) = calendar::Parameter::parse(name)
                {
                    Expression::CalendarCellParam(parameter)
                } else if self.in_section_header
                    && let Some(parameter) = runtime::ListSectionParameter::parse(name)
                {
                    Expression::ListSectionParam(parameter)
                } else if self.in_combo_option
                    && let Some(parameter) = runtime::ComboOptionParameter::parse(name)
                {
                    Expression::ComboOptionParam(parameter)
                } else {
                    return Err(invalid(op, format_args!("unknown parameter {name}")));
                }
            }
            "xr.unary" => {
                let operator =
                    UnaryOperator::from_operation(op).map_err(|error| invalid(op, error))?;
                let input = argument(self, 0)?;
                if operator == UnaryOperator::Positive {
                    return Ok(input);
                }
                Expression::Unary(operator, input)
            }
            "xr.concat" => {
                let parts = (0..op.operand_count())
                    .map(|index| {
                        let input = argument(self, index)?;
                        Ok(match input.as_ref() {
                            Expression::Literal(Value::String(text)) => {
                                crate::TextPart::Static(Rc::from(text.as_str()))
                            }
                            _ => crate::TextPart::Dynamic(input),
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                Expression::Concat(parts)
            }
            "xr.binary" => Expression::Binary(
                BinaryOperator::from_operation(op).map_err(|error| invalid(op, error))?,
                argument(self, 0)?,
                argument(self, 1)?,
            ),
            "xr.enum_parameter" => {
                let name = spelling()?;
                let index = self
                    .enum_bindings
                    .iter()
                    .rposition(|binding| binding == name)
                    .ok_or_else(|| invalid(op, format_args!("unknown enum binding {name}")))?;
                Expression::Param(parameters.len() + index)
            }
            "xr.enum_construct" => {
                let Type::Record(name) = ty else {
                    return Err(invalid(op, "expected enum result"));
                };
                let tag = op
                    .integer_attribute("tag")
                    .ok_or_else(|| invalid(op, "missing enum tag"))?;
                let names = op
                    .string_array_attribute("fields")
                    .ok_or_else(|| invalid(op, "missing enum payload fields"))?;
                if names.len() != op.operand_count() {
                    return Err(invalid(op, "enum field count mismatch"));
                }
                let mut fields = vec![(
                    xrack_syntax::ast::ENUM_TAG_FIELD.into(),
                    Rc::new(Expression::Literal(Value::Int(tag))),
                )];
                for (index, field) in names.into_iter().enumerate() {
                    fields.push((field.into(), argument(self, index)?));
                }
                Expression::Record {
                    name: name.into(),
                    fields,
                    base: None,
                }
            }
            "xr.enum_match" => {
                let subject = operand(op, 0)?;
                let Type::Record(name) = value_type(op, subject)? else {
                    return Err(invalid(op, "expected enum scrutinee"));
                };
                let schema = self
                    .records
                    .get(name.as_ref())
                    .ok_or_else(|| invalid(op, "unknown enum schema"))?;
                let mut cases = Vec::new();
                for case in op.children().filter(|op| op.name() == "xr.enum_case") {
                    let ordinal = case
                        .integer_attribute("ordinal")
                        .and_then(|tag| usize::try_from(tag).ok())
                        .ok_or_else(|| invalid(case, "invalid enum case ordinal"))?;
                    let fields = schema
                        .variants
                        .get(ordinal)
                        .ok_or_else(|| invalid(case, "unknown enum case variant"))?;
                    let scope = attribute(case, "name")?;
                    let names: Vec<_> = fields.iter().map(|field| field.name.clone()).collect();
                    let result = case
                        .children()
                        .find(|child| child.name() == "xr.enum_result")
                        .ok_or_else(|| invalid(case, "missing enum case result"))?;
                    cases.push((names, result, scope));
                }
                let cases = cases
                    .into_iter()
                    .map(|(fields, op, scope)| {
                        let input = operand(op, 0)?;
                        let enclosing = self.enum_bindings.len();
                        self.enum_bindings
                            .extend((0..fields.len()).map(|index| format!("{scope}_{index}")));
                        let result = self.expression(input, parameters);
                        self.enum_bindings.truncate(enclosing);
                        Ok(EnumCase {
                            fields,
                            result: result?,
                        })
                    })
                    .collect::<Result<_>>()?;
                Expression::EnumMatch {
                    name: name.into(),
                    subject: argument(self, 0)?,
                    cases,
                }
            }
            "xr.match_enum" => Expression::MatchEnum(
                argument(self, 0)?,
                (1..op.operand_count())
                    .map(|index| argument(self, index))
                    .collect::<Result<_>>()?,
            ),
            "xr.select" => {
                Expression::Select(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            "xr.cast" | "xr.to_ratio" => Expression::Cast(argument(self, 0)?),
            "xr.math_function" => {
                let kind = MathFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown math function"))?;
                Expression::MathFunction(kind, arguments(self)?)
            }
            "xr.physics_function" => {
                let kind = PhysicsFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown physics function"))?;
                Expression::PhysicsFunction(kind, arguments(self)?)
            }
            "xr.geometry_function" => {
                let kind = GeometryFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown geometry function"))?;
                Expression::GeometryFunction(kind, arguments(self)?)
            }
            "xr.string_split" => {
                Expression::StringFunction(StringFunction::Split, arguments(self)?)
            }
            "xr.string_join" => Expression::StringFunction(StringFunction::Join, arguments(self)?),
            "xr.string_function" => {
                let kind = StringFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown string function"))?;
                Expression::StringFunction(kind, arguments(self)?)
            }
            "xr.scene_measure_path" => {
                Expression::SceneMeasurePath(argument(self, 0)?, argument(self, 1)?)
            }
            "xr.model_filter" | "xr.model_lookup" | "xr.model_sort_by" => {
                Expression::ModelProjection {
                    model: argument(self, 0)?,
                    field: spelling()?.split('.').map(str::to_owned).collect(),
                    option: argument(self, 1)?,
                    filter: op.name() != "xr.model_sort_by",
                    exact: op.name() == "xr.model_lookup",
                }
            }
            "xr.model_count" => Expression::ModelCount(argument(self, 0)?),
            "xr.model_is_empty" => Expression::ModelIsEmpty(argument(self, 0)?),
            "xr.model_at" => {
                Expression::ModelAt(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            "xr.model_sum_prefix" => Expression::ModelSumPrefix {
                model: argument(self, 0)?,
                field: ModelNumberField::parse(spelling()?),
                end: argument(self, 1)?,
                sign: argument(self, 2)?,
            },
            "xr.model_numeric_bound" => Expression::ModelNumericBound {
                model: argument(self, 0)?,
                field: ModelNumberField::parse(spelling()?),
                fallback: argument(self, 1)?,
                upper: argument(self, 2)?,
            },
            "xr.model_nearest_index" => Expression::ModelNearestIndex(
                argument(self, 0)?,
                ModelNumberField::parse(spelling()?),
                argument(self, 1)?,
            ),
            "xr.model_index_of" => Expression::ModelIndexOf(
                argument(self, 0)?,
                spelling()?.split('.').map(str::to_owned).collect(),
                argument(self, 1)?,
            ),
            "xr.color_function" => {
                let kind = ColorFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown color function"))?;
                Expression::ColorFunction(kind, arguments(self)?)
            }
            "xr.source_directory" => {
                let (source, absolute, web) =
                    xrack_resources::visual::canvas_source_paths(op, &self.assets.entry_file);
                let directory = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
                    web
                } else {
                    xrack_runtime::canvas_source_directory(&source, &absolute)
                };
                Expression::Literal(Value::String(directory))
            }
            "xr.locale" => Expression::Locale,
            "xr.system_color_scheme"
            | "xr.system_layout_direction"
            | "xr.system_increased_contrast"
            | "xr.system_reduce_motion" => Expression::SystemAppearance(
                xrack_syntax::builtins::SystemAppearanceProperty::from_operation(op.name())
                    .ok_or_else(|| invalid(op, "unknown system appearance operation"))?,
            ),
            "xr.format_number" => Expression::FormatNumber(argument(self, 0)?, argument(self, 1)?),
            "xr.parse_number" => Expression::ParseNumber(argument(self, 0)?, argument(self, 1)?),
            "xr.format_fixed" => Expression::FormatFixed(
                argument(self, 0)?,
                spelling()?
                    .parse::<usize>()
                    .map_err(|_| invalid(op, "invalid fixed precision"))?,
            ),
            "xr.round" => Expression::Round(argument(self, 0)?),
            "xr.stringify" => Expression::Stringify(argument(self, 0)?),
            "xr.solid_brush" => Expression::SolidBrush(argument(self, 0)?),
            "xr.linear_gradient" | "xr.radial_gradient" => {
                let GradientRef { angle, stops } =
                    GradientRef::from_operation(op).map_err(|error| invalid(op, error))?;
                let angle = angle
                    .map(|value| self.expression(value, parameters))
                    .transpose()?;
                let stops = stops
                    .into_iter()
                    .map(|(color, offset)| {
                        Ok((
                            self.expression(color, parameters)?,
                            self.expression(offset, parameters)?,
                        ))
                    })
                    .collect::<Result<_>>()?;
                let cache = if self.use_visual_plan {
                    GradientRef::static_group(op)
                        .map(|group| static_cache(Some(group), &self.assets.gradients))
                } else {
                    None
                };
                Expression::Gradient {
                    angle,
                    stops,
                    cache,
                }
            }
            "xr.state_select" => {
                let conditions = arguments(self)?;
                let index = self.selectors.len();
                let owner = attribute(op, "owner")?;
                self.selectors.push(StateSelector {
                    owner: owner.into(),
                    conditions,
                    persistent: self.analysis.persistent_state_selectors.contains_key(owner),
                });
                Expression::StateSelect(index)
            }
            "xr.translate" => {
                let translation =
                    TranslationRef::from_operation(op).map_err(|error| invalid(op, error))?;
                Expression::Translate {
                    id: translation.id.to_owned(),
                    arguments: translation
                        .arguments
                        .into_iter()
                        .map(|(name, value)| {
                            Ok((name.to_owned(), self.expression(value, parameters)?))
                        })
                        .collect::<Result<_>>()?,
                }
            }
            "xr.markdown" => Expression::Literal(Value::StyledText(
                self.assets
                    .markdown
                    .get(spelling()?)
                    .ok_or_else(|| invalid(op, "unresolved Markdown literal"))?
                    .clone(),
            )),
            "xr.make_record" => {
                let Type::Record(name) = ty else {
                    return Err(invalid(op, "expected record result"));
                };
                let names: Vec<_> = self
                    .record_fields(op, &name)?
                    .iter()
                    .map(|field| field.name.clone())
                    .collect();
                let values: Vec<_> = arguments(self)?;
                if names.len() != values.len() {
                    return Err(invalid(op, "record field count mismatch"));
                }
                Expression::Record {
                    name: name.into(),
                    fields: names.into_iter().zip(values).collect(),
                    base: None,
                }
            }
            "xr.update_record" => {
                let Type::Record(name) = ty else {
                    return Err(invalid(op, "expected record result"));
                };
                let update =
                    RecordUpdateRef::from_operation(op).map_err(|error| invalid(op, error))?;
                Expression::Record {
                    name: name.into(),
                    fields: update
                        .fields
                        .into_iter()
                        .map(|(name, value)| {
                            Ok((name.to_owned(), self.expression(value, parameters)?))
                        })
                        .collect::<Result<_>>()?,
                    base: Some(self.expression(update.base, parameters)?),
                }
            }
            "xr.default_record" => {
                let Type::Record(name) = ty else {
                    return Err(invalid(op, "expected record result"));
                };
                Expression::Literal(self.default_record(op, name.into())?)
            }
            "xr.record_array" => {
                let Type::RecordList(name) = ty else {
                    return Err(invalid(op, "expected record list result"));
                };
                Expression::RecordArray(name.into(), arguments(self)?)
            }
            "xr.get_field" => Expression::RecordField(argument(self, 0)?, spelling()?.to_owned()),
            "xr.date_field"
            | "xr.time_field"
            | "xr.font_field"
            | "xr.point2d_field"
            | "xr.point3d_field"
            | "xr.vector3d_field"
            | "xr.transform3d_field"
            | "xr.quaternion3d_field"
            | "xr.rotation_track3d_field"
            | "xr.hit3d_field"
            | "xr.physics_contact3d_field"
            | "xr.physics_hit3d_field"
            | "xr.bounds3d_field"
            | "xr.mesh_asset3d_field"
            | "xr.mesh_node3d_field"
            | "xr.mesh_material3d_field"
            | "xr.bounds2d_field"
            | "xr.viewray3d_field"
            | "xr.projected_point3d_field"
            | "xr.surface_anchor3d_field"
            | "xr.render_stats3d_field"
            | "xr.instance3d_field"
            | "xr.instance_table3d_field"
            | "xr.texture_data2d_field"
            | "xr.texture_data3d_field"
            | "xr.walk_result3d_field"
            | "xr.vector2d_field"
            | "xr.key_field"
            | "xr.wheel_field"
            | "xr.pointer_field"
            | "xr.touch_point_field" => Expression::BuiltinField(
                argument(self, 0)?,
                BuiltinField::from_operation(op).map_err(|error| invalid(op, error))?,
            ),
            "xr.walk_result3d" => {
                Expression::MakeWalkResult3D([argument(self, 0)?, argument(self, 1)?])
            }
            "xr.make_date" => {
                Expression::MakeDate([argument(self, 0)?, argument(self, 1)?, argument(self, 2)?])
            }
            "xr.date_is_valid" => Expression::DateIsValid(argument(self, 0)?),
            "xr.date_weekday" => Expression::DateWeekday(argument(self, 0)?),
            "xr.date_months" => Expression::DateMonths(argument(self, 0)?, argument(self, 1)?),
            "xr.date_month_index" => Expression::DateMonthIndex(
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
            ),
            "xr.date_parse_iso" => Expression::DateParseIso(argument(self, 0)?, argument(self, 1)?),
            "xr.date_is_selectable" => Expression::DateIsSelectable(arguments(self)?),
            "xr.date_add_days" => {
                Expression::DateAddDays(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            "xr.date_add_months" => Expression::DateAddMonths(
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
            ),
            "xr.time_parse_iso" => Expression::TimeParseIso(argument(self, 0)?, argument(self, 1)?),
            "xr.time_is_valid_iso" => Expression::TimeIsValidIso(argument(self, 0)?),
            "xr.time_format_iso" => {
                Expression::TimeFormatIso(argument(self, 0)?, argument(self, 1)?)
            }
            "xr.time_in_range" => {
                Expression::TimeInRange(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            "xr.make_time" => {
                Expression::MakeTime([argument(self, 0)?, argument(self, 1)?, argument(self, 2)?])
            }
            "xr.make_font" => Expression::MakeFont([
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
                argument(self, 3)?,
            ]),
            "xr.pointer_buttons" => Expression::PointerButtons(arguments(self)?),
            "xr.array" => Expression::Array(arguments(self)?),
            "xr.int_array" => Expression::IntArray(arguments(self)?),
            "xr.date_array" => Expression::DateArray(arguments(self)?),
            "xr.hit3d_array" => Expression::Hit3DArray(arguments(self)?),
            "xr.physics_contact3d_array" => Expression::PhysicsContact3DArray(arguments(self)?),
            "xr.physics_hit3d_array" => Expression::PhysicsHit3DArray(arguments(self)?),
            "xr.call" => Expression::Call(
                member(op, "value")?,
                arguments(self)?,
                CallSite::from_operation(op),
            ),
            _ => return Err(unsupported(op, op.name())),
        };
        let expression = Rc::new(expression);
        self.expressions.insert(key, expression.clone());
        Ok(expression)
    }
}

fn load_control(op: Op<'_>, name: &'static str, ty: Type) -> Result<Control> {
    let kind_name = op
        .require_item_kind()
        .map_err(|message| invalid(op, &message))?;
    let default = control_default(kind_name, name, &ty).ok_or_else(|| {
        invalid(
            op,
            format_args!("unsupported control default {kind_name}.{name}"),
        )
    })?;
    let fallback = |value| match value {
        ControlLiteral::Literal(value) => literal(op, &ty, value),
        ControlLiteral::TypeDefault => runtime_default(&kind(op, &ty)?)
            .ok_or_else(|| invalid(op, "missing control type default")),
    };
    Ok(Control {
        name,
        default: match default {
            ControlDefault::Value(value) => ControlDefault::Value(fallback(value)?),
            ControlDefault::Binding(property, value) => {
                ControlDefault::Binding(property, fallback(value)?)
            }
            ControlDefault::Control(property) => ControlDefault::Control(property),
        },
        omit_default: name == "edit-text" && default_combo_edit_text(op),
    })
}

pub(super) fn default_value(
    records: &RecordSchemas,
    ty: &ValueType,
) -> std::result::Result<Value, String> {
    match ty {
        ValueType::Record(name) => {
            let schema = records
                .get(name.as_ref())
                .ok_or_else(|| format!("unknown record {name}"))?;
            let fields = schema
                .fields
                .iter()
                .chain(schema.variants.first().into_iter().flatten())
                .map(|field| Ok((field.name.clone(), default_value(records, &field.ty)?)))
                .collect::<std::result::Result<_, String>>()?;
            Ok(Value::Record(RecordValue::new(name.clone(), fields)))
        }
        ValueType::RecordList(name) => {
            Ok(Value::RecordList(RecordList::new(name.clone(), Vec::new())))
        }
        ValueType::StringList => Ok(Value::StringList(Vec::new())),
        ValueType::IntList => Ok(Value::IntList(Vec::new())),
        ValueType::DateList => Ok(Value::DateList(Vec::new())),
        _ => runtime_default(ty).ok_or_else(|| format!("no runtime default for {ty:?}")),
    }
}

/// Match the defaults of the concrete runtime fields in generated Rust records.
fn runtime_default(kind: &ValueType) -> Option<Value> {
    macro_rules! defaults {
        ($($variant:ident),* $(,)?) => {
            match kind {
                $(ValueType::$variant => Value::$variant(Default::default()),)*
                ValueType::Image => Value::ImageAsset(ImageAsset::default()),
                ValueType::SceneModel3D => Value::SceneObjects(Default::default()),
                ValueType::Percent => Value::Percent(Percent(0.0)),
                ValueType::Record(_) | ValueType::RecordList(_) | ValueType::StringList | ValueType::IntList | ValueType::DateList => return None,
            }
        };
    }
    Some(defaults!(
        Point2D,
        Point3D,
        Vector3D,
        Quaternion3D,
        RotationTrack3D,
        Hit3D,
        Hit3DList,
        PhysicsContact3D,
        PhysicsHit3D,
        PhysicsContact3DList,
        PhysicsHit3DList,
        Bounds2D,
        ViewRay3D,
        ProjectedPoint3D,
        SurfaceAnchor3D,
        RenderStats3D,
        Instance3D,
        InstanceTable3D,
        TextureData2D,
        TextureData3D,
        MeshAsset3D,
        MeshNode3D,
        MeshMaterial3D,
        Bounds3D,
        WalkResult3D,
        PhysicsWorld3D,
        Vector2D,
        Transform2D,
        Transform3D,
        EventResult,
        FocusReason,
        DialogRole,
        StandardButtonKind,
        DrawerEdge,
        FileDialogMode,
        MessageLevel,
        MessageButtons,
        KeyEvent,
        WheelEvent,
        PointerEvent,
        PointerEventKind,
        PointerButton,
        PointerButtons,
        CursorShape,
        SwipeSide,
        DragAction,
        TouchPoint,
        TouchPoints,
        KeyModifiers,
        Bool,
        Int,
        Float,
        Length,
        Color,
        Brush,
        String,
        Date,
        Time,
        Font,
        CheckState,
        StyledText,
        LayoutAlignment,
        Orientation,
        ScrollSnapMode,
        ScrollAlignment,
        SelectionTarget,
        SelectionGesture,
        ScrollBarPolicy,
        FlickDirection,
        FlickBoundsBehavior,
        FlickBoundsMovement,
        PopupPlacement,
        LayoutDirection,
        FlexboxLayoutDirection,
        FlexboxLayoutWrap,
        CrossAxisAlignment,
        TextWrap,
        MouseSelectionMode,
        InputValidity,
        TextHorizontalAlignment,
        TextVerticalAlignment,
        TextOverflow,
        ColorScheme,
        ApplicationState,
        SceneToneMap,
        InputType,
        InputPurpose,
        KeyboardCapitalization,
        ReturnKey,
        AccessibleLive,
        DialInputMode,
        LogLevel,
        ImageFit,
        ImageTileMode,
        ImageHorizontalAlignment,
        ImageVerticalAlignment,
        ImageRendering,
        ButtonDisplay,
    ))
}

fn static_name(value: &str, names: &'static [&'static str]) -> Option<&'static str> {
    names.iter().copied().find(|&name| name == value)
}

fn property_name(op: Op<'_>) -> Result<&'static str> {
    let name = attribute(op, "name")?;
    static_name(name, PROPERTIES)
        .or_else(|| {
            xrack_syntax::builtins::SPRITE_FRAME_PROPERTIES
                .iter()
                .find_map(|(field, _)| (*field == name).then_some(*field))
        })
        .or_else(|| xrack_syntax::builtins::spatial_property_names().find(|field| *field == name))
        .or_else(|| {
            xrack_syntax::builtins::MESH_LOADER_INPUTS
                .iter()
                .chain(xrack_syntax::builtins::SOUND_SPATIAL_FIELDS)
                .find_map(|(field, _)| (*field == name).then_some(*field))
        })
        .ok_or_else(|| unsupported(op, &format!("visual property {name}")))
}

const PROPERTIES: &[&str] = &[
    "area-tag",
    "area-shape",
    "area-sweep-epoch",
    "monitoring",
    "monitorable",
    "collision-layer",
    "collision-mask",
    "center",
    "zoom",
    "rotation",
    "limit-min",
    "limit-max",
    "map-columns",
    "tiles",
    "tile-transforms",
    "tile-width",
    "tile-height",
    "canvas-commands",
    "canvas-viewport-w",
    "canvas-viewport-h",
    "canvas-item-w",
    "canvas-item-h",
    "canvas-view-w",
    "canvas-view-h",
    "canvas-content-w",
    "canvas-content-h",
    "canvas-offset-x",
    "canvas-offset-y",
    "canvas-tile-size",
    "canvas-tile-width",
    "canvas-tile-height",
    "canvas-threaded",
    "canvas-cooperative",
    "canvas-context-idle",
    "canvas-paint-serial",
    "canvas-no-antialias",
    "canvas-smooth",
    "canvas-image-requests",
    "canvas-resource-directory",
    "canvas-request-id",
    "canvas-request-kind",
    "canvas-request-x",
    "canvas-request-y",
    "canvas-request-w",
    "canvas-request-h",
    "canvas-request-text",
    "canvas-request-directory",
    "canvas-request-font",
    "canvas-request-small-caps",
    "canvas-request-oblique",
    "canvas-request-scale",
    "canvas-request-exact-size",
    "canvas-request-window-scale",
    "canvas-request-output-w",
    "canvas-request-output-h",
    "canvas-request-commands",
    "canvas-request-sources",
    "canvas-request-content-w",
    "canvas-request-content-h",
    "canvas-request-background",
    "canvas-request-radius",
    "canvas-request-no-antialias",
    "__column-rank",
    "fill-even-odd",
    "stroke-line-cap",
    "stroke-line-join",
    "stroke-dashes",
    "stroke-dash-offset",
    "stroke-miter-limit",
    "anchor-fill",
    "anchor-center-in",
    "implementation",
    "focusable",
    "anchor-left",
    "anchor-right",
    "anchor-top",
    "anchor-baseline",
    "anchor-bottom",
    "anchor-horizontal-center",
    "anchor-vertical-center",
    "anchor-margin",
    "anchor-left-margin",
    "anchor-right-margin",
    "anchor-top-margin",
    "anchor-bottom-margin",
    "x",
    "y",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "preferred-width",
    "preferred-height",
    "horizontal-stretch",
    "vertical-stretch",
    "row",
    "col",
    "rowspan",
    "colspan",
    "spacing",
    "dot-size",
    "padding",
    "padding-left",
    "padding-right",
    "padding-top",
    "handle-size",
    "handle-hit-size",
    "handle-color",
    "interval",
    "repeat",
    "running",
    "triggered-on-start",
    "canvas-offscreen",
    "game-actions",
    "game-enabled",
    "game-key-capture",
    "steps-per-second",
    "max-steps-per-frame",
    "initial-tick",
    "time-scale",
    "delay",
    "timeout",
    "tooltip",
    "progress",
    "progress-color",
    "indeterminate",
    "animated",
    "track-color",
    "padding-bottom",
    "visible",
    "source",
    "source-url",
    "autoplay",
    "muted",
    "playback-rate",
    "network-bandwidth",
    "audio-track",
    "subtitle-track",
    "subtitle-file",
    "volume",
    "low-pass-cutoff",
    "icon",
    "icon-template",
    "icon-size",
    "image-fit",
    "image-rendering",
    "horizontal-tile-mode",
    "vertical-tile-mode",
    "source-clip-x",
    "source-clip-y",
    "source-clip-width",
    "source-clip-height",
    "colorize",
    "playing",
    "paused",
    "speed",
    "loops",
    "spatial",
    "commands",
    "viewbox-x",
    "viewbox-y",
    "viewbox-width",
    "viewbox-height",
    "fill",
    "stroke",
    "stroke-width",
    "fit",
    "opacity",
    "cache-rendering-hint",
    "z",
    "clip",
    "title",
    "no-frame",
    "resize-border-width",
    "resizable",
    "mode",
    "directory",
    "file-name",
    "name-filters",
    "export-source",
    "level",
    "buttons",
    "informative-text",
    "enabled",
    "highlighted",
    "text",
    "checked",
    "check-state",
    "tristate",
    "read-only",
    "placeholder-text",
    "placeholder-text-color",
    "max-length",
    "font-size",
    "font-family",
    "font",
    "default-font",
    "default-font-family",
    "default-font-size",
    "default-font-weight",
    "default-font-italic",
    "font-weight",
    "font-italic",
    "letter-spacing",
    "line-height",
    "background",
    "color",
    "current-color",
    "border-width",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "alignment",
    "cross-axis-line-alignment",
    "horizontal-spacing",
    "vertical-spacing",
    "spacing-horizontal",
    "spacing-vertical",
    "flex-direction",
    "flex-wrap",
    "flick-deceleration",
    "layout-order",
    "max-lines",
    "row-height",
    "section-height",
    "sticky-section-headers",
    "typeahead-enabled",
    "header-height",
    "row-header-width",
    "reorderable",
    "tabs-closable",
    "closable",
    "row-header-text",
    "current-row",
    "current-key",
    "root-key",
    "parent-key",
    "key",
    "indentation",
    "follow-current",
    "frozen-columns",
    "multi-select",
    "selection-target",
    "drag-select",
    "selection-gesture",
    "selection-hold-interval",
    "resizable-columns",
    "resizable-rows",
    "movable-columns",
    "movable-rows",
    "resizable",
    "sortable",
    "copyable",
    "pasteable",
    "undoable",
    "edit-on-click",
    "edit-on-selected-click",
    "edit-on-double-click",
    "edit-on-key",
    "edit-on-typing",
    "edit-on-tab",
    "clipboard-text",
    "auto-sort",
    "filter-text",
    "filter-field",
    "cell-width",
    "cell-height",
    "column-width",
    "preserve-scroll-anchor",
    "link-color",
    "selection-color",
    "selected-text-color",
    "selectable",
    "model",
    "text-role",
    "value-role",
    "enabled-role",
    "edit-text",
    "auto-complete",
    "current-index",
    "value",
    "minimum",
    "maximum",
    "step-size",
    "lower-value",
    "upper-value",
    "date",
    "display-month",
    "minimum-date",
    "disabled-weekdays",
    "disabled-dates",
    "fixed-month",
    "highlight-start",
    "highlight-end",
    "maximum-date",
    "today",
    "week-start",
    "weekday-labels",
    "time",
    "use-24-hour-format",
    "show-seconds",
    "minimum-time",
    "maximum-time",
    "show-alpha",
    "show-color-plane",
    "preview-text",
    "accept-text",
    "cancel-text",
    "visible-item-count",
    "path",
    "item-width",
    "item-height",
    "count",
    "input-mode",
    "start-angle",
    "end-angle",
    "decimals",
    "decimal-separator",
    "live",
    "wheel-enabled",
    "scroll-indicator",
    "cursor-shape",
    "blocking",
    "accepted-buttons",
    "multi-touch",
    "press-and-hold-interval",
    "password-character",
    "password-mask-delay",
    "password-visible",
    "input-mask",
    "input-pattern",
    "mouse-selection-mode",
    "overwrite-mode",
    "persistent-selection",
    "maximum-length",
    "minimum-length",
    "minimum-value",
    "maximum-value",
    "submit-when",
    "suggestions",
    "suggestions-for",
    "step",
    "editable",
    "orientation",
    "snap-mode",
    "current-value",
    "cross-axis-alignment",
    "cross-axis-self-alignment",
    "layout-direction",
    "horizontal-alignment",
    "vertical-alignment",
    "wrap",
    "overflow",
    "input-type",
    "input-purpose",
    "return-key",
    "keyboard-navigation",
    "keyboard-capitalization",
    "auto-correct",
    "spell-check",
    "color-scheme",
    "accent-color",
    "content-width",
    "content-height",
    "pull-to-refresh",
    "dismiss-keyboard-on-drag",
    "refreshing",
    "mouse-drag-pan-enabled",
    "reserve-scroll-bar-space",
    "auto-reveal-focus",
    "handle-swipe-left",
    "handle-swipe-right",
    "handle-swipe-up",
    "handle-swipe-down",
    "open-side",
    "full-swipe-left",
    "full-swipe-right",
    "data",
    "renderer",
    "fragment-shader",
    "shader-uniforms",
    "texture-inputs",
    "revision",
    "camera",
    "auto-camera",
    "camera-yaw",
    "camera-pitch",
    "camera-distance",
    "camera-orthographic-height",
    "camera-orthographic-zoom",
    "camera-fit",
    "section-normal",
    "section-point",
    "section-planes",
    "path-points",
    "closed",
    "interpolation",
    "debug-view",
    "orient-to-path",
    "path-up",
    "sweep-profile",
    "sweep-width",
    "sweep-up",
    "sweep-sides",
    "sweep-capped",
    "decal-target",
    "reflection-clip-bias",
    "normal-angle",
    "surface-offset",
    "section-cap-color",
    "camera-fit-margin",
    "light-yaw",
    "light-elevation",
    "lights",
    "reflection-probes",
    "physics-world",
    "physics-debug",
    "physics-debug-body",
    "reflection-faces-per-frame",
    "reflection-capture-texels-per-frame",
    "reflection-filter-passes-per-frame",
    "reflection-filter-texels-per-frame",
    "bake-denoise-passes",
    "bake-indirect-factor",
    "particle-emitters",
    "particle-instance-models",
    "particle-affectors",
    "particle-time",
    "particle-budget",
    "fog-volumes",
    "fog-volume-scattering",
    "fog-volume-anisotropy",
    "fog-volume-samples",
    "fog-volume-density-samples",
    "ambient-color",
    "ambient-intensity",
    "shadows",
    "imported-lights",
    "shadow-map-size",
    "shadow-map-precision",
    "scissor-rect",
    "depth-test",
    "depth-prepass",
    "debug-wireframe",
    "collision-debug",
    "shadow-debug-cascades",
    "shadow-debug-light-volumes",
    "shadow-debug-casters",
    "shadow-debug-receivers",
    "shadow-debug-intersections",
    "shadow-freeze-camera",
    "oit-method",
    "material-debug",
    "shadow-bias",
    "shadow-cascades",
    "shadow-distance",
    "shadow-cascade-blend",
    "shadow-split-balance",
    "environment",
    "environment-settings",
    "environment-sky",
    "skybox-source",
    "skybox-texture",
    "skybox-sky",
    "skybox-yaw",
    "skybox-pitch",
    "skybox-roll",
    "skybox-intensity",
    "skybox-blur",
    "environment-intensity",
    "environment-yaw",
    "environment-pitch",
    "environment-roll",
    "environment-horizon",
    "environment-skybox",
    "render-stats-revision",
    "scene-grid",
    "scene-grid-axes",
    "scene-grid-color",
    "scene-grid-height",
    "scene-grid-spacing",
    "frustum-culling",
    "multisampling",
    "multisample-count",
    "supersampling",
    "progressive-aa",
    "temporal-aa",
    "temporal-aa-mode",
    "temporal-aa-strength",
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
    "render-scale",
    "texture-width",
    "texture-height",
    "layer-mask",
    "cache-rendering",
    "preload-meshes",
    "preload-model",
    "preload-textures",
    "lod-fade-width",
    "lod-fade-distance",
    "render-mode",
    "render-format",
    "render-overrides",
    "render-models",
    "specular-aa",
    "order-independent-transparency",
    "ambient-occlusion",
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
    "depth-of-field",
    "dof-blur-radius",
    "dof-focus-distance",
    "dof-focus-range",
    "ao-strength",
    "ao-distance",
    "ao-bias",
    "ao-dither",
    "ao-sample-rate",
    "ao-softness",
    "fog-color",
    "fog-near",
    "fog-far",
    "fog-density",
    "fog-depth-enabled",
    "fog-height-enabled",
    "fog-transmit-enabled",
    "fog-depth-curve",
    "fog-height-start",
    "fog-height-end",
    "fog-height-curve",
    "fog-transmit-curve",
    "scene-exposure",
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
    "fxaa",
    "fxaa-edge-threshold",
    "fxaa-min-threshold",
    "fxaa-subpixel",
    "fxaa-strength",
    "fxaa-search-steps",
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
    "scene-effect",
    "scene-effect-strength",
    "scene-effect-uniforms",
    "scene-effect-depth",
    "scene-effect-history-revision",
    "render-extensions",
    "render-extension-revision",
    "scene-effect-animate",
    "scene-effects",
    "scene-captures",
    "scene-color-capture",
    "input-capture",
    "scene-depth-capture",
    "scene-background",
    "texture-source",
    "texture-only",
    "texture-mipmaps",
    "texture-input",
    "selected-object",
    "selected-nodes",
    "drag-key",
    "touch-drag-delay",
    "drag-auto-scroll",
    "allow-copy",
    "allow-move",
    "allow-link",
    "drop-action",
    "keys",
    "accept-files",
    "file-extensions",
    "viewport-height",
    "vertical-scroll-bar-policy",
    "horizontal-scroll-bar-policy",
    "policy",
    "minimum-size",
    "flick-direction",
    "bounds-behavior",
    "bounds-movement",
    "open",
    "close-on-escape",
    "close-on-outside",
    "placement",
    "anchor-gap",
    "modal",
    "focus",
    "dim",
    "rebound-duration",
    "interactive",
    "initial-page",
    "transition-duration",
    "size",
    "position",
    "accessible-name",
    "accessible-description",
    "accessible-heading-level",
    "accessible-live",
    "focus-on-click",
    "restore-focus",
    "focus-on-tab-navigation",
    "context-menu-enabled",
    "sequence",
    "shortcut",
    "exclusive",
    "checkable",
    "expanded",
    "icon-only",
    "display",
    "colorize-icon",
    "radius",
    "content-padding",
    "role",
    "kind",
    "primary",
    "flat",
    "edge",
    "drag-margin",
    "sequences",
    "focus-within",
    "auto-repeat",
    "auto-repeat-delay",
    "auto-repeat-interval",
    "border-color",
    "drop-shadow-color",
    "drop-shadow-blur",
    "drop-shadow-spread",
    "drop-shadow-offset-x",
    "drop-shadow-offset-y",
    "inner-shadow-color",
    "inner-shadow-blur",
    "inner-shadow-spread",
    "inner-shadow-offset-x",
    "inner-shadow-offset-y",
    "transform-rotation",
    "transform",
    "transform-scale",
    "transform-scale-x",
    "transform-scale-y",
    "transform-origin-x",
    "transform-origin-y",
];
