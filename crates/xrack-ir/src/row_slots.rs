//! Give a filled repeating component the same lifetime as other row delegates.
use std::collections::{BTreeMap, BTreeSet};
use xrack_syntax::ast::{
    AnimationValue, Binding, Call, Callback, Component, Diagnostic, Element, Expr, ExprKind,
    Handler, Member, Parameter, Property, PropertyMode, Span, Statement, Type,
};

type Result<T> = std::result::Result<T, Diagnostic>;

fn supplied_content(member: &Member) -> bool {
    matches!(member, Member::Element(_) | Member::SlotFill { .. })
}

pub(crate) fn needs_specialization(parent: &str, element: &Element) -> bool {
    !matches!(parent, "Loader" | "Loader3D" | "Repeater3D")
        && element.repeat.is_some()
        && !crate::semantic::is_builtin(&element.ty)
        && element.members.iter().any(supplied_content)
        && !element
            .members
            .iter()
            .any(|member| matches!(member, Member::Children(_) | Member::SlotMarker { .. }))
}

pub(crate) fn has_specializations(parent: &str, members: &[Member]) -> bool {
    members.iter().any(|member| match member {
        Member::Element(element) => {
            needs_specialization(parent, element)
                || has_specializations(&element.ty, &element.members)
        }
        _ => false,
    })
}

pub(crate) fn specialize(
    instance: &mut Element,
    definition: &Component,
    symbol: String,
    value_type: impl FnMut(&str, Span) -> Result<Type>,
    callback: impl FnMut(&str, Span) -> Result<Callback>,
    caller_id: &dyn Fn(&str) -> bool,
) -> Result<(Component, Vec<Member>)> {
    let repeat = instance.repeat.as_ref().ok_or_else(|| Diagnostic {
        span: instance.span,
        message: "missing composed row template".into(),
    })?;
    let row = repeat.item.clone();
    let index = repeat.index.clone();
    let mut bridge = Bridge {
        row: &row,
        index: index.as_deref(),
        value_type,
        callback,
        caller_id,
        supplied_ids: supplied_ids(&instance.members),
        names: definition
            .members
            .iter()
            .filter_map(|member| match member {
                Member::Property(property) => Some(property.name.clone()),
                Member::Callback(callback) => Some(callback.name.clone()),
                _ => None,
            })
            .collect(),
        inputs: BTreeMap::new(),
        calls: BTreeMap::new(),
        declarations: Vec::new(),
        forwarded: Vec::new(),
    };
    let mut content = Vec::new();
    let mut bindings = Vec::new();
    for mut member in std::mem::take(&mut instance.members) {
        if supplied_content(&member) {
            bridge.member(&mut member, &BTreeSet::new())?;
            content.push(member);
        } else {
            bindings.push(member);
        }
    }
    let mut component = definition.clone();
    component.name = symbol.clone();
    component.exported = false;
    component.members.extend(bridge.declarations);
    instance.ty = symbol;
    instance.members = bindings;
    instance.members.extend(bridge.forwarded);
    Ok((component, content))
}

struct Bridge<'a, ValueType, CallbackType> {
    row: &'a str,
    index: Option<&'a str>,
    value_type: ValueType,
    callback: CallbackType,
    caller_id: &'a dyn Fn(&str) -> bool,
    supplied_ids: BTreeSet<String>,
    names: BTreeSet<String>,
    inputs: BTreeMap<(String, Capture), String>,
    calls: BTreeMap<String, String>,
    declarations: Vec<Member>,
    forwarded: Vec<Member>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Capture {
    Value,
    Link,
}

fn supplied_ids(members: &[Member]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let mut pending: Vec<_> = members.iter().collect();
    while let Some(member) = pending.pop() {
        match member {
            Member::Element(element) => {
                ids.extend(element.id.iter().cloned());
                pending.extend(&element.members);
            }
            Member::SlotFill { members, .. } => pending.extend(members),
            _ => {}
        }
    }
    ids
}

