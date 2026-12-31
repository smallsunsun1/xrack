use super::*;

impl Instance {
    fn locate<'a, 'p>(
        &self,
        program: &'a Program,
        element: &'a Element,
        scene: &Node,
        path: &'p [usize],
        mut route: TargetRoute<'_>,
    ) -> Result<Option<LocatedTarget<'a, 'p>>> {
        if let Some(repeat) = &element.repeat
            && !self.in_row(element)
        {
            let Some((&index, tail)) = path.split_first() else {
                return Ok(None);
            };
            let Some(node) = scene.child_at(index) else {
                return Ok(None);
            };
            let Some(key) = node.row_key else {
                return Ok(None);
            };
            let state = if let Some((owner, candidate)) = &repeat.loader {
                let Some(state) = self.loader_slot(owner).get::<RepeatState>(*candidate) else {
                    return Ok(None);
                };
                state
            } else {
                self.repeat_state(element)
            };
            let Some(row) = state.row(self, repeat, index, key, route.follow_row)? else {
                return Ok(None);
            };
            return row.locate(program, element, node, tail, route);
        }
        let visibility_overridden = route
            .input
            .is_some_and(InputRoute::root_visibility_overridden);
        if let Some(input) = route.input {
            let is_instance = matches!(element.visual, Visual::Instance { .. });
            let mut visible = None;
            let flag = |element, name| self.input_flag_value(element, name);
            if !input.try_available(|| -> Result<bool> {
                if path.is_empty()
                    && scene.is_item_delegate()
                    && self.row_template().is_some()
                    && input
                        .event()
                        .activates_item_delegate(element.action.is_some())
                {
                    return self.item_delegate_available(element);
                }
                if scene.input_requires_enabled(path.is_empty())
                    && flag(element, "enabled")? == Some(false)
                {
                    return Ok(false);
                }
                if !self.element_conditions_met(element)? {
                    return Ok(false);
                }
                visible = if visibility_overridden {
                    Some(true)
                } else {
                    flag(element, "visible")?
                };
                if !visible.unwrap_or(true) {
                    return Ok(false);
                }
                if is_instance {
                    // The instance and its component root share the same scene node.
                    // The root owns the control state that governs its descendants.
                    return Ok(true);
                }
                if let Some((&index, tail)) = path.split_first()
                    && (scene.kind != ItemKind::TabWidget || !tail.is_empty())
                {
                    let active = match scene.kind {
                        ItemKind::TabWidget if element.selection_property() != "current-value" => {
                            usize::try_from(self.current_index(element)?).ok()
                        }
                        ItemKind::TabWidget | ItemKind::SwipeView | ItemKind::StackLayout => {
                            self.navigation_choice(element)?
                        }
                        ItemKind::StackView => self
                            .stack_snapshot_for(element)?
                            .current()
                            .and_then(|route| scene.stack_route_index(route)),
                        _ => Some(index),
                    };
                    if active != Some(index) {
                        return Ok(false);
                    }
                }
                if scene.kind == ItemKind::Expander
                    && !path.is_empty()
                    && self.control_value(element, "expanded")? != Some(Value::Bool(true))
                {
                    return Ok(false);
                }
                scene.try_input_scope_available(
                    path.first().and_then(|&index| scene.child_at(index)),
                    || {
                        Ok(input.can_open_drawer(scene, path.is_empty())
                            || self.control_value(element, "open")? == Some(Value::Bool(true)))
                    },
                    || Ok(flag(element, "checkable")?.unwrap_or(false)),
                    || Ok(self.control_value(element, "checked")? != Some(Value::Bool(false))),
                    || {
                        Ok(match self.control_value(element, "open-side")? {
                            Some(Value::SwipeSide(side)) => side,
                            _ => xrack_runtime::SwipeSide::Closed,
                        })
                    },
                )
            })? {
                return Ok(None);
            }
            if element.table.is_some() || element.tree.is_some() {
                input.record_root_visibility_override(&self.0.binding_lifetime);
            }
            route.input =
                Some(input.with_root_visibility_override(visible.is_some() && is_instance));
        }
        let target = |remaining| LocatedTarget {
            owner: self.clone(),
            element,
            remaining,
            visibility_overridden,
        };
        if let Visual::Instance { component, .. } = &element.visual {
            #[cfg(all(feature = "live-reload", any(unix, windows)))]
            if route.inspect_instance && path.is_empty() {
                return Ok(Some(target(&[])));
            }
            let Some(child) = self.children().get(&element.key) else {
                return Ok(None);
            };
            if element
                .repeat
                .as_ref()
                .is_some_and(|repeat| repeat.item == "_")
                && scene.loader_mount().as_ref() != Some(child.0.binding_lifetime.loader_mount())
            {
                return Ok(None);
            }
            return child.locate(
                program,
                &program.definition(component)?.root,
                scene,
                path,
                route,
            );
        }
        let Some((&index, tail)) = path.split_first() else {
            return Ok(Some(target(&[])));
        };
        let Some(node) = scene.child_at(index) else {
            return Ok(None);
        };
        if picker::property(element).is_some()
            || matches!(element.visual, Visual::Builtin(ItemKind::TimePicker))
        {
            return Ok(Some(target(path)));
        }
        if scene
            .list_view()
            .metrics
            .is_some_and(|list| list.row_count == 0)
            && node.kind == ItemKind::EmptyState
        {
            let Some(slot) = element.empty_state() else {
                return Ok(None);
            };
            if let Some(input) = route.input
                && !input
                    .try_available(|| self.view_count(&element.key, false).map(|rows| rows == 0))?
            {
                return Ok(None);
            }
            return self.locate(program, slot, node, tail, route);
        }
        if scene.list_view().metrics.is_some() {
            let Some((&0, tail)) = tail.split_first() else {
                return Ok(Some(target(&[])));
            };
            let (Some(template), Some((index, row_key, child))) =
                (element.view_template(), scene.list_event_row(index))
            else {
                return Ok(None);
            };
            let Some(repeat) = &template.repeat else {
                return Ok(None);
            };
            let state = self.repeat_state(template);
            let (model, source) = if route.follow_row {
                (state.row_model(self, repeat)?, Some(index))
            } else if element.tree.is_some() {
                let Some(tree) = &scene.tree_view().snapshot else {
                    return Ok(None);
                };
                let (live, model) = self.tree_projection(element)?;
                (model, tree.event_source_index(&live, index, row_key))
            } else {
                let model = self.view_model(element)?;
                let source = xrack_runtime::TableRowPositions::event_source_index_in(
                    model.positions(),
                    scene,
                    index,
                );
                let Some(model) = model.source else {
                    return Ok(None);
                };
                (model, source)
            };
            let Some(source) = source else {
                return Ok(None);
            };
            let Some(row) = state.resolved_row(repeat, &model, source, row_key, route.follow_row)
            else {
                return Ok(None);
            };
            if child.is_item_delegate()
                && template.action.is_some()
                && route
                    .input
                    .is_some_and(|input| input.event().activates_item_delegate(true))
            {
                model.track_item(source);
            }
            return row.locate(program, template, child, tail, route);
        }
        if matches!(
            scene.kind,
            ItemKind::SwipeView | ItemKind::TabWidget | ItemKind::StackLayout
        ) && let Some(template) = element.children.first()
            && let Some(repeat) = &template.repeat
        {
            let Some(key) = node.row_key else {
                return Ok(None);
            };
            let state = self.repeat_state(template);
            let model = state.row_model(self, repeat)?;
            let Some(row) = state.resolved_row(repeat, &model, index, key, false) else {
                return Ok(None);
            };
            return row.locate(program, template, node, tail, route);
        }
        let Some(child) = index
            .checked_sub(element.synthetic_child_count())
            .and_then(|index| element.children.get(index))
        else {
            return Ok(None);
        };
        self.locate(program, child, node, tail, route)
    }

