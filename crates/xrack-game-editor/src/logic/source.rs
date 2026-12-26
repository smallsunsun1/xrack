//! Project the XRack AST onto source ranges. The ranges are transient. Every
//! edit splices the original UTF-8 buffer and goes back through the compiler.
use super::{
    fields::{self, Access},
    invalid,
    ports::{Port, Ports},
};
use std::{collections::BTreeMap, io, ops::Range};
use xrack_parser::{
    FormatToken,
    ast::{self, Expr, ExprKind, Member, Statement, Type},
};

pub const FILE: &str = "actor.xr";
pub const EXAMPLE: &str = include_str!("actor.xr");
pub const LIMIT: usize = xrack_game::authoring::MAX_COMPONENT_FIELD_BYTES;
pub(crate) const MAX_NODES: usize = 128;

#[derive(Default)]
pub struct Input {
    // Nested calls stay in their source expression so short-circuit and
    // conditional evaluation remain under the XRack execution backend.
    pub(super) reads: Vec<Access>,
    pub(super) calls: Vec<String>,
    pub text: Range<usize>,
    pub links: Vec<(usize, usize)>,
}
pub struct Node {
    pub span: ast::Span,
    pub access: Option<Access>,
    pub port: Option<String>,
    pub label: String,
    pub inputs: Vec<Input>,
    pub outputs: Vec<String>,
    binding: Option<Range<usize>>,
    pub mutable: bool,
    pub assignment: Option<String>,
    pub range: Range<usize>,
    // Closing brace of the function, true block, or false block.
    pub ends: Vec<usize>,
    // An unbraced else-if owns exactly one statement. Preserve it on read
    // and on expression edits. Structural edits may need a real block.
    inline_else: Option<usize>,
    pub parent: Option<(usize, usize)>,
    pub depth: usize,
    pub column: usize,
    pub row: usize,
}
impl Node {
    pub fn branch(&self) -> bool {
        self.ends.len() == 2
    }
    pub fn insert(&self, pin: usize) -> io::Result<(usize, usize)> {
        match (self.parent, pin) {
            (None, 0) => Ok((self.ends[0], 2)),
            (Some(_), 0) => Ok((self.range.end, self.depth)),
            (Some(_), 1 | 2) if self.branch() => Ok((self.ends[pin - 1], self.depth + 1)),
            _ => Err(invalid("Select an execution output")),
        }
    }
}
pub struct Projection {
    pub source_only: Option<String>,
    pub text: String,
    pub nodes: Vec<Node>,
    pub anchors: Vec<String>,
    pub requests: Vec<Access>,
    declarations: Vec<String>,
    event_declarations: BTreeMap<String, Range<usize>>,
    pub header: usize,
    pub end: usize,
    pub ports: Ports,
    pub variables: BTreeMap<String, super::variables::Variable>,
    pub defs: BTreeMap<String, super::functions::Definition>,
}

pub(super) fn error(d: Vec<ast::Diagnostic>) -> io::Error {
    io::Error::other(xrack_compiler::format_diagnostics(FILE, &d))
}

