use crate::{Module, ffi, module::string_ref};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    ptr,
};
use xrack_ir::{
    self as ir, CheckedDocument, FrontendSession,
    semantic::{LoweredElementKind, LoweredMember},
};
use xrack_syntax::ast::{Component, Diagnostic, Document, Span, Type};

type BuildResult<T> = Result<T, Diagnostic>;

struct Builder<'a> {
    context: ffi::MlirContext,
    blocks: Vec<(ffi::MlirBlock, Span)>,
    filename: String,
    source_files: &'a [String],
    state_selectors: BTreeMap<String, ffi::MlirValue>,
    locals: BTreeMap<String, ffi::MlirValue>,
}

impl Builder<'_> {
    fn location(&self, span: Span) -> ffi::MlirLocation {
        let coordinate = |value: usize| u32::try_from(value.max(1)).unwrap_or(u32::MAX);
        let filename = span
            .source
            .checked_sub(1)
            .and_then(|index| self.source_files.get(index))
            .unwrap_or(&self.filename);
        // The context interns the filename. MLIR borrows it only during the call.
        unsafe {
            ffi::mlirLocationFileLineColGet(
                self.context,
                string_ref(filename),
                coordinate(span.line),
                coordinate(span.column),
            )
        }
    }

    fn result_type(&self, ty: &Type, span: Span) -> BuildResult<ffi::MlirType> {
        let (mnemonic, record) = match ty {
            Type::Record(record) => (Cow::Borrowed("record"), record.as_ref()),
            Type::RecordList(record) => (Cow::Borrowed("recordlist"), record.as_ref()),
            _ => (ty.name(), ""),
        };
        let native = unsafe {
            ffi::xrackMlirGetType(self.context, string_ref(&mnemonic), string_ref(record))
        };
        if native.ptr.is_null() {
            return Err(Diagnostic::new(span, format!("unknown XR type {mnemonic}")));
        }
        Ok(native)
    }

    fn attr(&self, name: &str, value: ffi::MlirAttribute) -> ffi::MlirNamedAttribute {
        unsafe {
            ffi::mlirNamedAttributeGet(
                ffi::mlirIdentifierGet(self.context, string_ref(name)),
                value,
            )
        }
    }

    fn strings(&self, pairs: &[(&str, &str)]) -> Vec<ffi::MlirNamedAttribute> {
        pairs
            .iter()
            .map(|&(name, value)| {
                self.attr(name, unsafe {
                    ffi::mlirStringAttrGet(self.context, string_ref(value))
                })
            })
            .collect()
    }

    fn integer(&self, name: &str, value: i64) -> ffi::MlirNamedAttribute {
        self.attr(name, unsafe {
            ffi::mlirIntegerAttrGet(ffi::mlirIntegerTypeGet(self.context, 64), value)
        })
    }

    fn string_array(
        &self,
        name: &str,
        values: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> ffi::MlirNamedAttribute {
        let strings: Vec<_> = values
            .into_iter()
            .map(|value| unsafe {
                ffi::mlirStringAttrGet(self.context, string_ref(value.as_ref()))
            })
            .collect();
        self.attr(name, unsafe {
            ffi::mlirArrayAttrGet(self.context, strings.len() as isize, strings.as_ptr())
        })
    }

    fn animation(
        &self,
        op: &str,
        animation: &ir::Animation,
        mut operands: Vec<ffi::MlirValue>,
        mut attrs: Vec<ffi::MlirNamedAttribute>,
    ) -> BuildResult<()> {
        let duration =
            ir::Expr::literal(Type::Int, animation.duration_ms.to_string(), animation.span);
        operands.push(self.expr(&duration)?);
        if let Some(enabled) = &animation.enabled {
            operands.push(self.expr(enabled)?);
        }
        attrs.extend(self.strings(&[("name", &animation.property)]));
        if animation.delay_ms != 0 {
            attrs.push(self.integer("delay", i64::from(animation.delay_ms)));
        }
        if let Some(curve) = animation.curve {
            // The context copies the array before the stack value goes out of scope.
            let curve = unsafe { ffi::mlirDenseF64ArrayGet(self.context, 4, curve.as_ptr()) };
            attrs.push(self.attr("curve", curve));
        }
        self.emit(op, animation.span, &operands, &[], &attrs)?;
        Ok(())
    }

    fn emit(
        &self,
        op: &str,
        span: Span,
        operands: &[ffi::MlirValue],
        results: &[ffi::MlirType],
        attrs: &[ffi::MlirNamedAttribute],
    ) -> BuildResult<ffi::MlirOperation> {
        let &(block, _) = self
            .blocks
            .last()
            .ok_or_else(|| Diagnostic::new(span, "missing active lowering block".into()))?;
        // The generated builder inserts the operation into the current block.
        // All handles belong to the same module context and slices are borrowed for this call.
        let native = unsafe {
            ffi::xrackMlirBuildOp(
                block,
                self.location(span),
                string_ref(op),
                results.len() as isize,
                results.as_ptr(),
                operands.len() as isize,
                operands.as_ptr(),
                attrs.len() as isize,
                attrs.as_ptr(),
            )
        };
        if native.ptr.is_null() {
            return Err(Diagnostic::new(
                span,
                format!("unknown XR operation xr.{op}"),
            ));
        }
        Ok(native)
    }

    fn open(&mut self, op: &str, span: Span, attrs: &[ffi::MlirNamedAttribute]) -> BuildResult<()> {
        let scope = self.emit(op, span, &[], &[], attrs)?;
        self.enter_region(scope, 0, span);
        Ok(())
    }

    fn enter_region(&mut self, scope: ffi::MlirOperation, region: isize, span: Span) {
        // ODS creates the region. Transfer ownership of the new block to it.
        let body = unsafe {
            let body = ffi::mlirBlockCreate(0, ptr::null(), ptr::null());
            ffi::mlirRegionAppendOwnedBlock(ffi::mlirOperationGetRegion(scope, region), body);
            body
        };
        self.blocks.push((body, span));
    }

    fn close(&mut self) -> BuildResult<()> {
        let &(_, span) = self.blocks.last().ok_or_else(|| {
            Diagnostic::new(
                Span {
                    line: 1,
                    column: 1,
                    source: 0,
                },
                "missing block to close".into(),
            )
        })?;
        self.emit("end", span, &[], &[], &[])?;
        self.blocks.pop();
        Ok(())
    }

    fn operands(&self, args: &[ir::Expr]) -> BuildResult<Vec<ffi::MlirValue>> {
        args.iter().map(|arg| self.expr(arg)).collect()
    }

    fn expr(&self, expr: &ir::Expr) -> BuildResult<ffi::MlirValue> {
        if expr.op == "local_read" {
            return self.locals.get(&expr.value).copied().ok_or_else(|| {
                Diagnostic::new(
                    expr.span,
                    format!("unresolved local binding {}", expr.value),
                )
            });
        }
        if expr.op == "model_lambda" {
            let input = self.expr(&expr.args[0])?;
            let mut operands = vec![input];
            operands.extend(self.operands(&expr.args[2..])?);
            let ty = self.result_type(&expr.ty, expr.span)?;
            let attrs = self.strings(&[
                ("value", &expr.value),
                ("item", expr.owner.as_deref().unwrap_or_default()),
            ]);
            let op = self.emit("model_lambda", expr.span, &operands, &[ty], &attrs)?;
            let mut body = self.region_builder();
            body.enter_region(op, 0, expr.span);
            let result = body.expr(&expr.args[1])?;
            body.emit("model_yield", expr.args[1].span, &[result], &[], &[])?;
            body.close()?;
            return Ok(unsafe { ffi::mlirOperationGetResult(op, 0) });
        }
        if expr.op == "enum_match" {
            return self.enum_match(expr);
        }
        let operands = self.operands(&expr.args)?;
        let ty = self.result_type(&expr.ty, expr.span)?;
        let mut attrs = if expr.op == "translate" {
            let (id, names): (&str, Vec<&str>) =
                serde_json::from_str(&expr.value).map_err(|error| {
                    Diagnostic::new(
                        expr.span,
                        format!("invalid translation expression: {error}"),
                    )
                })?;
            let mut attrs = self.strings(&[("value", id)]);
            attrs.push(self.string_array("arg_names", names));
            attrs
        } else if expr.op == "enum_construct" {
            let (tag, fields): (i64, Vec<&str>) =
                serde_json::from_str(&expr.value).map_err(|error| {
                    Diagnostic::new(expr.span, format!("invalid enum constructor: {error}"))
                })?;
            let mut attrs = self.strings(&[("value", "")]);
            attrs.extend([
                self.integer("tag", tag),
                self.string_array("fields", fields),
            ]);
            attrs
        } else if expr.op == "update_record" {
            let mut attrs = self.strings(&[("value", "")]);
            attrs.push(self.string_array("fields", expr.value.split_terminator(',')));
            attrs
        } else {
            self.strings(&[("value", &expr.value)])
        };
        if let Some(owner) = &expr.owner {
            attrs.extend(self.strings(&[("owner", owner)]));
        }
        let op = self.emit(&expr.op, expr.span, &operands, &[ty], &attrs)?;
        // All XR expressions in the semantic stream produce exactly one result.
        Ok(unsafe { ffi::mlirOperationGetResult(op, 0) })
    }

    fn region_builder(&self) -> Builder<'_> {
        Builder {
            context: self.context,
            blocks: Vec::new(),
            filename: self.filename.clone(),
            source_files: self.source_files,
            state_selectors: self.state_selectors.clone(),
            locals: self.locals.clone(),
        }
    }

    fn enum_match(&self, expr: &ir::Expr) -> BuildResult<ffi::MlirValue> {
        let Some((subject, branches)) = expr.args.split_first() else {
            return Err(Diagnostic::new(expr.span, "missing enum scrutinee".into()));
        };
        let operand = self.expr(subject)?;
        let result = self.result_type(&expr.ty, expr.span)?;
        let attrs = self.strings(&[("value", "")]);
        let operation = self.emit("enum_match", expr.span, &[operand], &[result], &attrs)?;
        let mut cases = self.region_builder();
        cases.enter_region(operation, 0, expr.span);
        for (ordinal, branch) in branches.iter().enumerate() {
            let [value] = branch.args.as_slice() else {
                return Err(Diagnostic::new(
                    branch.span,
                    "missing enum branch value".into(),
                ));
            };
            let mut attrs = cases.strings(&[("name", &branch.value)]);
            attrs.push(cases.integer("ordinal", ordinal as i64));
            let arm = cases.emit("enum_case", branch.span, &[], &[], &attrs)?;
            cases.enter_region(arm, 0, branch.span);
            let result = cases.expr(value)?;
            cases.emit("enum_result", value.span, &[result], &[], &[])?;
            cases.close()?;
        }
        cases.close()?;
        Ok(unsafe { ffi::mlirOperationGetResult(operation, 0) })
    }

    fn consume(
        &self,
        op: &str,
        name: &str,
        expr: &ir::Expr,
        extra: &[(&str, &str)],
        span: Span,
    ) -> BuildResult<()> {
        let input = self.expr(expr)?;
        let mut attrs = self.strings(&[("name", name)]);
        attrs.extend(self.strings(extra));
        self.emit(op, span, &[input], &[], &attrs)?;
        Ok(())
    }

    fn callback(&mut self, op: &str, callback: &ir::Callback) -> BuildResult<()> {
        let parameters = serde_json::to_string(&callback.parameters)
            .map_err(|error| Diagnostic::new(callback.span, error.to_string()))?;
        let mut attrs = self.strings(&[("name", &callback.name), ("parameters", &parameters)]);
        if let Some(observation) = &callback.observation {
            attrs.extend(self.strings(&[("xr.observe", observation)]));
        }
        if callback.signal {
            attrs.extend(self.strings(&[("xr.signal", "true")]));
        }
        if callback.method {
            attrs.extend(self.strings(&[("xr.method", "true")]));
        }
        if callback.private {
            attrs.extend(self.strings(&[("xr.private", "true")]));
        }
        if callback.pure {
            attrs.extend(self.strings(&[("pure", "true")]));
        }
        if callback.composed_body {
            attrs.extend(self.strings(&[("composed_body", "true")]));
        }
        if op == "callback" {
            if let Some(target) = &callback.alias {
                attrs.extend(
                    self.strings(&[("alias_owner", &target.owner), ("alias_name", &target.name)]),
                );
            }
            if callback.has_handler && callback.alias.is_some() {
                attrs.extend(self.strings(&[("implementation", "true")]));
            }
        }
        self.open(op, callback.span, &attrs)?;
        self.locals.clear();
        self.statements(&callback.body)?;
        if let Some(result) = &callback.result {
            self.consume("return", "result", result, &[], result.span)?;
        }
        self.close()
    }

    fn statements(&mut self, statements: &[ir::Statement]) -> BuildResult<()> {
        for statement in statements {
            match statement {
                ir::Statement::Jump { jump, value, span } => {
                    use xrack_syntax::ast::Jump;
                    let name = match jump {
                        Jump::Return => "early_return",
                        Jump::Break => "loop_break",
                        Jump::Continue => "loop_continue",
                    };
                    self.emit(name, *span, &self.operands(value.as_slice())?, &[], &[])?;
                }
                ir::Statement::StoreLocal {
                    target_local,
                    value,
                    span,
                } => {
                    let target = self.locals.get(target_local).copied().ok_or_else(|| {
                        Diagnostic::new(*span, format!("unresolved local variable {target_local}"))
                    })?;
                    self.emit("store_local", *span, &[target, self.expr(value)?], &[], &[])?;
                }
                ir::Statement::Let {
                    mutable,
                    local,
                    source_name,
                    value,
                    span,
                } => {
                    let input = self.expr(value)?;
                    let ty = self.result_type(&value.ty, *span)?;
                    let attrs = self.strings(&[("name", local), ("xr.source_name", source_name)]);
                    let op = if *mutable { "variable" } else { "local" };
                    let operation = self.emit(op, *span, &[input], &[ty], &attrs)?;
                    self.locals.insert(local.clone(), unsafe {
                        ffi::mlirOperationGetResult(operation, 0)
                    });
                }
                ir::Statement::If {
                    condition,
                    then_body,
                    else_body,
                    span,
                } => {
                    let condition = self.expr(condition)?;
                    let branch = self.emit("if", *span, &[condition], &[], &[])?;
                    for (region, body) in [(0, then_body), (1, else_body)] {
                        self.enter_region(branch, region, *span);
                        self.statements(body)?;
                        self.close()?;
                    }
                }
                ir::Statement::For {
                    model,
                    item,
                    index,
                    body,
                    span,
                } => {
                    let model = self.expr(model)?;
                    let attrs =
                        self.strings(&[("item", item), ("index", index.as_deref().unwrap_or(""))]);
                    let loop_op = self.emit("for", *span, &[model], &[], &attrs)?;
                    self.enter_region(loop_op, 0, *span);
                    self.statements(body)?;
                    self.close()?;
                }
                ir::Statement::Assignment(s) => self.consume(
                    "assign",
                    &s.target.name,
                    &s.value,
                    &[("owner", &s.target.owner)],
                    s.span,
                )?,
                ir::Statement::Evaluate { evaluate } => {
                    let input = self.expr(evaluate)?;
                    self.emit("evaluate", evaluate.span, &[input], &[], &[])?;
                }
                ir::Statement::Emit { signal: call } | ir::Statement::Invoke(call) => {
                    let kind = if matches!(statement, ir::Statement::Emit { .. }) {
                        "emit"
                    } else {
                        "invoke"
                    };
                    let operands = self.operands(&call.args)?;
                    let attrs = self.strings(&[("owner", &call.owner), ("name", &call.name)]);
                    self.emit(kind, call.span, &operands, &[], &attrs)?;
                }
                ir::Statement::Log {
                    level,
                    message,
                    span,
                } => {
                    let level = self.expr(level)?;
                    let message = self.expr(message)?;
                    self.emit("log", *span, &[level, message], &[], &[])?;
                }
                ir::Statement::Navigate(navigation) => {
                    let mut operands = self.operands(navigation.page.as_slice())?;
                    if let Some(argument) = &navigation.argument {
                        operands.push(self.expr(argument)?);
                    }
                    let attrs = self
                        .strings(&[("owner", &navigation.owner), ("method", &navigation.method)]);
                    self.emit("navigate", navigation.span, &operands, &[], &attrs)?;
                }
                ir::Statement::Timer(timer) => {
                    let attrs =
                        self.strings(&[("owner", &timer.owner), ("command", &timer.command)]);
                    self.emit("timer_command", timer.span, &[], &[], &attrs)?;
                }
                ir::Statement::Media(media) => {
                    let operands = self.operands(media.position.as_slice())?;
                    let attrs = self.strings(&[("owner", &media.owner), ("method", &media.method)]);
                    self.emit("media_command", media.span, &operands, &[], &attrs)?;
                }
                ir::Statement::Popup(popup) => {
                    let attrs = self.strings(&[
                        ("owner", &popup.owner),
                        ("open", if popup.open { "true" } else { "false" }),
                    ]);
                    self.emit("popup_command", popup.span, &[], &[], &attrs)?;
                }
                ir::Statement::NativeDialogOpen(open) => {
                    let attrs = self.strings(&[("owner", &open.dialog)]);
                    self.emit("native_dialog_open", open.span, &[], &[], &attrs)?;
                }
                ir::Statement::WindowClose { window_close } => {
                    self.emit("window_close", *window_close, &[], &[], &[])?;
                }
                ir::Statement::WindowCommand(command) => {
                    let operands = self.operands(command.argument.as_slice())?;
                    let attrs = self.strings(&[("command", &command.window_command)]);
                    self.emit("window_command", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::CheckGroupCommand(command) => {
                    let state = self.expr(&command.state)?;
                    let attrs = self.strings(&[("owner", &command.check_group)]);
                    self.emit("check_group_command", command.span, &[state], &[], &attrs)?;
                }
                ir::Statement::SecondaryWindowCommand(command) => {
                    let attrs = self.strings(&[
                        ("owner", &command.secondary_window),
                        ("command", &command.command),
                    ]);
                    self.emit("secondary_window_command", command.span, &[], &[], &attrs)?;
                }
                ir::Statement::FocusCommand(command) => {
                    let attrs = self.strings(&[
                        ("target", &command.focus_owner),
                        ("action", &command.action),
                    ]);
                    self.emit("focus_command", command.span, &[], &[], &attrs)?;
                }
                ir::Statement::ButtonClick(command) => {
                    let mut attrs = self.strings(&[("owner", &command.button_owner)]);
                    if command.animated {
                        attrs.extend(self.strings(&[("animated", "true")]));
                    }
                    self.emit("button_click", command.span, &[], &[], &attrs)?;
                }
                ir::Statement::ButtonToggle {
                    toggle_button_owner,
                    span,
                } => {
                    let attrs = self.strings(&[("owner", toggle_button_owner)]);
                    self.emit("button_toggle", *span, &[], &[], &attrs)?;
                }
                ir::Statement::SwipeCancel { swipe_owner, span } => {
                    self.emit(
                        "swipe_cancel",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("owner", swipe_owner)]),
                    )?;
                }
                ir::Statement::TextCommand(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs =
                        self.strings(&[("owner", &command.owner), ("method", &command.method)]);
                    self.emit("text_command", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::TableSelectionCommand(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs = self.strings(&[
                        ("owner", &command.selection_owner),
                        ("method", &command.method),
                    ]);
                    self.emit(
                        "table_selection_command",
                        command.span,
                        &operands,
                        &[],
                        &attrs,
                    )?;
                }
                ir::Statement::TableSortCommand(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs = self
                        .strings(&[("owner", &command.sort_owner), ("method", &command.method)]);
                    self.emit("table_sort_command", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::TableHistoryCommand {
                    history_owner,
                    redo,
                    span,
                } => {
                    let method = if *redo { "redo" } else { "undo" };
                    let attrs = self.strings(&[("owner", history_owner), ("method", method)]);
                    self.emit("table_history_command", *span, &[], &[], &attrs)?;
                }
                ir::Statement::RestoreSplit(command) => {
                    let state = self.expr(&command.state)?;
                    let attrs = self.strings(&[("owner", &command.split_owner)]);
                    self.emit("split_restore", command.span, &[state], &[], &attrs)?;
                }
                ir::Statement::TreeCommand(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs = self
                        .strings(&[("owner", &command.tree_owner), ("method", &command.method)]);
                    self.emit("tree_command", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::SceneTouch(command) => {
                    let name = match command.input {
                        ir::SceneTouchInput::Named(_) => "scene_touch",
                        ir::SceneTouchInput::Hit(_) => "scene_hit_touch",
                    };
                    let operands = self.operands(command.input.operands())?;
                    let attrs = self.strings(&[("owner", &command.owner)]);
                    self.emit(name, command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::ScrollCommand(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs =
                        self.strings(&[("owner", &command.viewport), ("method", &command.method)]);
                    self.emit("scroll_command", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::PositionChild(command) => {
                    let operands = self.operands(&command.alignments)?;
                    let attrs = self.strings(&[
                        ("owner", &command.child_viewport),
                        ("target", &command.child),
                    ]);
                    self.emit("position_child", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::SourceSelection(command) => {
                    let operands = self.operands(&command.args)?;
                    let attrs = self
                        .strings(&[("owner", &command.source_view), ("method", &command.method)]);
                    self.emit("source_selection", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::CancelFlick {
                    flick_viewport,
                    span,
                } => {
                    self.emit(
                        "cancel_flick",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("owner", flick_viewport)]),
                    )?;
                }
                ir::Statement::ReturnToBounds {
                    bounds_viewport,
                    span,
                } => {
                    self.emit(
                        "return_to_bounds",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("owner", bounds_viewport)]),
                    )?;
                }
                ir::Statement::MoveColumn(command) => {
                    let operands = self.operands(&command.positions)?;
                    let attrs = self.strings(&[("owner", &command.table_owner)]);
                    self.emit("move_column", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::MoveRow(command) => {
                    let operands = self.operands(&command.positions)?;
                    let attrs = self.strings(&[("owner", &command.table_owner)]);
                    self.emit("move_row", command.span, &operands, &[], &attrs)?;
                }
                ir::Statement::ModelEdit {
                    method,
                    model,
                    arguments,
                    span,
                } => {
                    let mut operands = vec![self.expr(model)?];
                    operands.extend(self.operands(arguments)?);
                    let attrs = self.strings(&[("method", method)]);
                    self.emit("model_edit", *span, &operands, &[], &attrs)?;
                }
                ir::Statement::MoveNavigationItem {
                    owner,
                    positions,
                    span,
                } => {
                    let operands = self.operands(positions)?;
                    let attrs = self.strings(&[("owner", owner)]);
                    self.emit("move_navigation_item", *span, &operands, &[], &attrs)?;
                }
                ir::Statement::SetRowHeight(command) => {
                    let operands = self.operands(&command.arguments)?;
                    let attrs = self.strings(&[("owner", &command.row_height_owner)]);
                    self.emit("set_row_height", command.span, &operands, &[], &attrs)?;
                }
            }
        }
        Ok(())
    }

    fn component(
        &mut self,
        component: &Component,
        members: &[LoweredMember],
        filename: &str,
    ) -> BuildResult<()> {
        self.filename = component.filename.as_deref().unwrap_or(filename).into();
        self.state_selectors.clear();
        let exported = if component.exported { "true" } else { "false" };
        let mut attrs = self.strings(&[("sym_name", &component.name), ("exported", exported)]);
        // Keep declaration ownership separate from diagnostic locations.
        // Inlining may relocate the latter without changing the owner.
        if let Some(origin) = component
            .filename
            .as_deref()
            .filter(|file| *file != filename)
        {
            let key = ir::modules::module_key(filename.as_ref(), origin.as_ref());
            attrs.extend(self.strings(&[(crate::module::SOURCE_MODULE, &key)]));
        }
        if component.nonvisual {
            attrs.extend(self.strings(&[("xr.object", "true")]));
        }
        if component.global {
            attrs.extend(self.strings(&[("global", "true")]));
        }
        self.open("component", component.span, &attrs)?;
        let toggle_targets: BTreeSet<_> = members
            .iter()
            .filter_map(|member| match member {
                LoweredMember::Callback(callback)
                | LoweredMember::Handler(callback)
                | LoweredMember::InstanceHandler(callback) => Some(&callback.body),
                _ => None,
            })
            .flat_map(|body| ir::walk_statements(body))
            .filter_map(|statement| match statement {
                ir::Statement::ButtonToggle {
                    toggle_button_owner,
                    ..
                } => Some(toggle_button_owner.clone()),
                _ => None,
            })
            .collect();
        for member in members {
            match member {
                LoweredMember::Property(p) => {
                    let mut attributes = vec![("visibility", p.visibility.as_str())];
                    if let Some(mode) = p.mode.mlir_name() {
                        attributes.push(("mode", mode));
                    }
                    if p.alias {
                        attributes.push(("alias", "true"));
                    }
                    if p.composed_body {
                        attributes.push(("composed_body", "true"));
                    }
                    self.consume("property", &p.name, &p.init, &attributes, p.span)?;
                }
                LoweredMember::Callback(cb) | LoweredMember::InstanceHandler(cb) => {
                    self.callback("callback", cb)?
                }
                LoweredMember::ClipboardPaste(paste) => {
                    let attrs = self.strings(&[
                        ("target", &paste.target),
                        ("text_parameter", &paste.text_parameter),
                    ]);
                    self.open("clipboard_paste", paste.span, &attrs)?;
                    self.consume("return", "result", &paste.result, &[], paste.result.span)?;
                    self.close()?;
                }
                LoweredMember::BeginElement {
                    layout_target,
                    nonvisual,
                    kind,
                    delegate,
                    id,
                    key,
                    span,
                } => {
                    let mut attrs =
                        self.strings(&[("id", id.as_deref().unwrap_or_default()), ("key", key)]);
                    if let Some(target) = layout_target {
                        attrs.extend(self.strings(&[("layout_target", target)]));
                    }
                    let op = match kind {
                        LoweredElementKind::Component(symbol) => {
                            let target = unsafe {
                                ffi::mlirFlatSymbolRefAttrGet(self.context, string_ref(symbol))
                            };
                            attrs.push(self.attr("component", target));
                            if *nonvisual {
                                attrs.extend(self.strings(&[("xr.object", "true")]));
                            }
                            "instance"
                        }
                        LoweredElementKind::Builtin(kind) => {
                            let kind_id = kind.builtin_id().ok_or_else(|| {
                                Diagnostic::new(*span, format!("unknown built-in item {kind}"))
                            })?;
                            let kind_attr =
                                unsafe { ffi::xrackMlirItemKindAttrGet(self.context, kind_id) };
                            attrs.push(self.attr("kind", kind_attr));
                            if toggle_targets.contains(key) {
                                attrs.extend(self.strings(&[("toggle_storage", "true")]));
                            }
                            if let Some(delegate) = delegate {
                                attrs.extend(self.strings(&[("delegate", delegate)]));
                            }
                            "element"
                        }
                    };
                    self.open(op, *span, &attrs)?;
                }
                LoweredMember::Binding(b) => self.consume(
                    "bind",
                    &b.name,
                    &b.value,
                    if b.initial {
                        &[("initial", "true")]
                    } else {
                        &[]
                    },
                    b.span,
                )?,
                LoweredMember::RadioGroupRef { group, span } => {
                    self.emit(
                        "radio_group_ref",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("group", group)]),
                    )?;
                }
                LoweredMember::CheckGroupRef {
                    group,
                    property,
                    span,
                } => {
                    self.emit(
                        "check_group_ref",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("group", group), ("property", property)]),
                    )?;
                }
                LoweredMember::ActionRef { owner, span } => {
                    self.emit(
                        "action_ref",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("owner", owner)]),
                    )?;
                }
                LoweredMember::ActionGroupRef { membership, span } => {
                    self.emit(
                        "action_group_ref",
                        *span,
                        &[],
                        &[],
                        &self
                            .strings(&[("group", &membership.group), ("value", &membership.value)]),
                    )?;
                }
                LoweredMember::ScrollTarget { target, span } => {
                    self.emit(
                        "scroll_target",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("target", target)]),
                    )?;
                }
                LoweredMember::SplitFill { target, span } => {
                    self.emit(
                        "split_fill",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("target", target)]),
                    )?;
                }
                LoweredMember::InstanceLayout(b) => self.consume(
                    "layout_bind",
                    &b.name,
                    &b.value,
                    if b.initial {
                        &[("initial", "true")]
                    } else {
                        &[]
                    },
                    b.span,
                )?,
                LoweredMember::ControlLink(b) => {
                    self.consume("control_link", &b.name, &b.value, &[], b.span)?
                }
                LoweredMember::InstanceLink(b) => {
                    self.consume("instance_link", &b.name, &b.value, &[], b.span)?;
                }
                LoweredMember::RowLink(b) => {
                    self.consume("row_link", &b.name, &b.value, &[], b.span)?
                }
                LoweredMember::Animation(animation) => {
                    self.animation("animate", animation, Vec::new(), Vec::new())?;
                }
                LoweredMember::StateSelection(selection) => {
                    let inputs = selection
                        .cases
                        .iter()
                        .map(|(_, condition)| self.expr(condition))
                        .collect::<BuildResult<Vec<_>>>()?;
                    let mut attrs = self.strings(&[("owner", &selection.owner)]);
                    attrs.push(
                        self.string_array("names", selection.cases.iter().map(|(name, _)| name)),
                    );
                    let result = self.result_type(&Type::Int, selection.span)?;
                    let selector =
                        self.emit("state_select", selection.span, &inputs, &[result], &attrs)?;
                    self.state_selectors
                        .insert(selection.owner.clone(), unsafe {
                            ffi::mlirOperationGetResult(selector, 0)
                        });
                }
                LoweredMember::StateBinding(state) => {
                    let binding = &state.binding;
                    let value = self.expr(&binding.value)?;
                    let mut attrs = self.strings(&[("name", &binding.name)]);
                    attrs.push(self.integer("case_index", state.case));
                    let selector = self.state_selectors[&state.owner];
                    let operation = if state.instance_input {
                        "instance_state"
                    } else {
                        "state_set"
                    };
                    self.emit(operation, binding.span, &[selector, value], &[], &attrs)?;
                }
                LoweredMember::StateTiming(state) => {
                    let mut attrs = self.strings(&[("direction", &state.direction)]);
                    attrs.push(self.integer("case_index", state.case));
                    self.animation(
                        "state_timing",
                        &state.animation,
                        vec![self.state_selectors[&state.owner]],
                        attrs,
                    )?;
                }
                LoweredMember::AccessibleLabel { target, span } => {
                    self.emit(
                        "accessible_label",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("target", target)]),
                    )?;
                }
                LoweredMember::InitialFocus { target, span } => {
                    self.emit(
                        "focus_target",
                        *span,
                        &[],
                        &[],
                        &self.strings(&[("target", target)]),
                    )?;
                }
                LoweredMember::Condition(value) => {
                    self.consume("show_if", "visible", value, &[], value.span)?
                }
                LoweredMember::Repeat { model, item, index } => self.consume(
                    "repeat",
                    "model",
                    model,
                    &[
                        ("item", item),
                        ("index", index.as_deref().unwrap_or_default()),
                    ],
                    model.span,
                )?,
                LoweredMember::Handler(h) => self.callback("handler", h)?,
                LoweredMember::EndElement => self.close()?,
            }
        }
        self.close()
    }
}

