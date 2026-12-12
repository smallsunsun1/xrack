//! Lower control references and two-way bindings with element-wide conflict checks.
use super::super::{
    Diagnostic, ExprKind, LoweredMember, Member, Result, RowTemplate, Scope, Type, ast, builtins,
    control_binding_conflict, expression, expression_as, fail, focus_target_kind, ir,
    is_record_projection, linked_action_owns_property, named_binding, non_exclusive_group,
    nonvisual_element, picker_popup, row_editor_type, selection_list, text_input, viewport_kind,
    viewport_offset_property,
};
use super::{BindingTargets, MemberContext};
impl<'a> MemberContext<'a, '_> {
    pub(super) fn lower_control(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        targets: &mut BindingTargets<'a>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<bool> {
        let Self {
            kind,
            members,
            owner,
            action_group,
            combo,
            clipboard_parser,
            scroll_control,
            attached_scroll,
            ..
        } = self;
        if !targets.bindings.insert(b.name.as_str()) {
            return fail(b.span, format!("duplicate binding `{}`", b.name));
        }
        if let Some(membership) = action_group
            && (matches!(b.name.as_str(), "group" | "value")
                || b.name == "checked"
                    && !non_exclusive_group(scope.owners[&membership.group].members))
        {
            return Ok(true);
        }
        if matches!(kind, "Tumbler" | "PathView") {
            if b.name == "current-value" && combo.is_none() {
                return fail(
                    b.span,
                    format!("current-value requires a record {kind} model"),
                );
            }
            if b.name == "current-text" {
                return fail(b.span, format!("{kind} current-text is read-only"));
            }
        }
        if kind == "ActionGroup" && b.name == "current-value" && non_exclusive_group(members) {
            return fail(
                b.span,
                "ActionGroup current-value requires an exclusive group",
            );
        }
        if scroll_control && b.name == "target" {
            if !b.two_way
                && let ExprKind::Reference(target) = &b.value.kind
                && scope
                    .owners
                    .get(target)
                    .is_some_and(|element| !element.instance && viewport_kind(&element.kind))
            {
                scope.require_static_viewport(owner, b.span)?;
                scope.require_static_viewport(target, b.span)?;
                lowered.push(LoweredMember::ScrollTarget {
                    target: target.clone(),
                    span: b.span,
                });
                return Ok(true);
            }
            return fail(
                b.span,
                "target requires the id of a viewport in this component",
            );
        }
        if kind == "SplitView" && b.name == "fill-pane" {
            if !b.two_way
                && let ExprKind::Reference(target) = &b.value.kind
                && scope.owners.get(target).is_some_and(|pane| {
                    pane.parent.as_deref() == Some(owner)
                        && !pane.repeated
                        && !nonvisual_element(&pane.kind)
                        && !matches!(
                            pane.kind.as_str(),
                            "Menu" | "Tooltip" | "Dialog" | "Drawer" | "PopupWindow" | "Shortcut"
                        )
                })
            {
                scope.require_static_viewport(owner, b.span)?;
                lowered.push(LoweredMember::SplitFill {
                    target: target.clone(),
                    span: b.span,
                });
                return Ok(true);
            }
            return fail(
                b.span,
                "fill-pane requires a named direct pane of this SplitView",
            );
        }
        if attached_scroll && matches!(b.name.as_str(), "position" | "size") {
            return fail(
                b.span,
                "attached scroll controls derive their range from the viewport",
            );
        }
        if clipboard_parser && b.name == "clipboard-target" {
            return Ok(true);
        }
        Ok(false)
    }
    pub(super) fn lower_reference(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        targets: &mut BindingTargets<'a>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<bool> {
        let Self {
            kind,
            members,
            owner,
            instance,
            has_action,
            ..
        } = self;
        if b.name == "clipboard-text"
            && (!instance
                || scope.owners[owner]
                    .parent
                    .as_deref()
                    .is_some_and(|parent| scope.owners[parent].kind == "TableRow"))
        {
            if b.two_way
                || !scope.owners[owner]
                    .parent
                    .as_deref()
                    .is_some_and(|parent| scope.owners[parent].kind == "TableRow")
            {
                return fail(
                    b.span,
                    "clipboard-text requires a string binding on a direct table cell",
                );
            }
            let value = expression_as(&b.value, scope, owner, Type::String)?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if b.name == "initial-focus" && kind == "FocusScope" {
            let ExprKind::Reference(target) = &b.value.kind else {
                return fail(b.span, "initial-focus requires a descendant element id");
            };
            let Some(element) = scope
                .owners
                .get(target)
                .filter(|element| !element.instance && focus_target_kind(&element.kind))
            else {
                return fail(
                    b.span,
                    "initial-focus requires a focusable descendant element",
                );
            };
            let mut current = element;
            if target == owner {
                return fail(b.span, "initial-focus cannot refer to the scope itself");
            }
            loop {
                if current.repeated || current.instance {
                    return fail(
                        b.span,
                        "initial-focus cannot cross a component or repetition boundary",
                    );
                }
                let Some(parent) = &current.parent else {
                    return fail(b.span, "initial-focus requires a descendant element");
                };
                if parent == owner {
                    break;
                }
                current = &scope.owners[parent];
            }
            if b.two_way {
                return fail(b.span, "initial-focus cannot be two-way");
            }
            lowered.push(LoweredMember::InitialFocus {
                target: target.clone(),
                span: b.span,
            });
            return Ok(true);
        }
        if b.name == "action"
            && matches!(
                kind,
                "Button" | "ToolButton" | "RoundButton" | "MenuItem" | "Shortcut"
            )
        {
            if !b.two_way
                && let ExprKind::Reference(reference) = &b.value.kind
                && scope
                    .owners
                    .get(reference)
                    .is_some_and(|target| target.kind == "Action")
            {
                lowered.push(LoweredMember::ActionRef {
                    owner: reference.clone(),
                    span: b.span,
                });
                return Ok(true);
            }
            return fail(
                b.span,
                "action requires the id of an Action in this component",
            );
        }
        if builtins::button_group_member(kind) && b.name == "group" {
            let mut current = &scope.owners[owner];
            if current
                .parent
                .as_deref()
                .is_some_and(|parent| scope.owners[parent].kind == "RadioGroup")
            {
                return fail(
                    b.span,
                    "RadioButton already belongs to its parent RadioGroup",
                );
            }
            loop {
                if current.repeated {
                    return fail(
                        b.span,
                        "ButtonGroup membership requires a stable element path",
                    );
                }
                let Some(parent) = current.parent.as_deref() else {
                    break;
                };
                current = &scope.owners[parent];
            }
            if !b.two_way
                && let ExprKind::Reference(reference) = &b.value.kind
                && let Some(group) = scope
                    .owners
                    .get(reference)
                    .filter(|target| target.kind == "ButtonGroup")
            {
                let non_exclusive = non_exclusive_group(group.members);
                let push_button = builtins::push_button(kind);
                if !push_button && (kind == "RadioButton") == non_exclusive {
                    return fail(
                        b.span,
                        if non_exclusive {
                            "RadioButton requires an exclusive ButtonGroup"
                        } else {
                            "CheckBox and Switch require a non-exclusive ButtonGroup"
                        },
                    );
                }
                if push_button {
                    if has_action {
                        return fail(
                            b.span,
                            "a button linked to an Action cannot also join a ButtonGroup",
                        );
                    }
                    if let Some(checkable) = named_binding(members, "checkable")
                        && !matches!(&checkable.value.kind, ExprKind::Literal { value, ty: Type::Bool } if value == "true")
                    {
                        return fail(checkable.span, "ButtonGroup members are checkable");
                    }
                    if !non_exclusive && let Some(checked) = named_binding(members, "checked") {
                        return fail(
                            checked.span,
                            "bind the exclusive ButtonGroup selection instead of checked",
                        );
                    }
                }
                if non_exclusive {
                    if members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "check-state" && !binding.two_way)) {
                                return fail(b.span, "ButtonGroup members require writable check-state; use a two-way binding");
                            }
                    let property = if kind == "CheckBox" && members.iter().any(|member| matches!(member, Member::Binding(binding) if matches!(binding.name.as_str(), "check-state" | "tristate"))) { "check-state" } else { "checked" };
                    lowered.push(LoweredMember::CheckGroupRef {
                        group: reference.clone(),
                        property,
                        span: b.span,
                    });
                } else {
                    lowered.push(LoweredMember::RadioGroupRef {
                        group: reference.clone(),
                        span: b.span,
                    });
                }
                return Ok(true);
            }
            return fail(
                b.span,
                "group requires the id of a ButtonGroup in this component",
            );
        }
        if has_action && linked_action_owns_property(&b.name) {
            return fail(
                b.span,
                "checked, checkable and shortcut belong to the linked Action",
            );
        }
        if let Some(error) = control_binding_conflict(kind, |name| targets.bindings.contains(name))
        {
            return fail(b.span, error);
        }
        Ok(false)
    }
    pub(super) fn lower_link(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        targets: &mut BindingTargets<'a>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<()> {
        let Self {
            kind,
            members,
            owner,
            instance,
            combo,
            ..
        } = self;
        let viewport_offset = viewport_offset_property(kind, &b.name);
        if instance {
            let declaration = scope.owners[owner]
                .properties
                .get(b.name.as_str())
                .filter(|property| {
                    property.visibility == "in-out" && property.mode != ast::PropertyMode::Formula
                })
                .ok_or_else(|| Diagnostic {
                    span: b.span,
                    message: format!(
                        "two-way binding requires an in-out component property `{kind}.{}`",
                        b.name
                    ),
                })?;
            scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
            let ExprKind::Reference(reference) = &b.value.kind else {
                return fail(b.span, "two-way binding requires a property reference");
            };
            let head = reference
                .split_once('.')
                .map_or(reference.as_str(), |(head, _)| head);
            let value = if scope.parameters.contains_key(head) {
                let Some(repeat) = scope
                    .repeat_source
                    .as_ref()
                    .filter(|repeat| repeat.item == head)
                else {
                    return fail(
                        b.span,
                        "only the repeated item or one of its fields can be linked",
                    );
                };
                let Some((model, span)) = &repeat.property else {
                    return fail(b.span, "delegate links require a writable model property");
                };
                let (_, model_type) = scope.property(&repeat.owner, model, true, *span)?;
                if !matches!(model_type, Type::StringList | Type::RecordList(_)) {
                    return fail(
                        b.span,
                        "delegate links require a writable string or record model",
                    );
                }
                let value = expression(&b.value, scope, owner)?;
                if !is_record_projection(&value, head) {
                    return fail(b.span, "delegate links require a writable model field");
                }
                value
            } else {
                let (target, ty) = scope.property(owner, reference, true, b.value.span)?;
                ir::Expr::read(target, ty, b.value.span)
            };
            if value.ty != declaration.ty {
                return fail(
                    b.value.span,
                    format!(
                        "two-way binding requires a writable {} property or model field, found {}",
                        declaration.ty.name(),
                        value.ty.name()
                    ),
                );
            }
            lowered.push(LoweredMember::InstanceLink(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(());
        }
        let field_type = match (kind, b.name.as_str()) {
            ("TableCell" | "TreeCell", "text") => Some(Type::String),
            _ if scope.row_template.is_some() => row_editor_type(kind, &b.name),
            _ => None,
        };
        if let Some(field_type) = field_type {
            let Some(item) = scope.writable_row.as_deref().filter(|item| {
                matches!(&b.value.kind, ExprKind::Reference(reference)
                                if reference.split('.').next() == Some(*item)
                                    && (kind == "TableCell" || reference.contains('.')))
            }) else {
                let message = if kind == "TableCell" {
                    "editable TableCell text requires the repeated item of a writable [string] property or a string field of a writable record list"
                } else if kind == "TreeCell" {
                    "editable TreeCell text requires a string field of a writable record list"
                } else if scope.row_template == Some(RowTemplate::Tree) {
                    "tree editor binding requires a matching field of a writable record list"
                } else if scope.row_template == Some(RowTemplate::List) {
                    "a virtual toggle delegate requires a matching field of a writable record list"
                } else {
                    "table editor binding requires a matching field of a writable record list"
                };
                return fail(b.span, message);
            };
            let value = expression(&b.value, scope, owner)?;
            if !is_record_projection(&value, item) {
                return fail(b.span, "row editor requires a writable model field");
            }
            if value.ty != field_type {
                let editor = if kind == "TreeCell" {
                    "TreeCell"
                } else if scope.row_template == Some(RowTemplate::Tree) {
                    kind
                } else {
                    "table"
                };
                return fail(
                    b.value.span,
                    format!(
                        "type mismatch: {editor} editor expects {}, found {}",
                        field_type.name(),
                        value.ty.name()
                    ),
                );
            }
            lowered.push(LoweredMember::RowLink(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(());
        }
        let expected = match (kind, b.name.as_str()) {
            _ if viewport_offset => Type::Length,
            (kind, "text") if text_input(kind) => Type::String,
            ("CheckBox" | "Switch", "checked") | ("Expander", "expanded") => Type::Bool,
            ("CheckBox", "check-state") => Type::CheckState,
            (kind, "checked")
                if matches!(kind, "MenuItem" | "Action" | "DelayButton" | "GroupBox")
                    || builtins::push_button(kind) =>
            {
                Type::Bool
            }
            (kind, "open")
                if matches!(kind, "Dialog" | "Drawer" | "PopupWindow") || picker_popup(kind) =>
            {
                Type::Bool
            }
            ("TableView" | "StandardTableView", "current-row") => Type::Int,
            (kind, "current-key") if kind == "TreeView" || selection_list(kind) => Type::Int,
            ("SwipeDelegate", "open-side") => Type::SwipeSide,
            ("Timer" | "FrameAnimation" | "GameClock", "running") => Type::Bool,
            ("SecondaryWindow", "visible") => Type::Bool,
            ("PageIndicator" | "Tumbler" | "PathView", "current-index") => Type::Int,
            ("Calendar" | "MonthGrid", "date" | "display-month") | ("DatePickerPopup", "date") => {
                Type::Date
            }
            ("TimePicker" | "TimePickerPopup", "time") => Type::Time,
            ("ColorPickerPopup", "color") => Type::Color,
            ("FontPickerPopup", "font") => Type::Font,
            ("Slider" | "Dial" | "DoubleSpinBox", "value") => Type::Float,
            ("ScrollBar", "position") => Type::Float,
            ("RangeSlider", "lower-value" | "upper-value") => Type::Float,
            ("SpinBox", "value")
            | (
                "ComboBox" | "RadioGroup" | "ButtonGroup" | "TabWidget" | "TabBar" | "SwipeView"
                | "StackLayout" | "ListView" | "GridView" | "StandardListView",
                "current-index",
            ) => Type::Int,
            ("ComboBox" | "Tumbler" | "PathView", "current-value") => combo
                .as_ref()
                .map_or(Type::String, |combo| combo.value_type.clone()),
            (kind, "current-value") if builtins::navigation_group(kind) => Type::String,
            ("RadioGroup" | "ButtonGroup", "current-value") => Type::String,
            ("ActionGroup", "current-value") => Type::String,
            ("ComboBox", "edit-text") => Type::String,
            _ => {
                return fail(
                    b.span,
                    "two-way binding requires an editable control property",
                );
            }
        };
        let ExprKind::Reference(reference) = &b.value.kind else {
            return fail(b.span, "two-way binding requires a property reference");
        };
        if kind == "CheckBox"
            && b.name == "check-state"
            && let Some(value) = scope.check_group_read(reference, b.span)?
        {
            if members.iter().any(
                |member| matches!(member, Member::Binding(binding) if binding.name == "tristate"),
            ) {
                return fail(
                    b.span,
                    "an aggregate CheckBox uses the group's three-state value without tristate",
                );
            }
            lowered.push(LoweredMember::ControlLink(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(());
        }
        let (target, ty) = scope.property(owner, reference, true, b.value.span)?;
        if viewport_offset
            && targets.viewport_target.replace(target.clone()).as_ref() == Some(&target)
        {
            return fail(b.span, "viewport axes require distinct writable properties");
        }
        if kind == "RangeSlider"
            && targets.range_target.replace(target.clone()).as_ref() == Some(&target)
        {
            return fail(
                b.span,
                "RangeSlider endpoints require distinct writable properties",
            );
        }
        if matches!(kind, "Calendar" | "MonthGrid")
            && targets.calendar_target.replace(target.clone()).as_ref() == Some(&target)
        {
            return fail(
                b.span,
                "Calendar date and display-month require distinct writable properties",
            );
        }
        if kind == "ComboBox"
            && matches!(b.name.as_str(), "current-value" | "edit-text")
            && targets.combo_text_target.replace(target.clone()).as_ref() == Some(&target)
        {
            return fail(
                b.span,
                "ComboBox edit-text and current-value require distinct writable properties",
            );
        }
        if ty != expected {
            return fail(
                b.span,
                format!(
                    "two-way binding requires a writable {} property",
                    expected.name()
                ),
            );
        }
        lowered.push(LoweredMember::ControlLink(ir::Binding {
            initial: b.initial,
            name: b.name.clone(),
            value: ir::Expr::read(target, ty, b.value.span),
            span: b.span,
        }));
        Ok(())
    }
}