// The host contract is independent of graph editability. Never resolve imports
// or resource URLs from a map before checking the actor boundary.
pub(super) fn contract(doc: &ast::Document) -> io::Result<(Vec<&ast::Handler>, Ports)> {
    let bad = || {
        invalid(
            "Expected one exported ActorLogic inherits Object with public function tick(frame: int, hp: int)",
        )
    };
    let [c] = doc.components.as_slice() else {
        return Err(bad());
    };
    if !doc.imports.is_empty()
        || !doc.fonts.is_empty()
        || !doc.translations.is_empty()
        || doc.records.len() > 32
        || !c.exported
        || c.global
        || c.name != "ActorLogic"
        || c.base != "Object"
        || c.members.len() > 91
    {
        return Err(bad());
    }
    let mut found = 0;
    let mut channels = std::collections::BTreeSet::new();
    let mut handlers = Vec::new();
    let mut subscriptions = Vec::new();
    let mut ports = Ports::new();
    let mut members = c.members.iter();
    while let Some(member) = members.next() {
        if matches!(member, Member::Property(_)) {
            continue;
        }
        if let Member::Handler(handler) = member
            && handler.signal_source.as_deref() == Some("root")
        {
            subscriptions.push(handler);
            continue;
        }
        let Member::Callback(cb) = member else {
            return Err(io::Error::other(format!(
                "L{} · Unsupported actor declaration",
                member.span().line
            )));
        };
        let bad = || {
            io::Error::other(format!(
                "L{}:{} · Invalid actor signature for {} · expected {}",
                cb.span.line,
                cb.span.column,
                cb.name,
                if cb.name == "tick" {
                    "public function tick(frame: int, hp: int)"
                } else {
                    "a unique, typed actor port. Pose, tilt and drive signals require two integers"
                }
            ))
        };
        if !channels.insert(&cb.name) {
            return Err(bad());
        }
        if fields::valid_declaration(cb) {
            continue;
        }
        if matches!(cb.name.as_str(), "pose" | "tilt" | "drive" | "tick") {
            if cb.private
                || cb.return_type.is_some()
                || cb.alias.is_some()
                || cb.parameters.len() != 2
                || !cb.parameters.iter().all(|p| p.ty == Type::Int)
            {
                return Err(bad());
            }
            found |= match cb.name.as_str() {
                "pose" if cb.signal => 1,
                "tilt" if cb.signal => 2,
                "drive" if cb.signal => 8,
                "tick"
                    if cb.method
                        && cb.parameters[0].name == "frame"
                        && cb.parameters[1].name == "hp" =>
                {
                    let Some(Member::Handler(h)) = members.next() else {
                        return Err(bad());
                    };
                    if h.name != "tick" || h.result.is_some() || h.signal_source.is_some() {
                        return Err(bad());
                    }
                    handlers.push(h);
                    4
                }
                _ => return Err(bad()),
            };
            continue;
        }
        let port = Port::parse(cb)?;
        if port.pure {
            let Some(Member::Handler(h)) = members.next() else {
                return Err(bad());
            };
            if h.name != port.name || h.signal_source.is_some() || !h.statements.is_empty() {
                return Err(invalid(
                    "Visual pure functions require a single return expression",
                ));
            }
            let expr = h
                .result
                .as_ref()
                .ok_or_else(|| invalid("Pure function lacks a return expression"))?;
            references(expr, &Names::new(), None, &mut Input::default())?;
        }
        ports.insert(cb.name.clone(), port);
    }
    if found & 4 == 0 {
        return Err(bad());
    }
    // XRack signal declarations and handlers need not be adjacent. Keep
    // tick first and match subscriptions by the resolved name and arity.
    let mut seen = std::collections::BTreeSet::new();
    for h in subscriptions {
        if h.result.is_some()
            || !seen.insert(h.name.as_str())
            || !ports
                .get(&h.name)
                .is_some_and(|p| p.event && p.parameters.len() == h.parameters.len())
        {
            return Err(io::Error::other(format!(
                "L{}:{} · Invalid or duplicate handler for {}",
                h.span.line, h.span.column, h.name
            )));
        }
        handlers.push(h);
    }
    if let Some(port) = ports
        .values()
        .find(|p| p.event && !seen.contains(p.name.as_str()))
    {
        return Err(io::Error::other(format!(
            "Missing handler for actor signal {}",
            port.name
        )));
    }
    Ok((handlers, ports))
}
type Names = BTreeMap<String, (usize, usize)>;
pub(super) fn scalar_builtin(call: &ast::Call) -> bool {
    // The XRack type checker owns overload resolution and signatures.
    call.callee == "Vector3D.new" || call.callee.starts_with("Math.")
}
fn references(
    expr: &Expr,
    scope: &Names,
    ports: Option<&Ports>,
    input: &mut Input,
) -> io::Result<()> {
    let visit = |arg: &Expr, out: &mut Input| references(arg, scope, ports, out);
    match &expr.kind {
        ExprKind::Literal {
            ty: Type::Int | Type::Bool | Type::Float,
            ..
        } => {}
        ExprKind::Literal {
            ty: Type::String,
            value,
        } if xrack_ecs::Scalar::valid_text(value) => {}
        ExprKind::Reference(name) => {
            let name = name.split_once('.').map_or(name.as_str(), |v| v.0);
            if let Some(&source) = scope.get(name)
                && !input.links.contains(&source)
            {
                input.links.push(source);
            }
        }
        ExprKind::Call(call) => {
            if !scalar_builtin(call) {
                let ports =
                    ports.ok_or_else(|| invalid("Pure expressions cannot call host functions"))?;
                if let Some(port) = call.callee.strip_prefix("root.").and_then(|n| ports.get(n)) {
                    if port.event
                        || port.result.is_none()
                        || call.arguments.len() != port.parameters.len()
                    {
                        return Err(invalid(
                            "Expressions require a declared function with a result and matching arguments",
                        ));
                    }
                    input.calls.push(port.name.clone());
                } else {
                    // Access::parse also checks literal component/field names
                    // and rejects arbitrary calls, computed paths and writes.
                    input.reads.push(Access::parse(call, false)?);
                    return Ok(());
                }
            }
            for arg in &call.arguments {
                visit(arg, input)?;
            }
        }
        ExprKind::Unary { value, .. } => visit(value, input)?,
        ExprKind::Binary { left, right, .. } => {
            visit(left, input)?;
            visit(right, input)?;
        }
        ExprKind::Conditional { condition, yes, no } => {
            visit(condition, input)?;
            visit(yes, input)?;
            visit(no, input)?;
        }
        _ => {
            return Err(invalid(
                "Use scalar expressions, vector constructors, field reads or declared functions.",
            ));
        }
    }
    Ok(())
}