/// Raw operations and the exact source bodies used to create them. Backend
/// reuse never relies on the most recent frontend request being lowered.
struct LoweredSnapshot {
    filename: String,
    raw: Module,
    components: crate::module::CheckedBodies,
    generations: usize,
}

#[derive(Default)]
pub struct LoweringCache {
    previous: Option<LoweredSnapshot>,
    reused: BTreeSet<String>,
}

impl LoweringCache {
    /// Discard last request's counters but keep its valid operation snapshot.
    pub fn reset_reuse(&mut self) {
        self.reused.clear();
    }

    pub fn reused(&self) -> &BTreeSet<String> {
        &self.reused
    }

    pub fn lower(
        &mut self,
        checked: &CheckedDocument<'_>,
        filename: &str,
    ) -> Result<Module, Vec<Diagnostic>> {
        // Bound the lifetime of strings and attributes interned in MLIR.
        let previous = self
            .previous
            .as_ref()
            .filter(|p| p.filename == filename && p.generations < 32);
        self.reused.clear();
        let (raw, reused) = build_module(checked, filename, previous)?;
        let generation = previous.map_or(1, |p| p.generations + 1);
        if previous.is_some_and(|p| p.components.len() == reused.len())
            && checked.components().len() == reused.len()
            && let Some(snapshot) = &mut self.previous
        {
            // Only component bodies are taken from this snapshot. Imports,
            // fonts, schemas and resource contents are still resolved anew.
            snapshot.generations = generation;
        } else {
            self.previous = Some(LoweredSnapshot {
                filename: filename.into(),
                raw: raw.copy_raw(),
                components: checked
                    .components()
                    .iter()
                    .map(|c| (c.syntax().name.clone(), c.clone()))
                    .collect::<BTreeMap<_, _>>()
                    .into(),
                generations: generation,
            });
        }
        self.reused = reused;
        raw.lowered.set(
            self.previous
                .as_ref()
                .map(|snapshot| snapshot.components.clone()),
        );
        Ok(raw)
    }
}

