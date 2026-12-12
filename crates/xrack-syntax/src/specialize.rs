//! Resolve file-local type aliases and specialize generic declarations before
//! module linking. The downstream IR and both backends see ordinary XR types.
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, Diagnostic>;
type Arguments = BTreeMap<String, String>;

#[derive(Clone)]
enum Template {
    Record(RecordDef),
    Component(Component),
}

#[derive(Default)]
struct Specializer {
    templates: BTreeMap<String, (Vec<String>, Template)>,
    aliases: BTreeMap<String, (String, Span)>,
    resolving: BTreeSet<String>,
    instances: BTreeMap<String, String>,
    records: Vec<RecordDef>,
    components: Vec<Component>,
}

fn error(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        span,
        message: message.into(),
    }
}

// These spellings come from typeArguments and typeParameters, so the grammar
// has already checked nesting, separators and individual identifiers.
fn application(name: &str) -> Option<(&str, Vec<&str>)> {
    let (base, args) = name.strip_suffix('>')?.split_once('<')?;
    let mut depth = 0;
    let args = args
        .split(|ch| match ch {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth -= 1;
                false
            }
            ',' => depth == 0,
            _ => false,
        })
        .collect();
    Some((base, args))
}

pub fn expand(
    doc: &mut Document,
    aliases: Vec<(String, String, Span)>,
    library: Document,
) -> Result<()> {
    let mut env = Specializer::default();
    let mut names = BTreeSet::new();
    for (name, target, span) in aliases {
        if Type::parse(&name).is_some() || !names.insert(name.clone()) {
            return Err(error(
                span,
                format!("duplicate or reserved type alias {name}"),
            ));
        }
        env.aliases.insert(name, (target, span));
    }
    let source = std::mem::take(&mut doc.records)
        .into_iter()
        .map(Template::Record)
        .chain(
            std::mem::take(&mut doc.components)
                .into_iter()
                .map(Template::Component),
        );
    let builtins = library
        .records
        .into_iter()
        .map(Template::Record)
        .chain(library.components.into_iter().map(Template::Component));
    for (definition, builtin) in source
        .map(|d| (d, false))
        .chain(builtins.map(|d| (d, true)))
    {
        let (name, span) = match &definition {
            Template::Record(r) => (&r.name, r.span),
            Template::Component(c) => (&c.name, c.span),
        };
        let Some((base, params)) = application(name) else {
            if env.aliases.contains_key(name) {
                return Err(error(span, format!("duplicate declaration {name}")));
            }
            names.insert(name.clone());
            match definition {
                Template::Record(record) => doc.records.push(record),
                Template::Component(component) => doc.components.push(component),
            }
            continue;
        };
        if !names.insert(base.to_owned()) {
            if builtin {
                continue;
            }
            return Err(error(span, format!("duplicate template {base}")));
        }
        let mut unique = BTreeSet::new();
        if params
            .iter()
            .any(|param| Type::parse(param).is_some() || !unique.insert(*param))
        {
            return Err(error(span, "duplicate or reserved type parameter"));
        }
        let params = params.into_iter().map(str::to_owned).collect();
        env.templates.insert(base.to_owned(), (params, definition));
    }
    let empty = Arguments::new();
    for (name, (_, span)) in env.aliases.clone() {
        env.resolve(&name, &empty, span)?;
    }
    for record in &mut doc.records {
        env.record(record, &empty)?;
    }
    for component in &mut doc.components {
        env.component(component, &empty)?;
    }
    doc.records.extend(env.records);
    doc.components.extend(env.components);
    Ok(())
}