// Token boundaries come from XRack's formatter. In particular, comments
// containing braces/commas, non-ASCII text and parentheses need no lexer here.
struct Ranges<'a> {
    source: &'a str,
    tokens: &'a [FormatToken],
    ports: &'a Ports,
    variables: &'a BTreeMap<String, super::variables::Variable>,
    last_end: usize,
    nodes: Vec<Node>,
}
impl Ranges<'_> {
    fn next(&mut self) -> io::Result<Range<usize>> {
        let (token, rest) = self
            .tokens
            .split_first()
            .ok_or_else(|| invalid("Missing XRack Source location"))?;
        self.tokens = rest;
        self.last_end = token.offset + token.byte_len;
        let range = token.offset..self.last_end;
        self.source
            .get(range.clone())
            .ok_or_else(|| invalid("Invalid XRack Source range"))?;
        Ok(range)
    }
    fn until(&mut self, end: &str) -> io::Result<Range<usize>> {
        loop {
            let t = self.next()?;
            if &self.source[t.clone()] == end {
                return Ok(t);
            }
        }
    }
    fn exact(&mut self, value: &str) -> io::Result<Range<usize>> {
        let r = self.next()?;
        if &self.source[r.clone()] != value {
            return Err(invalid("Expected a braced block in the visual logic graph"));
        }
        Ok(r)
    }
    fn input(&mut self, expr: &Expr, scope: &Names, end: &str) -> io::Result<Input> {
        let mut input = Input::default();
        references(expr, scope, Some(self.ports), &mut input)?;
        let start = self.next()?;
        let mut prev = start.clone();
        let mut depth = usize::from(&self.source[start.clone()] == "(");
        loop {
            let t = self.next()?;
            let text = &self.source[t.clone()];
            if text == end && (end != "," || depth == 0) {
                input.text = start.start..prev.end;
                return Ok(input);
            }
            match text {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
            prev = t;
        }
    }
    fn last_argument(&mut self, expr: &Expr, scope: &Names) -> io::Result<Input> {
        // Strip only the invocation's closing parenthesis, preserving nested operands.
        let mut arg = self.input(expr, scope, ";")?;
        let body = self.source[arg.text.clone()]
            .strip_suffix(')')
            .ok_or_else(|| invalid("Signal call missing closing parenthesis"))?;
        arg.text.end = arg.text.start + body.trim_end().len();
        Ok(arg)
    }
    fn method_declared(&self, call: &ast::Call) -> bool {
        call.callee
            .strip_prefix("root.")
            .and_then(|name| self.ports.get(name))
            .is_some_and(|port| !port.event)
    }
    fn method(
        &mut self,
        call: &ast::Call,
        scope: &Names,
        has_result: bool,
    ) -> io::Result<(String, Vec<Input>)> {
        let name = call
            .callee
            .strip_prefix("root.")
            .ok_or_else(|| invalid("Method calls must use root"))?;
        let port = self
            .ports
            .get(name)
            .filter(|p| !p.event)
            .ok_or_else(|| invalid("Undeclared Rust Method"))?;
        if call.arguments.len() != port.parameters.len() || has_result != port.result.is_some() {
            return Err(invalid("Check argument count and return binding"));
        }
        self.until("(")?;
        let mut args = vec![];
        if call.arguments.is_empty() {
            self.exact(")")?;
            self.exact(";")?;
        } else {
            for argument in &call.arguments[..call.arguments.len() - 1] {
                args.push(self.input(argument, scope, ",")?);
            }
            args.push(self.last_argument(&call.arguments[call.arguments.len() - 1], scope)?);
        }
        Ok((name.into(), args))
    }
    fn block(
        &mut self,
        statements: &[Statement],
        mut scope: Names,
        mut parent: (usize, usize),
        depth: usize,
        mut row: usize,
        inline: bool,
    ) -> io::Result<(usize, usize)> {
        let first = self.nodes[parent.0].column + 1;
        for (column, stmt) in (first..).zip(statements) {
            if self.nodes.len() >= MAX_NODES || depth > 9 {
                return Err(invalid("Graph limit 128 nodes, 8 nested levels"));
            }
            let key = self.nodes.len();
            let start = self.next()?.start;
            let mut inputs = Vec::new();
            let mut outputs = Vec::new();
            let mut binding = None;
            let mut mutable = false;
            let mut assignment = None;
            let mut access = None;
            let mut port = None;
            let (span, label) = match stmt {
                Statement::Let {
                    local,
                    value,
                    span,
                    mutable: writable,
                    ..
                } => {
                    mutable = *writable;
                    binding = Some(self.until(local)?);
                    self.until("=")?;
                    let label = if let ExprKind::Call(call) = &value.kind
                        && !scalar_builtin(call)
                    {
                        if !self.method_declared(call) {
                            let read = Access::parse(call, false)?;
                            let label = format!("Load  ·  {}", read.path);
                            self.until(";")?;
                            access = Some(read);
                            label
                        } else {
                            let (name, args) = self.method(call, &scope, true)?;
                            let label = format!("ƒ  {name}");
                            inputs = args;
                            port = Some(name);
                            label
                        }
                    } else {
                        inputs.push(self.input(value, &scope, ";")?);
                        if mutable {
                            format!("let mut  {local}")
                        } else {
                            format!("let  {local}")
                        }
                    };
                    scope.insert(local.clone(), (key, 0));
                    outputs.push(local.clone());
                    (*span, label)
                }
                Statement::Assignment(write) => {
                    // Preserve the declaration's wire across branches. The
                    // interpreter and AOT resolve its value at each read.
                    if let Some(name) = write.target.strip_prefix("root.") {
                        self.exact(".")?;
                        self.exact(name)?;
                        if !self.variables.get(name).is_some_and(|v| v.writable()) {
                            return Err(invalid("Select a writable actor property"));
                        }
                    } else {
                        let &(decl, _) = scope
                            .get(&write.target)
                            .ok_or_else(|| invalid("Assign to a mutable local or root property"))?;
                        if !self.nodes[decl].mutable {
                            return Err(invalid("Cannot assign to an immutable local or argument"));
                        }
                    }
                    self.exact(&write.op)?;
                    inputs.push(self.input(&write.value, &scope, ";")?);
                    assignment = Some(write.target.clone());
                    (write.span, format!("{}  {}", write.target, write.op))
                }
                Statement::If {
                    condition, span, ..
                } => {
                    inputs.push(self.input(condition, &scope, "{")?);
                    (*span, "Branch".into())
                }
                Statement::Call(call)
                    if matches!(
                        call.callee.as_str(),
                        "root.pose.emit" | "root.tilt.emit" | "root.drive.emit"
                    ) && call.arguments.len() == 2 =>
                {
                    self.until("(")?;
                    inputs.push(self.input(&call.arguments[0], &scope, ",")?);
                    inputs.push(self.last_argument(&call.arguments[1], &scope)?);
                    (
                        call.span,
                        if call.callee == "root.pose.emit" {
                            "Pose  ·  pose"
                        } else if call.callee == "root.drive.emit" {
                            "Move  ·  drive"
                        } else {
                            "Tilt  ·  tilt"
                        }
                        .into(),
                    )
                }
                Statement::Call(call) if self.method_declared(call) => {
                    let (name, args) = self.method(call, &scope, false)?;
                    let label = format!("ƒ  {name}");
                    inputs = args;
                    port = Some(name);
                    (call.span, label)
                }
                Statement::Call(call) => {
                    let write = Access::parse(call, true)?;
                    self.until("(")?;
                    self.until(",")?;
                    self.until(",")?;
                    let input = self.last_argument(&call.arguments[2], &scope)?;
                    inputs.push(input);
                    let label = format!("Write  ·  {}", write.path);
                    access = Some(write);
                    (call.span, label)
                }
                _ => {
                    return Err(invalid(
                        "This view edits local bindings, assignments, branches and registered host calls",
                    ));
                }
            };
            self.nodes.push(Node {
                span,
                label,
                access,
                port,
                inputs,
                outputs,
                binding,
                mutable,
                assignment,
                range: start..start,
                ends: vec![],
                inline_else: None,
                parent: Some(parent),
                depth,
                column,
                row,
            });
            if let Statement::If {
                then_body,
                else_body,
                ..
            } = stmt
            {
                let (yes, next) =
                    self.block(then_body, scope.clone(), (key, 1), depth + 1, row, false)?;
                // Leave the original source untouched for a guard without
                // an else block. Its false output points just past the
                // statement, unlike a written block's closing brace.
                let has_else = self.tokens.first().is_some_and(|t| {
                    self.source.get(t.offset..t.offset + t.byte_len) == Some("else")
                });
                if has_else {
                    self.exact("else")?;
                    let chained = self.tokens.first().is_some_and(|t| {
                        self.source.get(t.offset..t.offset + t.byte_len) == Some("if")
                    });
                    if chained {
                        if !matches!(else_body.as_slice(), [Statement::If { .. }]) {
                            return Err(invalid("Invalid else-if range"));
                        }
                        self.nodes[key].inline_else = Some(self.nodes.len());
                    } else {
                        self.exact("{")?;
                    }
                    let (no, next) =
                        self.block(else_body, scope.clone(), (key, 2), depth + 1, next, chained)?;
                    self.nodes[key].ends = vec![yes, no];
                    row = next;
                } else {
                    self.nodes[key].ends = vec![yes, self.last_end];
                    row = next;
                }
                self.nodes[key].range.end = self.last_end;
            } else {
                self.nodes[key].range.end = self.last_end;
            }
            parent = (key, 0);
        }
        if inline {
            Ok((self.last_end, row))
        } else {
            Ok((self.exact("}")?.start, row + 1))
        }
    }
}