/// Build an in-memory XR module before native verification or optimization.
pub fn lower_module(doc: &Document, filename: &str) -> Result<Module, Vec<Diagnostic>> {
    let checked = FrontendSession::single_use().analyze(doc)?;
    lower_checked(&checked, filename)
}

/// Use an analysis that has already passed all frontend checks.
pub fn lower_checked(
    checked: &CheckedDocument<'_>,
    filename: &str,
) -> Result<Module, Vec<Diagnostic>> {
    build_module(checked, filename, None).map(|(module, _)| module)
}

fn build_module(
    checked: &CheckedDocument<'_>,
    filename: &str,
    previous: Option<&LoweredSnapshot>,
) -> Result<(Module, BTreeSet<String>), Vec<Diagnostic>> {
    let doc = checked.syntax();
    let mut module = previous.map_or_else(Module::empty, |p| p.raw.empty_sibling());
    let snapshots = previous
        .into_iter()
        .flat_map(|p| p.raw.operations())
        .filter(|op| op.kind() == crate::OperationKind::Component)
        .filter_map(|op| op.attribute("sym_name").map(|name| (name, op)))
        .collect::<BTreeMap<_, _>>();
    let (context, body) = module.builder_handles();
    let mut builder = Builder {
        context,
        blocks: vec![(body, Span::default())],
        filename: filename.into(),
        source_files: &doc.source_files,
        state_selectors: BTreeMap::new(),
        locals: BTreeMap::new(),
    };
    for font in &doc.fonts {
        let path: String = serde_json::from_str(&font.path).map_err(|error| {
            vec![Diagnostic::new(
                font.span,
                format!("invalid font import path: {error}"),
            )]
        })?;
        builder.filename = font.filename.as_deref().unwrap_or(filename).into();
        let attrs = builder.strings(&[("path", &path)]);
        builder
            .emit("font", font.span, &[], &[], &attrs)
            .map_err(|error| vec![error])?;
    }
    builder.filename = filename.into();
    for catalog in &doc.translations {
        let path: String = serde_json::from_str(&catalog.path).map_err(|error| {
            vec![Diagnostic::new(
                catalog.span,
                format!("invalid translation catalog path: {error}"),
            )]
        })?;
        let attrs = builder.strings(&[("path", &path)]);
        builder
            .emit("translation_catalog", catalog.span, &[], &[], &attrs)
            .map_err(|error| vec![error])?;
    }
    for record in &doc.records {
        let fields = record
            .fields
            .iter()
            .map(|field| xrack_syntax::ast::Parameter {
                name: field.name.clone(),
                ty: field.ty.clone(),
            })
            .collect::<Vec<_>>();
        let fields = serde_json::to_string(&fields)
            .map_err(|error| vec![Diagnostic::new(record.span, error.to_string())])?;
        let mut attrs = builder.strings(&[("sym_name", &record.name), ("fields", &fields)]);
        if let Some(original) = &record.declaration_name {
            attrs.extend(builder.strings(&[("xr.declaration_name", original)]));
        }
        if !record.variants.is_empty() {
            attrs.push(builder.string_array(
                "variants",
                record.variants.iter().map(|variant| &variant.name),
            ));
            let variants: Vec<_> = record
                .variants
                .iter()
                .map(|variant| xrack_syntax::ast::EnumVariantSchema {
                    name: variant.name.clone(),
                    shape: variant.shape,
                    fields: variant
                        .fields
                        .iter()
                        .map(|field| xrack_syntax::ast::Parameter {
                            name: field.name.clone(),
                            ty: field.ty.clone(),
                        })
                        .collect(),
                })
                .collect();
            let variants = serde_json::to_string(&variants)
                .map_err(|error| vec![Diagnostic::new(record.span, error.to_string())])?;
            attrs.extend(builder.strings(&[("variant_payloads", &variants)]));
        }
        builder
            .emit("record_decl", record.span, &[], &[], &attrs)
            .map_err(|error| vec![error])?;
    }
    let mut reused = BTreeSet::new();
    for component in checked.components() {
        let syntax = component.syntax();
        if let Some(operation) = snapshots.get(syntax.name.as_str())
            && previous
                .and_then(|p| p.components.get(&syntax.name))
                .is_some_and(|old| old.same_analysis(component))
        {
            module.append_component(*operation);
            reused.insert(syntax.name.clone());
        } else {
            builder
                .component(syntax, component.members(), filename)
                .map_err(|e| vec![e])?;
        }
    }
    Ok((module, reused))
}

/// Print the unoptimized native module for inspection.
pub fn lower(doc: &Document, filename: &str) -> Result<String, Vec<Diagnostic>> {
    lower_module(doc, filename).map(|module| module.to_mlir())
}