    pub(crate) fn try_target<'a>(
        &'a self,
        scene: &Node,
        path: &[usize],
    ) -> Result<Option<(Self, &'a Element)>> {
        Ok(self
            .locate(
                &self.0.program,
                &self.definition().root,
                scene,
                path,
                TargetRoute {
                    follow_row: false,
                    #[cfg(all(feature = "live-reload", any(unix, windows)))]
                    inspect_instance: false,
                    input: None,
                },
            )?
            .and_then(LocatedTarget::exact))
    }

    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    pub(crate) fn inspect_target<'a>(
        &'a self,
        scene: &Node,
        path: &[usize],
    ) -> Option<(Self, &'a Element)> {
        self.locate(
            &self.0.program,
            &self.definition().root,
            scene,
            path,
            TargetRoute {
                follow_row: false,
                inspect_instance: true,
                input: None,
            },
        )
        .ok()
        .flatten()
        .and_then(LocatedTarget::exact)
    }

    pub(crate) fn input_route_target<'a, 'i>(
        &'a self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'i>,
    ) -> Result<Option<(Self, &'a Element, InputRoute<'i>)>> {
        Ok(self.locate_input(scene, path, input)?.and_then(|target| {
            let input = input.with_root_visibility_override(target.visibility_overridden);
            let (owner, element) = target.exact()?;
            Some((owner, element, input))
        }))
    }

    pub(super) fn locate_input<'a, 'p>(
        &'a self,
        scene: &Node,
        path: &'p [usize],
        input: InputRoute<'_>,
    ) -> Result<Option<LocatedTarget<'a, 'p>>> {
        self.locate(
            &self.0.program,
            &self.definition().root,
            scene,
            path,
            TargetRoute {
                follow_row: input.event().follows_row(scene, path),
                #[cfg(all(feature = "live-reload", any(unix, windows)))]
                inspect_instance: false,
                input: Some(input),
            },
        )
    }
}
