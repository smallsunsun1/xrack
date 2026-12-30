use super::*;
use xrack_syntax::{item_schema::Capability, item_schema::methods::methods_for};

#[derive(Clone, Copy)]
struct ReceiverCall<'a> {
    call: &'a ast::Call,
    current: &'a str,
    owner: &'a str,
    method: &'a str,
}

impl<'a> Scope<'a> {
    pub(super) fn effect_call(&self, call: &ast::Call, current: &str) -> Result<ir::Statement> {
        if let Some(signal) = call.callee.strip_suffix(".emit")
            && let Some((receiver, name)) = signal.rsplit_once('.')
        {
            if receiver != "root" {
                return fail(call.span, "only the declaring component can emit a signal");
            }
            if !self.effects_allowed {
                return fail(call.span, "a pure function cannot emit a signal");
            }
            // An @children composition places the component root on a named element.
            // Resolve it in the emitter's lexical scope, just like a property read.
            let Some(source) = self.receiver(current, receiver) else {
                return fail(call.span, "missing signal owner");
            };
            let Some(decl) = self
                .callback_info(source, name)
                .filter(|cb| cb.signature.signal)
            else {
                return fail(call.span, format!("unknown signal `{signal}`"));
            };
            self.member_reference(call.span, signal, source, decl.signature.span, name);
            let params = &decl.signature.parameters;
            if params.len() != call.arguments.len() {
                return fail(
                    call.span,
                    format!(
                        "signal `{name}` expects {} arguments, found {}",
                        params.len(),
                        call.arguments.len()
                    ),
                );
            }
            let args = call
                .arguments
                .iter()
                .zip(params)
                .map(|(arg, param)| expression_as(arg, self, current, param.ty.clone()))
                .collect::<Result<_>>()?;
            return Ok(ir::Statement::Emit {
                signal: ir::CallbackCall {
                    owner: source.into(),
                    name: name.into(),
                    args,
                    span: call.span,
                },
            });
        }
        if let Some(evaluate) = self.dynamic_call(call, current)? {
            return Ok(ir::Statement::Evaluate { evaluate });
        }
        if let Some(function) = self.builtin_call(call)? {
            return match function.kind {
                FunctionKind::ModelEdit(edit) => self.model_edit(call, current, function, edit),
                FunctionKind::Physics(kind) if kind.writes() => Ok(ir::Statement::Evaluate {
                    evaluate: physics_call(call, self, current, function, kind)?,
                }),
                _ => self.log_call(call, current, function.kind),
            };
        }
        if let Some((receiver, method)) = call.callee.rsplit_once('.') {
            let owner = self.receiver(current, receiver).unwrap_or(receiver);
            // A method may be shadowed by an instance or a declared callback.
            // Only a recognized command can reject its arguments. Otherwise allow
            // normal call resolution to diagnose or invoke the member.
            let command = ReceiverCall {
                call,
                current,
                owner,
                method,
            };
            if let Some(statement) = self.selection_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.structure_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.viewport_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.input_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.window_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.playback_effect(command)? {
                return Ok(statement);
            }
            if let Some(statement) = self.navigation_effect(command)? {
                return Ok(statement);
            }
        }
        Ok(ir::Statement::Invoke(self.call(call, current)?.0))
    }

