//! Resolve owners, lexical scopes, member declarations, and source references.

use super::*;

impl<'a> Scope<'a> {
    pub(super) fn reference(
        &self,
        usage: Span,
        spelling: &str,
        segment: usize,
        declaration: Span,
        name: &str,
    ) {
        if let Some(references) = &self.references {
            references.borrow_mut().push(SymbolReference {
                usage,
                spelling: spelling.into(),
                segment,
                declaration,
                name: name.into(),
            });
        }
    }

    pub(super) fn member_reference(
        &self,
        usage: Span,
        spelling: &str,
        owner: &str,
        declaration: Span,
        name: &str,
    ) {
        if let Some((receiver, member)) = spelling.split_once('.') {
            if !matches!(receiver, "root" | "self") {
                let source = receiver
                    .split_once('@')
                    .map_or(receiver, |(source, _)| source);
                let spelling = format!("{source}.{member}");
                self.reference(usage, &spelling, 0, self.owners[owner].span, source);
                self.reference(usage, &spelling, 1, declaration, name);
                return;
            }
            self.reference(usage, spelling, 1, declaration, name);
        } else {
            self.reference(usage, spelling, 0, declaration, name);
        }
    }

    pub(super) fn record_handler_parameters(&mut self, handler: &ast::Handler) {
        for name in &handler.parameters {
            self.slot_aliases.remove(name);
            self.enum_locals.remove(name);
        }
        if self.references.is_some() {
            self.parameter_sites.extend(
                handler
                    .parameters
                    .iter()
                    .cloned()
                    .zip(handler.parameter_spans.iter().copied()),
            );
        }
    }

    pub(super) fn callback_info(&self, owner: &str, name: &str) -> Option<&ResolvedCallback> {
        let element = self.owners.get(owner)?;
        let (component, owner) = if element.instance {
            if !element.callbacks.contains_key(name) {
                return None;
            }
            (element.kind.as_str(), "root")
        } else {
            (self.component_name, owner)
        };
        self.callback_catalog
            .as_ref()?
            .get(&callback_key(component, owner, name))
    }

