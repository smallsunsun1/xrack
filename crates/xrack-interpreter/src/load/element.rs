//! Resolve view roles, decode members in source order and assemble the element.
use super::{
    AnimationRef, ItemKind, Loader, Op, OperationKind, Parameter, RecordComboRef, RepeatRef,
    StandardTableRef, StateCaseRef, TableClipboardRef, TablePasteRef, TreeViewRef, Type, ValueRef,
    attribute, controlled_properties, invalid, load_control, operand, prepare_literal_properties,
    property_id, reference, repeat_scope, runtime, static_cache, table_history_item,
    table_option_configured, trace_location, unsupported, value_kind, viewport,
};
use crate::{
    Animation, AnimationSpec, Arc, BTreeMap, BTreeSet, Binding, Control, Element, Expr, Expression,
    Function, Input, InputSource, Member, Rc, RecordCombo, RecordField, Repeat, Result, RowField,
    RowSceneCache, StandardList, StateCase, StateTimingSpec, Value, ValueType, Visual, action,
    group, split, table, table_edit, tree,
};
use xrack_syntax::property::PropertyId as Prop;

struct ViewFields {
    record_combo: Option<RecordCombo>,
    standard_list: Option<StandardList>,
    table: Option<table::Definition>,
    tree: Option<tree::Definition>,
    visible_field: Option<Rc<[String]>>,
    height_field: Option<Rc<[String]>>,
    section_field: Option<Rc<[String]>>,
    typeahead_field: Option<Rc<[String]>>,
}
fn decode_role(op: Op<'_>, name: &str) -> Result<Option<Rc<[String]>>> {
    xrack_mlir::record_role(op, name)
        .map(|path| path.map(|path| path.split('.').map(str::to_owned).collect::<Rc<[_]>>()))
        .map_err(|error| invalid(op, error))
}
#[derive(Default)]
struct ElementMembers {
    bindings: Vec<Binding>,
    read_only_bindings: BTreeSet<&'static str>,
    offsets: Vec<(xrack_runtime::Orientation, viewport::Offset)>,
    scroll_target: Option<String>,
    accessible_label: Option<String>,
    initial_focus: Option<String>,
    action: Option<String>,
    action_group: Option<action::Membership>,
    button_group: Option<group::Membership>,
    non_exclusive: bool,
    render_selector: Option<usize>,
    state_bindings: BTreeMap<&'static str, Vec<StateCase>>,
    conditions: Vec<Expr>,
    static_hidden: bool,
    animations: Vec<(&'static str, AnimationSpec)>,
    state_timings: BTreeMap<&'static str, Vec<StateTimingSpec>>,
    handlers: BTreeMap<String, Function>,
    links: BTreeMap<&'static str, Member>,
    row_links: BTreeMap<&'static str, RowField>,
    children: Vec<Element>,
    timers: Vec<Element>,
    sound_effects: Vec<Element>,
    commands: Vec<Element>,
    native_dialogs: Vec<Element>,
    objects: Vec<Element>,
    mesh_loaders: Vec<Element>,
    scene_repeaters: Vec<Element>,
    scene_loaders: Vec<Element>,
    secondary_windows: Vec<Element>,
    split_handle: Option<Box<Element>>,
    section_header: Option<Box<Element>>,
    combo_option: Option<Box<Element>>,
    day_cell: Option<Box<Element>>,
}
impl<'m> Loader<'m> {
    pub(super) fn element(&mut self, op: Op<'m>) -> Result<Element> {
        self.load_element(op, false)
    }

