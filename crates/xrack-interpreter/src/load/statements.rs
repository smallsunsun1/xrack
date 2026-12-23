//! Decode ordered callback statements, local scope and debugger locations.
use super::{
    Loader, Op, OperationKind, Parameter, Type, attribute, invalid, member, operand, runtime,
    unsupported, value_type,
};
use crate::{CallSite, Result, Statement, debugger, table};

impl<'m> Loader<'m> {
    pub(super) fn statement_block(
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
            match statement.kind() {
                OperationKind::LoopBreak => body.push(Statement::Break),
                OperationKind::LoopContinue => body.push(Statement::Continue),
                OperationKind::EarlyReturn => {
                    let result = statement
                        .operand(0)
                        .map(|value| self.expression(value, parameters))
                        .transpose()?;
                    body.push(Statement::EarlyReturn(result));
                }
                OperationKind::StoreLocal => {
                    let target = operand(statement, 0)?
                        .defining_operation()
                        .ok_or_else(|| invalid(statement, "missing variable declaration"))?;
                    let name = attribute(target, "name")?;
                    let index = parameters
                        .iter()
                        .rposition(|param| param.name == name)
                        .ok_or_else(|| invalid(statement, "unknown variable"))?;
                    body.push(Statement::StoreLocal(index, expression(self, 1)?));
                }
                OperationKind::Local | OperationKind::Variable => {
                    let init = expression(self, 0)?;
                    body.push(if statement.kind() == OperationKind::Variable {
                        Statement::Variable(init)
                    } else {
                        Statement::Local(init)
                    });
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
                OperationKind::If => {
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
                OperationKind::For => {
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
                        spatial_snapshot: statement.attribute("xr.spatial_snapshot")
                            == Some("true"),
                        indexed,
                        body: self.statement_block(&mut statement.children(), &locals)?,
                    });
                }
                OperationKind::Assign => body.push(Statement::Assign(
                    member(statement, "name")?,
                    expression(self, 0)?,
                )),
                OperationKind::Evaluate => body.push(Statement::Evaluate(expression(self, 0)?)),
                OperationKind::Invoke | OperationKind::Emit => {
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    body.push(Statement::Call(
                        member(statement, "name")?,
                        arguments,
                        CallSite::from_operation(statement),
                    ));
                }
                OperationKind::Log => {
                    body.push(Statement::Log {
                        level: expression(self, 0)?,
                        message: expression(self, 1)?,
                        file: statement.source_file().unwrap_or("<MLIR>").to_owned(),
                        span: statement.span(),
                    });
                }
                OperationKind::PositionChild => {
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
                OperationKind::ScrollCommand
                | OperationKind::CancelFlick
                | OperationKind::ReturnToBounds => {
                    let target = attribute(statement, "owner")?.to_owned();
                    let method = match statement.kind() {
                        OperationKind::CancelFlick => "cancel-flick",
                        OperationKind::ReturnToBounds => "return-to-bounds",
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
                OperationKind::SourceSelection => {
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
                OperationKind::ModelEdit => {
                    let method = attribute(statement, "method")?;
                    let method = xrack_syntax::builtins::ModelEditKind::parse(method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let args = (1..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    body.push(Statement::ModelEdit(expression(self, 0)?, method, args));
                }
                OperationKind::MoveNavigationItem => {
                    body.push(Statement::MoveNavigationItem(
                        attribute(statement, "owner")?.into(),
                        [expression(self, 0)?, expression(self, 1)?],
                    ));
                }
                OperationKind::SetRowHeight
                | OperationKind::MoveColumn
                | OperationKind::MoveRow
                | OperationKind::TableSortCommand
                | OperationKind::TableSelectionCommand
                | OperationKind::TableHistoryCommand => {
                    let method = statement.attribute("method").unwrap_or(statement.name());
                    let command = table::Command::parse(statement.kind(), method)
                        .ok_or_else(|| unsupported(statement, method))?;
                    let arguments = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    let owner = attribute(statement, "owner")?.to_owned();
                    body.push(Statement::Table(owner, command, arguments));
                }
                OperationKind::FocusCommand | OperationKind::TextCommand => {
                    let (owner, method) = if statement.kind() == OperationKind::FocusCommand {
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
                OperationKind::SceneTouch => {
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
                OperationKind::SceneHitTouch => {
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
                OperationKind::ButtonClick => {
                    let owner = attribute(statement, "owner")?;
                    self.focus_targets.insert(owner.into());
                    self.button_press_targets.insert(owner.into());
                    let animated = statement.attribute("animated") == Some("true");
                    if animated {
                        self.button_animation_targets.insert(owner.into());
                    }
                    body.push(Statement::ButtonClick(owner.into(), animated));
                }
                OperationKind::ButtonToggle => {
                    body.push(Statement::ButtonToggle(
                        attribute(statement, "owner")?.into(),
                    ));
                }
                OperationKind::TreeCommand => {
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
                OperationKind::MediaCommand => {
                    let command = xrack_resources::visual::MediaEffect::from_operation(statement)
                        .map_err(|error| invalid(statement, error))?;
                    body.push(Statement::Media(
                        attribute(statement, "owner")?.into(),
                        command
                            .try_map_position(|position| self.expression(position, parameters))?,
                    ));
                }
                OperationKind::TimerCommand => {
                    let name = attribute(statement, "command")?;
                    let command = runtime::TimerCommand::parse(name)
                        .ok_or_else(|| unsupported(statement, name))?;
                    body.push(Statement::Timer(
                        attribute(statement, "owner")?.into(),
                        command,
                    ));
                }
                OperationKind::CheckGroupCommand => body.push(Statement::SetCheckGroup(
                    attribute(statement, "owner")?.into(),
                    expression(self, 0)?,
                )),
                OperationKind::Navigate => {
                    let method = attribute(statement, "method")?;
                    let command =
                        runtime::StackNavigationMethod::parse(method).ok_or_else(|| {
                            invalid(statement, format_args!("unknown stack command {method}"))
                        })?;
                    let operands = (0..statement.operand_count())
                        .map(|index| expression(self, index))
                        .collect::<Result<_>>()?;
                    body.push(Statement::StackNavigate(
                        attribute(statement, "owner")?.into(),
                        command,
                        operands,
                    ));
                }
                OperationKind::SwipeCancel => body.push(Statement::SwipeCancel(
                    attribute(statement, "owner")?.into(),
                )),
                OperationKind::SplitRestore => body.push(Statement::SplitRestore(
                    attribute(statement, "owner")?.into(),
                    expression(self, 0)?,
                )),
                OperationKind::PopupCommand => body.push(Statement::Popup(
                    attribute(statement, "owner")?.into(),
                    attribute(statement, "open")? == "true",
                )),
                OperationKind::FileDialogOpen | OperationKind::NativeDialogOpen => {
                    body.push(Statement::NativeDialogOpen(
                        attribute(statement, "owner")?.into(),
                    ));
                }
                OperationKind::WindowClose => body.push(Statement::WindowClose),
                OperationKind::SecondaryWindowCommand => {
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
                OperationKind::WindowCommand => {
                    let name = attribute(statement, "command")?;
                    let command = runtime::WindowCommandMethod::parse(name).ok_or_else(|| {
                        invalid(statement, format_args!("unknown window command {name}"))
                    })?;
                    let enabled = (command == runtime::WindowCommandMethod::SetFullScreen)
                        .then(|| expression(self, 0))
                        .transpose()?;
                    body.push(Statement::WindowCommand(command, enabled));
                }
                OperationKind::Return => body.push(Statement::Return(expression(self, 0)?)),
                OperationKind::End => {}
                kind if kind.is_expression() => {}
                _ => return Err(unsupported(statement, statement.name())),
            }
            if body.len() > statement_count
                && let Some(debugger) = &self.debugger
                && let Some(location) = debugger::Location::from_operation(statement)
                && let Some(operation) = body.pop()
            {
                debugger.register_location(&location);
                // A declared local enters scope after the declaration has run.
                let scope = &locals[..locals.len()
                    - usize::from(matches!(
                        statement.kind(),
                        OperationKind::Local | OperationKind::Variable
                    ))];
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
}
