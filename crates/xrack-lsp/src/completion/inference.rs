//! Resolve model roles, binding types, repeaters, and event parameters.

use super::*;

impl<'a> Index<'a> {
    pub(super) fn combo_option_data(
        &self,
        scope: usize,
    ) -> Option<(Option<Type>, Option<PathBuf>)> {
        let template = self.ancestors(scope).find(|&id| {
            matches!(
                self.scopes[id].role,
                Role::Element {
                    kind: "ComboOption" | "TumblerOption" | "PathViewOption",
                    ..
                }
            )
        })?;
        let parent = self.scopes[template].parent;
        if matches!(
            self.scopes[template].role,
            Role::Element {
                kind: "TumblerOption" | "PathViewOption",
                ..
            }
        ) && !self.combo_models.contains_key(&parent)
        {
            return Some((Some(Type::Int), None));
        }
        Some(self.choice_model_item(parent))
    }

    pub(super) fn choice_model_item(&self, combo: usize) -> (Option<Type>, Option<PathBuf>) {
        match self.combo_models.get(&combo) {
            Some(ComboModelHint::Reference(owner, member)) => {
                let typed = match owner {
                    Some("root") => self
                        .component(combo)
                        .and_then(|id| self.typed_member(id, member)),
                    Some("self") => self.typed_member(combo, member),
                    Some(owner) => self
                        .named_element(combo, owner)
                        .and_then(|id| self.typed_member(id, member)),
                    None => self
                        .ancestors(combo)
                        .find_map(|id| self.typed_member(id, member)),
                };
                typed.map_or((None, None), |(ty, file)| (ty.list_item(), file))
            }
            Some(ComboModelHint::RecordLiteral(record)) => {
                (Some(Type::Record((*record).into())), None)
            }
            Some(ComboModelHint::Unresolved) => (None, None),
            Some(ComboModelHint::Strings) | None => (Some(Type::String), None),
        }
    }

