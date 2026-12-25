//! Actor host boundary, independent of the visual projection. The compiler
//! still resolves types, scopes and control flow. This pass only limits work
//! and capabilities before a project can load resources or call the host.
use super::{
    fields::{self, Access},
    invalid,
    ports::{self, Ports},
    source,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_parser::ast::{self, Expr, ExprKind, Member, Span, Statement, Type};

pub(crate) struct Script {
    pub text: String,
    pub ports: Ports,
    pub requests: Vec<Access>,
    pub outputs: BTreeSet<String>,
    pub properties: Vec<ast::Property>,
    pub entries: Vec<Entry>,
}
pub(crate) struct Entry {
    pub span: Span,
    pub name: String,
    pub parameters: Vec<String>,
    pub lines: Vec<Span>,
}
fn at(span: Span, detail: &str) -> io::Error {
    io::Error::other(format!("L{}:{} · {detail}", span.line, span.column))
}

impl Script {
    pub fn parse(text: &str) -> io::Result<Self> {
        if text.len() > source::LIMIT {
            return Err(invalid("Script exceeds 32 KiB"));
        }
        // Bound parser recursion, excluding comments and string literals.
        let tokens = xrack_parser::format_tokens(text).map_err(source::error)?;
        let mut depth = 0usize;
        let mut operators = 0usize;
        for t in &tokens {
            match &text[t.offset..t.offset + t.byte_len] {
                "{" => {
                    depth += 1;
                    operators = 0;
                }
                "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth = depth.saturating_sub(1),
                ";" => operators = 0,
                "+" | "-" | "!" | "*" | "/" | "%" | "?" | "&&" | "||" => operators += 1,
                _ => {}
            }
            if depth > 48 || operators > 128 {
                return Err(invalid("Actor expression exceeds the parser depth budget"));
            }
        }
        let mut doc = xrack_parser::parse(text).map_err(source::error)?;
        if let Some(record) = doc.records.iter().find(|r| r.name == "EntityRef")
            && (!record.exported
                || record.fields.len() != 1
                || record.fields[0].name != "id"
                || record.fields[0].ty != Type::Int
                || !record.variants.is_empty())
        {
            return Err(invalid("Expected export struct EntityRef { id: int }"));
        }
        // Private methods are local XRack code, never ECS ports. Keep their
        // bodies available for cost and capability checks at each call site.
        let mut helpers = BTreeMap::new();
        // Linked libraries are ordinary XRack globals. Only stateless pure
        // methods are allowed. Charge every call against the same budget.
        for module in doc.components.iter().filter(|c| c.global) {
            if !module.exported || module.members.is_empty() {
                return Err(invalid("Expected an exported helper library"));
            }
            for pair in module.members.chunks(2) {
                let [Member::Callback(cb), Member::Handler(body)] = pair else {
                    return Err(invalid(
                        "Actor libraries contain only public pure functions",
                    ));
                };
                let name = format!("{}.{}", module.name, cb.name);
                if !cb.pure
                    || cb.private
                    || !cb.method
                    || cb.signal
                    || cb.alias.is_some()
                    || body.name != cb.name
                    || body.signal_source.is_some()
                    || helpers.len() >= 64
                    || helpers.insert(name, body.clone()).is_some()
                {
                    return Err(at(cb.span, "Invalid or duplicate library function"));
                }
            }
        }
        doc.components.retain(|c| !c.global);
        if let [component] = doc.components.as_mut_slice() {
            let mut members = std::mem::take(&mut component.members).into_iter();
            while let Some(member) = members.next() {
                if let Member::Callback(cb) = &member
                    && cb.private
                    && cb.method
                    && !cb.signal
                    && cb.name != "tick"
                {
                    let Some(Member::Handler(handler)) = members.next() else {
                        return Err(at(cb.span, "Missing helper body"));
                    };
                    if handler.name != cb.name
                        || handler.signal_source.is_some()
                        || cb.alias.is_some()
                        || !ports::available(&cb.name)
                        || helpers.len() >= 64
                        || helpers.insert(cb.name.clone(), handler).is_some()
                    {
                        return Err(at(cb.span, "Invalid, duplicate or excessive actor helper"));
                    }
                } else {
                    component.members.push(member);
                }
            }
        }
        let (handlers, ports) = source::contract(&doc)?;
        let mut script = Self {
            text: text.to_owned(),
            ports,
            requests: vec![],
            outputs: BTreeSet::new(),
            properties: vec![],
            entries: vec![],
        };
        let mut declarations = BTreeSet::new();
        let mut budget = Budget {
            remaining: 8192,
            requests: vec![],
            ports: &script.ports,
            helpers: &helpers,
            stack: Vec::new(),
        };
        for member in &doc.components[0].members {
            match member {
                Member::Callback(cb) if fields::valid_declaration(cb) => {
                    declarations.insert(cb.name.clone());
                }
                Member::Callback(cb)
                    if cb.signal && matches!(cb.name.as_str(), "pose" | "tilt" | "drive") =>
                {
                    script.outputs.insert(cb.name.clone());
                }
                Member::Property(p) => {
                    if script.properties.len() >= 48
                        || p.two_way
                        || !matches!(p.mode, ast::PropertyMode::Stored | ast::PropertyMode::Once)
                        || matches!(p.ty, Type::Record(_))
                        || ports::kind(&p.ty).is_none()
                    {
                        return Err(at(p.span, "Use at most 48 stored scalar actor properties"));
                    }
                    if let Some(expr) = &p.value {
                        budget.expression(expr, 1, true)?;
                    }
                    script.properties.push(p.clone());
                }
                _ => {}
            }
        }
        for handler in handlers {
            let mut lines = vec![];
            budget.block(&handler.statements, 1, &BTreeMap::new(), &mut lines)?;
            script.entries.push(Entry {
                name: handler.name.clone(),
                span: handler.span,
                parameters: handler.parameters.clone(),
                lines,
            });
        }
        for (name, handler) in &helpers {
            let mut lines = vec![handler.span];
            budget.helper(name, 1, &mut lines)?;
            if let Some(tick) = script.entries.first_mut() {
                tick.lines.extend(lines);
            }
        }
        for (span, access) in budget.requests {
            if !declarations.contains(&access.channel()) {
                return Err(at(
                    span,
                    &format!("Missing declaration {}", access.declaration()),
                ));
            }
            if !script.requests.contains(&access) {
                script.requests.push(access);
            }
        }
        Ok(script)
    }
}

struct Budget<'a> {
    remaining: usize,
    ports: &'a Ports,
    requests: Vec<(Span, Access)>,
    helpers: &'a BTreeMap<String, ast::Handler>,
    stack: Vec<String>,
}
impl Budget<'_> {
    fn helper(&mut self, name: &str, weight: usize, lines: &mut Vec<Span>) -> io::Result<()> {
        let helpers = self.helpers;
        let handler = &helpers[name];
        if self.stack.len() >= 16 || self.stack.iter().any(|s| s == name) {
            return Err(at(
                handler.span,
                "Recursive or excessively nested actor function",
            ));
        }
        self.charge(handler.span, weight)?;
        self.stack.push(name.to_owned());
        self.block(&handler.statements, weight, &BTreeMap::new(), lines)?;
        if let Some(expr) = &handler.result {
            self.expression(expr, weight, false)?;
        }
        self.stack.pop();
        Ok(())
    }
    fn charge(&mut self, span: Span, weight: usize) -> io::Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(weight)
            .ok_or_else(|| at(span, "Actor exceeds the per-invocation work budget"))?;
        Ok(())
    }
    fn expression(&mut self, expr: &Expr, weight: usize, initial: bool) -> io::Result<()> {
        self.charge(expr.span, weight)?;
        match &expr.kind {
            ExprKind::Literal {
                ty: Type::Int | Type::Float | Type::Bool,
                ..
            } => (),
            ExprKind::Literal {
                ty: Type::String,
                value,
            } if xrack_ecs::Scalar::valid_text(value) => (),
            ExprKind::Reference(_) if !initial => (),
            ExprKind::Array(items) if !initial && items.len() <= 256 => {
                for item in items {
                    self.expression(item, weight, false)?;
                }
            }
            ExprKind::Record { fields, base, .. } if !initial => {
                if let Some(base) = base {
                    self.expression(base, weight, false)?;
                }
                for field in fields {
                    self.expression(&field.value, weight, false)?;
                }
            }
            ExprKind::EnumValue { fields, .. } if !initial => {
                for field in fields {
                    self.expression(&field.value, weight, false)?;
                }
            }
            ExprKind::Match { selector, arms } if !initial => {
                self.expression(selector, weight, false)?;
                for arm in arms {
                    self.expression(&arm.result, weight, false)?;
                }
            }
            ExprKind::Unary { value, .. } => self.expression(value, weight, initial)?,
            ExprKind::Binary { left, right, .. } => {
                self.expression(left, weight, initial)?;
                self.expression(right, weight, initial)?;
            }
            ExprKind::Conditional { condition, yes, no } => {
                for e in [condition, yes, no] {
                    self.expression(e, weight, initial)?;
                }
            }
            ExprKind::Call(call) => {
                if !source::scalar_builtin(call) {
                    if initial {
                        return Err(at(call.span, "Use a constant actor property initializer"));
                    }
                    let key = call.callee.strip_prefix("root.").unwrap_or(&call.callee);
                    if self.helpers.contains_key(key) {
                        self.helper(key, weight, &mut Vec::new())?;
                    } else if !self.ports.get(key).is_some_and(|p| {
                        !p.event && p.result.is_some() && p.parameters.len() == call.arguments.len()
                    }) {
                        self.requests.push((call.span, Access::parse(call, false)?));
                    }
                }
                for e in &call.arguments {
                    self.expression(e, weight, initial)?;
                }
            }
            _ => {
                return Err(at(
                    expr.span,
                    "This expression is unavailable in a portable actor",
                ));
            }
        }
        Ok(())
    }
    fn block(
        &mut self,
        statements: &[Statement],
        weight: usize,
        inherited: &BTreeMap<String, usize>,
        lines: &mut Vec<Span>,
    ) -> io::Result<()> {
        let mut arrays = inherited.clone();
        for stmt in statements {
            let span = match stmt {
                Statement::Assignment(a) => a.span,
                Statement::Call(c) => c.span,
                Statement::If { span, .. }
                | Statement::Match { span, .. }
                | Statement::Let { span, .. }
                | Statement::Jump { span, .. }
                | Statement::For { span, .. } => *span,
            };
            self.charge(span, weight)?;
            lines.push(span);
            match stmt {
                Statement::Assignment(a) => self.expression(&a.value, weight, false)?,
                Statement::Let {
                    local,
                    mutable,
                    value,
                    ..
                } => {
                    self.expression(value, weight, false)?;
                    arrays.remove(local);
                    if !mutable && let ExprKind::Array(items) = &value.kind {
                        arrays.insert(local.clone(), items.len());
                    }
                }
                Statement::Jump { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value, weight, false)?;
                    }
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.expression(condition, weight, false)?;
                    self.block(then_body, weight, &arrays, lines)?;
                    self.block(else_body, weight, &arrays, lines)?;
                }
                Statement::For {
                    iteration, body, ..
                } => {
                    let count = match &iteration.model.kind {
                        ExprKind::Array(items) => Some(items.len()),
                        ExprKind::Literal { ty: Type::Int, value } => value.parse::<usize>().ok().filter(|n|*n<=256),
                        ExprKind::Reference(name) => arrays.get(name).copied(),
                        _ => None,
                    }.ok_or_else(|| at(span, "Use an integer literal up to 256, a bounded array literal or an immutable array local in actor loops"))?;
                    self.expression(&iteration.model, weight, false)?;
                    let mut local = arrays.clone();
                    local.remove(&iteration.item);
                    if let Some(i) = &iteration.index {
                        local.remove(i);
                    }
                    let work = weight.saturating_mul(count.max(1));
                    self.charge(span, work)?;
                    self.block(body, work, &local, lines)?;
                }
                Statement::Match { selector, arms, .. } => {
                    self.expression(selector, weight, false)?;
                    for (_, arm) in arms {
                        self.block(arm, weight, &arrays, lines)?;
                    }
                }
                Statement::Call(c) => {
                    let key = c.callee.strip_prefix("root.").unwrap_or(&c.callee);
                    match c.callee.strip_prefix("root.") {
                        _ if self.helpers.contains_key(key) => {
                            self.helper(key, weight, &mut Vec::new())?
                        }
                        Some("pose.emit" | "drive.emit" | "tilt.emit")
                            if c.arguments.len() == 2 =>
                        {
                            ()
                        }
                        Some(n)
                            if self.ports.get(n).is_some_and(|p| {
                                !p.event
                                    && p.result.is_none()
                                    && p.parameters.len() == c.arguments.len()
                            }) =>
                        {
                            ()
                        }
                        _ => self.requests.push((span, Access::parse(c, true)?)),
                    }
                    for arg in &c.arguments {
                        self.expression(arg, weight, false)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::source::Projection;

    #[test]
    fn source_helpers_preserve_static_limits_and_diagnostics() -> io::Result<()> {
        let source = r#"export component ActorLogic inherits Object {
            private property <int> count: 0;
            private function advance(by:int) {
                for n in [1,2] {root.count+=by*n;}
            }
            public function tick(frame:int,hp:int) {root.advance(2);}
        }"#;
        let graph = Projection::for_editor(source)?;
        assert!(graph.source_only.is_some());
        assert!(graph.add(0, 0, "let lost=1;").is_err());
        assert!(Script::parse(&source.replace("root.count+=by*n;", "root.advance(n);")).is_err());
        assert!(Script::parse(&source.replace("root.count+=by*n;", "root.hidden(n);")).is_err());
        assert!(
            Script::parse(&source.replace("by*n;", "by*n; let value = @text-file(\"no.txt\");"))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn graph_adds_the_exact_optional_channel_once() -> io::Result<()> {
        let base = "export component ActorLogic inherits Object { public function tick(frame:int,hp:int){} }";
        let mut text = base.to_owned();
        for _ in 0..2 {
            let graph = Projection::parse(&text)?;
            text = graph.add_output(0, 0, "pose", "root.pose.emit(frame,100);")?;
        }
        assert_eq!(text.matches("signal pose(").count(), 1);
        assert_eq!(text.matches("root.pose.emit").count(), 2);
        assert!(!text.contains("tilt"));
        super::super::host::check_source(&text)
    }
}
