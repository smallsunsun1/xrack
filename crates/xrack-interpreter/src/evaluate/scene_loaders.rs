use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl Instance {
    pub(super) fn mesh_loader(&self, key: &str) -> xrack_runtime::MeshLoader3D {
        self.0
            .mesh_loaders
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    fn configure_mesh_loader(&self, element: &Element) -> Result<()> {
        let source = match self.binding_value(element, "source")? {
            Some(Value::String(source)) => source,
            _ => String::new(),
        };
        let active = self.binding_value(element, "active")? != Some(Value::Bool(false));
        let revision = match self.binding_value(element, "revision")? {
            Some(Value::Int(revision)) => revision,
            _ => 0,
        };
        let automatic_lod = self.binding_value(element, "auto-lod")? == Some(Value::Bool(true));
        let lightmap_uv = self.binding_value(element, "lightmap-uv")? == Some(Value::Bool(true));
        let loader = self.mesh_loader(&element.key);
        loader.configure(
            element.media_source_file.as_deref().unwrap_or_default(),
            &source,
            active,
            revision,
            xrack_runtime::scene3d::MeshImportOptions {
                automatic_lod,
                lightmap_uv,
            },
        );
        let table = match self.binding_value(element, "instance-table")? {
            Some(Value::InstanceTable3D(table)) => table,
            _ => Default::default(),
        };
        loader.set_instance_table(table);
        Ok(())
    }

    fn prepare_scene_loaders(
        &self,
        element: &Element,
        registrations: &mut Vec<(String, xrack_runtime::SceneLoaderRegistration)>,
    ) -> Result<()> {
        if !element.has_scene_loaders {
            return Ok(());
        }
        for loader in &element.scene_loaders {
            let mut registration = xrack_runtime::SceneLoaderRegistration::default();
            if let Some(source) = loader
                .bindings
                .iter()
                .find(|binding| binding.input.id() == Prop::SOURCE_URL)
            {
                let Value::String(source) = self.evaluate(&source.expression, &[])? else {
                    return Err(evaluation("expected Loader3D source URL"));
                };
                registration = self.external_loader(&loader.key).prepare_scene(&source);
            } else {
                let slot = self.loader_slot(&loader.key);
                for (candidate, template) in loader.children.iter().enumerate() {
                    let Some(repeat) = &template.repeat else {
                        continue;
                    };
                    let mode = self.int_argument(&repeat.model, &[])?;
                    if mode <= 0 {
                        slot.clear(candidate);
                        continue;
                    }
                    registration = slot.try_prepare_scene::<RepeatState, _>(
                        candidate,
                        mode == 2,
                        |state| state.prepare_scene_loader(self, template),
                        |state| {
                            let key = xrack_runtime::ListModel::row_key(&1i64, 0);
                            let row = state.row(self, repeat, 0, key, false)?;
                            Ok(row.and_then(|row| {
                                row.children()
                                    .get(&template.key)
                                    .map(|child| child.0.binding_lifetime.loader_mount().clone())
                            }))
                        },
                        evaluation,
                    )?;
                }
            }
            registrations.push((loader.key.clone(), registration));
        }
        for child in element
            .children
            .iter()
            .filter(|child| child.repeat.is_none() && matches!(child.visual, Visual::Builtin(_)))
        {
            self.prepare_scene_loaders(child, registrations)?;
        }
        Ok(())
    }

    fn attach_scene_loaders(
        &self,
        node: &mut Node,
        registrations: Vec<(String, xrack_runtime::SceneLoaderRegistration)>,
    ) {
        for (key, registration) in registrations {
            let loader = self.definition().root.find_key(&key);
            let handler = |event: &'static str| {
                let owner = self.as_weak();
                let key = key.clone();
                move || {
                    if let Some(owner) = owner.upgrade()
                        && let Some(loader) = owner.definition().root.find_key(&key)
                    {
                        owner.capture_result(owner.handler(loader, event, &[]));
                    }
                }
            };
            if loader.is_some_and(|loader| loader.handlers.contains_key("unloaded")) {
                registration.watch_unload(
                    node,
                    &self.loader_slot(&key).lifecycle,
                    handler("unloaded"),
                );
            }
            registration.attach(
                node,
                loader
                    .is_some_and(|loader| loader.handlers.contains_key("loaded"))
                    .then(|| handler("loaded")),
            );
        }
    }

    fn append_scene_delegate_commits(&self, element: &Element, node: &mut Node) {
        for repeater in &element.scene_repeaters {
            if !ItemKind::Repeater3D
                .declaration()
                .events
                .iter()
                .any(|event| repeater.handlers.contains_key(event.name))
            {
                continue;
            }
            let Some(template) = repeater.children.first() else {
                continue;
            };
            let Visual::Instance { component, .. } = &template.visual else {
                continue;
            };
            let owner = self.as_weak();
            let key = repeater.key.clone();
            let component = component.clone();
            if let Some(commit) = self
                .repeat_state(template)
                .scene_delegate_commit(move |event| {
                    let Some(owner) = owner.upgrade() else {
                        return;
                    };
                    let Some(element) = owner.definition().root.find_key(&key) else {
                        return;
                    };
                    let name = if event.added {
                        "object-added"
                    } else {
                        "object-removed"
                    };
                    owner.capture_result(owner.handler(
                        element,
                        name,
                        &[
                            Value::Int(event.index),
                            dynamic_handle(&component, event.handle),
                        ],
                    ));
                })
            {
                node.push_scene_delegate_commit(commit);
            }
        }
        for child in element
            .children
            .iter()
            .filter(|child| child.repeat.is_none() && matches!(child.visual, Visual::Builtin(_)))
        {
            self.append_scene_delegate_commits(child, node);
        }
    }

    pub(super) fn observe_component(&self, node: &mut Node) -> Result<()> {
        for (member, function) in &self.definition().callbacks {
            let Some(event) = &function.observation else {
                continue;
            };
            let target = member.clone();
            if let Some(name) = event.strip_prefix("@changed.") {
                let value = callback_value(self.read(&Member::root(name))?);
                node.observe_component(self.as_weak(), event, value, move |ui, old, new| {
                    ui.capture_result(ui.call(&target, vec![old, new]));
                });
            } else {
                node.observe_component(self.as_weak(), event, (), move |ui, _, _| {
                    ui.capture_result(ui.call(&target, Vec::new()));
                });
            }
        }
        Ok(())
    }

    pub(crate) fn render_scene(&self) -> Result<Rc<Node>> {
        self.0.scene.try_get(|| {
            let root = &self.definition().root;
            for loader in &root.mesh_loaders {
                self.configure_mesh_loader(loader)?;
            }
            let mut registrations = Vec::new();
            self.prepare_scene_loaders(root, &mut registrations)?;
            let mut node = self.render_element(root)?;
            self.attach_scene_loaders(&mut node, registrations);
            self.bind_button_groups(&mut node)?;
            let slots = &self.definition().layout_slots;
            if !slots.is_empty() {
                node.project_layout_items(
                    slots
                        .iter()
                        .map(|p| (p.source.as_slice(), p.destination.as_slice())),
                );
            }
            self.append_scene_delegate_commits(root, &mut node);
            self.observe_component(&mut node)?;
            node.set_loaded_fonts(self.0.program.fonts.clone());
            Ok(Rc::new(node))
        })
    }
}