fn reference(name: impl Into<String>, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Reference(name.into()),
        span,
    }
}

impl<V, C> Bridge<'_, V, C>
where
    V: FnMut(&str, Span) -> Result<Type>,
    C: FnMut(&str, Span) -> Result<Callback>,
{
    fn is_caller_reference(&self, reference: &str, locals: &BTreeSet<String>) -> bool {
        let Some((head, _)) = reference.split_once('.') else {
            return false;
        };
        head == "root"
            || (!matches!(head, "self" | "parent")
                && head != self.row
                && self.index != Some(head)
                && !locals.contains(head)
                && !self.supplied_ids.contains(head)
                && (self.caller_id)(head))
    }

    fn name(&mut self) -> String {
        for index in self.names.len().. {
            let name = format!("xrack-filled-row-{index}");
            if self.names.insert(name.clone()) {
                return name;
            }
        }
        unreachable!()
    }

    fn input(&mut self, target: &str, span: Span, capture: Capture) -> Result<String> {
        let key = (target.to_owned(), capture);
        if let Some(name) = self.inputs.get(&key) {
            return Ok(name.clone());
        }
        let ty = (self.value_type)(target, span)?;
        let name = self.name();
        self.declarations.push(Member::Property(Property {
            mode: PropertyMode::Stored,
            name: name.clone(),
            ty,
            type_span: span,
            visibility: if capture == Capture::Link {
                "in-out"
            } else {
                "in"
            }
            .into(),
            value: None,
            two_way: false,
            span,
        }));
        self.forwarded.push(Member::Binding(Binding {
            name: name.clone(),
            value: reference(target, span),
            span,
            two_way: capture == Capture::Link,
            initial: false,
        }));
        self.inputs.insert(key, name.clone());
        Ok(name)
    }

    fn binding(
        &mut self,
        value: &mut Expr,
        two_way: bool,
        locals: &BTreeSet<String>,
    ) -> Result<()> {
        if !two_way {
            return self.expression(value, locals);
        }
        if let ExprKind::Reference(target) = &mut value.kind {
            let head = target.split('.').next().unwrap_or(target);
            if !locals.contains(head)
                && (head == self.row || self.is_caller_reference(target, locals))
            {
                *target = format!("root.{}", self.input(target, value.span, Capture::Link)?);
            }
        }
        Ok(())
    }

    fn member(&mut self, member: &mut Member, locals: &BTreeSet<String>) -> Result<()> {
        match member {
            Member::Element(element) => {
                let mut scoped = locals.clone();
                scoped.extend(element.members.iter().filter_map(|member| match member {
                    Member::Property(property) => Some(property.name.clone()),
                    _ => None,
                }));
                if let Some(arm) = &mut element.view_match {
                    self.expression(&mut arm.selector, locals)?;
                    scoped.extend(arm.pattern.fields.iter().map(|field| field.binding.clone()));
                    if let Some(guard) = &mut arm.guard {
                        self.expression(guard, &scoped)?;
                    }
                }
                if let Some(condition) = &mut element.condition {
                    self.expression(condition, &scoped)?;
                }
                if let Some(repeat) = &mut element.repeat {
                    self.expression(&mut repeat.model, locals)?;
                    scoped.insert(repeat.item.clone());
                    scoped.extend(repeat.index.iter().cloned());
                }
                for member in &mut element.members {
                    self.member(member, &scoped)?;
                }
            }
            Member::Property(property) => {
                if let Some(value) = &mut property.value {
                    self.binding(value, property.two_way, locals)?;
                }
            }
            Member::Binding(binding) => {
                self.binding(&mut binding.value, binding.two_way, locals)?
            }
            Member::Handler(handler) => {
                let mut locals = locals.clone();
                locals.extend(handler.parameters.iter().cloned());
                self.statements(&mut handler.statements, &mut locals)?;
                if let Some(value) = &mut handler.result {
                    self.expression(value, &locals)?;
                }
            }
            Member::Animation(animation) => {
                self.animations(std::slice::from_mut(animation), locals)?
            }
            Member::States(block) => {
                for state in &mut block.states {
                    if let Some(when) = &mut state.when {
                        self.expression(when, locals)?;
                    }
                    for change in &mut state.changes {
                        self.expression(&mut change.value, locals)?;
                    }
                    for transition in &mut state.transitions {
                        self.animations(&mut transition.animations, locals)?;
                    }
                }
            }
            Member::SlotFill {
                members,
                parameters,
                ..
            } => {
                let mut nested = locals.clone();
                nested.extend(parameters.iter().map(|(name, _)| name.clone()));
                for member in members {
                    self.member(member, &nested)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn animations(
        &mut self,
        animations: &mut [xrack_syntax::ast::Animation],
        locals: &BTreeSet<String>,
    ) -> Result<()> {
        for animation in animations {
            for option in &mut animation.options {
                if let AnimationValue::Expression(value) = &mut option.value {
                    self.expression(value, locals)?;
                }
            }
        }
        Ok(())
    }

    fn statements(&mut self, body: &mut [Statement], locals: &mut BTreeSet<String>) -> Result<()> {
        for statement in body {
            match statement {
                Statement::Assignment(assignment) => {
                    self.expression(&mut assignment.value, locals)?;
                    if self.is_caller_reference(&assignment.target, locals) {
                        let span = assignment.span;
                        let ty = (self.value_type)(&assignment.target, span)?;
                        let name = self.name();
                        let value =
                            std::mem::replace(&mut assignment.value, reference("value", span));
                        self.forward(
                            &name,
                            vec![Parameter {
                                name: "value".into(),
                                ty,
                            }],
                            vec![Statement::Assignment(assignment.clone())],
                            None,
                            false,
                            None,
                            span,
                        );
                        *statement = Statement::Call(Call {
                            callee: format!("root.{name}"),
                            arguments: vec![value],
                            span,
                        });
                    }
                }
                Statement::Jump { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value, locals)?;
                    }
                }
                Statement::Let { local, value, .. } => {
                    self.expression(value, locals)?;
                    locals.insert(local.clone());
                }
                Statement::Call(call) => self.call(call, locals)?,
                Statement::Match { selector, arms, .. } => {
                    self.expression(selector, locals)?;
                    for (pattern, body) in arms {
                        let mut nested = locals.clone();
                        nested.extend(pattern.fields.iter().map(|field| field.binding.clone()));
                        self.statements(body, &mut nested)?;
                    }
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.expression(condition, locals)?;
                    self.statements(then_body, &mut locals.clone())?;
                    self.statements(else_body, &mut locals.clone())?;
                }
                Statement::For {
                    iteration, body, ..
                } => {
                    self.expression(&mut iteration.model, locals)?;
                    let mut nested = locals.clone();
                    nested.insert(iteration.item.clone());
                    nested.extend(iteration.index.iter().cloned());
                    self.statements(body, &mut nested)?;
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, call: &mut Call, locals: &BTreeSet<String>) -> Result<()> {
        for argument in &mut call.arguments {
            self.expression(argument, locals)?;
        }
        if !self.is_caller_reference(&call.callee, locals) {
            return Ok(());
        }
        let target = &call.callee;
        let name = if let Some(name) = self.calls.get(target) {
            name.clone()
        } else {
            let signature = (self.callback)(target, call.span)?;
            let parameters: Vec<_> = signature
                .parameters
                .into_iter()
                .enumerate()
                .map(|(n, p)| Parameter {
                    name: format!("argument-{n}"),
                    ty: p.ty,
                })
                .collect();
            let invoke = Call {
                callee: target.clone(),
                arguments: parameters
                    .iter()
                    .map(|p| reference(&p.name, call.span))
                    .collect(),
                span: call.span,
            };
            let name = self.name();
            let (body, result) = if signature.return_type.is_some() {
                (
                    Vec::new(),
                    Some(Expr {
                        kind: ExprKind::Call(invoke),
                        span: call.span,
                    }),
                )
            } else {
                (vec![Statement::Call(invoke)], None)
            };
            self.forward(
                &name,
                parameters,
                body,
                result,
                signature.pure,
                signature.return_type,
                call.span,
            );
            self.calls.insert(target.clone(), name.clone());
            name
        };
        call.callee = format!("root.{name}");
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn forward(
        &mut self,
        name: &str,
        parameters: Vec<Parameter>,
        statements: Vec<Statement>,
        result: Option<Expr>,
        pure: bool,
        return_type: Option<Type>,
        span: Span,
    ) {
        let names: Vec<_> = parameters.iter().map(|p| p.name.clone()).collect();
        self.forwarded.push(Member::Handler(Handler {
            signal_source: None,
            name: name.into(),
            parameter_spans: vec![span; names.len()],
            parameters: names,
            statements,
            span,
            result,
        }));
        self.declarations.push(Member::Callback(Callback {
            signal: false,
            method: false,
            observation: None,
            private: false,
            name: name.into(),
            parameter_type_spans: vec![span; parameters.len()],
            parameters,
            result_type_span: return_type.as_ref().map(|_| span),
            span,
            return_type,
            pure,
            alias: None,
            alias_span: None,
        }));
    }

    fn expression(&mut self, expr: &mut Expr, locals: &BTreeSet<String>) -> Result<()> {
        match &mut expr.kind {
            ExprKind::Reference(value) => {
                let head = value.split('.').next().unwrap_or(value);
                if locals.contains(head) {
                    return Ok(());
                }
                if head == self.row || self.index == Some(head) {
                    let name = self.input(head, expr.span, Capture::Value)?;
                    *value = format!("root.{name}{}", &value[head.len()..]);
                } else if self.is_caller_reference(value, locals) {
                    *value = format!("root.{}", self.input(value, expr.span, Capture::Value)?);
                }
            }
            ExprKind::Call(call) => self.call(call, locals)?,
            ExprKind::Array(items) => {
                for item in items {
                    self.expression(item, locals)?;
                }
            }
            ExprKind::Record { fields, base, .. } => {
                if let Some(base) = base {
                    self.expression(base, locals)?;
                }
                for field in fields {
                    self.expression(&mut field.value, locals)?;
                }
            }
            ExprKind::EnumValue { fields, .. }
            | ExprKind::Translation {
                arguments: fields, ..
            } => {
                for field in fields {
                    self.expression(&mut field.value, locals)?;
                }
            }
            ExprKind::Lambda { parameter, body } => {
                let mut nested = locals.clone();
                nested.insert(parameter.clone());
                self.expression(body, &nested)?;
            }
            ExprKind::Match { selector, arms } => {
                self.expression(selector, locals)?;
                for arm in arms {
                    let mut nested = locals.clone();
                    nested.extend(arm.pattern.fields.iter().map(|field| field.binding.clone()));
                    self.expression(&mut arm.result, &nested)?;
                }
            }
            ExprKind::LinearGradient { stops, .. } | ExprKind::RadialGradient { stops } => {
                for stop in stops {
                    self.expression(&mut stop.color, locals)?;
                }
            }
            ExprKind::Unary { value, .. } => self.expression(value, locals)?,
            ExprKind::Binary { left, right, .. } => {
                self.expression(left, locals)?;
                self.expression(right, locals)?;
            }
            ExprKind::Conditional { condition, yes, no } => {
                self.expression(condition, locals)?;
                self.expression(yes, locals)?;
                self.expression(no, locals)?;
            }
            _ => {}
        }
        Ok(())
    }
}