impl Projection {
    pub(crate) fn validate_signal(&self, name: &str) -> io::Result<()> {
        if self.ports.get(name).is_some_and(|port| port.event)
            || super::script::Script::parse(&self.text)?
                .outputs
                .contains(name)
        {
            Ok(())
        } else {
            Err(io::Error::other(format!("Unknown actor signal {name}")))
        }
    }

    /// A valid component need not round-trip through the visual subset.
    /// Keep exact source offsets and event roots so debugging still works.
    pub fn for_editor(text: &str) -> io::Result<Self> {
        let reason = match Self::parse(text) {
            Ok(doc) => return Ok(doc),
            Err(e) => e.to_string(),
        };
        let script = super::script::Script::parse(text)?;
        super::host::check_source(text)?;
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let mut nodes = Vec::new();
        for entry in script.entries {
            let root = nodes.len();
            for (index, span) in std::iter::once(entry.span).chain(entry.lines).enumerate() {
                let start = starts
                    .get(span.line.saturating_sub(1))
                    .copied()
                    .unwrap_or(text.len());
                let end = starts.get(span.line).copied().unwrap_or(text.len());
                let label = if index == 0 {
                    entry.name.clone()
                } else {
                    text[start..end].trim().chars().take(48).collect()
                };
                nodes.push(Node {
                    span,
                    access: None,
                    port: (index == 0 && entry.name != "tick").then(|| entry.name.clone()),
                    label: format!("L{} · {label}", span.line),
                    inputs: vec![],
                    outputs: if index == 0 {
                        entry.parameters.clone()
                    } else {
                        vec![]
                    },
                    binding: None,
                    mutable: false,
                    assignment: None,
                    range: start..end,
                    ends: vec![end],
                    inline_else: None,
                    parent: if index == 0 {
                        None
                    } else {
                        Some((nodes.len() - 1, 0))
                    },
                    depth: if index == 0 { 1 } else { 2 },
                    column: index,
                    row: root,
                });
            }
        }
        let mut result = Self {
            text: script.text,
            nodes,
            requests: script.requests,
            declarations: vec![],
            event_declarations: BTreeMap::new(),
            header: 0,
            end: text.len(),
            ports: script.ports,
            variables: BTreeMap::new(),
            defs: BTreeMap::new(),
            anchors: vec![],
            source_only: Some(reason),
        };
        result.anchors = super::marks::anchors(&result);
        Ok(result)
    }
    pub fn parse(text: &str) -> io::Result<Self> {
        if text.len() > LIMIT
            || text.matches(['{', '(']).count() > 128
            || text
                .matches(['!', '-', '+', '*', '/', '%', '&', '|', '<', '>', '?'])
                .count()
                > 160
        {
            return Err(invalid("Source exceeds 32 KiB or expression too complex"));
        }
        let doc = xrack_parser::parse(text).map_err(error)?;
        if !doc.records.is_empty() {
            return Err(invalid("Use source view for record declarations"));
        }
        let (handlers, ports) = contract(&doc)?;
        let tokens = xrack_parser::format_tokens(text).map_err(error)?;
        let variables = super::variables::discover(text, &doc, &tokens)?;
        let mut view = Ranges {
            source: text,
            ports: &ports,
            variables: &variables,
            tokens: &tokens,
            last_end: 0,
            nodes: vec![],
        };
        let header = view.until("{")?.end;
        let token = |t: &FormatToken| &text[t.offset..t.offset + t.byte_len];
        let mut event_declarations = BTreeMap::new();
        let mut subscriptions = BTreeMap::new();
        for (i, prefix) in tokens.windows(4).enumerate() {
            let name = token(&prefix[1]);
            if token(&prefix[0]) == "signal"
                && token(&prefix[2]) == "("
                && ports.get(name).is_some_and(|p| p.event)
            {
                let end = tokens[i + 3..]
                    .iter()
                    .find(|t| token(t) == ";")
                    .ok_or_else(|| invalid("Missing signal terminator"))?;
                event_declarations
                    .insert(name.to_owned(), prefix[0].offset..end.offset + end.byte_len);
            }
            if token(&prefix[0]) == "on" && name == "root" && token(&prefix[2]) == "." {
                subscriptions.insert(token(&prefix[3]), i);
            }
        }
        let mut row = 0;
        for method in handlers {
            let key = view.nodes.len();
            if key >= MAX_NODES {
                return Err(invalid("Graph limit 128 nodes"));
            }
            let event = method.signal_source.is_some();
            let start = if event {
                let index = *subscriptions
                    .get(method.name.as_str())
                    .filter(|_| event_declarations.contains_key(&method.name))
                    .ok_or_else(|| invalid("Missing event source range"))?;
                view.tokens = &tokens[index..];
                view.exact("on")?.start
            } else {
                loop {
                    let at = view.until("function")?.start;
                    let name = view.next()?;
                    if &view.source[name] == "tick" {
                        break at;
                    }
                }
            };
            view.until("{")?;
            view.nodes.push(Node {
                span: method.span,
                access: None,
                port: event.then(|| method.name.clone()),
                label: if event {
                    format!("Event  ·  {}", method.name)
                } else {
                    "Each frame  ·  tick".into()
                },
                inputs: vec![],
                outputs: method.parameters.clone(),
                binding: None,
                mutable: false,
                assignment: None,
                range: start..start,
                ends: vec![],
                inline_else: None,
                parent: None,
                depth: 1,
                column: 0,
                row,
            });
            let scope = method
                .parameters
                .iter()
                .enumerate()
                .map(|(i, name)| (name.clone(), (key, i)))
                .collect();
            let (end, next) = view.block(&method.statements, scope, (key, 0), 2, row, false)?;
            view.nodes[key].ends.push(end);
            view.nodes[key].range.end = end + 1;
            row = next;
        }
        let end = tokens
            .iter()
            .rev()
            .find(|t| &text[t.offset..t.offset + t.byte_len] == "}")
            .ok_or_else(|| invalid("Missing component closing brace"))?
            .offset;
        let defs = super::functions::discover(text, &tokens)?;
        if defs.len() != ports.values().filter(|p| p.pure).count()
            || defs
                .keys()
                .any(|name| !ports.get(name).is_some_and(|p| p.pure))
        {
            return Err(invalid("Pure function signature mismatch"));
        }
        let declarations: Vec<_> = doc.components[0]
            .members
            .iter()
            .filter_map(|member| match member {
                Member::Callback(cb) if fields::valid_declaration(cb) || cb.signal => {
                    Some(cb.name.clone())
                }
                _ => None,
            })
            .collect();
        let mut requests = Vec::new();
        for node in &view.nodes {
            for access in node
                .access
                .iter()
                .chain(node.inputs.iter().flat_map(|i| &i.reads))
            {
                if !declarations.contains(&access.channel()) {
                    return Err(io::Error::other(format!(
                        "L{} · Missing declaration {}",
                        node.span.line,
                        access.declaration()
                    )));
                }
                if !requests.contains(access) {
                    requests.push(access.clone());
                }
            }
        }
        let mut doc = Self {
            source_only: None,
            anchors: Vec::new(),
            text: text.into(),
            nodes: view.nodes,
            defs,
            ports,
            end,
            header,
            declarations,
            event_declarations,
            variables,
            requests,
        };
        doc.anchors = super::marks::anchors(&doc);
        Ok(doc)
    }
    pub fn assignment_after(&self, key: usize) -> io::Result<String> {
        let node = self.node(key)?;
        let name = node
            .binding
            .as_ref()
            .filter(|_| node.mutable)
            .map(|r| &self.text[r.clone()])
            .or(node.assignment.as_deref())
            .ok_or_else(|| invalid("Select a mutable local or an assignment"))?;
        self.add(key, 0, &format!("{name} = {name};"))
    }
    pub fn local(&self) -> io::Result<String> {
        (1..=MAX_NODES + 1)
            .map(|i| format!("value{i}"))
            .find(|name| {
                !self.variables.contains_key(name)
                    && !self.nodes.iter().any(|n| n.outputs.contains(name))
            })
            .ok_or_else(|| invalid("Too many variables"))
    }
    pub fn add_field(
        &self,
        key: usize,
        pin: usize,
        access: &Access,
        statement: &str,
    ) -> io::Result<String> {
        let mut text = self.add(key, pin, statement)?;
        if !self.declarations.contains(&access.channel()) {
            text.insert_str(self.header, &format!("\n    {}", access.declaration()));
        }
        Ok(text)
    }
    pub fn node(&self, i: usize) -> io::Result<&Node> {
        self.nodes
            .get(i)
            .ok_or_else(|| invalid("Node changed, Select again"))
    }
}

