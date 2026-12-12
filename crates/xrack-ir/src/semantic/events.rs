use super::*;
use xrack_syntax::item_schema::{EventParameters, EventRoute};

pub(super) fn control_event(kind: &str, event: &str) -> bool {
    ItemKind::from_name(kind)
        .and_then(|k| k.declaration().event(event))
        .is_some_and(|e| matches!(e.route, EventRoute::Control | EventRoute::Internal))
}

/// Whether an element kind declares an event, independently of instance constraints.
pub fn builtin_event(kind: &str, event: &str) -> bool {
    item_builtin_event(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
    )
}

pub fn supports_linked_action(kind: &str) -> bool {
    matches!(
        kind,
        "Button" | "ToolButton" | "RoundButton" | "MenuItem" | "Shortcut"
    )
}

pub fn linked_action_owns_handler(event: &str) -> bool {
    !matches!(
        event,
        "press-and-hold" | "double-clicked" | "pressed" | "released" | "canceled"
    )
}

pub fn linked_action_owns_property(property: &str) -> bool {
    matches!(property, "checked" | "checkable" | "shortcut")
}

pub fn item_builtin_event(kind: ItemKind, event: &str) -> bool {
    kind.declaration().event(event).is_some()
}
pub(super) fn scene_repeater_delegate(members: &[Member]) -> Option<&str> {
    members.iter().find_map(|member| match member {
        Member::Element(element) => Some(element.ty.as_str()),
        _ => None,
    })
}

pub fn event_parameters<'a>(
    kind: &str,
    event: &str,
    combo_value: Option<&'a Type>,
    span: Span,
) -> Result<&'a [Type]> {
    item_event_parameters(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
        combo_value,
        span,
    )
}

pub fn item_event_parameters<'a>(
    kind: ItemKind,
    event: &str,
    combo_value: Option<&'a Type>,
    span: Span,
) -> Result<&'a [Type]> {
    let Some(decl) = kind.declaration().event(event) else {
        return fail(span, format!("unknown event {kind}.{event}"));
    };
    match decl.parameters {
        EventParameters::ChoiceValue => match combo_value {
            Some(ty) => Ok(std::slice::from_ref(ty)),
            None => fail(
                span,
                format!("value-selected requires a record {kind} model"),
            ),
        },
        EventParameters::SceneDelegate => {
            fail(span, format!("{kind} requires a component delegate"))
        }
        EventParameters::Fixed(types) => Ok(&types[..types.len() - decl.optional_tail]),
    }
}
pub fn event_return_type(kind: &str, event: &str) -> Option<Type> {
    item_event_return_type(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
    )
}

pub fn item_event_return_type(kind: ItemKind, event: &str) -> Option<Type> {
    kind.declaration().event(event)?.result.clone()
}
