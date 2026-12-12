use super::*;

impl Instance {
    pub(super) fn bind_callback(&self, function: Function) -> CallbackBinding {
        let owner = Rc::downgrade(&self.0);
        let records = self.program().records.clone();
        Rc::new(move |args| {
            let Some(owner) = owner.upgrade() else {
                return function
                    .result
                    .as_ref()
                    .map(|ty| load::default_value(&records, ty).map_err(evaluation))
                    .transpose();
            };
            owner.binding_lifetime.track();
            Instance(owner, None).execute(&function, args, None)
        })
    }

    fn callback_definition(&self, member: &Member) -> Result<&Function> {
        self.definition()
            .callbacks
            .get(member)
            .ok_or_else(|| evaluation(format!("unknown callback {}.{}", member.owner, member.name)))
    }

    pub(crate) fn register_callback(&self, member: &Member, callback: Callback) -> Result<()> {
        let definition = self.callback_definition(member)?;
        if definition.method {
            return Err(evaluation(format!(
                "function {} has a fixed implementation",
                member.name
            )));
        }
        if definition.pure {
            self.install_callback(
                member,
                Rc::new(move |args| {
                    callback(&host_callback_arguments(args)).map_err(Error::Evaluation)
                }),
            )
        } else {
            self.install_mut_callback(member, move |args| callback(args))
        }
    }

    pub(crate) fn register_mut_callback(
        &self,
        member: &Member,
        callback: impl FnMut(&[Value]) -> std::result::Result<Option<Value>, String> + 'static,
    ) -> Result<()> {
        let definition = self.callback_definition(member)?;
        if definition.method {
            return Err(evaluation(format!(
                "function {} has a fixed implementation",
                member.name
            )));
        }
        if definition.pure {
            return Err(evaluation(format!(
                "pure callback {}.{} requires an immutable handler",
                member.owner, member.name
            )));
        }
        self.install_mut_callback(member, callback)
    }

    fn install_mut_callback(
        &self,
        member: &Member,
        callback: impl FnMut(&[Value]) -> std::result::Result<Option<Value>, String> + 'static,
    ) -> Result<()> {
        let handler = EffectfulCallback::new(callback);
        self.install_callback(
            member,
            Rc::new(move |args| {
                handler
                    .try_call(|callback| callback(&host_callback_arguments(args)))
                    .map_err(|error| evaluation(error.to_string()))?
                    .map_err(Error::Evaluation)
            }),
        )
    }

    fn install_callback(&self, member: &Member, callback: CallbackBinding) -> Result<()> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self
                .shared_global(name)?
                .install_callback(&Member::root(&member.name), callback);
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.install_callback(&Member::root(&member.name), callback);
        }
        if !self.0.callbacks.contains_key(member)
            && let Some(owner) = self.row_owner()
        {
            return owner.install_callback(member, callback);
        }
        if let Some(target) = self
            .definition()
            .callbacks
            .get(member)
            .and_then(|function| function.alias.as_ref())
        {
            return self.install_callback(target, callback);
        }
        let slot = self.0.callbacks.get(member).ok_or_else(|| {
            evaluation(format!("unknown callback {}.{}", member.owner, member.name))
        })?;
        slot.set(callback);
        Ok(())
    }

    pub(crate) fn call(&self, member: &Member, arguments: Vec<Value>) -> Result<Option<Value>> {
        self.call_at(member, arguments, None)
    }

    fn call_at(
        &self,
        member: &Member,
        arguments: Vec<Value>,
        _site: Option<&CallSite>,
    ) -> Result<Option<Value>> {
        if let Some(name) = member.owner.strip_prefix("__global_") {
            return self.shared_global(name)?.call_at(
                &Member::root(&member.name),
                arguments,
                _site,
            );
        }
        if let Some(child) = self.children().get(&member.owner) {
            return child.call_at(&Member::root(&member.name), arguments, _site);
        }
        if !self.0.callbacks.contains_key(member)
            && let Some(owner) = self.row_owner()
        {
            return owner.call_at(member, arguments, _site);
        }
        let function = self.definition().callbacks.get(member).ok_or_else(|| {
            evaluation(format!("unknown callback {}.{}", member.owner, member.name))
        })?;
        if let Some(target) = &function.alias {
            return self.call_at(target, arguments, _site);
        }
        self.program().validate_callback_arguments(
            &member.name,
            &function.parameters,
            &arguments,
        )?;
        let slot = &self.0.callbacks[member];
        let execute = || {
            let result = if function.cache_default
                && function.pure
                && function.parameters.is_empty()
                && !slot.has_handler()
                && let Some(cache) = self.0.callback_defaults.get(member)
            {
                slot.track();
                cache.try_get(|| self.execute_body(function, &arguments, Some(slot)))?
            } else if function.inline_default
                && !slot.has_handler()
                && let [Statement::Return(expression)] = function.body.as_slice()
            {
                slot.track();
                Some(self.evaluate(expression, &arguments)?)
            } else {
                self.execute_body(function, &arguments, Some(slot))?
            };
            self.program().validate_callback_result(
                &member.name,
                function.result.as_ref(),
                result.as_ref(),
            )?;
            Ok(result)
        };
        #[cfg(all(feature = "live-reload", unix))]
        let result = match self.trace() {
            Some(trace) => trace.record(
                &self.0.name,
                function,
                _site.and_then(|site| site.0.as_deref()),
                &arguments,
                execute,
            )?,
            None => execute()?,
        };
        #[cfg(not(all(feature = "live-reload", unix)))]
        let result = execute()?;
        // A host handler can return its argument. Release the call's copies
        // before deciding whether the returned model is shared.
        drop(arguments);
        Ok(result.map(callback_value))
    }

    pub(super) fn call_with_operands(
        &self,
        target: &Member,
        operands: &[Expr],
        args: &[Value],
        site: &CallSite,
    ) -> Result<Option<Value>> {
        // A later operand can call the host and edit a model read by an earlier operand.
        let arguments = operands
            .iter()
            .map(|operand| self.evaluate(operand, args).map(callback_value))
            .collect::<Result<Vec<_>>>()?;
        self.call_at(target, arguments, Some(site))
    }

    pub(super) fn hover_handle(&self, element: &Element) -> xrack_runtime::HoverHandle {
        self.0
            .hover
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    pub(super) fn pointer_handle(&self, element: &Element) -> xrack_runtime::PointerHandle {
        self.0
            .pointers
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    pub(super) fn focus_handle(&self, target: &str) -> Result<xrack_runtime::FocusHandle> {
        if let Some(handle) = self.0.focus.get(target) {
            return Ok(handle.clone());
        }
        self.row_owner()
            .ok_or_else(|| evaluation(format!("unmounted focus target {target}")))?
            .focus_handle(target)
    }
}
