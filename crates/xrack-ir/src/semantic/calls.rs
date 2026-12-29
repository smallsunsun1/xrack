use super::*;
use xrack_syntax::{item_schema::Capability, item_schema::methods::methods_for};

impl<'a> Scope<'a> {
    pub(super) fn call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<(ir::CallbackCall, Option<Type>)> {
        let span = call.span;
        let reference = &call.callee;
        if !reference.contains('.') && self.parameters.contains_key(reference) {
            return fail(span, format!("parameter `{reference}` cannot be called"));
        }
        let (owner, name) =
            self.member_owner(current, reference, "callback", span, |scope, name| {
                scope.callbacks.contains_key(name) || scope.properties.contains_key(name)
            })?;
        let callback = self
            .callback_info(owner, name)
            .map(|info| &info.signature)
            .or_else(|| self.owners[owner].callbacks.get(name).copied())
            .ok_or_else(|| Diagnostic {
                span,
                message: format!("unknown callback `{reference}`"),
            })?;
        if callback.private && self.is_external_access(current, owner) {
            return fail(span, format!("function `{reference}` is private"));
        }
        if let Some(declaration) = self.owners[owner].callbacks.get(name) {
            self.member_reference(span, reference, owner, declaration.span, name);
        }
        if callback.signal {
            return fail(
                span,
                format!("use root.{name}.emit(...) inside the declaring component"),
            );
        }
        if !callback.pure && !self.effects_allowed {
            return fail(
                span,
                format!("impure callback `{reference}` cannot be called in a pure context"),
            );
        }
        if call.arguments.len() != callback.parameters.len() {
            return fail(
                span,
                format!(
                    "callback `{reference}` expects {} arguments, found {}",
                    callback.parameters.len(),
                    call.arguments.len()
                ),
            );
        }
        let args = call
            .arguments
            .iter()
            .zip(&callback.parameters)
            .map(|(value, param)| expression_as(value, self, current, param.ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok((
            ir::CallbackCall {
                owner: owner.into(),
                name: name.into(),
                args,
                span,
            },
            callback.return_type.clone(),
        ))
    }

    pub(super) fn check_stack_route(&self, owner: &str, page: &ir::Expr) -> Result<()> {
        if page.op == "literal"
            && let Ok(route) = serde_json::from_str::<String>(&page.value)
            && !self.owners.get(owner).is_some_and(|view| {
                // A placed page keeps its declared route despite its unique owner key.
                view.members.iter().any(|member| {
                    matches!(member, Member::Element(page) if page.ty == "StackPage"
                        && page.id.as_deref() == Some(route.as_str()))
                })
            })
        {
            return fail(
                page.span,
                format!("unknown StackPage route `{route}` for `{owner}`"),
            );
        }
        Ok(())
    }

    pub(super) fn check_stack_path(
        &self,
        owner: &str,
        path: &ir::Expr,
        values: Option<&ir::Expr>,
    ) -> Result<()> {
        if path.op != "array" {
            return Ok(());
        }
        if path.args.is_empty() {
            return fail(path.span, "StackView path requires at least one route");
        }
        if let Some(values) = values
            && values.op == "array"
            && values.args.len() != path.args.len()
        {
            return fail(values.span, "StackView requires one argument per route");
        }
        let mut entries = BTreeSet::new();
        for (index, page) in path.args.iter().enumerate() {
            self.check_stack_route(owner, page)?;
            // Dynamic argument lists are checked atomically by StackState.
            let argument = match values {
                None => String::new(),
                Some(values) if values.op == "array" && values.args[index].op == "literal" => {
                    serde_json::from_str::<String>(&values.args[index].value).unwrap_or_default()
                }
                Some(_) => continue,
            };
            if page.op == "literal"
                && let Ok(route) = serde_json::from_str::<String>(&page.value)
                && !entries.insert((route.clone(), argument))
            {
                return fail(
                    page.span,
                    format!("duplicate StackPage route `{route}` with the same argument"),
                );
            }
        }
        Ok(())
    }

    pub(super) fn split_resizing(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((id, name @ "resizing")) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        if !self
            .owners
            .get(owner)
            .is_some_and(|element| !element.instance && element.kind == "SplitView")
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "split_resizing".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Bool,
            args: vec![],
            span,
        }))
    }

    pub(super) fn split_state_read(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, "save-state")) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if !self.owners.get(owner).is_some_and(|target| {
            !target.instance
                && target.kind == "SplitView"
                && !target.callbacks.contains_key("save-state")
        }) {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if !call.arguments.is_empty() {
            return fail(call.span, "save-state() takes no arguments");
        }
        Ok(Some(ir::Expr {
            op: "split_state_read".into(),
            owner: Some(owner.into()),
            value: String::new(),
            ty: Type::String,
            args: Vec::new(),
            span: call.span,
        }))
    }

    pub(super) fn tree_query(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if !matches!(
            method,
            "is-expanded" | "depth" | "row-for-key" | "is-row-selected" | "is-key-selected"
        ) || !self.owners.get(owner).is_some_and(|target| {
            !target.instance && target.kind == "TreeView" && !target.callbacks.contains_key(method)
        }) {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != 1 {
            let argument = if method == "is-row-selected" {
                "row"
            } else {
                "key"
            };
            return fail(
                call.span,
                format!("{method}() takes one {argument} argument"),
            );
        }
        let key = expression_as(&call.arguments[0], self, current, Type::Int)?;
        Ok(Some(ir::Expr {
            op: "tree_query".into(),
            owner: Some(owner.into()),
            value: method.into(),
            ty: if matches!(
                method,
                "is-expanded" | "is-row-selected" | "is-key-selected"
            ) {
                Type::Bool
            } else {
                Type::Int
            },
            args: vec![key],
            span: call.span,
        }))
    }

    pub(super) fn view_index_query(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if method == "column-index-for-field"
            && let Some(target) = self.owners.get(owner)
            && !target.instance
            && target.kind == "StandardTableView"
            && !target.callbacks.contains_key(method)
        {
            self.require_static_viewport(owner, call.span)?;
            let [field] = call.arguments.as_slice() else {
                return fail(call.span, "column-index-for-field() takes one field path");
            };
            let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &field.kind
            else {
                return fail(
                    field.span,
                    "column-index-for-field() requires a constant string field path",
                );
            };
            let name = serde_json::from_str::<String>(value).map_err(|error| Diagnostic {
                span: field.span,
                message: error.to_string(),
            })?;
            let mut fields = Vec::new();
            if named_binding(target.members, "columns-model").is_some() {
                let model = named_binding(target.members, "model").ok_or_else(|| Diagnostic {
                    span: field.span,
                    message: "column-index-for-field() requires a table model".into(),
                })?;
                let caller = self.for_caller(owner, "model");
                if let Type::RecordList(row) =
                    expression(&model.value, caller.as_ref().unwrap_or(self), owner)?.ty
                {
                    collect_table_column_fields(&self.records, &row, "", &mut fields);
                }
            } else {
                for member in target.members {
                    if let Member::Element(column) = member
                        && column.ty == "TableColumn"
                        && let Some(binding) = named_binding(&column.members, "field")
                        && let ExprKind::Literal {
                            value,
                            ty: Type::String,
                        } = &binding.value.kind
                        && let Ok(path) = serde_json::from_str::<String>(value)
                    {
                        fields.push(path);
                    }
                }
            }
            let index = fields
                .iter()
                .position(|field| *field == name)
                .map_or(-1, |index| index as i64);
            return Ok(Some(ir::Expr::literal(
                Type::Int,
                index.to_string(),
                call.span,
            )));
        }
        let membership = method == "is-row-selected";
        let business_key = method == "view-index-for-key";
        if !matches!(
            method,
            "view-index-for-source"
                | "source-index-for-view"
                | "view-index-for-key"
                | "is-row-selected"
        ) || !self.owners.get(owner).is_some_and(|target| {
            !target.instance
                && !target.callbacks.contains_key(method)
                && viewport_kind(&target.kind)
                && !content_viewport(&target.kind)
                && (!membership || selection_list(&target.kind))
        }) {
            return Ok(None);
        }
        if business_key && !keyed_row_view(&self.owners[owner].kind, self.owners[owner].members) {
            return fail(call.span, "view-index-for-key() requires row-key-field");
        }
        self.require_static_viewport(owner, call.span)?;
        let [index] = call.arguments.as_slice() else {
            return fail(call.span, format!("{method}() takes one index argument"));
        };
        Ok(Some(ir::Expr {
            op: if membership {
                "list_row_selected"
            } else {
                "view_index"
            }
            .into(),
            owner: Some(owner.into()),
            value: method.into(),
            ty: if membership { Type::Bool } else { Type::Int },
            args: vec![expression_as(index, self, current, Type::Int)?],
            span: call.span,
        }))
    }

    pub(super) fn game_action_call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let Some(target) = self.owners.get(owner) else {
            return Ok(None);
        };
        if target.callbacks.contains_key(name) {
            return Ok(None);
        }
        let Some(method) = methods_for(&target.kind, &[Capability::GameActions])
            .iter()
            .find(|method| method.name == name)
        else {
            return Ok(None);
        };
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != method.parameters.len() {
            return fail(call.span, format!("expected {}", method.signature()));
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, Type::String))
            .collect::<Result<Vec<_>>>()?;
        let output = if method.result == Some("bool") {
            Type::Bool
        } else {
            Type::Int
        };
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("game_action_read", output, args, call.span)
        }))
    }

    pub(super) fn text_query_call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let target = &self.owners[owner];
        if target.callbacks.contains_key(name) {
            return Ok(None);
        }
        let Some(method) = ItemKind::from_name(&target.kind)
            .and_then(|kind| xrack_syntax::text_query::method(kind, name))
        else {
            return Ok(None);
        };
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != method.inputs.len() {
            return fail(
                call.span,
                format!("expected {}", method.signature.signature()),
            );
        }
        let args = call
            .arguments
            .iter()
            .zip(method.inputs)
            .map(|(expr, ty)| expression_as(expr, self, current, ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("text_query", method.output.clone(), args, call.span)
        }))
    }

    pub(super) fn camera_2d_call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(method) = builtins::CAMERA_2D_METHODS
            .iter()
            .find(|method| method.name == name)
        else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let target = &self.owners[owner];
        if target.callbacks.contains_key(name)
            || self.spatial_base(&target.kind) != Some(ItemKind::Camera2D)
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if !(1..=2).contains(&call.arguments.len()) {
            return fail(call.span, format!("expected {}", method.signature()));
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, Type::Point2D))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("camera_2d_query", Type::Point2D, args, call.span)
        }))
    }

    pub(super) fn spatial_pose_call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(method) = builtins::SCENE_NODE_POSE_METHODS
            .iter()
            .find(|method| method.signature.name == name)
            .or_else(|| builtins::camera_viewport_method(name))
        else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let Some(target) = self.owners.get(owner) else {
            return Ok(None);
        };
        if target.callbacks.contains_key(name) || !self.has_spatial_pose(&target.kind) {
            return Ok(None);
        }
        if builtins::camera_viewport_method(name).is_some()
            && self.spatial_base(&target.kind) != Some(ItemKind::Camera3D)
        {
            return fail(call.span, format!("{name} requires a Camera3D"));
        }
        self.require_static_viewport(owner, call.span)?;
        if !(1..=2).contains(&call.arguments.len()) {
            return fail(
                call.span,
                format!("expected {}", method.signature.signature()),
            );
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, method.ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("spatial_pose_query", method.ty.clone(), args, call.span)
        }))
    }

    pub(super) fn scene_view_call(
        &self,
        call: &ast::Call,
        current: &str,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        if self
            .owners
            .get(owner)
            .is_none_or(|element| element.kind != "SceneView3D" || element.instance)
        {
            return Ok(None);
        }
        let Some(method) = builtins::SCENE_VIEW_METHODS
            .iter()
            .find(|method| method.signature.name == name)
        else {
            return Ok(None);
        };
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != method.inputs.len() {
            return fail(
                call.span,
                format!("expected {}", method.signature.signature()),
            );
        }
        let args = call
            .arguments
            .iter()
            .zip(method.inputs)
            .map(|(argument, ty)| expression_as(argument, self, current, ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("scene_view_query", method.output.clone(), args, call.span)
        }))
    }

    pub(super) fn builtin_call(
        &self,
        call: &ast::Call,
    ) -> Result<Option<&'static builtins::Function>> {
        let Some((namespace, member)) = call.callee.split_once('.') else {
            return Ok(None);
        };
        if self.owners.contains_key(namespace)
            || self.parameters.contains_key(namespace)
            || !builtins::NAMESPACES.contains(&namespace)
        {
            return Ok(None);
        }
        builtins::function(namespace, member)
            .map(Some)
            .ok_or_else(|| Diagnostic {
                span: call.span,
                message: format!("unknown built-in function `{}`", call.callee),
            })
    }

    pub(super) fn log_call(
        &self,
        call: &ast::Call,
        current: &str,
        kind: FunctionKind,
    ) -> Result<ir::Statement> {
        let name = call.callee.as_str();
        let (level, message) = match (kind, call.arguments.as_slice()) {
            (FunctionKind::Log, [level, message]) => (
                expression_as(level, self, current, Type::LogLevel)?,
                message,
            ),
            (FunctionKind::LogAt(level), [message]) => {
                (ir::Expr::literal(Type::LogLevel, level, call.span), message)
            }
            (FunctionKind::Log, _) => {
                return fail(call.span, "Log.write expects a level and a message");
            }
            (FunctionKind::LogAt(_), _) => {
                return fail(call.span, format!("{name} expects one message"));
            }
            _ => {
                return fail(
                    call.span,
                    format!("{name} produces a value and must be used as an expression"),
                );
            }
        };
        if !self.effects_allowed {
            return fail(
                call.span,
                format!("{name} is not allowed in a pure callback"),
            );
        }
        Ok(ir::Statement::Log {
            level,
            message: expression_as(message, self, current, Type::String)?,
            span: call.span,
        })
    }
}
