use super::popup::DialogRole;
use crate::{ItemKind, Node, PropertyId as Prop};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

/// Identity shared by all presentations of one component instance's Action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionKey(u64);

impl ActionKey {
    #[doc(hidden)]
    pub fn present_with(
        self,
        node: &mut Node,
        checkable: impl FnOnce() -> bool,
        enabled: impl FnOnce() -> bool,
        checked: impl FnOnce(bool) -> bool,
    ) {
        self.try_present_with(
            node,
            || Ok::<_, std::convert::Infallible>(checkable()),
            || Ok(enabled()),
            |checkable| Ok(checked(checkable)),
        )
        .unwrap_or_else(|error| match error {});
    }

    /// Resolve presentation bindings in their render order.
    #[doc(hidden)]
    pub fn try_present_with<E>(
        self,
        node: &mut Node,
        checkable: impl FnOnce() -> Result<bool, E>,
        enabled: impl FnOnce() -> Result<bool, E>,
        checked: impl FnOnce(bool) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let checkable = checkable()?;
        let enabled = enabled()?;
        let checked = checked(checkable)?;
        self.present(node, enabled, checkable, checked);
        Ok(enabled)
    }

    #[doc(hidden)]
    pub fn present(self, node: &mut crate::Node, enabled: bool, checkable: bool, checked: bool) {
        node.button_view_mut().action = Some(self);
        node.properties.insert(Prop::ENABLED, enabled.into());
        node.properties.insert(Prop::CHECKABLE, checkable.into());
        node.properties.insert(Prop::CHECKED, checked.into());
    }
}

impl Node {
    /// A disabled Action forces its presentation's state-controlled enabled value.
    #[doc(hidden)]
    pub fn action_state_override(&self, property: &str) -> Option<crate::Value> {
        (property == "enabled"
            && self.button_view().action.is_some()
            && !self.boolean(Prop::ENABLED, true))
        .then_some(crate::Value::Bool(false))
    }
}

impl Default for ActionKey {
    #[expect(
        clippy::expect_used,
        reason = "action IDs must remain unique across all action instances"
    )]
    fn default() -> Self {
        static NEXT_ACTION: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ACTION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .expect("Action keys exhausted");
        Self(id)
    }
}

pub fn is_button(kind: ItemKind) -> bool {
    matches!(
        kind.behavior(),
        crate::ControlBehavior::PushButton
            | crate::ControlBehavior::DialogButton
            | crate::ControlBehavior::DelayButton
    )
}

pub fn delay_millis(node: &Node) -> u64 {
    normalized_delay_millis(node.int(Prop::DELAY))
}

fn normalized_delay_millis(delay: Option<i64>) -> u64 {
    delay.unwrap_or(3_000).clamp(0, 60_000) as u64
}

/// Confirm that a pending hold or reset still applies to the live button.
#[doc(hidden)]
pub fn try_delay_button_transition_is_current<E>(
    node: &Node,
    checked: bool,
    available: impl FnOnce() -> Result<bool, E>,
    delay: impl FnOnce() -> Result<Option<i64>, E>,
    current: impl FnOnce() -> Result<bool, E>,
) -> Result<bool, E> {
    crate::property::watch_reads(|reads| {
        if !available()? || reads.changed() {
            return Ok(false);
        }
        if checked && (normalized_delay_millis(delay()?) != delay_millis(node) || reads.changed()) {
            return Ok(false);
        }
        Ok(current()? != checked && !reads.changed())
    })
}

#[doc(hidden)]
pub fn delay_button_transition_is_current(
    node: &Node,
    checked: bool,
    available: impl FnOnce() -> bool,
    delay: impl FnOnce() -> Option<i64>,
    current: impl FnOnce() -> bool,
) -> bool {
    try_delay_button_transition_is_current(
        node,
        checked,
        || Ok::<_, std::convert::Infallible>(available()),
        || Ok(delay()),
        || Ok(current()),
    )
    .unwrap_or_else(|error| match error {})
}

pub fn button_text(node: &Node) -> &str {
    node.text(Prop::TEXT).unwrap_or_else(|| {
        if let Some(kind) = node.standard_button_kind() {
            return kind.label();
        }
        match (node.kind, node.dialog_role()) {
            (ItemKind::DialogButton, DialogRole::Accept) => "OK",
            (ItemKind::DialogButton, DialogRole::Reject) => "Cancel",
            _ => "",
        }
    })
}
