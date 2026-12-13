use super::*;

impl Instance {
    fn restore_navigation(&self, previous: &Instance) {
        for (key, state) in previous.0.stacks.borrow().iter() {
            if let Some(view) = self.definition().root.find_key(key)
                && !view.id.is_empty()
                && let Some(routes) = view.stack_routes.as_deref()
                && previous
                    .definition()
                    .root
                    .find_key(key)
                    .is_some_and(|old| old.id == view.id)
            {
                self.stack_state(view).restore_navigation(state, routes);
            }
        }
    }

    fn reload_root_values(&self) -> impl Iterator<Item = (&Member, &ValueType, Value)> {
        self.definition()
            .properties
            .iter()
            .filter(|(member, property)| {
                member.owner == "root" && property.public && property.writable
            })
            .filter_map(|(member, property)| {
                let binding = &self.0.values.get(member)?.value;
                let value = binding.explicit_value().or_else(|| {
                    // Model commands mutate the owned list without overriding its property.
                    // An edited literal is state. Computed lists and aliases retain their bindings.
                    let PropertySource::Initial(initial) = &property.source else {
                        return None;
                    };
                    let value = binding.cached_value()?;
                    let revision = match (initial.as_ref(), &value) {
                        (Expression::RecordArray(..), Value::RecordList(rows)) => {
                            rows.model().edit_stamp().1
                        }
                        (Expression::Array(_), Value::StringModel(rows)) => rows.edit_stamp().1,
                        (Expression::IntArray(_), Value::IntModel(rows)) => rows.edit_stamp().1,
                        (Expression::DateArray(_), Value::DateModel(rows)) => rows.edit_stamp().1,
                        (Expression::Hit3DArray(_), Value::Hit3DList(rows)) => rows.edit_stamp().1,
                        (
                            Expression::PhysicsContact3DArray(_),
                            Value::PhysicsContact3DList(rows),
                        ) => rows.edit_stamp().1,
                        (Expression::PhysicsHit3DArray(_), Value::PhysicsHit3DList(rows)) => {
                            rows.edit_stamp().1
                        }
                        _ => return None,
                    };
                    (revision != 0).then_some(value)
                })?;
                Some((member, &property.ty, value))
            })
    }

    fn restore_mesh_loaders(&self, previous: &Instance) {
        let current = previous.0.mesh_loaders.borrow();
        let restored = self
            .definition()
            .root
            .mesh_loaders
            .iter()
            .filter_map(|loader| {
                current
                    .get(&loader.key)?
                    .copy_completed()
                    .map(|slot| (loader.key.clone(), slot))
            });
        self.0.mesh_loaders.borrow_mut().extend(restored);
    }

    /// Restore the interactions of the same component in the editor preview.
    /// Properties added, removed or retyped in the editor use the new declaration.
    #[doc(hidden)]
    pub fn restore_preview_state(&self, previous: &Instance) -> Result<()> {
        if self.0.name != previous.0.name {
            return Ok(());
        }
        let properties = &self.definition().properties;
        for (member, previous_type, value) in previous.reload_root_values() {
            if let Some(property) = properties.get(member)
                && property.public
                && property.writable
                && &property.ty == previous_type
                && self
                    .program()
                    .validate_host_value(
                        &property.ty,
                        &value,
                        format_args!("property {}", member.name),
                    )
                    .is_ok()
            {
                self.write(member, value)?;
            }
        }
        self.restore_navigation(previous);
        self.restore_mesh_loaders(previous);
        Ok(())
    }

    pub(crate) fn reloaded_instance(
        &self,
        program: &Program,
        host: Option<&xrack_mlir::HostInterface>,
    ) -> Result<Instance> {
        // The host contract includes method and signal kinds, callback purity,
        // property access and all reachable payload schemas.
        if let Some(host) = host {
            host.check_live_component(&program.interface, self.component_name())
                .map_err(Error::Invalid)?;
        } else if !self
            .program()
            .interface
            .compatible_component(&program.interface, self.component_name())
        {
            return Err(Error::Invalid(format!(
                "public interface of {} changed; rebuild the application",
                self.0.name
            )));
        }
        let next = program.create(&self.0.name)?;
        for (member, _, value) in self.reload_root_values() {
            if host.is_some()
                && !self.host_interface().compatible_property(
                    &program.interface,
                    self.component_name(),
                    &member.name,
                )
            {
                continue;
            }
            next.set(&member.name, value)?;
        }
        // Remember explicit starts and stops, including completion of a named
        // one-shot timer. Untouched timers use the new declaration's bindings.
        for key in self.0.timers.keys() {
            let Some(timer) = self.definition().root.find_key(key) else {
                continue;
            };
            if timer.id.is_empty() || !next.0.timers.contains_key(key) {
                continue;
            }
            let running = Member::new(key, "running");
            if let Some(value) = self
                .0
                .controls
                .get(&running)
                .and_then(Property::explicit_value)
                && let Some(slot) = next.0.controls.get(&running)
                && next
                    .definition()
                    .root
                    .find_key(key)
                    .is_some_and(|timer| !timer.links.contains_key("running"))
            {
                slot.set(value);
            }
        }
        next.restore_navigation(self);
        next.restore_mesh_loaders(self);
        Ok(next)
    }
}
