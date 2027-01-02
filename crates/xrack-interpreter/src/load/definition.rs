//! Decode component declarations, including stored and linked properties.
use super::{
    AliasGraphs, AssetValues, ComponentAnalysis, Loader, Op, OperationKind, VisualBindings,
    attribute, invalid, kind, operand, reference, unsupported, value_kind, value_type,
};
use crate::{
    BTreeSet, Definition, Function, Member, PropertyDef, PropertySource, Rc, RecordSchemas, Result,
    debugger, group,
};

impl<'m> Loader<'m> {
    pub(super) fn definition(
        op: Op<'m>,
        use_visual_plan: bool,
        records: Rc<RecordSchemas>,
        assets: Rc<AssetValues<'m>>,
        aliases: &AliasGraphs<'m>,
        debugger: Option<Rc<debugger::Debugger>>,
    ) -> Result<Definition> {
        let visual_bindings = op
            .children()
            .find(|child| child.kind() == OperationKind::Element)
            .map(|root| VisualBindings::new(root, use_visual_plan))
            .unwrap_or_default();
        let root_reads = op
            .children()
            .filter(|child| child.kind() == OperationKind::Property)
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
        let mut layout_slots = Vec::new();
        for child in op.children() {
            match child.kind() {
                OperationKind::Property => loader.property("root", child)?,
                OperationKind::Callback => loader.callback("root", child)?,
                OperationKind::Element => {
                    layout_slots = xrack_resources::ScenePlan::layout_slots(child)
                        .map_err(|e| invalid(child, e))?;
                    root = Some(loader.element(child)?);
                }
                OperationKind::End => {}
                kind if kind.is_expression() => {}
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
            layout_slots,
            render_slots: if use_visual_plan {
                op.render_slot_count()
            } else {
                0
            },
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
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
            text_view_targets: loader.text_view_targets,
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

    pub(super) fn property(&mut self, owner: &str, op: Op<'m>) -> Result<()> {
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
        let ty = value_type(op, input)?;
        let property = PropertyDef {
            compare_result: op.compares_formula_result(&ty),
            item_input: matches!(visibility, "in" | "in-out"),
            item_writable: visibility == "in-out" && op.host_writable(),
            mode,
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            location: crate::live_inspect::Source::from_operation(op),
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            visibility: visibility.into(),
            ty: kind(op, &ty)?,
            source,
            public: owner == "root" && visibility != "private",
            writable: op.host_writable(),
        };
        self.properties.insert(Member::new(owner, name), property);
        Ok(())
    }

    pub(super) fn callback(&mut self, owner: &str, op: Op<'m>) -> Result<()> {
        let mut callback = self.function(op)?;
        if let Some(target) = op.attribute("alias_owner") {
            callback.alias = Some(Member::new(target, attribute(op, "alias_name")?));
        }
        self.callbacks
            .insert(Member::new(owner, attribute(op, "name")?), callback);
        Ok(())
    }

    pub(super) fn function(&mut self, op: Op<'m>) -> Result<Function> {
        let parameters = op.parameters().map_err(|error| invalid(op, error))?;
        let parameter_types = parameters
            .iter()
            .map(|param| kind(op, &param.ty))
            .collect::<Result<_>>()?;
        let result = op
            .children()
            .find(|statement| statement.kind() == OperationKind::Return)
            .map(|statement| value_kind(statement, operand(statement, 0)?))
            .transpose()?;
        let body = self.statement_block(&mut op.children(), &parameters)?;
        Ok(Function {
            signal: op.attribute("xr.signal") == Some("true"),
            method: op.attribute("xr.method") == Some("true"),
            observation: op.attribute("xr.observe").map(str::to_owned),
            private: op.attribute("xr.private") == Some("true"),
            debug_name: self
                .debugger
                .as_ref()
                .map(|_| op.attribute("name").unwrap_or(op.name()).into()),
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            name: op.attribute("name").unwrap_or(op.name()).into(),
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            location: crate::live_inspect::Source::from_operation(op),
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            parameter_names: parameters
                .iter()
                .map(|parameter| parameter.name.clone())
                .collect(),
            parameters: parameter_types,
            result,
            body,
            pure: op.attribute("pure") == Some("true"),
            cache_default: op.cache_callback_default(),
            inline_default: op.inline_callback_default(),
            alias: None,
        })
    }
}
