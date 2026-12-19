use super::*;

impl Instance {
    /// Mount a host component into a named, non-repeated DynamicContainer.
    pub fn dynamic_container(&self, id: &str) -> Option<Rc<xrack_runtime::DynamicChildren>> {
        fn find<'a>(element: &'a Element, id: &str) -> Option<&'a Element> {
            if matches!(element.visual, Visual::Builtin(ItemKind::DynamicContainer))
                && (element.id.as_ref() == id || element.key == "root" && id == "root")
            {
                return Some(element);
            }
            element
                .children
                .iter()
                .filter(|child| child.repeat.is_none())
                .find_map(|child| find(child, id))
        }
        if id.is_empty() {
            return None;
        }
        let element = find(&self.definition().root, id)?;
        Some(self.dynamic_children(&element.key))
    }

    /// Get the current declared candidate of a Loader in this component.
    pub fn loader_item(&self, id: &str) -> Option<xrack_runtime::LoaderItem<Self>> {
        fn find<'a>(element: &'a Element, id: &str) -> Option<&'a Element> {
            if matches!(
                element.visual,
                Visual::Builtin(ItemKind::Loader | ItemKind::Loader3D)
            ) && (element.id.as_ref() == id || element.key == "root" && id == "root")
            {
                return Some(element);
            }
            element
                .children
                .iter()
                .filter(|child| child.repeat.is_none())
                .find_map(|child| find(child, id))
        }
        let loader = find(&self.definition().root, id)?;
        if let Some(slot) = self.0.external_loaders.borrow().get(&loader.key) {
            return slot.item();
        }
        let slot = self.0.loaders.borrow().get(&loader.key)?.clone();
        for candidate in &loader.children {
            let Some(repeat) = candidate.repeat.as_ref() else {
                continue;
            };
            let Some((_, index)) = repeat.loader else {
                continue;
            };
            let Some(state) = slot.get::<RepeatState>(index) else {
                continue;
            };
            let key = xrack_runtime::ListModel::row_key(&1i64, 0);
            let row = self
                .capture_result(state.row(self, repeat, 0, key, false))
                .flatten()?;
            return slot.item(index, row.children().get(&candidate.key)?.as_weak());
        }
        None
    }

    pub(super) fn dynamic_children(&self, owner: &str) -> Rc<xrack_runtime::DynamicChildren> {
        self.0
            .dynamic_children
            .borrow_mut()
            .entry(owner.into())
            .or_default()
            .clone()
    }

    pub(super) fn dynamic_expression(
        &self,
        owner: &str,
        names: &[String],
        values: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let [verb, component, members @ ..] = names else {
            return Err(evaluation("invalid dynamic component operation"));
        };
        let arg = |index| {
            values
                .get(index)
                .ok_or_else(|| evaluation("missing dynamic argument"))
                .and_then(|value| self.evaluate(value, args))
        };
        let owner_element = self.definition().root.find_key(owner);
        let scene_loader = owner_element
            .is_some_and(|element| matches!(element.visual, Visual::Builtin(ItemKind::Loader3D)));
        let argument_count = values
            .len()
            .checked_sub(usize::from(scene_loader))
            .ok_or_else(|| evaluation("missing Loader3D selection"))?;
        let loader = scene_loader.then(|| self.loader_slot(owner));
        let selected = || {
            let Value::Int(selected) = arg(argument_count)? else {
                return Err(evaluation("expected Loader3D selection"));
            };
            Ok(selected)
        };
        if verb == "item"
            && let Some(slot) = &loader
        {
            let selected = selected()?;
            let id = usize::try_from(selected)
                .ok()
                .and_then(|index| self.mounted_loader_child(owner, index))
                .filter(|child| child.0.name == *component)
                .map_or(0, |_| slot.mounted_handle(selected));
            return Ok(dynamic_handle(component, id));
        }
        let repeater = owner_element
            .filter(|element| matches!(element.visual, Visual::Builtin(ItemKind::Repeater3D)))
            .map(|element| -> Result<_> {
                let template = element
                    .children
                    .first()
                    .ok_or_else(|| evaluation("missing Repeater3D delegate"))?;
                let repeat = template
                    .repeat
                    .as_ref()
                    .ok_or_else(|| evaluation("missing Repeater3D model"))?;
                let state = self.repeat_state(template);
                let model = state.row_model(self, repeat)?;
                Ok((template, state, model))
            })
            .transpose()?;
        if let Some((_, state, model)) = &repeater {
            if verb == "count" {
                return Ok(Value::Int(
                    xrack_runtime::ListModel::row_count(model.as_ref()) as i64,
                ));
            }
            if verb == "object-at" {
                let Value::Int(index) = arg(0)? else {
                    return Err(evaluation("expected a delegate index"));
                };
                return Ok(dynamic_handle(
                    component,
                    state.scene_handle_at(model, index),
                ));
            }
        }
        let children =
            (repeater.is_none() && loader.is_none()).then(|| self.dynamic_children(owner));
        if verb == "mount-url" {
            let children = children.ok_or_else(|| evaluation("expected DynamicContainer"))?;
            let Value::String(source) = arg(0)? else {
                return Err(evaluation("expected component URL"));
            };
            let id = children.mount_url_with_system_appearance(source, &self.0.system_appearance);
            return Ok(dynamic_handle("ExternalComponent", id));
        }
        if matches!(verb.as_str(), "mount" | "mount-async") {
            let children = children.ok_or_else(|| evaluation("expected DynamicContainer"))?;
            let initial = values
                .iter()
                .map(|value| self.evaluate(value, args))
                .collect::<Result<Vec<_>>>()?;
            let members = members.to_vec();
            let target = component.clone();
            let program = self.0.program.clone();
            let parent = Rc::downgrade(&self.0);
            let create = move || {
                let incoming = members
                    .iter()
                    .zip(initial)
                    .map(|(member, value)| {
                        let input = BoundInput::default();
                        input.set_if_changed_by(Ok(value), |_, _| false);
                        (vec![Member::root(member)], input)
                    })
                    .collect();
                let item = program.allocate(
                    &target,
                    Some(parent),
                    incoming,
                    BTreeMap::new(),
                    &mut Vec::new(),
                )?;
                let weak = item.as_weak();
                Ok::<_, Error>((item, weak))
            };
            let id = if verb == "mount-async" {
                children.prepare(move || {
                    let (item, weak) = create().map_err(|error| error.to_string())?;
                    Ok(xrack_runtime::LoadedExternal::new(item, weak))
                })
            } else {
                let (item, weak) = create()?;
                children.mount(item, weak)
            };
            return Ok(dynamic_handle(component, id));
        }
        let Value::Record(handle) = arg(0)? else {
            return Err(evaluation("expected a component handle"));
        };
        let Some(Value::Int(id)) = handle.field("id") else {
            return Err(evaluation("invalid component handle"));
        };
        let id = *id;
        let writes_row = verb == "set"
            && repeater.as_ref().is_some_and(|(template, ..)| {
                matches!((&template.visual, members), (Visual::Instance { inputs, .. }, [member])
                if inputs.get(member.as_str()).is_some_and(|input| {
                    matches!(input.source, Some(InputSource::RowLink(_)))
                }))
            });
        if writes_row && !self.scene_model_write_allowed(owner)? {
            return Ok(Value::Bool(false));
        }
        let item = || -> Result<Option<Self>> {
            let candidate = if let Some(slot) = &loader {
                let selected = selected()?;
                slot.matches_handle(selected, id)
                    .then(|| self.mounted_loader_child(owner, usize::try_from(selected).ok()?))
                    .flatten()
            } else if let Some((template, state, model)) = &repeater {
                state.scene_handle_item(model, template, id, writes_row)
            } else {
                children
                    .as_ref()
                    .and_then(|children| children.get::<Self>(id))
            };
            Ok(candidate.filter(|child| child.0.name == *component))
        };
        match (verb.as_str(), members) {
            ("is-mounted", []) => Ok(Value::Bool(if let Some(children) = &children {
                children.contains(id)
            } else {
                item()?.is_some()
            })),
            ("status", []) => Ok(Value::String(
                children
                    .as_ref()
                    .map_or("null", |children| children.status(id))
                    .into(),
            )),
            ("remove", []) => Ok(Value::Bool(
                children
                    .as_ref()
                    .is_some_and(|children| children.remove(id)),
            )),
            ("move", []) => {
                let Value::Int(index) = arg(1)? else {
                    return Err(evaluation("expected index"));
                };
                Ok(Value::Bool(
                    children
                        .as_ref()
                        .is_some_and(|children| children.move_to(id, index)),
                ))
            }
            ("get", [member]) => match item()? {
                Some(ui) => ui.get(member),
                None => arg(1),
            },
            ("set", [member]) => {
                let Some(ui) = item()? else {
                    return Ok(Value::Bool(false));
                };
                ui.set(member, arg(1)?)?;
                Ok(Value::Bool(true))
            }
            ("call" | "call-value", [member]) => {
                let has_value = verb == "call-value";
                let Some(ui) = item()? else {
                    return if has_value {
                        arg(1)
                    } else {
                        Ok(Value::Bool(false))
                    };
                };
                let first = if has_value { 2 } else { 1 };
                let arguments = (first..argument_count)
                    .map(arg)
                    .collect::<Result<Vec<_>>>()?;
                let value = ui.invoke(member, &arguments)?;
                if has_value {
                    value.ok_or_else(|| evaluation("dynamic callback returned no value"))
                } else {
                    Ok(Value::Bool(true))
                }
            }
            _ => Err(evaluation("invalid dynamic component operation")),
        }
    }

    pub(super) fn external_loader(&self, owner: &str) -> Rc<xrack_runtime::ExternalLoader> {
        self.0
            .external_loaders
            .borrow_mut()
            .entry(owner.into())
            .or_insert_with(|| {
                let loader = Rc::new(xrack_runtime::ExternalLoader::default());
                loader.inherit_system_appearance(&self.0.system_appearance);
                loader
            })
            .clone()
    }

    pub(super) fn loader_slot(&self, owner: &str) -> Rc<xrack_runtime::LoaderSlot> {
        let mut loaders = self.0.loaders.borrow_mut();
        if let Some(slot) = loaders.get(owner) {
            return slot.clone();
        }
        let slot = Rc::default();
        loaders.insert(owner.into(), Rc::clone(&slot));
        slot
    }

    fn mounted_loader_child(&self, owner: &str, index: usize) -> Option<Self> {
        let state = self.loader_slot(owner).read_mounted::<RepeatState>(index)?;
        let loader = self.definition().root.find_key(owner)?;
        let (element, repeat) = loader.children.iter().find_map(|element| {
            let repeat = element.repeat.as_ref()?;
            (repeat.loader.as_ref()?.1 == index).then_some((element, repeat))
        })?;
        let key = xrack_runtime::ListModel::row_key(&1i64, 0);
        let row = self
            .capture_result(state.row(self, repeat, 0, key, false))
            .flatten()?;
        row.children().get(&element.key).cloned()
    }

    pub(super) fn mounted_loader_scene(
        &self,
        owner: &str,
        index: usize,
    ) -> Option<(Arc<SceneModel>, Option<xrack_runtime::LoaderMount>)> {
        let instance = self.mounted_loader_child(owner, index)?;
        let scene = instance.exported_scene3d()?;
        let loader = self.definition().root.find_key(owner)?;
        let mount = matches!(loader.visual, Visual::Builtin(ItemKind::Loader3D))
            .then(|| instance.0.binding_lifetime.loader_mount().clone());
        Some((scene, mount))
    }

    pub(super) fn scene_mount_placement(
        &self,
        placement: &SceneMountArguments,
        args: &[Value],
    ) -> Result<SceneMountPlacement> {
        let [position, orientation, scale, pivot] = &placement.transform;
        let (
            Value::Point3D(position),
            Value::Quaternion3D(orientation),
            Value::Vector3D(scale),
            Value::Point3D(pivot),
        ) = (
            self.evaluate(position, args)?,
            self.evaluate(orientation, args)?,
            self.evaluate(scale, args)?,
            self.evaluate(pivot, args)?,
        )
        else {
            return Err(evaluation("invalid 3D scene transform"));
        };
        let (opacity, visible) = if let Some([opacity, visible]) = &placement.appearance {
            let (Value::Float(opacity), Value::Bool(visible)) =
                (self.evaluate(opacity, args)?, self.evaluate(visible, args)?)
            else {
                return Err(evaluation("invalid 3D scene appearance"));
            };
            (opacity, visible)
        } else {
            (1.0, true)
        };
        Ok(SceneMountPlacement {
            transform: SceneLoaderTransform {
                position,
                orientation,
                scale,
                pivot,
            },
            opacity,
            visible,
        })
    }

    pub(crate) fn repeat_state(&self, template: &Element) -> Rc<RepeatState> {
        self.0
            .repeats
            .borrow_mut()
            .entry(template.key.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn row_owner(&self) -> Option<Self> {
        self.0.row.as_ref()?.owner.upgrade().map(Self::from_state)
    }
}
