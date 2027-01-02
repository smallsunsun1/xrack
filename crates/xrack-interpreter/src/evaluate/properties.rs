use super::*;

impl Instance {
    pub(super) fn bind_input(&self, source: &InputSource) -> BoundInput {
        let owner = Rc::downgrade(&self.0);
        match source {
            InputSource::Binding {
                expression,
                initial,
            } => {
                let expression = expression.clone();
                let read = move || {
                    let owner = owner.upgrade()?;
                    owner.binding_lifetime.track();
                    Some(Instance(owner, None).evaluate(&expression, &[]))
                };
                if *initial {
                    BoundInput::initial_optional(read)
                } else {
                    BoundInput::bound_optional(read).protect_binding()
                }
            }
            InputSource::RowLink(field) => {
                let read_field = field.clone();
                let write_field = field.clone();
                let write_owner = owner.clone();
                BoundInput::linked(
                    move || {
                        let owner = owner.upgrade()?;
                        owner.binding_lifetime.track();
                        Instance(owner, None)
                            .read_row_field(&read_field)
                            .transpose()
                    },
                    move |value| {
                        if let Some(owner) = write_owner.upgrade() {
                            let instance = Instance(owner, None);
                            if let Err(error) = value.and_then(|value| {
                                instance.write_row_field(&write_field, None, value)
                            }) {
                                instance.0.error.set(Some(error));
                            }
                        }
                    },
                )
            }
            InputSource::Linked(target) => {
                let read_target = target.clone();
                let write_target = target.clone();
                let write_owner = owner.clone();
                BoundInput::linked(
                    move || {
                        let owner = owner.upgrade()?;
                        owner.binding_lifetime.track();
                        Some(Instance(owner, None).read(&read_target))
                    },
                    move |value| {
                        if let Some(owner) = write_owner.upgrade() {
                            let instance = Instance(owner, None);
                            if let Err(error) =
                                value.and_then(|value| instance.write(&write_target, value))
                            {
                                instance.0.error.set(Some(error));
                            }
                        }
                    },
                )
            }
        }
    }

    pub(crate) fn shared_global(&self, name: &str) -> Result<Instance> {
        let registry = self.0.globals.registry()?;
        if let Some(instance) = registry.borrow().get(name).cloned() {
            return Ok(instance);
        }
        self.program().allocate(
            name,
            Some(Rc::downgrade(&self.0)),
            BTreeMap::new(),
            BTreeMap::new(),
            &mut Vec::new(),
        )
    }

    pub(super) fn property(&self, member: &Member) -> Result<&PropertyDef> {
        self.definition()
            .properties
            .get(member)
            .map(Rc::as_ref)
            .ok_or_else(|| evaluation(format!("unknown property {}.{}", member.owner, member.name)))
    }