    pub(super) fn infer_choice_roles(&mut self, tokens: &'a [Token<'a>]) {
        let tokens: Vec<_> = tokens
            .iter()
            .filter(|token| token.code() || token.quoted())
            .collect();
        for window in tokens.windows(3) {
            let [role, colon, field] = window else {
                continue;
            };
            if !matches!(colon.text, ":" | "<-")
                || !field.quoted()
                || !matches!(role.text, "text-role" | "value-role")
            {
                continue;
            }
            let owner = self.scope_at(role.range.start);
            if !self.combo_models.contains_key(&owner) {
                continue;
            }
            if let Ok(field) = serde_json::from_str(field.text) {
                self.choice_roles.insert((owner, role.text), field);
            }
        }
    }

    pub(super) fn scene_repeater_event_types(&self, scope: usize) -> Option<[Type; 2]> {
        let delegate = self.scopes.iter().find_map(|candidate| {
            if candidate.parent == scope
                && !candidate.repeat_model.is_empty()
                && let Role::Element { kind, .. } = candidate.role
            {
                Some(kind)
            } else {
                None
            }
        })?;
        Some(builtins::scene_repeater_event_types(delegate))
    }

    pub(super) fn choice_value_type(&self, scope: usize) -> Option<Type> {
        let item = self.choice_model_item(scope).0;
        if self.combo_models.contains_key(&scope) && matches!(item, Some(Type::String)) {
            return Some(Type::String);
        }
        let Some(mut ty @ Type::Record(_)) = item else {
            return None;
        };
        let field = self
            .choice_roles
            .get(&(scope, "value-role"))
            .or_else(|| self.choice_roles.get(&(scope, "text-role")))
            .map_or("text", String::as_str);
        for name in field.split('.') {
            let Type::Record(record) = ty else {
                return None;
            };
            let fields = self
                .imported_members
                .get(record.as_ref())
                .map_or_else(|| self.record(&record), Vec::as_slice);
            ty = fields
                .iter()
                .find(|member| member.name == name)?
                .ty
                .clone()?;
        }
        Some(ty)
    }

    pub(super) fn component(&self, scope: usize) -> Option<usize> {
        self.ancestors(scope)
            .find(|&i| matches!(self.scopes[i].role, Role::Component { .. }))
    }

    pub(super) fn element(&self, scope: usize) -> Option<usize> {
        self.ancestors(scope).find(|&i| {
            matches!(
                self.scopes[i].role,
                Role::Element { .. } | Role::Component { .. }
            )
        })
    }

    pub(super) fn named_element(&self, scope: usize, name: &str) -> Option<usize> {
        let component = self.component(scope)?;
        self.scopes.iter().enumerate().find_map(|(i, s)| {
            (matches!(s.role, Role::Element { id: Some(id), .. } if id == name)
                && self.component(i) == Some(component))
            .then_some(i)
        })
    }

    pub(super) fn builtin_namespace_visible(&self, scope: usize, namespace: &str) -> bool {
        self.named_element(scope, namespace).is_none()
            && !self.ancestors(scope).any(|id| {
                self.scopes[id]
                    .members
                    .iter()
                    .any(|member| member.kind == VARIABLE && member.name == namespace)
            })
    }

    pub(super) fn builtin_receiver(
        &self,
        scope: usize,
        tokens: &[&Token<'_>],
        member: usize,
    ) -> Option<&'static str> {
        let receiver = member.checked_sub(2)?;
        let namespace = tokens.get(receiver)?.text;
        if tokens[member - 1].text != "."
            || (receiver > 0 && tokens[receiver - 1].text == ".")
            || !self.builtin_namespace_visible(scope, namespace)
        {
            return None;
        }
        builtins::NAMESPACES
            .iter()
            .copied()
            .find(|name| *name == namespace)
    }

    pub(super) fn declared_component(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .position(|s| matches!(s.role, Role::Component { name: n, .. } if n == name))
    }

    pub(super) fn record(&self, name: &str) -> &[Member] {
        self.scopes
            .iter()
            .find(|s| matches!(s.role, Role::Record { name: n, .. } if n == name))
            .map(|s| s.members.as_slice())
            .or_else(|| {
                let (alias, fields) = self.imported_record.as_ref()?;
                (*alias == name).then_some(fields.as_slice())
            })
            .unwrap_or_default()
    }

    pub(super) fn infer_repeat_items(&mut self, code: &[&Token<'_>], loops: bool) {
        for i in 1..self.scopes.len() {
            let scope = &self.scopes[i];
            if scope.repeat_model.is_empty() || matches!(scope.role, Role::StatementBlock) != loops
            {
                continue;
            }
            let Some(binding) = code.get(scope.header.start + 1) else {
                continue;
            };
            let parent = scope.parent;
            let ty = match scope.repeat_model.as_slice() {
                [owner, ".", field] => {
                    let owner = match *owner {
                        "root" => self.component(parent),
                        "self" => self.element(parent),
                        id => self.named_element(parent, id),
                    };
                    owner.and_then(|owner| self.typed_member(owner, field))
                }
                [count] if count.parse::<i64>().is_ok() => Some((Type::Int, None)),
                [name] => self
                    .ancestors(parent)
                    .find_map(|i| self.typed_member(i, name)),
                _ => None,
            };
            if let Some((ty, file)) = ty {
                let item_type = ty.repeat_item();
                if let Some(item_type) = item_type
                    && let Some(item) = self.scopes[i]
                        .members
                        .iter_mut()
                        .find(|member| member.range == binding.range)
                {
                    item.ty = Some(item_type);
                    item.type_file = file;
                }
            }
        }
    }

    pub(super) fn typed_member(&self, scope: usize, name: &str) -> Option<(Type, Option<PathBuf>)> {
        let member = self
            .members(scope, false)
            .into_iter()
            .find(|member| member.name == name);
        if let Some(member) =
            member.and_then(|member| Some((member.ty.clone()?, member.type_file.clone())))
        {
            return Some(member);
        }
        let kind = match self.scopes[scope].role {
            Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
            _ => return None,
        };
        xrack_ir::builtin_schema::named(kind)
            .and_then(|spec| spec.property(name))
            .and_then(|p| match p.type_rule {
                xrack_ir::builtin_schema::PropertyType::ValueRole => self.choice_value_type(scope),
                _ => Some(p.ty.clone()),
            })
            .or_else(|| self.spatial_pose_property(kind, name))
            .map(|ty| (ty, None))
    }

    fn local_binding_type(
        &self,
        scope: usize,
        declaration: &[&Token<'_>],
    ) -> Option<(Type, Option<PathBuf>)> {
        if let [colon, annotation @ ..] = declaration
            && colon.text == ":"
        {
            return Some((read_type(annotation)?, None));
        }
        let [equals, receiver, dot, method, open, arguments @ ..] = declaration else {
            return None;
        };
        if equals.text != "=" || dot.text != "." || open.text != "(" {
            return None;
        }
        let mut depth = 1;
        let closing = arguments.iter().position(|token| {
            match token.text {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        if closing + 1 != arguments.len() {
            return None;
        }
        let owner = match receiver.text {
            "root" => self.component(scope),
            "self" => self.element(scope),
            id => self.named_element(scope, id),
        }?;
        let callable = self
            .members(owner, false)
            .into_iter()
            .find(|member| member.kind == FUNCTION && member.name == method.text)?;
        Some((
            Type::from_source(callable.return_label.as_deref()?),
            callable.type_file.clone(),
        ))
    }

    pub(super) fn infer_local_bindings(
        &mut self,
        scope: usize,
        prior: &[&Token<'_>],
        items: &mut Items,
    ) {
        let end = prior
            .iter()
            .rposition(|token| token.text == ";")
            .unwrap_or(0);
        let mut seen = BTreeSet::new();
        for (start, keyword) in prior[..end].iter().enumerate().rev() {
            if keyword.text != "let" {
                continue;
            }
            let (binding, mutable) = match &prior[start + 1..end] {
                [marker, binding, operator, ..]
                    if marker.text == "mut" && matches!(operator.text, "=" | ":") =>
                {
                    (binding, true)
                }
                [binding, operator, ..] if matches!(operator.text, "=" | ":") => (binding, false),
                _ => continue,
            };
            let declaration_scope = self.scope_at(keyword.range.start);
            if !self
                .ancestors(scope)
                .any(|ancestor| ancestor == declaration_scope)
                || !seen.insert(binding.text)
            {
                continue;
            }
            let tail = &prior[start + 2 + usize::from(mutable)..=end];
            let terminator = tail
                .iter()
                .position(|token| token.text == ";")
                .unwrap_or(tail.len());
            let (ty, type_file) = self
                .local_binding_type(declaration_scope, &tail[..terminator])
                .map_or((None, None), |(ty, file)| (Some(ty), file));
            items.add(
                binding.text,
                VARIABLE,
                &ty.as_ref().map_or_else(
                    || {
                        if mutable {
                            "mutable local binding"
                        } else {
                            "immutable local binding"
                        }
                        .into()
                    },
                    Type::name,
                ),
            );
            self.scopes[declaration_scope].members.insert(
                0,
                Member {
                    name: binding.text.into(),
                    ty,
                    visibility: "private".into(),
                    kind: VARIABLE,
                    is_callback: false,
                    is_signal: false,
                    pure: false,
                    range: binding.range.clone(),
                    file: None,
                    type_file,
                    parameters: vec![],
                    parameter_labels: vec![],
                    return_label: None,
                    callback_alias: None,
                },
            );
        }
    }

    pub(super) fn builtin_base(&self, mut kind: &'a str) -> Option<builtins::ItemKind> {
        let mut visited = BTreeSet::new();
        while visited.insert(kind) {
            if let Some(&base) = self.imported_bases.get(kind) {
                return Some(base);
            }
            if let Some(item) = builtins::ItemKind::from_name(kind) {
                return Some(item);
            }
            let component = self.declared_component(kind)?;
            let Role::Component { base, .. } = self.scopes[component].role else {
                return None;
            };
            kind = base;
        }
        None
    }

    pub(super) fn spatial_pose_property(&self, kind: &'a str, name: &str) -> Option<Type> {
        builtins::scene_node_pose_property_for(self.builtin_base(kind)?, name)
    }

    pub(super) fn infer_handler_parameters(&mut self, code: &[&Token<'_>]) {
        for i in 1..self.scopes.len() {
            let scope = &self.scopes[i];
            if !matches!(scope.role, Role::Handler) {
                continue;
            }
            let (owner, name) = match &code[scope.header.clone()] {
                [keyword, target, dot, event, ..] if keyword.text == "on" && dot.text == "." => {
                    let Some(owner) = self.item_owner(scope.parent, target.text) else {
                        continue;
                    };
                    (owner, event.text)
                }
                [first, ..] => (scope.parent, first.text),
                [] => continue,
            };
            let signature = self
                .members(owner, false)
                .into_iter()
                .find(|member| (member.is_callback || member.is_signal) && member.name == name)
                .map(|member| (member.parameters.clone(), member.file.clone()));
            let signature = signature.or_else(|| {
                let kind = match self.scopes[scope.parent].role {
                    Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
                    _ => return None,
                };
                let event = xrack_ir::builtin_schema::named(kind)?.event(name)?;
                self.event_types(scope.parent, event)
                    .map(|types| (types, None))
            });
            if let Some((types, file)) = signature {
                for (parameter, ty) in self.scopes[i].members.iter_mut().zip(types) {
                    parameter.ty = Some(ty);
                    parameter.type_file = file.clone();
                }
            }
        }
    }

    pub(super) fn members(&self, scope: usize, public: bool) -> Vec<&Member> {
        let mut members = Vec::new();
        let mut scope = Some((scope, public));
        let mut seen = BTreeSet::new();
        while let Some((i, public)) = scope.filter(|(i, _)| seen.insert(*i)) {
            let current = &self.scopes[i];
            members.extend(
                current
                    .members
                    .iter()
                    .filter(|member| !public || member.visibility != "private"),
            );
            let base = match current.role {
                Role::Component { base, .. } | Role::Element { kind: base, .. } => base,
                _ => break,
            };
            scope = self.declared_component(base).map(|i| (i, true));
            if scope.is_none()
                && let Some(imported) = self.imported_members.get(base)
            {
                members.extend(imported);
            }
        }
        members
    }
}

pub(super) fn collection_members(kind: &str, head: &[&Token<'_>]) -> Vec<Member> {
    use xrack_parser::ast::Member as Decl;
    let Ok(library) = xrack_parser::collection_library() else {
        return vec![];
    };
    let Some(component) = library
        .components
        .iter()
        .find(|c| c.name.split_once('<').is_some_and(|(name, _)| name == kind))
    else {
        return vec![];
    };
    let Some((_, parameters)) = component
        .name
        .strip_suffix('>')
        .and_then(|name| name.split_once('<'))
    else {
        return vec![];
    };
    let Some(start) = head.iter().position(|token| token.text == "<") else {
        return vec![];
    };
    let arguments = split_types(&head[start + 1..head.len() - 1])
        .into_iter()
        .map(type_spelling);
    let bindings: BTreeMap<_, _> = parameters.split(',').zip(arguments).collect();
    let resolve = |ty: &Type| match ty {
        Type::Record(name) => bindings
            .get(name.as_ref())
            .cloned()
            .unwrap_or_else(|| name.to_string()),
        ty => completion_type_name(ty).into_owned(),
    };
    let mut members = Vec::new();
    for declaration in &component.members {
        let mut member = Member {
            name: String::new(),
            ty: None,
            visibility: "out".into(),
            kind: PROPERTY,
            is_callback: false,
            is_signal: false,
            pure: false,
            range: head[0].range.clone(),
            file: None,
            type_file: None,
            parameters: vec![],
            parameter_labels: vec![],
            return_label: None,
            callback_alias: None,
        };
        match declaration {
            Decl::Property(p) if p.visibility != "private" => {
                member.name = p.name.clone();
                member.visibility = p.visibility.clone();
                member.ty = Some(Type::from_source(&resolve(&p.ty)));
            }
            Decl::Callback(c) if !c.private => {
                member.name = c.name.clone();
                member.kind = FUNCTION;
                member.pure = c.pure;
                member.is_callback = !component
                    .members
                    .iter()
                    .any(|m| matches!(m, Decl::Handler(h) if h.name == c.name));
                member.return_label = c.return_type.as_ref().map(resolve);
                for parameter in &c.parameters {
                    let ty = resolve(&parameter.ty);
                    member
                        .parameter_labels
                        .push(format!("{}: {ty}", parameter.name));
                    member.parameters.push(Type::from_source(&ty));
                }
            }
            _ => continue,
        }
        members.push(member);
    }
    members
}

pub(super) fn split_types<'a, 'src>(tokens: &'a [&'a Token<'src>]) -> Vec<&'a [&'a Token<'src>]> {
    let mut depth = 0usize;
    tokens
        .split(|token| match token.text {
            "<" => {
                depth += 1;
                false
            }
            ">" => {
                depth = depth.saturating_sub(1);
                false
            }
            "," => depth == 0,
            _ => false,
        })
        .collect()
}

fn type_len(tokens: &[&Token<'_>]) -> Option<usize> {
    let first = tokens.first()?.text;
    if first == "[" {
        let end = 1 + type_len(&tokens[1..])?;
        return (tokens.get(end)?.text == "]").then_some(end + 1);
    }
    if !name(first) {
        return None;
    }
    if tokens.get(1).is_none_or(|token| token.text != "<") {
        return Some(1);
    }
    let mut end = 2;
    loop {
        end += type_len(tokens.get(end..)?)?;
        match tokens.get(end)?.text {
            ">" => return Some(end + 1),
            "," => end += 1,
            _ => return None,
        }
    }
}

pub(super) fn type_spelling(tokens: &[&Token<'_>]) -> String {
    tokens[..type_len(tokens).unwrap_or(0)]
        .iter()
        .map(|token| token.text)
        .collect()
}

pub(super) fn read_type(tokens: &[&Token<'_>]) -> Option<Type> {
    let spelling = type_spelling(tokens);
    (!spelling.is_empty()).then(|| Type::from_source(&spelling))
}

pub(super) fn property_type(tokens: &[&Token<'_>]) -> Option<(Type, usize)> {
    if tokens.first()?.text != "<" {
        return None;
    }
    let end = 1 + type_len(&tokens[1..])?;
    if tokens.get(end)?.text != ">" {
        return None;
    }
    Some((read_type(&tokens[1..end])?, end + 1))
}
