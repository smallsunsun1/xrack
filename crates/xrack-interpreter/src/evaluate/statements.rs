use super::*;

enum Flow<'a> {
    Next,
    Break,
    Continue,
    Return(Option<&'a Expr>),
}

impl Instance {
    /// Intrinsic events and instance listeners do not have a replaceable slot.
    /// Named calls validate their arguments and result against the program schema in call_at.
    pub(crate) fn execute(&self, function: &Function, args: &[Value]) -> Result<Option<Value>> {
        let execute = || {
            if args.len() != function.parameters.len()
                || !args
                    .iter()
                    .zip(&function.parameters)
                    .all(|(arg, ty)| ty.matches(arg))
            {
                return Err(evaluation("callback argument types do not match"));
            }
            let result = self.execute_body(function, args, None)?;
            match (function.result.as_ref(), &result) {
                (None, None) => Ok(result),
                (Some(ty), Some(value)) if ty.matches(value) => Ok(result),
                _ => Err(evaluation("callback return type does not match")),
            }
        };
        #[cfg(all(feature = "live-reload", any(unix, windows)))]
        if let Some(trace) = self.trace() {
            return trace.record(&self.0.name, function, None, args, None, execute);
        }
        execute()
    }

    pub(super) fn execute_body(
        &self,
        function: &Function,
        args: &[Value],
        slot: Option<&CallbackSlot<CallbackBinding>>,
    ) -> Result<Option<Value>> {
        let _frame = self.program().debugger.as_ref().map(|debugger| {
            debugger.enter(
                &self.0.name,
                function.debug_name.as_deref().unwrap_or("callback"),
            )
        });
        let mut locals = std::borrow::Cow::Borrowed(args);
        let fallback = match self.execute_statements(&function.body, &mut locals)? {
            Flow::Return(value) => value,
            Flow::Next => None,
            Flow::Break | Flow::Continue => return Err(evaluation("loop control outside loop")),
        };
        match slot.and_then(CallbackSlot::get) {
            Some(callback) => callback(args),
            None => fallback
                .map(|expression| self.evaluate(expression, &locals))
                .transpose(),
        }
    }

