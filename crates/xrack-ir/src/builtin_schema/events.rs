use crate::semantic as sem;
use xrack_syntax::{
    ast::{Span, Type},
    builtins::{self, ItemKind},
};

/// Specializations are resolved using the current component's model and delegate.
pub enum EventParameters {
    Fixed(&'static [Type]),
    ChoiceValue,
    SceneDelegate,
}

pub struct EventSpec {
    pub name: &'static str,
    pub parameters: EventParameters,
    pub labels: &'static [&'static str],
    pub optional_tail: usize,
    pub result: Option<Type>,
}

impl EventSpec {
    pub fn parameter_labels(&self, types: &[Type]) -> Vec<String> {
        self.labels
            .iter()
            .zip(types)
            .map(|(name, ty)| {
                let ty = match ty {
                    Type::PhysicsContact3DList => "[physicscontact3d]".into(),
                    Type::StringList => "[string]".into(),
                    _ => ty.name(),
                };
                format!("{name}: {ty}")
            })
            .collect()
    }

    /// A named signature is shared by hover, snippets and the reference.
    pub fn signature(&self, types: &[Type]) -> String {
        let mut args = self.parameter_labels(types);
        if args.is_empty() {
            args.extend(types.iter().map(|ty| ty.name().into_owned()));
        }
        for arg in args.iter_mut().rev().take(self.optional_tail) {
            *arg = arg.replacen(':', "?:", 1);
        }
        let mut text = format!("{}({})", self.name, args.join(", "));
        if let Some(result) = &self.result {
            text.push_str(&format!(" -> {}", result.name()));
        }
        text
    }
}

pub(super) fn for_item(kind: ItemKind) -> Vec<EventSpec> {
    let declared = kind.declaration();
    let mut events = Vec::new();
    for name in EVENT_NAMES
        .split_ascii_whitespace()
        .chain(declared.events.iter().map(|event| event.name))
    {
        if !sem::item_builtin_event(kind, name) || events.iter().any(|e: &EventSpec| e.name == name)
        {
            continue;
        }
        let labels: &'static [&'static str] = match name {
            builtins::GAMEPAD_CHANGED => builtins::GAMEPAD_PARAMETER_NAMES,
            "area-crossed" => &["other", "handle", "fraction"],
            "area-entered" | "area-exited" => &["other", "handle"],
            "shape-hit" => &["body", "position", "impulse", "normal"],
            "body-contact" => &["body", "contacts"],
            event if builtins::PHYSICS_TRANSITION_EVENTS.contains(&event) => &["body"],
            _ if kind == ItemKind::Repeater3D => &["index", "item"],
            _ => declared.event(name).map_or(&[], |e| e.labels),
        };
        let parameters = match (kind, name) {
            (ItemKind::Repeater3D, _) => EventParameters::SceneDelegate,
            (_, "value-selected") => EventParameters::ChoiceValue,
            (ItemKind::Area2D, "area-crossed") => {
                EventParameters::Fixed(builtins::AREA_2D_CROSSING_PARAMETERS)
            }
            _ => match sem::item_event_parameters(kind, name, None, Span::default()) {
                Ok(types) => EventParameters::Fixed(types),
                Err(_) => continue,
            },
        };
        events.push(EventSpec {
            name,
            parameters,
            labels,
            optional_tail: usize::from(name == "area-crossed"),
            result: sem::item_event_return_type(kind, name),
        });
    }
    events
}

// Shared spelling pool for legacy event families. Item-specific declarations
// contribute their own names and are never repeated in the editor or site.
const EVENT_NAMES: &str = "trigger-entered trigger-exited contact-entered contact-exited body-contact entered-trigger-body exited-trigger-body shape-hit area-entered area-exited area-crossed object-added object-removed step mounted loaded accepted activated activated-ambiguously applied canceled cancelled capture-key-pressed capture-key-released changed check-state-changed clicked close-requested gamepad-changed closed collapsed deactivated wheel pointer-event hit-test
    column-moved current-cell-changed current-row-changed discarded drag-finished drag-started dropped edited editing-finished entered exited expanded failed files-dropped files-entered files-failed finished focus-changed-event focus-gained focus-lost focus-within-changed help-requested key-pressed key-released leave-requested link-activated month-changed opened position-changed pressed rejected released refresh-requested removed reset resized row-moved search-triggered selected selection-changed
    application-state-changed double-clicked ended exported flicked full-swiped moved press-and-hold scroll-event scrolled sort-ascending sort-descending started swiped tab-close-requested tab-moved tab-reselected page-moved toggled triggered updated value-selected expanded-changed";