    fn selection_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if matches!(
            method,
            "select-source-index" | "select-source-cell" | "select-key" | "select-keys"
        ) && let Some(target) = self.owners.get(owner)
            && !target.instance
            && !target.callbacks.contains_key(method)
        {
            if !viewport_kind(&target.kind) || content_viewport(&target.kind) {
                return fail(call.span, format!("{method}() requires a virtual view"));
            }
            if matches!(method, "select-key" | "select-keys")
                && target.kind != "TreeView"
                && !keyed_row_view(&target.kind, target.members)
            {
                return fail(
                    call.span,
                    format!("{method}() requires a TreeView or a view with row-key-field"),
                );
            }
            let batch = method == "select-keys";
            let cell = method == "select-source-cell";
            if cell && !table_view(&target.kind) {
                return fail(call.span, "select-source-cell() requires a table");
            }
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "source selection is not allowed in a pure callback",
                );
            }
            self.require_static_viewport(owner, call.span)?;
            let arity = if cell { 2 } else { 1 };
            if call.arguments.len() != arity {
                return fail(call.span, format!("{method}() expects {arity} arguments"));
            }
            let args = call
                .arguments
                .iter()
                .map(|argument| {
                    expression_as(
                        argument,
                        self,
                        current,
                        if batch { Type::IntList } else { Type::Int },
                    )
                })
                .collect::<Result<Vec<_>>>()?;
            return Ok(Some(ir::Statement::SourceSelection(ir::SourceSelection {
                source_view: owner.into(),
                method: method.into(),
                args,
                span: call.span,
            })));
        }
        if matches!(
            method,
            "select-cell"
                | "set-current-cell"
                | "toggle-cell"
                | "select-row"
                | "toggle-row"
                | "select-column"
                | "select-range"
                | "select-all"
                | "clear-selection"
        ) && self.owners.get(owner).is_some_and(|target| {
            !target.instance
                && (table_view(&target.kind) && method != "toggle-row"
                    || row_selection_view(&target.kind)
                        && matches!(
                            method,
                            "select-row" | "toggle-row" | "select-all" | "clear-selection"
                        ))
                && !target.callbacks.contains_key(method)
        }) {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "selection commands are not allowed in a pure callback",
                );
            }
            self.require_static_viewport(owner, call.span)?;
            let arity = match method {
                "select-all" | "clear-selection" => 0,
                "select-cell" | "set-current-cell" | "toggle-cell" => 2,
                "select-range" => 4,
                _ => 1,
            };
            if call.arguments.len() != arity {
                return fail(call.span, format!("{method}() expects {arity} arguments"));
            }
            let args = call
                .arguments
                .iter()
                .map(|argument| expression_as(argument, self, current, Type::Int))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Some(ir::Statement::TableSelectionCommand(
                ir::TableSelectionCommand {
                    selection_owner: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                },
            )));
        }
        if matches!(method, "sort-by" | "clear-sort")
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && table_view(&target.kind)
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(call.span, "table sorting is not allowed in a pure callback");
            }
            self.require_static_viewport(owner, call.span)?;
            let types: &[Type] = if method == "sort-by" {
                &[Type::Int, Type::Bool]
            } else {
                &[]
            };
            if call.arguments.len() != types.len() {
                return fail(
                    call.span,
                    format!("{method}() expects {} arguments", types.len()),
                );
            }
            let args = call
                .arguments
                .iter()
                .zip(types)
                .map(|(argument, ty)| expression_as(argument, self, current, ty.clone()))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Some(ir::Statement::TableSortCommand(
                ir::TableSortCommand {
                    sort_owner: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                },
            )));
        }
        if matches!(method, "undo" | "redo")
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && table_view(&target.kind)
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "table history commands are not allowed in a pure callback",
                );
            }
            self.require_static_viewport(owner, call.span)?;
            if !call.arguments.is_empty() {
                return fail(call.span, format!("{method}() takes no arguments"));
            }
            return Ok(Some(ir::Statement::TableHistoryCommand {
                history_owner: owner.into(),
                redo: method == "redo",
                span: call.span,
            }));
        }

        Ok(None)
    }

    fn structure_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if method == "restore-state"
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && target.kind == "SplitView"
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "restoring split state is not allowed in a pure callback",
                );
            }
            self.require_static_viewport(owner, call.span)?;
            let [state] = call.arguments.as_slice() else {
                return fail(call.span, "restore-state() takes one string argument");
            };
            return Ok(Some(ir::Statement::RestoreSplit(ir::RestoreSplit {
                split_owner: owner.into(),
                state: expression_as(state, self, current, Type::String)?,
                span: call.span,
            })));
        }
        if matches!(
            method,
            "expand"
                | "collapse"
                | "toggle-expanded"
                | "expand-recursively"
                | "collapse-recursively"
                | "expand-to"
        ) && self.owners.get(owner).is_some_and(|target| {
            !target.instance && target.kind == "TreeView" && !target.callbacks.contains_key(method)
        }) {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "tree commands are not allowed in a pure callback",
                );
            }
            self.require_static_viewport(owner, call.span)?;
            let arity = match method {
                "expand-recursively" => 0..=2,
                "collapse-recursively" => 0..=1,
                _ => 1..=1,
            };
            if !arity.contains(&call.arguments.len()) {
                return fail(
                    call.span,
                    format!("incorrect number of arguments for tree command `{method}`"),
                );
            }
            let mut args = call
                .arguments
                .iter()
                .map(|argument| expression_as(argument, self, current, Type::Int))
                .collect::<Result<Vec<_>>>()?;
            let operands = if method == "expand-recursively" { 2 } else { 1 };
            args.resize_with(operands, || ir::Expr::literal(Type::Int, "-1", call.span));
            return Ok(Some(ir::Statement::TreeCommand(ir::TreeCommand {
                tree_owner: owner.into(),
                method: method.into(),
                args,
                span: call.span,
            })));
        }
        if method == "set-check-state"
            && let Some(group) = self
                .owners
                .get(owner)
                .filter(|group| group.kind == "ButtonGroup")
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "group commands are not allowed in a pure callback",
                );
            }
            if !crate::builtin_schema::ItemContext::group(non_exclusive_group(group.members))
                .permits_receiver(ItemKind::ButtonGroup, method)
            {
                return fail(
                    call.span,
                    "set-check-state() requires a non-exclusive ButtonGroup",
                );
            }
            let [value] = call.arguments.as_slice() else {
                return fail(call.span, "set-check-state() takes one CheckState argument");
            };
            return Ok(Some(ir::Statement::CheckGroupCommand(
                ir::CheckGroupCommand {
                    check_group: owner.into(),
                    state: expression_as(value, self, current, Type::CheckState)?,
                    span: call.span,
                },
            )));
        }
        if method == builtins::MOVE_NAVIGATION_ITEM.name
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && builtins::navigation_move_event(&target.kind).is_some()
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(call.span, "move-item() is not allowed in a pure callback");
            }
            let [from, to] = call.arguments.as_slice() else {
                return fail(call.span, "move-item() takes two int arguments");
            };
            self.require_static_viewport(owner, call.span)?;
            self.require_writable_navigation_model(owner, call.span, "move-item()")?;
            return Ok(Some(ir::Statement::MoveNavigationItem {
                owner: owner.into(),
                positions: [
                    expression_as(from, self, current, Type::Int)?,
                    expression_as(to, self, current, Type::Int)?,
                ],
                span: call.span,
            }));
        }
        if matches!(method, "move-column" | "move-row" | "set-row-height")
            && let Some(target) = self.owners.get(owner)
            && !target.instance
            && table_view(&target.kind)
            && !target.callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{method}() is not allowed in a pure callback"),
                );
            }
            let [first, second] = call.arguments.as_slice() else {
                return fail(call.span, format!("{method}() takes two arguments"));
            };
            self.require_static_viewport(owner, call.span)?;
            let setting_height = method == "set-row-height";
            let values = [
                expression_as(first, self, current, Type::Int)?,
                expression_as(
                    second,
                    self,
                    current,
                    if setting_height {
                        Type::Length
                    } else {
                        Type::Int
                    },
                )?,
            ];
            if setting_height {
                return Ok(Some(ir::Statement::SetRowHeight(ir::SetRowHeight {
                    row_height_owner: owner.into(),
                    arguments: values,
                    span: call.span,
                })));
            }
            let move_item = ir::MoveTableItem {
                table_owner: owner.into(),
                positions: values,
                span: call.span,
            };
            return Ok(Some(if method == "move-row" {
                ir::Statement::MoveRow(move_item)
            } else {
                ir::Statement::MoveColumn(move_item)
            }));
        }

        Ok(None)
    }

    fn viewport_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if matches!(method, "cancel-flick" | "return-to-bounds")
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && target.kind == "Flickable"
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{method}() is not allowed in a pure callback"),
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, format!("{method}() takes no arguments"));
            }
            self.require_static_viewport(owner, call.span)?;
            return Ok(Some(if method == "cancel-flick" {
                ir::Statement::CancelFlick {
                    flick_viewport: owner.into(),
                    span: call.span,
                }
            } else {
                ir::Statement::ReturnToBounds {
                    bounds_viewport: owner.into(),
                    span: call.span,
                }
            }));
        }
        if let Some(signature) = [
            &builtins::SCENE_TOUCH_METHOD,
            &builtins::SCENE_HIT_TOUCH_METHOD,
        ]
        .into_iter()
        .find(|signature| method == signature.name)
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && target.kind == "SceneView3D"
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{method}() is not allowed in a pure callback"),
                );
            }
            self.require_static_viewport(owner, call.span)?;
            let input = match (
                method == builtins::SCENE_HIT_TOUCH_METHOD.name,
                call.arguments.as_slice(),
            ) {
                (true, [hit, id, pressed]) => ir::SceneTouchInput::Hit([
                    expression_as(hit, self, current, Type::Hit3D)?,
                    expression_as(id, self, current, Type::Int)?,
                    expression_as(pressed, self, current, Type::Bool)?,
                ]),
                (false, [source, position, id, pressed]) => ir::SceneTouchInput::Named([
                    expression_as(source, self, current, Type::String)?,
                    expression_as(position, self, current, Type::Point2D)?,
                    expression_as(id, self, current, Type::Int)?,
                    expression_as(pressed, self, current, Type::Bool)?,
                ]),
                _ => return fail(call.span, format!("expected {}", signature.signature())),
            };
            return Ok(Some(ir::Statement::SceneTouch(ir::SceneTouch {
                owner: owner.into(),
                input,
                span: call.span,
            })));
        }
        if method == builtins::POSITION_CHILD_METHOD.name
            && let Some(view) = self.owners.get(owner)
            && !view.instance
            && content_viewport(&view.kind)
            && !view.callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "scroll commands are not allowed in a pure callback",
                );
            }
            let [target, horizontal, vertical] = call.arguments.as_slice() else {
                return fail(call.span, "position-view-at-child() takes 3 arguments");
            };
            let ExprKind::Reference(name) = &target.kind else {
                return fail(
                    target.span,
                    "position-view-at-child() requires a named descendant",
                );
            };
            let Some(child) = self
                .receiver(current, name)
                .filter(|child| *child != owner && self.owners.contains_key(*child))
            else {
                return fail(
                    target.span,
                    "position-view-at-child() requires a named descendant",
                );
            };
            self.require_static_viewport(child, target.span)?;
            let mut parent = child;
            while parent != owner {
                let element = &self.owners[parent];
                if !visual_state_target(&element.kind)
                    || !control_part_parents(&element.kind).is_empty()
                    || matches!(
                        element.kind.as_str(),
                        "PopupWindow" | "Dialog" | "Drawer" | "Menu" | "Tooltip" | "Shortcut"
                    )
                {
                    return fail(
                        target.span,
                        "position-view-at-child() requires a descendant in the viewport content",
                    );
                }
                let Some(ancestor) = element.parent.as_deref() else {
                    return fail(
                        target.span,
                        "position-view-at-child() requires a descendant in the viewport content",
                    );
                };
                parent = ancestor;
            }
            if name != "self" {
                self.reference(target.span, name, 0, self.owners[child].span, name);
            }
            return Ok(Some(ir::Statement::PositionChild(ir::PositionChild {
                child_viewport: owner.into(),
                child: child.into(),
                alignments: [
                    expression_as(horizontal, self, current, Type::ScrollAlignment)?,
                    expression_as(vertical, self, current, Type::ScrollAlignment)?,
                ],
                span: call.span,
            })));
        }
        if let Some(target) = self.owners.get(owner)
            && !target.instance
            && !target.callbacks.contains_key(method)
            && methods_for(&target.kind, &[Capability::ScrollBar])
                .iter()
                .any(|entry| entry.name == method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "scroll commands are not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, format!("{method}() takes no arguments"));
            }
            self.require_static_viewport(owner, call.span)?;
            return Ok(Some(ir::Statement::ScrollCommand(ir::ScrollCommand {
                viewport: owner.into(),
                method: method.into(),
                args: Vec::new(),
                span: call.span,
            })));
        }
        if matches!(
            method,
            "scroll-to"
                | "scroll-by"
                | "position-view-at-index"
                | "position-view-at-source-index"
                | "position-view-at-key"
                | "position-view-at-row"
                | "position-view-at-column"
                | "position-view-at-cell"
                | "position-view-at-source-cell"
        ) && let Some(target) = self.owners.get(owner)
            && !target.instance
            && viewport_kind(&target.kind)
            && !target.callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "scroll commands are not allowed in a pure callback",
                );
            }
            if method == "position-view-at-key" && !keyed_row_view(&target.kind, target.members) {
                return fail(call.span, "position-view-at-key() requires row-key-field");
            }
            let cell = matches!(
                method,
                "position-view-at-cell" | "position-view-at-source-cell"
            );
            let arity = if cell { 4 } else { 2 };
            if call.arguments.len() != arity {
                return fail(call.span, format!("{method}() takes {arity} arguments"));
            }
            if matches!(
                method,
                "position-view-at-index" | "position-view-at-source-index"
            ) && content_viewport(&target.kind)
            {
                return fail(
                    call.span,
                    format!("{method}() requires a list, grid, tree, or table"),
                );
            }
            if matches!(
                method,
                "position-view-at-row"
                    | "position-view-at-column"
                    | "position-view-at-cell"
                    | "position-view-at-source-cell"
            ) && !matches!(target.kind.as_str(), "TableView" | "StandardTableView")
            {
                return fail(call.span, format!("{method}() requires a table"));
            }
            self.require_static_viewport(owner, call.span)?;
            let types: &[Type] = if matches!(method, "scroll-to" | "scroll-by") {
                &[Type::Length, Type::Length]
            } else if cell {
                &[
                    Type::Int,
                    Type::Int,
                    Type::ScrollAlignment,
                    Type::ScrollAlignment,
                ]
            } else {
                &[Type::Int, Type::ScrollAlignment]
            };
            let args = call
                .arguments
                .iter()
                .zip(types)
                .map(|(arg, ty)| expression_as(arg, self, current, ty.clone()))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Some(ir::Statement::ScrollCommand(ir::ScrollCommand {
                viewport: owner.into(),
                method: method.into(),
                args,
                span: call.span,
            })));
        }

        Ok(None)
    }

    fn input_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if let Some(target) = self.owners.get(owner)
            && !target.instance
            && !target.callbacks.contains_key(method)
            && (methods_for(
                &target.kind,
                &[Capability::TextEditing, Capability::SelectableText],
            )
            .iter()
            .any(|editor_method| editor_method.name == method)
                || methods_for(&target.kind, &[Capability::RichTextEditing])
                    .iter()
                    .any(|m| m.name == method)
                || table_view(&target.kind) && matches!(method, "edit-cell" | "cancel-edit"))
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "text commands are not allowed in a pure callback",
                );
            }
            if methods_for(&target.kind, &[Capability::RichTextEditing])
                .iter()
                .any(|m| m.name == method)
                && !named_binding(target.members, "styled-content").is_some_and(|b| b.two_way)
            {
                return fail(
                    call.span,
                    format!("{method}() requires a two-way styled-content binding"),
                );
            }
            let types: &[Type] = match method {
                "insert-formatted-text" => &[Type::StyledText],
                "set-text-color" | "set-text-background" => &[Type::Color],
                "set-font-size" | "set-paragraph-space-before" | "set-paragraph-space-after" => {
                    &[Type::Length]
                }
                "set-font-family" | "set-link" => &[Type::String],
                "set-paragraph-alignment" => &[Type::TextHorizontalAlignment],
                "set-cell-vertical-alignment" => &[Type::TextVerticalAlignment],
                "set-paragraph-direction" => &[Type::LayoutDirection],
                "set-paragraph-margin-left"
                | "set-paragraph-margin-right"
                | "set-first-line-indent"
                | "set-paragraph-line-height" => &[Type::Length],
                "set-paragraph-line-height-factor" => &[Type::Float],
                "set-quote-depth" => &[Type::Int],
                "set-paragraph-background" => &[Type::Color],
                "set-table-width"
                | "set-column-width"
                | "set-cell-padding"
                | "set-cell-spacing"
                | "set-table-border-width" => &[Type::Length],
                "set-table-width-percent" | "set-column-width-percent" => &[Type::Float],
                "set-table-border-color" => &[Type::Color],
                "set-font-weight" => &[Type::Int],
                "set-letter-spacing" | "set-word-spacing" => &[Type::Length],
                "set-font-features" | "set-font-variations" => &[Type::String],
                "set-heading-level" | "set-numbered-list" => &[Type::Int],
                "set-selection-offsets" | "edit-cell" | "remove-text" => &[Type::Int, Type::Int],
                "replace-text" => &[Type::Int, Type::Int, Type::String],
                "insert-text" => &[Type::Int, Type::String],
                "append-text" => &[Type::String],
                _ => &[],
            };
            let arity = types.len();
            if call.arguments.len() != arity {
                return fail(call.span, format!("{method}() expects {arity} arguments"));
            }
            let mut current_target = Some(owner);
            while let Some(key) = current_target {
                let element = &self.owners[key];
                if element.repeated {
                    return fail(
                        call.span,
                        "text commands require a statically addressed editor",
                    );
                }
                current_target = element.parent.as_deref();
            }
            let args = call
                .arguments
                .iter()
                .zip(types)
                .map(|(arg, ty)| expression_as(arg, self, current, ty.clone()))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Some(ir::Statement::TextCommand(ir::TextCommand {
                owner: owner.into(),
                method: method.into(),
                args,
                span: call.span,
            })));
        }
        if method == "cancel"
            && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && target.kind == "SwipeGestureHandler"
                    && !target.callbacks.contains_key(method)
            })
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "swipe cancellation is not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, "cancel() takes no arguments");
            }
            let mut ancestor = Some(owner);
            while let Some(key) = ancestor {
                let element = &self.owners[key];
                if element.repeated {
                    return fail(
                        call.span,
                        "cancel() requires a statically addressed swipe handler",
                    );
                }
                ancestor = element.parent.as_deref();
            }
            return Ok(Some(ir::Statement::SwipeCancel {
                swipe_owner: owner.into(),
                span: call.span,
            }));
        }
        if matches!(method, "click" | "animate-click" | "toggle")
            && let Some(target) = self.owners.get(owner)
            && !target.instance
            && builtins::push_button(&target.kind)
            && !target.callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "button activation is not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, format!("{method}() takes no arguments"));
            }
            if method == "toggle" {
                self.require_control_row_scope(current, owner, call.span)?;
                return Ok(Some(ir::Statement::ButtonToggle {
                    toggle_button_owner: owner.into(),
                    span: call.span,
                }));
            }
            let context = crate::builtin_schema::ItemContext {
                repeated: self.containing_repeat(owner).is_some(),
                ..Default::default()
            };
            if !context.permits_receiver(
                ItemKind::from_name(&target.kind).unwrap_or(ItemKind::Other("")),
                method,
            ) {
                return fail(
                    call.span,
                    format!("{method}() requires a statically addressed button"),
                );
            }
            return Ok(Some(ir::Statement::ButtonClick(ir::ButtonClick {
                button_owner: owner.into(),
                animated: method == "animate-click",
                span: call.span,
            })));
        }
        if matches!(
            method,
            "focus" | "clear-focus" | "open-popup" | "close-popup"
        ) && let Some(target) = self.owners.get(owner)
            && !target.instance
            && focus_target_kind(&target.kind)
            && (matches!(method, "focus" | "clear-focus") || target.kind == "ComboBox")
            && !target.callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "focus commands are not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, format!("{method}() takes no arguments"));
            }
            let context = crate::builtin_schema::ItemContext {
                repeated: self.containing_repeat(owner).is_some(),
                ..Default::default()
            };
            if !context.permits_receiver(
                ItemKind::from_name(&target.kind).unwrap_or(ItemKind::Other("")),
                method,
            ) {
                return fail(
                    call.span,
                    "focus commands require a statically addressed element",
                );
            }
            return Ok(Some(ir::Statement::FocusCommand(ir::FocusCommand {
                focus_owner: owner.into(),
                action: if method == "clear-focus" {
                    "clear"
                } else {
                    method
                }
                .into(),
                span: call.span,
            })));
        }

        Ok(None)
    }

    fn window_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if matches!(method, "show" | "hide" | "close")
            && self
                .owners
                .get(owner)
                .is_some_and(|target| target.kind == "SecondaryWindow")
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "secondary window commands are not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(
                    call.span,
                    format!("SecondaryWindow.{method}() takes no arguments"),
                );
            }
            return Ok(Some(ir::Statement::SecondaryWindowCommand(
                ir::SecondaryWindowCommand {
                    secondary_window: owner.into(),
                    command: method.into(),
                    span: call.span,
                },
            )));
        }
        if owner == "root"
            && method == "close"
            && is_window(&self.owners["root"].kind)
            && !self.owners["root"].callbacks.contains_key("close")
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "Window.close() is not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(call.span, "Window.close() takes no arguments");
            }
            return Ok(Some(ir::Statement::WindowClose {
                window_close: call.span,
            }));
        }
        if owner == "root"
            && methods_for(&self.owners["root"].kind, &[Capability::Window])
                .iter()
                .any(|command| command.name == method)
            && !self.owners["root"].callbacks.contains_key(method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "window commands are not allowed in a pure callback",
                );
            }
            let argument = match (method, call.arguments.as_slice()) {
                ("set-full-screen", [enabled]) => {
                    Some(expression_as(enabled, self, current, Type::Bool)?)
                }
                ("set-full-screen", _) => {
                    return fail(call.span, "set-full-screen() takes one bool argument");
                }
                (_, []) => None,
                _ => return fail(call.span, format!("{method}() takes no arguments")),
            };
            return Ok(Some(ir::Statement::WindowCommand(ir::WindowCommand {
                window_command: method.into(),
                argument,
                span: call.span,
            })));
        }
        if method == "open"
            && let Some(target) = self
                .owners
                .get(owner)
                .filter(|target| native_dialog(&target.kind))
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{}.open() is not allowed in a pure callback", target.kind),
                );
            }
            if !call.arguments.is_empty() {
                return fail(
                    call.span,
                    format!("{}.open() takes no arguments", target.kind),
                );
            }
            return Ok(Some(ir::Statement::NativeDialogOpen(
                ir::NativeDialogOpen {
                    dialog: owner.into(),
                    span: call.span,
                },
            )));
        }
        if self
            .owners
            .get(owner)
            .is_some_and(|target| target.kind == "PopupWindow")
            && matches!(method, "show" | "close")
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "popup commands are not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(
                    call.span,
                    format!("popup command `{method}` takes no arguments"),
                );
            }
            return Ok(Some(ir::Statement::Popup(ir::PopupEffect {
                owner: owner.into(),
                open: method == "show",
                span: call.span,
            })));
        }

        Ok(None)
    }

    fn playback_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if let Some(target) = self.owners.get(owner)
            && methods_for(&target.kind, &[Capability::Media, Capability::Sound])
                .iter()
                .any(|command| command.name == method)
        {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{} commands require an impure callback", target.kind),
                );
            }
            let position = match (method, call.arguments.as_slice()) {
                ("seek", [position]) => Some(expression_as(position, self, current, Type::Float)?),
                ("seek", _) => return fail(call.span, "seek() takes one position in seconds"),
                (_, []) => None,
                _ => return fail(call.span, format!("{method}() takes no arguments")),
            };
            return Ok(Some(ir::Statement::Media(ir::MediaEffect {
                owner: owner.into(),
                method: method.into(),
                position,
                span: call.span,
            })));
        }
        if self.owners.get(owner).is_some_and(|target| {
            methods_for(&target.kind, &[Capability::Clock])
                .iter()
                .any(|command| command.name == method)
        }) {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "timer commands are not allowed in a pure callback",
                );
            }
            if !call.arguments.is_empty() {
                return fail(
                    call.span,
                    format!("timer command `{method}` takes no arguments"),
                );
            }
            return Ok(Some(ir::Statement::Timer(ir::TimerEffect {
                owner: owner.into(),
                command: method.into(),
                span: call.span,
            })));
        }

        Ok(None)
    }

    fn navigation_effect(&self, command: ReceiverCall<'_>) -> Result<Option<ir::Statement>> {
        let ReceiverCall {
            call,
            current,
            owner,
            method,
        } = command;
        if let Some(command) = self.owners.get(owner).and_then(|target| {
            let kind = ItemKind::from_name(&target.kind)?;
            if kind != ItemKind::StackView {
                return None;
            }
            kind.declaration()
                .methods
                .iter()
                .find(|command| command.name == method)
        }) {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    "stack navigation is not allowed in a pure callback",
                );
            }
            let maximum = command.parameters.len();
            if !(maximum.min(1)..=maximum).contains(&call.arguments.len()) {
                let expected = if maximum == 2 {
                    "1 or 2".into()
                } else {
                    maximum.to_string()
                };
                return fail(
                    call.span,
                    format!("stack navigation `{method}` expects {expected} arguments"),
                );
            }
            let path = matches!(method, "push-pages" | "reset-to");
            let page = call
                .arguments
                .first()
                .map(|page| {
                    expression_as(
                        page,
                        self,
                        current,
                        if path { Type::StringList } else { Type::String },
                    )
                })
                .transpose()?;
            let argument = call
                .arguments
                .get(1)
                .map(|value| {
                    expression_as(
                        value,
                        self,
                        current,
                        if path { Type::StringList } else { Type::String },
                    )
                })
                .transpose()?
                .map(Box::new);
            if let Some(page) = &page {
                if path {
                    self.check_stack_path(owner, page, argument.as_deref())?;
                } else {
                    self.check_stack_route(owner, page)?;
                }
            }
            return Ok(Some(ir::Statement::Navigate(ir::Navigation {
                owner: owner.into(),
                method: method.into(),
                page,
                argument,
                span: call.span,
            })));
        }

        Ok(None)
    }
}