/// An editor splice replaces exactly one expression. Use the same XRack
/// lexer as the compiler so delimiter-looking text inside a quoted value
/// cannot change expression boundaries. Parsing here never resolves assets.
pub(super) fn check_expression(value: &str) -> io::Result<()> {
    let bad = || invalid("Enter a single XRack expression");
    if value.is_empty()
        || value.len() > LIMIT
        || value.contains(['\n', '\r'])
        || value.matches(['{', '(']).count() > 128
        || value
            .matches(['!', '-', '+', '*', '/', '%', '&', '|', '<', '>', '?'])
            .count()
            > 160
    {
        return Err(bad());
    }
    const START: &str = "component Candidate inherits Object { function probe() { let data = ";
    let text = format!("{START}{value}; }} }}");
    let from = START.len();
    let until = from + value.len();
    let tokens = xrack_parser::format_tokens(&text).map_err(|_| bad())?;
    let mut cursor = from;
    let mut depth = 0usize;
    for token in tokens
        .into_iter()
        .filter(|t| t.offset >= from && t.offset < until)
    {
        let end = token.offset + token.byte_len;
        if end > until || !text[cursor..token.offset].trim().is_empty() {
            return Err(bad());
        }
        match &text[token.offset..end] {
            "(" => depth += 1,
            ")" => depth = depth.checked_sub(1).ok_or_else(bad)?,
            "," if depth == 0 => return Err(bad()),
            "{" | "}" | ";" => return Err(bad()),
            _ => {}
        }
        cursor = end;
    }
    if cursor != until || depth != 0 {
        return Err(bad());
    }
    Ok(())
}

