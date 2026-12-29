//! Presentation of compiler-resolved members at the active edit site.
use super::{FUNCTION, Index, Items, PROPERTY, anchor_completion_allowed, completion_type_name};
use xrack_ir::{
    builtin_schema::{
        self as schema, BuiltinSpec, EventParameters, MethodSpec, PropertyType, ReadKind,
    },
    semantic,
};
use xrack_syntax::builtins::{self, ItemKind};

impl<'a> Index<'a> {
    fn choice_context(&self, scope: usize) -> schema::ChoiceModel {
        use schema::ChoiceModel;
        if self
            .bound
            .get(&scope)
            .is_some_and(|bindings| bindings.contains_key("count"))
        {
            return ChoiceModel::Count;
        }
        if !self.combo_models.contains_key(&scope) {
            return ChoiceModel::Missing;
        }
        match self.choice_model_item(scope).0 {
            Some(xrack_syntax::ast::Type::String) => ChoiceModel::Strings,
            Some(xrack_syntax::ast::Type::Record(_)) => ChoiceModel::Records,
            _ => ChoiceModel::Unknown,
        }
    }

    pub(super) fn item_context(&self, owner: usize) -> schema::ItemContext {
        schema::ItemContext {
            model: self.choice_context(owner),
            writable_styled_content: self.writable_styled_content.contains(&owner),
            non_exclusive: self.non_exclusive.contains(&owner),
            repeated: self
                .ancestors(owner)
                .any(|s| !self.scopes[s].repeat_model.is_empty()),
            effects_allowed: true,
        }
    }

    pub(super) fn property_type(
        &self,
        scope: usize,
        property: &schema::PropertySpec,
    ) -> Option<xrack_syntax::ast::Type> {
        let role = (property.type_rule == PropertyType::ValueRole)
            .then(|| self.choice_value_type(scope))
            .flatten();
        property.resolved_type(role.as_ref()).cloned()
    }

    pub(super) fn event_types(
        &self,
        scope: usize,
        event: &schema::EventSpec,
    ) -> Option<Vec<xrack_syntax::ast::Type>> {
        match event.parameters {
            EventParameters::Fixed(types) => Some(types.to_vec()),
            EventParameters::ChoiceValue => Some(vec![self.choice_value_type(scope)?]),
            EventParameters::SceneDelegate => Some(self.scene_repeater_event_types(scope)?.into()),
        }
    }

    /// User components inherit spatial operations, but do not expose the
    /// implementation details of their root control to callers.
    pub(super) fn builtin_methods(
        &self,
        owner: usize,
        name: &'a str,
        effects_allowed: bool,
    ) -> impl Iterator<Item = &'static MethodSpec> {
        let kind = self.builtin_base(name);
        let context = schema::ItemContext {
            effects_allowed,
            ..self.item_context(owner)
        };
        let direct = kind.is_some_and(|kind| kind.name() == name);
        kind.and_then(schema::get)
            .into_iter()
            .flat_map(|spec| &spec.methods)
            .filter(move |m| {
                (direct || m.inherited) && kind.is_some_and(|k| context.permits_method(k, m))
            })
    }
}

pub(super) fn bindings(
    index: &Index<'_>,
    scope: usize,
    items: &mut Items<'_>,
    spec: &BuiltinSpec,
    animation: bool,
    mesh_attachment_allowed: bool,
) {
    let existing = index.bound.get(&scope);
    let has = |name: &str| existing.is_some_and(|v| v.contains_key(name));
    let model = index.item_context(scope);
    let role = std::cell::OnceCell::new();
    for property in &spec.properties {
        let name = property.name();
        if property.type_rule == PropertyType::Target(semantic::BindingTarget::ActionGroup)
            && matches!(
                index.scopes[index.scopes[scope].parent].role,
                super::Role::Element {
                    kind: "ActionGroup",
                    ..
                }
            )
        {
            continue;
        }
        if !property.access.bindable
            || !model.permits_binding(spec.kind, name)
            || !anchor_completion_allowed(index, scope, name)
            || name == "parent-node" && !mesh_attachment_allowed && spec.kind.is_spatial_visual()
            || index.action_links.contains(&scope) && semantic::linked_action_owns_property(name)
            || name == "current-index" && index.value_navigation.contains(&scope)
            || animation && !property.access.animatable
        {
            continue;
        }
        if !animation && (has(name) || semantic::conflicts_with_binding(spec.kind, name, has)) {
            continue;
        }
        let role = if property.type_rule == PropertyType::ValueRole {
            role.get_or_init(|| index.choice_value_type(scope)).as_ref()
        } else {
            None
        };
        items.add(name, PROPERTY, &property.type_label(role));
    }
}