impl Specializer {
    fn resolve(&mut self, name: &str, substitutions: &Arguments, span: Span) -> Result<String> {
        if let Some(concrete) = substitutions.get(name) {
            return Ok(concrete.clone());
        }
        if let Some(inner) = name.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let item = self.resolve(inner, substitutions, span)?;
            return Ok(format!("[{item}]"));
        }
        if let Some((target, site)) = self.aliases.get(name).cloned() {
            if !self.resolving.insert(name.into()) {
                return Err(error(site, format!("cyclic type alias {name}")));
            }
            let result = self.resolve(&target, &Arguments::new(), site);
            self.resolving.remove(name);
            return result;
        }
        let Some((base, raw)) = application(name) else {
            if self.templates.contains_key(name) {
                return Err(error(span, format!("{name} requires type arguments")));
            }
            return Ok(name.into());
        };
        let Some((parameters, definition)) = self.templates.get(base).cloned() else {
            return Err(error(span, format!("unknown generic declaration {base}")));
        };
        if raw.len() != parameters.len() {
            return Err(error(
                span,
                format!("{base} expects {} type arguments", parameters.len()),
            ));
        }
        if self.resolving.len() >= 32 {
            return Err(error(span, "type specialization nesting limit exceeded"));
        }
        let arguments = raw
            .into_iter()
            .map(|arg| self.resolve(arg, substitutions, span))
            .collect::<Result<Vec<_>>>()?;
        let signature = format!("{}<{}>", base, arguments.join(","));
        if let Some(symbol) = self.instances.get(&signature) {
            return Ok(symbol.clone());
        }
        if self.instances.len() >= 1024 || signature.len() > 4096 {
            return Err(error(span, "type specialization limit exceeded"));
        }
        let mut symbol = format!("XrType{}_{base}", base.len());
        for argument in &arguments {
            let part = argument.replace('[', "List_").replace(']', "_");
            symbol.push_str(&format!("_{}_{part}", part.len()));
        }
        self.instances.insert(signature.clone(), symbol.clone());
        self.resolving.insert(signature.clone());
        let bindings = parameters.into_iter().zip(arguments).collect();
        match definition {
            Template::Record(mut record) => {
                record.name = symbol.clone();
                self.record(&mut record, &bindings)?;
                self.records.push(record);
            }
            Template::Component(mut component) => {
                component.name = symbol.clone();
                self.component(&mut component, &bindings)?;
                self.components.push(component);
            }
        }
        self.resolving.remove(&signature);
        Ok(symbol)
    }

    fn ty(&mut self, ty: &mut Type, args: &Arguments, span: Span) -> Result<()> {
        if let Type::Record(name) | Type::RecordList(name) = ty {
            let concrete = self.resolve(name, args, span)?;
            *ty = if matches!(ty, Type::RecordList(_)) {
                Type::from_source(&format!("[{concrete}]"))
            } else {
                Type::from_source(&concrete)
            };
        }
        Ok(())
    }

    fn record(&mut self, record: &mut RecordDef, args: &Arguments) -> Result<()> {
        for field in record.fields.iter_mut().chain(
            record
                .variants
                .iter_mut()
                .flat_map(|variant| &mut variant.fields),
        ) {
            self.ty(&mut field.ty, args, field.type_span)?;
        }
        Ok(())
    }

    fn component(&mut self, component: &mut Component, args: &Arguments) -> Result<()> {
        component.base = self.resolve(&component.base, args, component.base_span)?;
        self.members(&mut component.members, args)
    }

    fn members(&mut self, members: &mut [Member], args: &Arguments) -> Result<()> {
        for member in members {
            match member {
                Member::Property(p) => {
                    self.ty(&mut p.ty, args, p.type_span)?;
                    if let Some(expr) = &mut p.value {
                        self.expr(expr, args)?;
                    }
                }
                Member::Callback(c) => {
                    for parameter in &mut c.parameters {
                        self.ty(&mut parameter.ty, args, c.span)?;
                    }
                    if let Some(ty) = &mut c.return_type {
                        self.ty(ty, args, c.span)?;
                    }
                }
                Member::Handler(h) => {
                    self.statements(&mut h.statements, args)?;
                    if let Some(expr) = &mut h.result {
                        self.expr(expr, args)?;
                    }
                }
                Member::Binding(b) => self.expr(&mut b.value, args)?,
                Member::Element(e) => {
                    e.ty = self.resolve(&e.ty, args, e.type_span)?;
                    if let Some(repeat) = &mut e.repeat {
                        self.expr(&mut repeat.model, args)?;
                    }
                    if let Some(guard) = &mut e.condition {
                        self.expr(guard, args)?;
                    }
                    if let Some(branch) = &mut e.view_match {
                        self.expr(&mut branch.selector, args)?;
                        if let Some(test) = &mut branch.guard {
                            self.expr(test, args)?;
                        }
                    }
                    self.members(&mut e.members, args)?;
                }
                Member::SlotFill { members, .. } => self.members(members, args)?,
                Member::Animation(animation) => self.animation(animation, args)?,
                Member::States(states) => {
                    for state in &mut states.states {
                        if let Some(test) = &mut state.when {
                            self.expr(test, args)?;
                        }
                        for change in &mut state.changes {
                            self.expr(&mut change.value, args)?;
                        }
                        for transition in &mut state.transitions {
                            for animation in &mut transition.animations {
                                self.animation(animation, args)?;
                            }
                        }
                    }
                }
                Member::Children(_) | Member::SlotMarker { .. } => {}
            }
        }
        Ok(())
    }

    fn animation(&mut self, animation: &mut Animation, args: &Arguments) -> Result<()> {
        for option in &mut animation.options {
            if let AnimationValue::Expression(expr) = &mut option.value {
                self.expr(expr, args)?;
            }
        }
        Ok(())
    }

    fn statements(&mut self, statements: &mut [Statement], args: &Arguments) -> Result<()> {
        for statement in statements {
            match statement {
                Statement::Jump { value, .. } => {
                    if let Some(value) = value {
                        self.expr(value, args)?;
                    }
                }
                Statement::Let {
                    ty, value, span, ..
                } => {
                    if let Some(ty) = ty {
                        self.ty(ty, args, *span)?;
                    }
                    self.expr(value, args)?;
                }
                Statement::For {
                    iteration, body, ..
                } => {
                    self.expr(&mut iteration.model, args)?;
                    self.statements(body, args)?;
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.expr(condition, args)?;
                    self.statements(then_body, args)?;
                    self.statements(else_body, args)?;
                }
                Statement::Assignment(s) => self.expr(&mut s.value, args)?,
                Statement::Match { selector, arms, .. } => {
                    self.expr(selector, args)?;
                    for (_, body) in arms {
                        self.statements(body, args)?;
                    }
                }
                Statement::Call(call) => {
                    for arg in &mut call.arguments {
                        self.expr(arg, args)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn expr(&mut self, expr: &mut Expr, args: &Arguments) -> Result<()> {
        use ExprKind::*;
        match &mut expr.kind {
            Record { name, fields, base } => {
                *name = self.resolve(name, args, expr.span)?;
                for field in fields {
                    self.expr(&mut field.value, args)?;
                }
                if let Some(base) = base {
                    self.expr(base, args)?;
                }
            }
            EnumValue { name, fields, .. } => {
                *name = self.resolve(name, args, expr.span)?;
                for field in fields {
                    self.expr(&mut field.value, args)?;
                }
            }
            Match { selector, arms } => {
                self.expr(selector, args)?;
                for arm in arms {
                    self.expr(&mut arm.result, args)?;
                }
            }
            Array(items) => {
                for item in items {
                    self.expr(item, args)?;
                }
            }
            Call(call) => {
                for item in &mut call.arguments {
                    self.expr(item, args)?;
                }
            }
            Translation { arguments, .. } => {
                for item in arguments {
                    self.expr(&mut item.value, args)?;
                }
            }
            LinearGradient { stops, .. } | RadialGradient { stops, .. } => {
                for stop in stops {
                    self.expr(&mut stop.color, args)?;
                }
            }
            Lambda { body, .. } => self.expr(body, args)?,
            Unary { value, .. } => self.expr(value, args)?,
            Binary { left, right, .. } => {
                self.expr(left, args)?;
                self.expr(right, args)?;
            }
            Conditional { condition, yes, no } => {
                self.expr(condition, args)?;
                self.expr(yes, args)?;
                self.expr(no, args)?;
            }
            _ => {}
        }
        Ok(())
    }
}