    pub(super) fn load_element(&mut self, op: Op<'m>, table_cell: bool) -> Result<Element> {
        let repeat = op
            .children()
            .find(|child| child.kind() == OperationKind::Repeat)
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
                    empty: self.use_visual_plan && child.is_empty_repeat(),
                    static_count: self
                        .use_visual_plan
                        .then(|| op.static_repeat_count())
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
        if xrack_mlir::has_combo_popup_content(op) {
            self.combo_popup_targets.insert(key.into());
        }
        let is_instance = op.kind() == OperationKind::Instance;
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
        let view = self.view_fields(op)?;
        let mut instance_handlers = BTreeMap::new();
        let instance_bindings = self.analysis.instances.remove(key).unwrap_or_default();
        for handler in instance_bindings.callbacks {
            let callback = handler.operation;
            if callback.attribute("alias_owner").is_some() {
                return Err(unsupported(callback, "instance callback aliases"));
            }
            instance_handlers
                .entry(Member::path(handler.endpoint))
                .or_insert_with(Vec::new)
                .push(self.function(callback)?);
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
        let mut inputs = BTreeMap::<String, Input>::new();
        for input in instance_bindings.inputs {
            let binding = input.operation;
            let value = operand(binding, 0)?;
            let source = if binding.kind() == OperationKind::Bind {
                InputSource::Binding {
                    expression: self.expression(value, &[])?,
                    initial: binding.attribute("initial") == Some("true"),
                }
            } else if value
                .defining_operation()
                .is_some_and(|op| op.kind() == OperationKind::Read)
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
        let ElementMembers {
            mut bindings,
            read_only_bindings,
            offsets,
            scroll_target,
            accessible_label,
            initial_focus,
            action,
            action_group,
            button_group,
            non_exclusive,
            render_selector,
            state_bindings,
            conditions,
            static_hidden,
            animations,
            state_timings,
            handlers,
            links,
            row_links,
            children,
            timers,
            sound_effects,
            commands,
            native_dialogs,
            objects,
            mesh_loaders,
            scene_repeaters,
            scene_loaders,
            secondary_windows,
            split_handle,
            section_header,
            combo_option,
            day_cell,
        } = self.element_members(op, key, &view)?;
        let ViewFields {
            record_combo,
            standard_list,
            table,
            tree,
            visible_field,
            height_field,
            section_field,
            typeahead_field,
        } = view;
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
            && (bindings
                .iter()
                .any(|binding| binding.input.id() == Prop::EDIT_ON_TAB)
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
            && accessible_label.is_none()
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
                    binding.input.id(),
                    Prop::X
                        | Prop::Y
                        | Prop::WIDTH
                        | Prop::HEIGHT
                        | Prop::Z
                        | Prop::VISIBLE
                        | Prop::OPACITY
                ) && binding.expression.fixed_literal().is_some()
            });
        let static_subtree = self.use_visual_plan && op.is_static_subtree();
        let literal_properties =
            if state_bindings.is_empty() && controls.is_empty() && !static_subtree {
                prepare_literal_properties(&visual, &mut bindings)
                    .map_err(|error| invalid(op, &error.to_string()))?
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
            child.kind() == OperationKind::Handler && child.attribute("name") == Some("clicked")
        });
        let action_source = if op.attribute("id").is_some_and(|name| !name.is_empty())
            || op.item_kind() == Some(ItemKind::Button)
            || click_handler.is_some()
        {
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
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
            row_key_field: decode_role(op, "row-key-field")?,
            instance_handlers,
            visual,
            render_slot: if self.use_visual_plan {
                op.render_slot()
            } else {
                None
            },
            render_plan: if self.use_visual_plan {
                xrack_resources::ScenePlan::render(op).map_err(|error| invalid(op, error))?
            } else {
                None
            },
            grid_plan: scene_plan.grid.map(Arc::from),
            layout_dependencies: scene_plan.dependencies,
            paint_plan: scene_plan.paint_order.map(Arc::from),
            static_subtree: static_subtree
                .then(|| static_cache(op.static_subtree_group(), &self.assets.subtrees)),
            fixed_instance_placement,
            instance_fill: op.planned_fill_instances(self.use_visual_plan),
            update_plan: op.element_update_plan(self.use_visual_plan),
            literal_properties,
            static_hidden,
            bindings,
            read_only_bindings,
            controls,
            offsets,
            scroll_target,
            accessible_label,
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
            objects,
            mesh_loaders,
            scene_repeaters,
            scene_loaders,
            has_scene_loaders,
            secondary_windows,
        })
    }

    fn view_fields(&mut self, op: Op<'m>) -> Result<ViewFields> {
        let record_combo = self.record_combo(op)?;
        let standard_list = self.standard_list(op)?;
        let field = |name| decode_role(op, name);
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
        Ok(ViewFields {
            record_combo,
            standard_list,
            table,
            tree,
            visible_field,
            height_field,
            section_field,
            typeahead_field,
        })
    }
    fn element_members(
        &mut self,
        op: Op<'m>,
        key: &str,
        view: &ViewFields,
    ) -> Result<ElementMembers> {
        let is_instance = op.kind() == OperationKind::Instance;
        let mut bindings = Vec::new();
        let mut read_only_bindings = BTreeSet::new();
        let mut offsets = Vec::new();
        let mut scroll_target = None;
        let mut accessible_label = None;
        let mut initial_focus = None;
        let mut action = None;
        let mut action_group = None;
        let mut button_group = None;
        let mut non_exclusive = false;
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
        let mut objects = Vec::new();
        let mut mesh_loaders = Vec::new();
        let mut scene_repeaters = Vec::new();
        let mut scene_loaders = Vec::new();
        let mut secondary_windows = Vec::new();
        let mut split_handle = None;
        let mut section_header = None;
        let mut combo_option = None;
        let mut day_cell = None;
        if op.children().any(|child| {
            child.kind() == OperationKind::Bind
                && matches!(
                    child.property_id(),
                    Some(Prop::PERSISTENT_SELECTION | Prop::GAME_ACTIONS)
                )
        }) {
            self.focus_targets.insert(key.into());
        }
        if op.children().any(|child| {
            child.kind() == OperationKind::Bind
                && child.property_id() == Some(Prop::PULL_TO_REFRESH)
        }) {
            self.viewport_targets.insert(key.into());
        }
        for child in op.children() {
            match child.kind() {
                OperationKind::Property => self.property(key, child)?,
                OperationKind::Callback if is_instance => {}
                OperationKind::Callback => self.callback(key, child)?,
                OperationKind::ClipboardPaste => {}
                OperationKind::Handler => {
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
                OperationKind::Element if child.item_kind() == Some(ItemKind::DayCell) => {
                    day_cell = Some(Box::new(self.element(child)?));
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::SplitHandle) => {
                    split_handle = Some(Box::new(self.element(child)?));
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::SectionHeader) => {
                    section_header = Some(Box::new(self.element(child)?));
                }
                OperationKind::Element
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
                OperationKind::Element
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)
                    ) =>
                {
                    timers.push(self.element(child)?)
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::SoundEffect) => {
                    sound_effects.push(self.element(child)?);
                }
                OperationKind::Element
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::Action | ItemKind::ActionGroup | ItemKind::ButtonGroup)
                    ) =>
                {
                    commands.push(self.element(child)?);
                }
                OperationKind::Element
                    if matches!(
                        child.item_kind(),
                        Some(ItemKind::FileDialog | ItemKind::MessageDialog)
                    ) =>
                {
                    native_dialogs.push(self.element(child)?);
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::Loader3D) => {
                    scene_loaders.push(self.element(child)?);
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::Repeater3D) => {
                    scene_repeaters.push(self.element(child)?);
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::MeshLoader3D) => {
                    mesh_loaders.push(self.element(child)?);
                }
                OperationKind::Element if child.item_kind() == Some(ItemKind::SecondaryWindow) => {
                    secondary_windows.push(self.element(child)?);
                }
                OperationKind::Instance if child.attribute("xr.object") == Some("true") => {
                    objects.push(self.element(child)?);
                }
                OperationKind::Element | OperationKind::Instance => {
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
                OperationKind::ActionRef => action = Some(attribute(child, "owner")?.into()),
                OperationKind::RadioGroupRef | OperationKind::CheckGroupRef => {
                    button_group = Some(group::Membership {
                        key: attribute(child, "group")?.into(),
                        check_property: child.attribute("property").map(str::to_owned),
                    });
                }
                OperationKind::ActionGroupRef => {
                    action_group = Some(action::Membership {
                        group: attribute(child, "group")?.into(),
                        value: attribute(child, "value")?.into(),
                    });
                }
                OperationKind::AccessibleLabel => {
                    let target = attribute(child, "target")?;
                    self.geometry_targets.insert(target.into());
                    accessible_label = Some(target.into());
                }
                OperationKind::FocusTarget => {
                    let target = attribute(child, "target")?;
                    self.focus_targets.insert(target.into());
                    initial_focus = Some(target.into());
                }
                OperationKind::SplitFill => {}
                OperationKind::Bind | OperationKind::InstanceLink if is_instance => {}
                OperationKind::Bind if child.property_id() == Some(Prop::CLIPBOARD_TEXT) => {}
                OperationKind::StateSelect => {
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
                OperationKind::StateSet => {
                    let name = property_id(child)?.name();
                    read_only_bindings.insert(name);
                    state_bindings
                        .entry(name)
                        .or_default()
                        .push(self.state_case(child)?);
                }
                OperationKind::InstanceState => {}
                OperationKind::ScrollTarget => {
                    let target = attribute(child, "target")?.to_owned();
                    self.viewport_targets.insert(target.clone());
                    scroll_target = Some(target);
                }
                OperationKind::Bind | OperationKind::ControlLink
                    if child
                        .attribute("name")
                        .and_then(viewport::offset_axis)
                        .is_some() =>
                {
                    let axis = viewport::offset_axis(attribute(child, "name")?)
                        .ok_or_else(|| invalid(child, "invalid viewport axis"))?;
                    let input = operand(child, 0)?;
                    let offset = if child.kind() == OperationKind::Bind {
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
                OperationKind::Bind if child.property_id() == Some(Prop::ROW_KEY_FIELD) => {}
                OperationKind::Bind
                    if child.property_id() == Some(Prop::ROW_VISIBLE_FIELD)
                        && view.visible_field.is_some() => {}
                OperationKind::Bind
                    if child.property_id() == Some(Prop::ROW_HEIGHT_FIELD)
                        && view.height_field.is_some() => {}
                OperationKind::Bind if child.property_id() == Some(Prop::SECTION_FIELD) => {}
                OperationKind::Bind if child.property_id() == Some(Prop::TYPEAHEAD_FIELD) => {}
                OperationKind::Bind
                    if view.table.is_some()
                        && matches!(
                            child.property_id(),
                            Some(Prop::MODEL | Prop::ROW_HEADER_FIELD)
                        ) => {}
                OperationKind::Bind
                    if op.item_kind() == Some(ItemKind::TableColumn)
                        && child.property_id() == Some(Prop::FIELD) => {}
                OperationKind::Bind | OperationKind::LayoutBind => {
                    let id = property_id(child)?;
                    if id == Prop::EXCLUSIVE
                        && matches!(
                            op.item_kind(),
                            Some(ItemKind::ActionGroup | ItemKind::ButtonGroup)
                        )
                    {
                        non_exclusive =
                            operand(child, 0)?
                                .defining_operation()
                                .is_some_and(|literal| {
                                    literal.kind() == OperationKind::Literal
                                        && literal.attribute("value") == Some("false")
                                });
                    }
                    if id == Prop::BOUNDS_BEHAVIOR && op.item_kind() == Some(ItemKind::Flickable) {
                        self.viewport_targets.insert(key.into());
                    }
                    if (view.record_combo.is_some()
                        && matches!(
                            id,
                            Prop::MODEL | Prop::TEXT_ROLE | Prop::VALUE_ROLE | Prop::ENABLED_ROLE
                        ))
                        || view.standard_list.is_some()
                            && matches!(id, Prop::MODEL | Prop::TEXT_ROLE)
                    {
                        continue;
                    }
                    let expression = self.visual_binding(child)?;
                    let vector_path = match expression.as_ref() {
                        Expression::Literal(Value::String(commands))
                            if self.use_visual_plan && child.has_precompiled_path() =>
                        {
                            self.assets.paths.get(commands).cloned()
                        }
                        _ => None,
                    };
                    if child.attribute("initial") != Some("true") {
                        read_only_bindings.insert(id.name());
                    }
                    bindings.push(Binding {
                        plan: xrack_syntax::item_schema::BindingPlan::resolve(op.item_kind(), id),
                        input: xrack_runtime::InputField::for_binding(op.item_kind(), id),
                        expression,
                        prepared_literal: false,
                        vector_path,
                    });
                }
                OperationKind::ControlLink => {
                    let name = property_id(child)?.name();
                    links.insert(name, reference(child, operand(child, 0)?)?);
                }
                OperationKind::RowLink => {
                    let name = property_id(child)?.name();
                    row_links.insert(name, self.row_field(child, operand(child, 0)?)?);
                }
                OperationKind::Animate => {
                    animations.push((property_id(child)?.name(), self.animation(child)?));
                }
                OperationKind::StateTiming => {
                    let case = StateCaseRef::from_operation(child)
                        .map_err(|error| invalid(child, error))?;
                    state_timings
                        .entry(property_id(child)?.name())
                        .or_default()
                        .push(StateTimingSpec {
                            selector: self.state_selector(child, case.selector)?,
                            index: case.index,
                            enter: attribute(child, "direction")? == "in",
                            animation: self.animation(child)?,
                        });
                }
                OperationKind::ShowIf => {
                    static_hidden |= self.use_visual_plan && child.is_statically_hidden();
                    conditions.push(self.visual_binding(child)?);
                }
                OperationKind::End | OperationKind::Repeat => {}
                kind if kind.is_expression() => {}
                _ => return Err(unsupported(child, child.name())),
            }
        }
        Ok(ElementMembers {
            bindings,
            read_only_bindings,
            offsets,
            scroll_target,
            accessible_label,
            initial_focus,
            action,
            action_group,
            button_group,
            non_exclusive,
            render_selector,
            state_bindings,
            conditions,
            static_hidden,
            animations,
            state_timings,
            handlers,
            links,
            row_links,
            children,
            timers,
            sound_effects,
            commands,
            native_dialogs,
            objects,
            mesh_loaders,
            scene_repeaters,
            scene_loaders,
            secondary_windows,
            split_handle,
            section_header,
            combo_option,
            day_cell,
        })
    }
    fn standard_list(&mut self, op: Op<'m>) -> Result<Option<StandardList>> {
        if op.item_kind() != Some(ItemKind::StandardListView) {
            return Ok(None);
        }
        let model = op
            .children()
            .find(|child| {
                child.kind() == OperationKind::Bind && child.property_id() == Some(Prop::MODEL)
            })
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

    pub(super) fn row_field(&self, op: Op<'m>, value: ValueRef<'m>) -> Result<RowField> {
        let (base, path) =
            xrack_mlir::record_field_path(value).map_err(|error| invalid(op, error))?;
        let parameter = base
            .defining_operation()
            .filter(|operation| operation.kind() == OperationKind::Param)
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

    pub(super) fn state_selector(&mut self, op: Op<'m>, value: ValueRef<'m>) -> Result<usize> {
        match self.expression(value, &[])?.as_ref() {
            Expression::StateSelect(index) => Ok(*index),
            _ => Err(invalid(op, "expected a state selector")),
        }
    }

    pub(super) fn state_case(&mut self, op: Op<'m>) -> Result<StateCase> {
        let case = StateCaseRef::from_operation(op).map_err(|error| invalid(op, error))?;
        Ok(StateCase {
            selector: self.state_selector(op, case.selector)?,
            index: case.index,
            value: self.expression(case.value, &[])?,
        })
    }

    pub(super) fn animation(&mut self, op: Op<'m>) -> Result<AnimationSpec> {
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
}