pub(super) fn handlers(
    index: &Index<'_>,
    scope: usize,
    items: &mut Items<'_>,
    spec: Option<&BuiltinSpec>,
) {
    let Some(spec) = spec else { return };
    let context = index.item_context(scope);
    for event in &spec.events {
        let name = event.name;
        if !context.permits_event(event.parameters) {
            continue;
        }
        if index
            .handled
            .get(&scope)
            .is_some_and(|v| v.contains_key(name))
            || index.action_links.contains(&scope) && semantic::linked_action_owns_handler(name)
        {
            continue;
        }
        let types = index.event_types(scope, event);
        let params = types.as_deref();
        let labels = params
            .map(|types| event.parameter_labels(types))
            .unwrap_or_default();
        let detail = match params {
            None if matches!(event.parameters, EventParameters::SceneDelegate) => {
                "event handler (index, item)".into()
            }
            None => "event handler · value-role".into(),
            Some(types)
                if !labels.is_empty()
                    && (spec.kind.is_timer()
                        || name == builtins::GAMEPAD_CHANGED
                        || matches!(
                            event.route,
                            xrack_syntax::item_schema::EventRoute::Area
                                | xrack_syntax::item_schema::EventRoute::Spatial
                        )
                        || matches!(event.parameters, EventParameters::SceneDelegate)) =>
            {
                event.signature(types)
            }
            Some(types) => {
                let mut text = "event handler".to_owned();
                if !types.is_empty() {
                    text.push_str(&format!(
                        " ({})",
                        types
                            .iter()
                            .map(completion_type_name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                if let Some(ty) = &event.result {
                    text.push_str(&format!(" -> {}", completion_type_name(ty)));
                }
                text
            }
        };
        items.handler(name, &detail, params, &labels, event.result.as_ref());
    }
}

pub(super) fn receiver<'a>(
    index: &Index<'a>,
    owner: usize,
    kind: &'a str,
    effects_allowed: bool,
    statement: bool,
    items: &mut Items<'_>,
) {
    for method in index.builtin_methods(owner, kind, effects_allowed) {
        if statement || method.signature.result.is_some() {
            let sig = method.signature;
            items.add(sig.name, FUNCTION, &sig.signature());
        }
    }
    if index.value_navigation.contains(&owner) {
        items.add(
            "current-index",
            PROPERTY,
            "read-only int · index of current-value",
        );
    }
    let Some(spec) = schema::named(kind) else {
        if semantic::geometry_owner(kind)
            && (index.declared_component(kind).is_some()
                || index.imported_members.contains_key(kind))
        {
            for name in [
                "layout-x",
                "layout-y",
                "layout-width",
                "layout-height",
                "window-bounds-x",
                "window-bounds-y",
                "window-bounds-width",
                "window-bounds-height",
                "layout-ready",
            ] {
                if let Some(ty) = semantic::geometry_property(name) {
                    items.add(name, PROPERTY, &format!("read-only {}", ty.name()));
                }
            }
            if let Some(base) = index.builtin_base(kind).and_then(schema::get) {
                for property in &base.properties {
                    let name = property.name();
                    if builtins::scene_node_pose_property_for(base.kind, name).is_some()
                        || (base.kind == ItemKind::Camera2D && name == "screen-center")
                    {
                        items.add(name, PROPERTY, &format!("read-only {}", property.ty.name()));
                    }
                }
            }
        }
        return;
    };
    let model = index.item_context(owner);
    let role = index.choice_value_type(owner);
    for p in &spec.properties {
        if !model.permits_read(spec.kind, p.name()) {
            continue;
        }
        let Some(read) = p.access.readable else {
            continue;
        };
        let name = p.name();
        let ty = completion_type_name(&p.ty);
        let detail = match read {
            ReadKind::Input => ty.to_string(),
            ReadKind::Committed => format!("committed {ty}"),
            ReadKind::Offset => "effective length · supports two-way binding".into(),
            ReadKind::Effective if p.type_rule == PropertyType::ValueRole => {
                role.as_ref().map_or_else(
                    || "effective value · model value-role".into(),
                    |ty| format!("effective {} · model value-role", ty.name()),
                )
            }
            ReadKind::Effective
                if name == "checked"
                    && (semantic::button_checked_property(kind, name)
                        || semantic::radio_checked_property(kind, name)) =>
            {
                "effective bool · selected state".into()
            }
            ReadKind::Effective
                if matches!(spec.kind, ItemKind::ScrollBar | ItemKind::ScrollIndicator) =>
            {
                "effective float · normalized range".into()
            }
            ReadKind::Effective => format!("effective {ty}"),
            ReadKind::ReadOnly if semantic::range_position_property(kind, name) => {
                "read-only float · normalized position".into()
            }
            ReadKind::ReadOnly if semantic::scroll_visual_property(kind, name) => {
                "read-only float · normalized thumb geometry".into()
            }
            ReadKind::ReadOnly if semantic::scroll_state_property(kind, name) => {
                "read-only bool · scroll interaction".into()
            }
            ReadKind::ReadOnly if name == "count" && spec.kind.is_navigation_group() => {
                "read-only int · number of navigation items".into()
            }
            ReadKind::ReadOnly if name == "selected-view-index" => {
                "read-only int · displayed selection position".into()
            }
            ReadKind::ReadOnly
                if name == "active" && semantic::navigation_active_property(kind, name) =>
            {
                "read-only bool · active page".into()
            }
            ReadKind::ReadOnly if builtins::scene_texture_size_axis(name).is_some() => {
                "read-only int · offscreen texture pixels".into()
            }
            ReadKind::ReadOnly if name == "input-validity" => "read-only InputValidity".into(),
            ReadKind::ReadOnly if name == "acceptable-input" => {
                "read-only bool · valid for submission".into()
            }
            ReadKind::ReadOnly if spec.kind == ItemKind::ButtonGroup && name == "check-state" => {
                "CheckState · non-exclusive groups".into()
            }
            ReadKind::ReadOnly => format!("read-only {ty}"),
        };
        items.add(name, PROPERTY, &detail);
    }
}