    fn execute_statements<'body>(
        &self,
        body: &'body [Statement],
        locals: &mut std::borrow::Cow<'_, [Value]>,
    ) -> Result<Flow<'body>> {
        let base = locals.len();
        for statement in body {
            let statement = self.located_statement(statement, locals);
            let flow = self.step(statement, locals)?;
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        // Keep outer variables, discard block-scoped declarations. A return
        // retains the full frame until the fallback expression is consumed.
        if locals.len() > base {
            locals.to_mut().truncate(base);
        }
        Ok(Flow::Next)
    }

    fn located_statement<'a>(&self, statement: &'a Statement, args: &[Value]) -> &'a Statement {
        match statement {
            Statement::Located(located) => {
                if let Some(debugger) = &self.program().debugger {
                    debugger.before(located, args, || {
                        self.0
                            .values
                            .entries
                            .iter()
                            .filter(|(member, _)| member.owner == "root")
                            .take(128)
                            .map(|(member, property)| {
                                let value = property
                                    .value
                                    .cached_value()
                                    .as_ref()
                                    .map_or_else(|| "<not cached>".into(), debugger::describe);
                                (member.name.clone(), value)
                            })
                            .collect()
                    });
                }
                &located.statement
            }
            statement => statement,
        }
    }

    fn step<'body>(
        &self,
        statement: &'body Statement,
        locals: &mut std::borrow::Cow<'_, [Value]>,
    ) -> Result<Flow<'body>> {
        let args = locals.as_ref();
        match statement {
            Statement::Located(_) => unreachable!("locations wrap a single statement"),
            Statement::Break => return Ok(Flow::Break),
            Statement::Continue => return Ok(Flow::Continue),
            Statement::EarlyReturn(value) => return Ok(Flow::Return(value.as_ref())),
            Statement::StoreLocal(index, expression) => {
                let value = self.evaluate(expression, args)?;
                locals.to_mut()[*index] = callback_value(value);
            }
            Statement::Variable(expression) => {
                let value = callback_value(self.evaluate(expression, args)?);
                locals.to_mut().push(value);
            }
            Statement::Local(expression) => {
                let value = self.evaluate(expression, args)?;
                locals.to_mut().push(value);
            }
            Statement::If { condition, yes, no } => {
                let Value::Bool(condition) = self.evaluate(condition, args)? else {
                    return Err(evaluation("if condition must be a bool"));
                };
                let flow = self.execute_statements(if condition { yes } else { no }, locals)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Statement::For {
                model,
                spatial_snapshot,
                indexed,
                body,
            } => {
                let items = if *spatial_snapshot
                    && let Expression::PhysicsFunction(kind, inputs, None) = model.as_ref()
                {
                    let inputs = self.arguments(inputs, args)?;
                    physics::spatial_query(*kind, &inputs, self.program(), None)?.into_items()?
                } else {
                    Self::model_items(self.evaluate(model, args)?)?
                };
                let flow = self.execute_loop(items, *indexed, body, locals)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Statement::Assign(target, expression) => {
                self.write(target, self.evaluate(expression, args)?)?;
            }
            Statement::Evaluate(value) => {
                self.evaluate(value, args)?;
            }
            Statement::Call(target, arguments, site) => {
                self.call_with_operands(target, arguments, args, site)?;
            }
            Statement::Log {
                level,
                message,
                file,
                span,
            } => {
                let Value::LogLevel(level) = self.evaluate(level, args)? else {
                    return Err(evaluation("log level must be a LogLevel"));
                };
                let Value::String(message) = self.evaluate(message, args)? else {
                    return Err(evaluation("log message must be a string"));
                };
                xrack_runtime::log_ui(level, &message, &self.0.name, file, span.line, span.column);
            }
            Statement::Scroll(target, command, arguments) => {
                self.scroll_command(target, *command, &self.arguments(arguments, args)?)?;
            }
            Statement::PositionChild {
                view,
                target,
                alignments,
            } => {
                let alignment = |expression| match self.evaluate(expression, args)? {
                    Value::ScrollAlignment(alignment) => Ok(alignment),
                    _ => Err(evaluation("invalid child positioning alignment")),
                };
                self.position_child(
                    view,
                    target,
                    alignment(&alignments[0])?,
                    alignment(&alignments[1])?,
                )?;
            }
            Statement::SelectKey(target, key) => {
                let key = self.int_argument(key, args)?;
                self.select_view_key(target, key)?;
            }
            Statement::SelectViewKeys(target, keys) => {
                self.replace_view_selection(target, self.evaluate(keys, args)?)?;
            }
            Statement::SelectSource(target, index, column) => {
                let index = self.int_argument(index, args)?;
                let column = column
                    .as_ref()
                    .map(|column| self.int_argument(column, args))
                    .transpose()?;
                self.select_source(target, index, column)?;
            }
            Statement::ModelEdit(model, method, inputs) => {
                // Reads of parameters snapshot their models. An edit must
                // use the local's own detached model, not another snapshot.
                let model = match model.as_ref() {
                    Expression::Param(index) => args
                        .get(*index)
                        .cloned()
                        .ok_or_else(|| evaluation("unbound mutable model"))?,
                    _ => self.evaluate(model, args)?,
                };
                repeat::edit_model(model, *method, &self.arguments(inputs, args)?)?;
            }
            Statement::MoveNavigationItem(target, [from, to]) => {
                let from = self.int_argument(from, args)?;
                let to = self.int_argument(to, args)?;
                if let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) {
                    let (owner, element) = self.element_owner(target)?;
                    if let Some(model) = owner.group_option_model(element)? {
                        owner.commit_navigation_move(element, &model, from, to, || true)?;
                    }
                }
            }
            Statement::Table(target, command, operands) => {
                self.table_command(target, *command, &self.arguments(operands, args)?)?;
            }
            Statement::SceneTouch(target, operands) => {
                let values: [Value; 4] = self
                    .arguments(operands, args)?
                    .try_into()
                    .map_err(|_| evaluation("invalid touchpoint arity"))?;
                let [
                    Value::String(source),
                    Value::Point2D(position),
                    Value::Int(id),
                    Value::Bool(pressed),
                ] = values
                else {
                    return Err(evaluation("invalid touchpoint operands"));
                };
                self.geometry_value(target, |handle| {
                    handle.request_scene_touch(source, position, id, pressed)
                })?;
            }
            Statement::SceneHitTouch(target, operands) => {
                let values: [Value; 3] = self
                    .arguments(operands, args)?
                    .try_into()
                    .map_err(|_| evaluation("invalid hit touchpoint arity"))?;
                let [Value::Hit3D(hit), Value::Int(id), Value::Bool(pressed)] = values else {
                    return Err(evaluation("invalid hit touchpoint operands"));
                };
                self.geometry_value(target, |handle| {
                    handle.request_scene_hit_touch(hit, id, pressed)
                })?;
            }
            Statement::Focus(target, command, operands) if command.edits_styled_text() => {
                let operand = operands
                    .first()
                    .map(|arg| self.evaluate(arg, args))
                    .transpose()?;
                // Operand types have been verified. Out-of-range dynamic sizes
                // and invalid family names are no-ops in both execution paths.
                if let Some(request) = command.rich_command(operand) {
                    self.focus_handle(target)?.request_rich_text(request);
                }
            }
            Statement::Focus(target, command, operands) => {
                let (text, offsets) = if command.uses_text_operand() {
                    let (text, offsets) = operands
                        .split_last()
                        .ok_or_else(|| evaluation("missing text command operand"))?;
                    (Some(text), offsets)
                } else {
                    (None, operands.as_slice())
                };
                let offsets = offsets
                    .iter()
                    .map(|arg| self.int_argument(arg, args))
                    .collect::<Result<Vec<_>>>()?;
                let handle = self.focus_handle(target)?;
                if command.edits_text() {
                    let value = if let Some(text) = text {
                        let Value::String(value) = self.evaluate(text, args)? else {
                            return Err(evaluation("expected text command string"));
                        };
                        value
                    } else {
                        String::new()
                    };
                    let replacement = command
                        .replacement(&offsets, value)
                        .ok_or_else(|| evaluation("invalid text edit command arguments"))?;
                    handle.request_text_edit(replacement);
                } else {
                    let action = command
                        .action(&offsets)
                        .ok_or_else(|| evaluation("invalid focus command arguments"))?;
                    handle.request(action);
                }
            }
            Statement::ButtonClick(target, animated) => {
                let (owner, _) = self.element_owner(target)?;
                let handle = owner
                    .0
                    .button_presses
                    .get(target)
                    .ok_or_else(|| evaluation("missing button activation handle"))?;
                let render = || owner.render_shared();
                let route = |scene: &Node, path: &[usize], input: InputRoute<'_>| {
                    owner.dispatch_routed(scene, path, input)
                };
                if *animated {
                    handle.try_animate_click(render, route)?;
                } else {
                    handle.try_click(render, route)?;
                }
            }
            Statement::ButtonToggle(target) => self.toggle_button(target)?,
            Statement::Tree(target, command, key, depth) => {
                let key = self.int_argument(key, args)?;
                let depth = depth
                    .as_ref()
                    .map(|depth| self.int_argument(depth, args))
                    .transpose()?;
                let action = command
                    .action(key, depth)
                    .ok_or_else(|| Error::Invalid("tree command missing depth".into()))?;
                self.tree_command(target, action)?;
            }
            Statement::Timer(target, command) => self.timer_command(target, *command)?,
            Statement::Media(target, command) => {
                let command = command.try_evaluate(|position| {
                    let Value::Float(seconds) = self.evaluate(position, args)? else {
                        return Err(evaluation("MediaPlayer seek requires seconds"));
                    };
                    Ok(seconds)
                })?;
                self.media_slot(target).command(command);
            }
            Statement::StackNavigate(target, command, operands) => {
                self.navigate_stack_command(target, *command, operands, args)?;
            }
            Statement::SetCheckGroup(target, state) => {
                self.set_check_group(target, self.evaluate(state, args)?)?;
            }
            Statement::SwipeCancel(target) => {
                let (owner, element) = self.element_owner(target)?;
                owner.0.gestures.swipe(&element.key).cancel();
            }
            Statement::SplitRestore(target, state) => {
                let Value::String(serialized) = self.evaluate(state, args)? else {
                    return Err(evaluation("split state must be a string"));
                };
                self.restore_split_state_by_key(target, &serialized)?;
            }
            Statement::Popup(target, open) => {
                self.set_overlay(target, *open, None)?;
            }
            Statement::NativeDialogOpen(target) => self.open_native_dialog(target)?,
            Statement::WindowClose => self.0.window.request_close(),
            Statement::SecondaryWindow(target, command) => {
                self.secondary_window_command(target, *command)?;
            }
            Statement::WindowCommand(method, enabled) => {
                let enabled = enabled
                    .as_ref()
                    .map(|expr| match self.evaluate(expr, args)? {
                        Value::Bool(value) => Ok(value),
                        _ => Err(evaluation("expected a boolean full-screen argument")),
                    })
                    .transpose()?;
                if !self.0.window.request_method(*method, enabled) {
                    return Err(evaluation("invalid window command arguments"));
                }
            }
            Statement::Return(expression) => return Ok(Flow::Return(Some(expression))),
        }

        Ok(Flow::Next)
    }

    pub(super) fn model_items(model: Value) -> Result<Box<dyn Iterator<Item = Value>>> {
        let items: Box<dyn Iterator<Item = Value>> = match model_value(model) {
            Value::Int(count) => Box::new((0..count).map(Value::Int)),
            Value::InstanceTable3D(table) => {
                Box::new(table.into_instances().map(Value::Instance3D))
            }
            Value::IntModel(items) => Box::new(items.into_snapshot().into_iter().map(Value::Int)),
            Value::StringModel(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::String))
            }
            Value::DateModel(items) => Box::new(items.into_snapshot().into_iter().map(Value::Date)),
            Value::Hit3DList(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::Hit3D))
            }
            Value::PhysicsContact3DList(items) => Box::new(
                items
                    .into_snapshot()
                    .into_iter()
                    .map(Value::PhysicsContact3D),
            ),
            Value::PhysicsHit3DList(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::PhysicsHit3D))
            }
            Value::RecordList(items) => {
                Box::new(items.into_snapshot().1.into_iter().map(Value::Record))
            }
            Value::TouchPoints(items) => {
                Box::new(items.into_snapshot().into_iter().map(Value::TouchPoint))
            }
            _ => return Err(evaluation("for requires a model or an integer count")),
        };
        Ok(items)
    }

    fn execute_loop<'body>(
        &self,
        items: Box<dyn Iterator<Item = Value>>,
        indexed: bool,
        body: &'body [Statement],
        locals: &mut std::borrow::Cow<'_, [Value]>,
    ) -> Result<Flow<'body>> {
        let base = locals.len();
        for (index, item) in items.enumerate() {
            locals.to_mut().push(item);
            if indexed {
                locals.to_mut().push(Value::Int(index as i64));
            }
            let flow = self.execute_statements(body, locals)?;
            if matches!(flow, Flow::Return(_)) {
                return Ok(flow);
            }
            locals.to_mut().truncate(base);
            if matches!(flow, Flow::Break) {
                break;
            }
        }
        Ok(Flow::Next)
    }

    pub(super) fn borrow_text_argument(&self, expression: &Expr) -> Result<Option<Rc<Value>>> {
        let binding = match expression.as_ref() {
            Expression::Read(member) if member.owner == "root" => self.0.values.get(member),
            Expression::ReadRoot(member, index) => self
                .0
                .values
                .root_at(*index, member)
                .or_else(|| self.0.values.get(member)),
            _ => None,
        };
        if let Some(binding) = binding
            && binding.input.is_none()
            && binding.definition.ty == ValueType::String
            && let PropertySource::Initial(initial) = &binding.definition.source
        {
            binding
                .value
                .try_get_shared(|| self.evaluate(initial, &[]))
                .map(Some)
        } else {
            Ok(None)
        }
    }
}