    pub(crate) fn require_public(&self, member: &Member, write: bool) -> Result<&PropertyDef> {
        let property = self.property(member)?;
        if !property.public {
            return Err(evaluation(format!("property {} is private", member.name)));
        }
        if write && !property.writable {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        Ok(property)
    }

    pub(super) fn initialize_allocated_graph(&self) -> Result<()> {
        self.initialize_once().inspect_err(|_| {
            if let GlobalContext::Member(registry) = &self.0.globals
                && let Some(registry) = registry.upgrade()
            {
                registry.borrow_mut().remove(&self.0.name);
            }
        })
    }

    pub(super) fn initialize_once(&self) -> Result<()> {
        for input in self.0.incoming.values() {
            input.freeze_initial_result()?;
        }
        for (_, binding) in &self.0.values.entries {
            let property = &binding.definition;
            if property.mode == PropertyMode::Once
                && let PropertySource::Initial(initial) = &property.source
            {
                binding.value.try_get_once(|| self.evaluate(initial, &[]))?;
            }
        }
        for child in self.children().values() {
            child.initialize_once()?;
        }
        Ok(())
    }

    pub(crate) fn read(&self, member: &Member) -> Result<Value> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self.shared_global(name)?.read(&Member::root(&member.name));
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.read_child_property(&member.name);
        }
        if self.is_check_group(member) {
            return self.check_group_state(&member.owner).map(Value::CheckState);
        }
        if let Some(element) = self.control_element(member) {
            return self
                .control_value(element, &member.name)?
                .map_or_else(|| self.default_control_value(element, &member.name), Ok);
        }
        if let Some(binding) = self.0.values.get(member) {
            self.read_property(binding)
        } else if let Some(owner) = self.row_owner() {
            owner.read(member)
        } else {
            Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )))
        }
    }

    fn read_child_property(&self, name: &str) -> Result<Value> {
        if self.0.row.is_none()
            && name != "check-state"
            && let Some(binding) = self.0.values.get_named("root", name)
            && binding.definition.public
            && !binding.shadowed_by_control
            && self.children().get("root").is_none()
        {
            return self.read_property(binding);
        }
        let member = Member::root(name);
        self.require_public(&member, false)?;
        self.read(&member)
    }

    pub(super) fn read_root_at(&self, member: &Member, index: usize) -> Result<Value> {
        if self.0.row.is_none()
            && let Some(binding) = self.0.values.root_at(index, member)
            && !binding.shadowed_by_control
            && self.children().get("root").is_none()
        {
            return self.read_property(binding);
        }
        self.read(member)
    }

    pub(super) fn read_property(&self, binding: &PropertyBinding) -> Result<Value> {
        let property = &binding.definition;
        let initial = match &property.source {
            PropertySource::Initial(initial) => initial,
            PropertySource::Alias(target) => return self.read(target),
        };
        let initial = || self.evaluate(initial, &[]);
        let local = || {
            if property.mode == PropertyMode::Once {
                binding.value.try_get_once(initial)
            } else {
                binding.value.try_get(initial)
            }
        };
        if let Some(input) = &binding.input {
            input.get_result(local)
        } else {
            local()
        }
    }

    pub(crate) fn choose_state(&self, index: usize) -> Result<i64> {
        for (case, condition) in self.definition().selectors[index]
            .conditions
            .iter()
            .enumerate()
        {
            match self.evaluate(condition, &[])? {
                Value::Bool(true) => return Ok(case as i64),
                Value::Bool(false) => {}
                _ => return Err(evaluation("invalid state condition")),
            }
        }
        Ok(-1)
    }

    fn read_state(&self, index: usize) -> Result<i64> {
        self.0.selectors[index]
            .binding
            .try_get(|| self.choose_state(index))
    }

    pub(super) fn select_state(&self, index: usize) -> Result<i64> {
        if self.definition().selectors[index].persistent {
            self.read_state(index)
        } else {
            self.choose_state(index)
        }
    }

    // Keep the selection stable for this render, even if a binding mutates a predicate input.
    pub(super) fn render_selection(&self, index: usize) -> Result<RenderedSelection<'_>> {
        Ok(self.scoped_selection(index, self.select_state(index)?))
    }

    pub(super) fn scoped_selection(&self, index: usize, selected: i64) -> RenderedSelection<'_> {
        let slot = &self.0.selectors[index].rendered;
        RenderedSelection {
            slot,
            previous: slot.replace(Some(selected)),
        }
    }

    pub(super) fn rendered_state(&self, index: usize) -> Result<i64> {
        self.0.selectors[index]
            .rendered
            .get()
            .map_or_else(|| self.select_state(index), Ok)
    }

    pub(crate) fn state_value(&self, cases: &[StateCase]) -> Result<Option<Value>> {
        self.state_value_with(cases, |selector| {
            if self.0.row.as_ref().is_some_and(|row| row.sampled) {
                // Table projections share a selector across the cells sampled for one row.
                self.read_state(selector)
            } else {
                self.select_state(selector)
            }
        })
    }

    pub(crate) fn input_state_value(&self, cases: &[StateCase]) -> Result<Option<Value>> {
        self.state_value_with(cases, |index| {
            let selector = &self.definition().selectors[index];
            if selector.persistent {
                self.read_state(index)
            } else {
                self.0
                    .binding_lifetime
                    .try_input_state(&selector.owner, || self.choose_state(index))
            }
        })
    }

    fn state_value_with(
        &self,
        cases: &[StateCase],
        select: impl FnOnce(usize) -> Result<i64>,
    ) -> Result<Option<Value>> {
        let Some(first) = cases.first() else {
            return Ok(None);
        };
        let selected = select(first.selector)?;
        cases
            .iter()
            .find(|case| case.index == selected)
            .map(|case| self.evaluate(&case.value, &[]))
            .transpose()
    }

    pub(crate) fn caches_action_flag(
        &self,
        element: &Element,
        name: &str,
        cases: &[StateCase],
    ) -> bool {
        element.action.is_some()
            && matches!(name, "enabled" | "visible")
            && self.definition().selectors[cases[0].selector].persistent
    }

    pub(crate) fn cached_action_flag(
        &self,
        element: &Element,
        name: &str,
        cases: &[StateCase],
    ) -> Result<Option<Value>> {
        let cache = self
            .0
            .action_flags
            .borrow_mut()
            .entry(Member::new(&element.key, name))
            .or_default()
            .clone();
        cache.try_get(|| match self.state_value(cases)? {
            Some(value) => Ok(Some(value)),
            None => self.binding_value(element, name),
        })
    }

    pub(crate) fn write(&self, member: &Member, value: Value) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .write(&Member::root(&member.name), value);
        }
        let value = model_value(value);
        if let Some(child) = self.children().get(&member.owner) {
            let member = Member::root(&member.name);
            child.require_public(&member, true)?;
            return child.write(&member, value);
        }
        if self.is_check_group(member) {
            return self.set_check_group(&member.owner, value);
        }
        if let Some(element) = self.control_element(member) {
            self.set_control_value(element, &member.name, value)?;
            return Ok(());
        }
        let Some(binding) = self.0.values.get(member) else {
            if let Some(owner) = self.row_owner() {
                return owner.write(member, value);
            }
            return Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )));
        };
        let property = &binding.definition;
        if property.mode == PropertyMode::Formula {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        if !property.ty.matches(&value) {
            return Err(evaluation(format!(
                "wrong value type for {}.{}: expected {:?}",
                member.owner, member.name, property.ty
            )));
        }
        if property.mode == PropertyMode::BoundInput {
            return Ok(());
        }
        if let PropertySource::Alias(target) = &property.source {
            return self.write(target, value);
        }
        if let Some(input) = &binding.input {
            input.set_if_changed_by(Ok(value), |left, right| {
                matches!((left, right), (Ok(left), Ok(right)) if left.same_property_value(right))
            });
        } else {
            binding
                .value
                .set_if_changed_by(value, Value::same_property_value);
        }
        Ok(())
    }

    pub(crate) fn reset_member(&self, member: &Member) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .reset_member(&Member::root(&member.name));
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.reset(&member.name);
        }
        if let Some(control) = self.0.controls.get(member) {
            if let Some(input) = self.0.incoming.get(member) {
                input.reset();
            } else {
                control.reset();
            }
            return Ok(());
        }
        let Some(binding) = self.0.values.get(member) else {
            if let Some(owner) = self.row_owner() {
                return owner.reset_member(member);
            }
            return Err(evaluation(format!(
                "unknown property {}.{}",
                member.owner, member.name
            )));
        };
        let property = &binding.definition;
        if property.mode == PropertyMode::Formula {
            return Err(evaluation(format!("property {} is read-only", member.name)));
        }
        if property.mode == PropertyMode::Once {
            return Err(evaluation(format!(
                "property {} is initialized only once",
                member.name
            )));
        }
        if property.mode == PropertyMode::BoundInput {
            return Ok(());
        }
        if let PropertySource::Alias(target) = &property.source {
            return self.reset_member(target);
        }
        if let Some(input) = &binding.input {
            input.reset();
        } else {
            binding.value.reset();
        }
        Ok(())
    }

    fn control_element(&self, member: &Member) -> Option<&Element> {
        self.0
            .controls
            .contains_key(member)
            .then(|| self.definition().root.find_key(&member.owner))
            .flatten()
    }
}