    pub(super) fn local_callbacks<'s>(
        &'s self,
        owner: &'s str,
    ) -> impl Iterator<Item = &'s ResolvedCallback> {
        self.callback_catalog
            .iter()
            .flat_map(|catalog| catalog.iter())
            .filter_map(move |((component, key, _), resolved)| {
                (component == self.component_name && key == owner).then_some(resolved)
            })
    }

    pub(super) fn record_type_reference(&self, ty: &Type, usage: Span) {
        if let Type::Record(name) | Type::RecordList(name) = ty
            && let Some(record) = self.records.get(name.as_ref())
        {
            self.reference(usage, "", 0, record.span, &record.name);
        }
    }

    pub(super) fn checked_type(&self, ty: &Type, span: Span) -> Result<()> {
        if matches!(ty, Type::Percent | Type::GradientStop) {
            return fail(span, format!("{} is an internal value type", ty.name()));
        }
        if let Type::Record(name) | Type::RecordList(name) = ty
            && !self.records.contains_key(name.as_ref())
        {
            return fail(span, format!("unknown record type `{name}`"));
        }
        Ok(())
    }

    fn lexical_scope(&self, owner: &str) -> usize {
        self.owners[owner]
            .placement
            .map_or(0, |placement| placement.lexical_scope)
    }

    pub(super) fn caller_lexical_scope(&self, current: &str) -> usize {
        self.caller_scope
            .as_ref()
            .map_or_else(|| self.lexical_scope(current), |(caller, _)| caller.scope)
    }

    // A component flattened by @children still owns its private members.
    // Listeners supplied by the parent run in the parent's lexical scope.
    pub(super) fn is_external_access(&self, current: &str, owner: &str) -> bool {
        let scope = &self.owners[owner];
        scope.instance
            || scope.placement.is_some_and(|placement| {
                placement.caller.is_some()
                    && self.caller_lexical_scope(current) != placement.lexical_scope
            })
    }

    fn caller_owner<'b>(&'b self, owner: &'b str) -> &'b str {
        match &self.caller_scope {
            Some((caller, destination)) if destination == owner => &caller.owner,
            _ => owner,
        }
    }

    pub(super) fn receiver<'b>(&'b self, current: &'b str, prefix: &'b str) -> Option<&'b str> {
        if prefix == "self" {
            return Some(self.caller_owner(current));
        }
        let (source, global_name) = prefix.split_once('@').unwrap_or((prefix, prefix));
        let prefix = source;
        let scope = self.caller_lexical_scope(current);
        let names = self.placement_names.get(scope);
        if prefix == "root" {
            return Some(names.map_or("root", |names| names.root.as_str()));
        }
        if let Some(key) = names.and_then(|names| names.ids.get(prefix)) {
            return Some(key);
        }
        if scope == 0
            && self.owners.get(prefix).is_some_and(|target| {
                target.placement.is_none_or(|placement| {
                    placement
                        .caller
                        .as_ref()
                        .map_or(placement.lexical_scope, |caller| caller.0)
                        == 0
                })
            })
        {
            return Some(prefix);
        }
        if self.global && global_name == self.component_name {
            return Some("root");
        }
        self.owners
            .get_key_value(&format!("__global_{global_name}"))
            .map(|(key, _)| key.as_str())
    }

    pub(super) fn lexical_parent<'b>(&'b self, owner: &'b str) -> Option<&'b str> {
        let element = &self.owners[owner];
        if let Some((caller, _)) = &self.caller_scope
            && caller.owner == owner
        {
            return Some(&caller.parent);
        }
        match element.placement {
            Some(placement) => placement.lexical_parent.as_deref(),
            None => element.parent.as_deref(),
        }
    }

    pub(super) fn for_caller(&self, owner: &str, member: &str) -> Option<Self> {
        let placement = self.owners[owner].placement?;
        let caller = placement.caller_members.get(member)?;
        let mut scope = self.clone();
        scope.caller_scope = Some((caller, owner.into()));
        Some(scope)
    }

    pub(super) fn member_owner<'b>(
        &'b self,
        current: &'b str,
        reference: &'b str,
        kind: &str,
        span: Span,
        contains: impl Fn(&Owner<'a>, &str) -> bool,
    ) -> Result<(&'b str, &'b str)> {
        if let Some((prefix, name)) = reference.split_once('.') {
            let owner = self.receiver(current, prefix).ok_or_else(|| Diagnostic {
                span,
                message: format!("unknown element id `{prefix}`"),
            })?;
            Ok((owner, name))
        } else {
            let mut owner = self.caller_owner(current);
            loop {
                let scope = &self.owners[owner];
                if contains(scope, reference) {
                    return Ok((owner, reference));
                }
                owner = self.lexical_parent(owner).ok_or_else(|| Diagnostic {
                    span,
                    message: format!("unknown {kind} `{reference}`"),
                })?;
            }
        }
    }

    pub(super) fn property(
        &self,
        current: &str,
        reference: &str,
        write: bool,
        span: Span,
    ) -> Result<(ir::PropertyRef, Type)> {
        if write
            && (self.stack_read(current, reference, span).is_some()
                || self.table_sort_read(current, reference, span)?.is_some()
                || self.table_history_read(current, reference, span)?.is_some()
                || self
                    .table_selection_read(current, reference, span)?
                    .is_some()
                || self.window_read(current, reference, span).is_some()
                || self.check_group_read(reference, span)?.is_some()
                || self.action_group_read(current, reference, span)?.is_some()
                || self.native_dialog_read(current, reference, span).is_some()
                || self.mesh_loader_read(current, reference, span).is_some()
                || self.image_playback_read(current, reference, span).is_some()
                || self.media_read(current, reference, span).is_some()
                || self.text_validation(current, reference, span)?.is_some()
                || self.viewport_read(current, reference, span)?.is_some()
                || self
                    .scroll_control_read(current, reference, span)?
                    .is_some()
                || self.geometry_read(current, reference, span)?.is_some()
                || self.game_clock_read(current, reference, span).is_some()
                || self.area_2d_read(current, reference, span)?.is_some()
                || self.gesture_read(current, reference, span)?.is_some()
                || self.split_resizing(current, reference, span)?.is_some()
                || self.control_state_read(current, reference, span)?.is_some()
                || self.focus_read(current, reference, span)?.is_some())
        {
            return fail(span, format!("property `{reference}` is read-only"));
        }
        let (owner, name) =
            self.member_owner(current, reference, "property", span, |scope, name| {
                scope.properties.contains_key(name)
            })?;
        let scope = &self.owners[owner];
        let p = scope.properties.get(name).ok_or_else(|| Diagnostic {
            span,
            message: format!("unknown property `{reference}`"),
        })?;
        let external = self.is_external_access(current, owner);
        if external && p.visibility == "private" {
            return fail(span, format!("property `{reference}` is private"));
        }
        let loader_read_only = (scope.properties.contains_key(LOADER_SELECTED)
            || scope.properties.contains_key(LOADER_SOURCE))
            && matches!(
                p.name.as_str(),
                "status" | LOADER_SELECTED | LOADER_SOURCE | LOADER_ASYNC
            );
        if write
            && (loader_read_only
                || p.mode == ast::PropertyMode::Formula
                || (scope.instance
                    && named_binding(scope.members, name)
                        .is_some_and(|binding| !binding.two_way && !binding.initial))
                || (external && p.visibility == "out")
                || (!external && p.visibility == "in"))
        {
            return fail(
                span,
                format!("property `{reference}` is read-only in this scope"),
            );
        }
        if !loader_read_only {
            self.member_reference(span, reference, owner, p.span, &p.name);
        }
        Ok((
            ir::PropertyRef {
                owner: owner.into(),
                name: name.into(),
            },
            p.ty.clone(),
        ))
    }
}
