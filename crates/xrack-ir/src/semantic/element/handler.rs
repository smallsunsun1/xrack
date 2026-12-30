//! Validate allowed member kinds and resolve handler parameter scopes.
use super::super::{
    BTreeSet, Diagnostic, LoweredMember, Member, Result, Scope, Type, ast, builtins, check_name,
    control_event, discarded_call, event_parameters, event_return_type, expression_as, fail, ir,
    is_window, linked_action_owns_handler, named_binding, native_dialog, non_exclusive_group,
    scene_repeater_delegate, statement_block,
};
use super::MemberContext;
impl<'a> MemberContext<'a, '_> {
    pub(super) fn check_member(self, m: &Member) -> Result<()> {
        let Self {
            kind,
            members,
            instance,
            scroll_control,
            attached_scroll,
            ..
        } = self;
        if scroll_control
            && matches!(m, Member::Element(child) if !matches!(child.ty.as_str(), "ScrollTrack" | "ScrollThumb"))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts ScrollTrack and ScrollThumb children"),
            );
        }
        if attached_scroll && matches!(m, Member::Handler(h) if control_event(kind, &h.name)) {
            return fail(
                m.span(),
                "handle scrolling on the target viewport with scrolled()",
            );
        }
        if kind == "ButtonGroup" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "ButtonGroup only accepts property bindings and selected(value)",
            );
        }
        if kind == "ButtonGroup"
            && non_exclusive_group(members)
            && matches!(m, Member::Handler(handler) if handler.name == "selected")
        {
            return fail(
                m.span(),
                "selected(value) requires an exclusive ButtonGroup",
            );
        }
        if kind == "Action" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Action only accepts property bindings and activated()",
            );
        }
        if kind == "ActionGroup"
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
            && !matches!(m, Member::Element(child) if child.ty == "Action")
        {
            return fail(
                m.span(),
                "ActionGroup only accepts bindings, Actions and activated(value)",
            );
        }
        if matches!(kind, "SoundEffect" | "MeshLoader3D")
            && !matches!(m, Member::Binding(b) if !b.two_way)
            && !(kind == "MeshLoader3D"
                && matches!(m, Member::Property(property)
                    if builtins::scene_mount_property(&property.name).is_some()))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts one-way property bindings"),
            );
        }
        if matches!(kind, "Timer" | "FrameAnimation" | "GameClock")
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and its clock handler"),
            );
        }
        if native_dialog(kind) && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and result handlers"),
            );
        }
        if kind == "SecondaryWindow" && !matches!(m, Member::Binding(_) | Member::Element(_)) {
            return fail(
                m.span(),
                "SecondaryWindow only accepts visibility and a Window instance",
            );
        }
        if kind == "Shortcut" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Shortcut only accepts bindings and activation handlers",
            );
        }
        if instance
            && !matches!(
                m,
                Member::Binding(_) | Member::Handler(_) | Member::States(_)
            )
        {
            return fail(
                m.span(),
                "a component instance body only supports inputs, layout bindings, states, and callback handlers",
            );
        }
        Ok(())
    }
    pub(super) fn lower_handler(
        self,
        h: &'a ast::Handler,
        scope: &Scope<'_>,
        handlers: &mut BTreeSet<&'a String>,
        lowered: &mut Vec<LoweredMember>,
    ) -> Result<()> {
        let Self {
            kind,
            id,
            members,
            owner,
            virtual_delegate,
            root,
            combo,
            has_action,
            ..
        } = self;
        if has_action && linked_action_owns_handler(&h.name) {
            return fail(h.span, "activation handler belongs to the linked Action");
        }
        let Some(event) =
            builtins::ItemKind::from_name(kind).and_then(|kind| kind.declaration().event(&h.name))
        else {
            return fail(h.span, format!("unknown event `{kind}.{}`", h.name));
        };
        if h.name == "styled-edited"
            && !named_binding(members, "styled-content").is_some_and(|b| b.two_way)
        {
            return fail(
                h.span,
                "styled-edited requires a two-way styled-content binding",
            );
        }
        let close_requested = is_window(kind) && h.name == "close-requested";
        let gamepad_changed = is_window(kind) && h.name == builtins::GAMEPAD_CHANGED;
        let application_state_changed =
            is_window(kind) && h.name == builtins::APPLICATION_STATE_CHANGED;
        let leave_requested = kind == "StackPage" && h.name == "leave-requested";
        let scrolled = matches!(h.name.as_str(), "scrolled" | "flicked");
        let row_link_event = kind == "StyledText"
            && matches!(h.name.as_str(), "link-activated" | "link-hovered")
            && scope.repeat_source.is_some();
        if (close_requested || gamepad_changed || application_state_changed) && !root {
            return fail(
                h.span,
                format!("{} requires the component's root Window", h.name),
            );
        }
        if id.is_none()
            && !virtual_delegate
            && !matches!(kind, "MenuItem" | "Shortcut")
            && !close_requested
            && !gamepad_changed
            && !application_state_changed
            && !(builtins::push_button(kind)
                && named_binding(members, "checkable").is_some()
                && matches!(h.name.as_str(), "clicked" | "toggled"))
            && !row_link_event
            && !(root && (scrolled || builtins::indexed_selector(kind)))
            && !(root
                && matches!(
                    kind,
                    "ListView"
                        | "GridView"
                        | "StandardListView"
                        | "SwipeView"
                        | "SwipeDelegate"
                        | "TabBar"
                        | "Calendar"
                        | "MonthGrid"
                        | "TimePicker"
                        | "TimePickerPopup"
                        | "DatePickerPopup"
                        | "ColorPickerPopup"
                        | "FontPickerPopup"
                        | "StackView"
                        | "TreeView"
                        | "TableView"
                        | "StandardTableView"
                        | "TextEdit"
                        | "TextArea"
                        | "Dialog"
                        | "Drawer"
                        | "SplitView"
                        | "RangeSlider"
                        | "Dial"
                        | "DoubleSpinBox"
                        | "SearchField"
                        | "Tumbler"
                        | "PathView"
                        | "DelayButton"
                        | "CheckBox"
                        | "GroupBox"
                        | "Expander"
                        | "FocusScope"
                        | "WheelHandler"
                        | "HoverHandler"
                        | "TouchArea"
                ))
        {
            return fail(
                h.span,
                "elements with handlers require an id (`name := Button { ... }`)",
            );
        }
        let scene_parameters = if matches!(
            event.parameters,
            xrack_syntax::item_schema::EventParameters::SceneDelegate
        ) {
            let delegate = scene_repeater_delegate(members).ok_or_else(|| Diagnostic {
                span: h.span,
                message: "invalid Repeater3D delegate".into(),
            })?;
            Some(builtins::scene_repeater_event_types(delegate))
        } else {
            None
        };
        let parameter_types = if let Some(types) = &scene_parameters {
            types.as_slice()
        } else if let Some(types) = event.fixed_parameters(h.parameters.len()) {
            types
        } else {
            event_parameters(
                kind,
                &h.name,
                combo.as_ref().map(|combo| &combo.value_type),
                h.span,
            )?
        };
        if h.parameters.len() != parameter_types.len() {
            let message = if kind == "Area2D" && h.name == "area-crossed" {
                "event area-crossed expects a string tag, an int handle and an optional float fraction".into()
            } else if parameter_types.is_empty() {
                format!("event {} takes no parameters", h.name)
            } else if kind == "Repeater3D" {
                format!(
                    "event {} expects an int index and a {} handle",
                    h.name,
                    parameter_types[1].name()
                )
            } else if kind == "GameClock" {
                "event step expects delta: float, elapsed: float and tick: int".into()
            } else if kind == "FrameAnimation" {
                "event triggered expects frame-time: float, elapsed-time: float and current-frame: int".into()
            } else if kind == "RangeSlider" {
                format!("event {} expects two float parameters", h.name)
            } else if matches!(
                h.name.as_str(),
                "current-cell-changed" | "column-moved" | "tab-moved" | "page-moved"
            ) {
                format!("event {} expects two int parameters", h.name)
            } else if h.name == "tab-close-requested" {
                "event tab-close-requested expects an int index and a string value".into()
            } else if gamepad_changed {
                format!(
                    "event {} expects {} parameters",
                    h.name,
                    parameter_types.len()
                )
            } else if h.name == "row-moved" {
                "event row-moved expects three int parameters".into()
            } else if kind == "StackView" {
                format!("event {} expects a string page and an int depth", h.name)
            } else if leave_requested {
                "event leave-requested expects a string destination and a bool removing flag".into()
            } else {
                format!(
                    "event {} expects one {} parameter",
                    h.name,
                    parameter_types[0].name()
                )
            };
            return fail(h.span, message);
        }
        let parameters = h
            .parameters
            .iter()
            .zip(parameter_types)
            .map(|(name, ty)| {
                check_name(name, h.span)?;
                Ok(ast::Parameter {
                    name: name.clone(),
                    ty: ty.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if !handlers.insert(&h.name) {
            return fail(h.span, "duplicate event handler");
        }
        let mut handler_scope = scope.clone();
        let hit_test = kind == "TouchArea" && h.name == "hit-test";
        handler_scope.effects_allowed = !hit_test;
        let row_button_event =
            builtins::push_button(kind) && matches!(h.name.as_str(), "clicked" | "toggled");
        if !virtual_delegate && !row_button_event && !row_link_event {
            handler_scope.parameters.clear();
            handler_scope.parameter_sites.clear();
            handler_scope.slot_aliases.clear();
        }
        handler_scope.record_handler_parameters(h);
        handler_scope.parameters.extend(
            parameters
                .iter()
                .map(|parameter| (parameter.name.clone(), parameter.ty.clone())),
        );
        handler_scope.return_type = event_return_type(kind, &h.name);
        let mut body = statement_block(&h.statements, &mut handler_scope, owner)?;
        let result = if let Some(ty) = handler_scope.return_type.clone() {
            if let Some(expr) = &h.result {
                Some(expression_as(expr, &handler_scope, owner, ty)?)
            } else if crate::semantic::statements::always_returns(&h.statements) {
                Some(crate::semantic::default(ty, h.span))
            } else {
                let message = if ty == Type::Bool {
                    format!("{} must return a bool", h.name)
                } else {
                    "input handlers must return EventResult.accept or EventResult.reject".into()
                };
                return fail(h.span, message);
            }
        } else {
            if let Some(expr) = &h.result {
                body.push(discarded_call(expr, &handler_scope, owner)?);
            }
            None
        };
        lowered.push(LoweredMember::Handler(ir::Callback {
            signal: false,
            method: false,
            observation: None,
            private: false,
            name: h.name.clone(),
            parameters,
            body,
            span: h.span,
            result,
            pure: false,
            alias: None,
            has_handler: true,
            composed_body: handler_scope.caller_lexical_scope(owner) != 0,
        }));
        Ok(())
    }
}