#[test]
fn expression_edits_distinguish_text_punctuation_from_argument_boundaries() -> io::Result<()> {
    let text = EXAMPLE
        .replace(
            "public function tick",
            "callback play-clip(name:string,restart:bool);\n    public function tick",
        )
        .replace(
            "let angle = frame * 2 % 360;",
            "root.play-clip(\"Run\", true);\n        let angle = frame * 2 % 360;",
        );
    let graph = Projection::parse(&text)?;
    let label = r#""Run, left (fast); // stage""#;
    let changed = graph.replace(1, &[(0, label)])?;
    assert_eq!(changed, text.replace("\"Run\"", label));
    let next = Projection::parse(&changed)?;
    assert_eq!(&changed[next.nodes[1].inputs[1].text.clone()], "true");
    for invalid in [
        r#""Run", false"#,
        r#""Run"); root.drive.emit(2,2); root.play-clip("Idle""#,
        r#""Run" /*extra*/"#,
        "x)",
        "(y",
        "",
        "true; let other = 2",
    ] {
        assert!(graph.replace(1, &[(0, invalid)]).is_err(), "{invalid}");
    }
    Ok(())
}

impl Projection {
    pub fn replace(&self, key: usize, changes: &[(usize, &str)]) -> io::Result<String> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        let mut text = self.text.clone();
        let node = self.node(key)?;
        let mut edits = changes.to_vec();
        edits.sort_unstable_by_key(|e| e.0);
        if edits.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(invalid("Each input can be replaced only once"));
        }
        for &(index, value) in edits.iter().rev() {
            let slot = node
                .inputs
                .get(index)
                .ok_or_else(|| invalid("No such input"))?;
            let value = value.trim();
            check_expression(value)?;
            text.replace_range(slot.text.clone(), value);
        }
        Ok(text)
    }
    pub fn insertion(&self, key: usize, pin: usize) -> io::Result<(usize, usize)> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        let n = self.node(key)?;
        let (mut at, indent) = n.insert(pin)?;
        // The entry output inserts before the first statement. A branch
        // output appends before the corresponding closing brace.
        if n.parent.is_none()
            && let Some(first) = self.nodes.get(key + 1).filter(|c| c.parent.is_some())
        {
            at = first.range.start;
        }
        Ok((at, indent))
    }
    // Materialization has no AST changes. Recompute source offsets before
    // the splice so a move across two chains cannot consume either brace.
    fn braced(&self, key: usize, pin: usize) -> io::Result<Option<Self>> {
        let n = self.node(key)?;
        let child = match pin {
            2 => n.inline_else,
            0 if n.parent.is_some_and(|(parent, pin)| {
                pin == 2 && self.nodes[parent].inline_else == Some(key)
            }) =>
            {
                Some(key)
            }
            _ => None,
        };
        let Some(child) = child else {
            return Ok(None);
        };
        let child = self.node(child)?;
        let mut text = self.text.clone();
        let indent = "    ".repeat(child.depth - 1);
        text.insert_str(child.range.end, &format!("\n{indent}}}"));
        text.insert_str(child.range.start, &format!("{{\n{indent}    "));
        Self::parse(&text).map(Some)
    }
    pub fn add_output(
        &self,
        key: usize,
        pin: usize,
        channel: &str,
        statement: &str,
    ) -> io::Result<String> {
        let fields = match channel {
            "pose" => "yaw: int, scale: int",
            "tilt" => "pitch: int, roll: int",
            "drive" => "vx: int, vz: int",
            _ => return Err(invalid("Unknown actor output")),
        };
        let mut text = self.add(key, pin, statement)?;
        if !self.declarations.iter().any(|name| name == channel) {
            text.insert_str(self.header, &format!("\n    signal {channel}({fields});"));
        }
        Ok(text)
    }
    pub fn add(&self, key: usize, pin: usize, body: &str) -> io::Result<String> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        if let Some(doc) = self.braced(key, pin)? {
            return doc.add(key, pin, body);
        }
        let (at, depth) = self.insertion(key, pin)?;
        let indent = "    ".repeat(depth);
        let code = body.replace('\n', &format!("\n{indent}"));
        let mut text = self.text.clone();
        if pin == 2 && self.nodes[key].branch() && at == self.nodes[key].range.end {
            let closing = "    ".repeat(depth - 1);
            text.insert_str(at, &format!(" else {{\n{indent}{code}\n{closing}}}"));
        } else if self.nodes[key].parent.is_some() && pin == 0 {
            text.insert_str(at, &format!("\n{indent}{code}"));
        } else {
            let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
            if text[line..at].trim().is_empty() {
                text.insert_str(line, &format!("{indent}{code}\n"));
            } else {
                let after = "    ".repeat(
                    if self.nodes[key].parent.is_none()
                        && self.nodes.get(key + 1).is_some_and(|n| n.parent.is_some())
                    {
                        depth
                    } else {
                        depth - 1
                    },
                );
                text.insert_str(at, &format!("\n{indent}{code}\n{after}"));
            }
        }
        Ok(text)
    }
    /// Copy only the selected statement, including its nested blocks. A
    /// local definition needs a fresh name in its enclosing scope. Never
    /// replace matching identifiers in the initializer or in comments.
    pub fn duplicate(&self, key: usize) -> io::Result<(String, usize)> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        if let Some(doc) = self.braced(key, 0)? {
            return doc.duplicate(key);
        }
        let n = self.node(key)?;
        if n.parent.is_none() {
            return Err(invalid("Cannot duplicate entry nodes"));
        }
        let mut body = self.text[n.range.clone()].to_owned();
        if let Some(name) = &n.binding {
            body.replace_range(
                name.start - n.range.start..name.end - n.range.start,
                &self.local()?,
            );
        }
        let mut text = self.text.clone();
        text.insert_str(n.range.end, &format!("\n{}{body}", "    ".repeat(n.depth)));
        let copy = self
            .nodes
            .iter()
            .take_while(|s| s.range.start < n.range.end)
            .count();
        Ok((text, copy))
    }
    pub fn guard(&self, key: usize) -> io::Result<String> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        if let Some(doc) = self.braced(key, 0)? {
            return doc.guard(key);
        }
        let n = self.node(key)?;
        if n.parent.is_none() {
            return Err(invalid("Entry nodes cannot move inside conditions"));
        }
        let mut text = self.text.clone();
        let body = self.text[n.range.clone()].replace('\n', "\n    ");
        let indent = "    ".repeat(n.depth);
        text.replace_range(
            n.range.clone(),
            &format!("if true {{\n{indent}    {body}\n{indent}}} else {{\n{indent}}}"),
        );
        Ok(text)
    }
    pub fn remove(&self, key: usize, destination: Option<(usize, usize)>) -> io::Result<String> {
        if self.source_only.is_some() {
            return Err(invalid("Edit this component in source view"));
        }
        if let Some(doc) = self.braced(key, 0)? {
            return doc.remove(key, destination);
        }
        if let Some((k, p)) = destination
            && let Some(doc) = self.braced(k, p)?
        {
            return doc.remove(key, destination);
        }
        let n = self.node(key)?;
        if key == 0 || n.parent.is_none() && destination.is_some() {
            return Err(invalid("Cannot move or remove entry tick Function"));
        }
        let mut range = n.range.clone();
        let line = self.text[..range.start].rfind('\n').map_or(0, |i| i + 1);
        if self.text[line..range.start].trim().is_empty()
            && self.text[range.end..].starts_with('\n')
        {
            range.start = line;
            range.end += 1;
        }
        let mut text = if let Some((k, p)) = destination {
            let (at, _) = self.insertion(k, p)?;
            if k == key
                || n.range.contains(&at)
                || (k != 0 && n.range.contains(&self.node(k)?.range.start))
            {
                return Err(invalid("Cannot connect to self or a child branch"));
            }
            let code =
                self.text[n.range.clone()].replace(&format!("\n{}", "    ".repeat(n.depth)), "\n");
            let result = self.add(k, p, &code)?;
            if at < range.start {
                let delta = result.len() - self.text.len();
                range = range.start + delta..range.end + delta;
            }
            result
        } else {
            self.text.clone()
        };
        // An event has two disjoint source spans. Never remove the
        // declarations or other handlers between them.
        if n.parent.is_none()
            && let Some(declaration) = n
                .port
                .as_ref()
                .and_then(|name| self.event_declarations.get(name))
        {
            let mut declaration = declaration.clone();
            if declaration.start < range.start {
                std::mem::swap(&mut declaration, &mut range);
            }
            text.replace_range(declaration, "");
        }
        text.replace_range(range, "");
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_declarations_are_independent_of_handler_order() -> io::Result<()> {
        let text = r#"export component ActorLogic inherits Object {
            signal group-message(name: string, value: int);
            // Preserve this unrelated declaration and its following handler.
            signal motion-rejected(state: int);
            signal pose(yaw: int, scale: int);
            on root.motion-rejected(state) => { root.pose.emit(state,100); }
            public function tick(frame: int, hp: int) { root.pose.emit(frame,100); }
            on root.group-message(name, value) => { root.pose.emit(value,100); }
        }"#;
        let doc = Projection::parse(text)?;
        assert_eq!(
            doc.event(2).map(|p| p.name.as_str()),
            Some("motion-rejected")
        );
        assert_eq!(doc.event(4).map(|p| p.name.as_str()), Some("group-message"));
        let removed = doc.remove(4, None)?;
        assert!(!removed.contains("group-message"));
        assert!(removed.contains("Preserve this unrelated declaration"));
        let next = Projection::parse(&removed)?;
        assert_eq!(next.nodes.len(), 4);
        let edited = next.add(2, 0, "root.pose.emit(8,100);")?;
        assert_eq!(Projection::parse(&edited)?.nodes.len(), 5);
        for invalid in [
            text.replace("root.group-message", "root.missing"),
            text.replace(
                "root.group-message(name, value)",
                "root.group-message(name)",
            ),
            text.replace(
                "root.group-message(name, value)",
                "root.motion-rejected(state)",
            ),
            text.replace(
                "on root.group-message(name, value) => { root.pose.emit(value,100); }",
                "",
            ),
            text.replace("on root.group-message", "on other.group-message"),
        ] {
            assert!(Projection::parse(&invalid).is_err());
            assert!(super::super::script::Script::parse(&invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn missing_else_is_materialized_only_when_a_false_wire_is_used() -> io::Result<()> {
        let text = EXAMPLE.replace(
            "} else {\n            root.pose.emit(angle, 100);\n        }",
            "} // keep this comment",
        );
        assert!(!text.contains("else"));
        let graph = Projection::parse(&text)?;
        assert_eq!(graph.text, text);
        assert!(graph.nodes[2].branch());
        let yes = graph.add(2, 1, "root.tilt.emit(0, 3);")?;
        assert!(!yes.contains("else"));
        assert_eq!(Projection::parse(&yes)?.nodes[4].parent, Some((3, 0)));
        let no = graph.add(2, 2, "root.drive.emit(1, 0);")?;
        assert!(no.contains("} else {"));
        assert!(no.contains("} // keep this comment"));
        let extended = Projection::parse(&no)?;
        assert_eq!(extended.nodes[4].parent, Some((2, 2)));
        let second = extended.add(2, 2, "root.drive.emit(2, 1);")?;
        assert_eq!(second.matches("else").count(), 1);
        assert_eq!(Projection::parse(&second)?.nodes[5].parent, Some((4, 0)));
        Ok(())
    }

    #[test]
    fn nested_guards_can_receive_an_existing_statement() -> io::Result<()> {
        let text=EXAMPLE.replace("let angle = frame * 2 % 360;", "let angle = frame * 2 % 360;\n        if frame > 0 { if hp > 0 { root.drive.emit(1, 2); } }");
        let doc = Projection::parse(&text)?;
        assert_eq!(doc.nodes[5].parent, Some((2, 0)));
        let moved = doc.remove(4, Some((2, 2)))?;
        let parsed = Projection::parse(&moved)?;
        assert_eq!(parsed.nodes[4].parent, Some((2, 2)));
        assert_eq!(moved.matches("drive.emit").count(), 1);
        assert!(parsed.remove(2, Some((3, 2))).is_err());
        Ok(())
    }
    #[test]
    fn chained_guards_preserve_source_and_splice_inside_the_correct_arm() -> io::Result<()> {
        let text = EXAMPLE.replace("} else {", "} else /* short branch */ if hp < 75 {\n            root.tilt.emit(4,0);\n        } else if frame > 4 {");
        let graph = Projection::parse(&text)?;
        assert_eq!(graph.text, text);
        assert_eq!(graph.nodes.len(), 8);
        assert_eq!(graph.nodes[4].parent, Some((2, 2)));
        assert_eq!(graph.nodes[6].parent, Some((4, 2)));
        assert_eq!(&text[graph.nodes[6].inputs[0].text.clone()], "frame > 4");
        let edit = graph.replace(4, &[(0, "hp <= 60")])?;
        assert_eq!(edit, text.replace("hp < 75", "hp <= 60"));
        let top = graph.add(2, 2, "root.drive.emit(4,1);")?;
        assert!(top.contains("else /* short branch */ {"));
        assert!(top.contains("else if frame > 4"));
        let checked = Projection::parse(&top)?;
        assert_eq!(checked.nodes[8].parent, Some((4, 0)));
        assert_eq!(graph.add(4, 0, "root.drive.emit(4,1);")?, top);
        let middle = Projection::parse(&graph.add(4, 2, "root.tilt.emit(2,1);")?)?;
        assert_eq!(middle.nodes[8].parent, Some((6, 0)));
        let last = Projection::parse(&graph.add(6, 2, "root.tilt.emit(2,1);")?)?;
        assert_eq!(last.nodes[8].parent, Some((6, 2)));
        let (twice, copy) = graph.duplicate(4)?;
        let twice = Projection::parse(&twice)?;
        assert_eq!(twice.nodes[copy].parent, Some((4, 0)));
        let removed = Projection::parse(&graph.remove(4, None)?)?;
        assert_eq!(removed.nodes.len(), 4);
        let moved = Projection::parse(&graph.remove(3, Some((4, 2)))?)?;
        assert_eq!(moved.nodes.last().and_then(|n| n.parent), Some((5, 0)));
        assert!(graph.remove(4, Some((6, 2))).is_err());
        let guarded = Projection::parse(&graph.guard(4)?)?;
        assert_eq!(guarded.nodes[4].parent, Some((2, 2)));
        Ok(())
    }
}
