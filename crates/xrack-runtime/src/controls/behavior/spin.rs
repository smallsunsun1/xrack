pub use crate::data::{SPIN_VIEW_PROPERTIES, is_spin_box};
use crate::{DecimalSpinRange, ItemKind, Node, PropertyId as Prop, SpinDecimal, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpinAction {
    Increase,
    Decrease,
    Step(i64),
    Minimum,
    Maximum,
    Commit(i64),
    CommitIfCurrent {
        original: i64,
        value: i64,
    },
    CommitDecimal(SpinDecimal),
    CommitDecimalIfCurrent {
        original: Option<SpinDecimal>,
        value: SpinDecimal,
    },
    #[doc(hidden)]
    StepFromIntegerDraft {
        original: Option<i64>,
        draft: i64,
        steps: i64,
    },
    #[doc(hidden)]
    StepFromDecimalDraft {
        original: Option<SpinDecimal>,
        draft: SpinDecimal,
        steps: i64,
    },
}

impl SpinAction {
    /// Compute against the displayed value. A draft can then be validated
    /// against live settings before writing through a host-specific binding.
    #[doc(hidden)]
    pub fn value_after(self, node: &Node) -> Option<Value> {
        match node.kind.behavior() {
            crate::ControlBehavior::SpinBox => spin_value_after(node, self).map(Value::Int),
            crate::ControlBehavior::DoubleSpinBox => {
                crate::decimal_spin_value_after(node, self).map(Value::Float)
            }
            _ => None,
        }
    }

    /// Read the live control value when applying an action based on an earlier draft.
    #[doc(hidden)]
    pub fn try_accepts_current<E>(
        self,
        current: impl FnOnce() -> Result<Value, E>,
    ) -> Result<bool, E> {
        Ok(match self {
            Self::CommitIfCurrent { original, .. }
            | Self::StepFromIntegerDraft {
                original: Some(original),
                ..
            } => {
                matches!(current()?, Value::Int(value) if value == original)
            }
            Self::CommitDecimalIfCurrent { original, .. }
            | Self::StepFromDecimalDraft { original, .. } => {
                matches!(current()?, Value::Float(value) if SpinDecimal::new(value) == original)
            }
            _ => true,
        })
    }

    #[doc(hidden)]
    pub fn accepts_current(self, current: impl FnOnce() -> Value) -> bool {
        self.try_accepts_current(|| Ok::<_, std::convert::Infallible>(current()))
            .unwrap_or_else(|error| match error {})
    }
}

pub struct SpinRange {
    min: i64,
    max: i64,
    value: i64,
    original: Option<i64>,
    step: i64,
    wrap: bool,
}

impl SpinRange {
    pub fn from_node(node: &Node) -> Self {
        let min = node.int(Prop::MINIMUM).unwrap_or(0);
        let max = node.int(Prop::MAXIMUM).unwrap_or(100).max(min);
        let original = node.int(Prop::VALUE);
        Self {
            min,
            max,
            value: original.unwrap_or(min).clamp(min, max),
            original,
            step: node.int(Prop::STEP_SIZE).unwrap_or(1).max(0),
            wrap: node.boolean(Prop::WRAP, false),
        }
    }

    pub fn value(&self) -> i64 {
        self.value
    }

    pub fn apply(&self, action: SpinAction) -> Option<i64> {
        let next = match action {
            SpinAction::Increase
                if self.wrap
                    && self
                        .value
                        .checked_add(self.step)
                        .is_none_or(|value| value > self.max) =>
            {
                self.min
            }
            SpinAction::Decrease
                if self.wrap
                    && self
                        .value
                        .checked_sub(self.step)
                        .is_none_or(|value| value < self.min) =>
            {
                self.max
            }
            SpinAction::Increase => self.value.saturating_add(self.step),
            SpinAction::Decrease => self.value.saturating_sub(self.step),
            SpinAction::Step(steps) => {
                let next = i128::from(self.value) + i128::from(self.step) * i128::from(steps);
                let min = i128::from(self.min);
                let max = i128::from(self.max);
                let step = i128::from(self.step);
                let value = i128::from(self.value);
                if self.wrap && next > max {
                    let remaining = i128::from(steps) - (max - value) / step - 1;
                    (min + remaining % ((max - min) / step + 1) * step) as i64
                } else if self.wrap && next < min {
                    let remaining = -i128::from(steps) - (value - min) / step - 1;
                    (max - remaining % ((max - min) / step + 1) * step) as i64
                } else {
                    next.clamp(min, max) as i64
                }
            }
            SpinAction::Minimum => self.min,
            SpinAction::Maximum => self.max,
            SpinAction::Commit(value) => value,
            SpinAction::CommitIfCurrent { original, value } if self.original == Some(original) => {
                value
            }
            SpinAction::CommitIfCurrent { .. } => return None,
            SpinAction::StepFromIntegerDraft {
                original,
                draft,
                steps,
            } if original.is_none() || original == self.original => {
                let value = draft.clamp(self.min, self.max);
                let range = Self { value, ..*self };
                range.apply(SpinAction::Step(steps)).unwrap_or(value)
            }
            SpinAction::CommitDecimal(_)
            | SpinAction::CommitDecimalIfCurrent { .. }
            | SpinAction::StepFromIntegerDraft { .. }
            | SpinAction::StepFromDecimalDraft { .. } => {
                return None;
            }
        }
        .clamp(self.min, self.max);
        (next != self.value).then_some(next)
    }
}

pub fn spin_value_after(node: &Node, action: SpinAction) -> Option<i64> {
    if node.boolean("read-only", false)
        || matches!(
            action,
            SpinAction::Commit(_)
                | SpinAction::CommitIfCurrent { .. }
                | SpinAction::StepFromIntegerDraft { .. }
        ) && !spin_editable(node)
    {
        return None;
    }
    SpinRange::from_node(node).apply(action)
}

/// Check that the options used to interpret an input are still current.
#[doc(hidden)]
pub fn try_spin_view_is_current<E>(
    node: &Node,
    action: SpinAction,
    available: impl FnOnce() -> Result<bool, E>,
    current: impl FnOnce() -> Result<Value, E>,
    read: impl FnMut(&str) -> Result<Option<Value>, E>,
) -> Result<bool, E> {
    try_prepare_spin_view(node, action, available, current, read, || Ok(Some(())))
        .map(|prepared| prepared.is_some())
}

#[doc(hidden)]
pub fn try_prepare_spin_view<T, E>(
    node: &Node,
    action: SpinAction,
    available: impl FnOnce() -> Result<bool, E>,
    current: impl FnOnce() -> Result<Value, E>,
    mut read: impl FnMut(&str) -> Result<Option<Value>, E>,
    prepare: impl FnOnce() -> Result<Option<T>, E>,
) -> Result<Option<T>, E> {
    let decimal = node.kind == ItemKind::DoubleSpinBox;
    let commit = matches!(
        action,
        SpinAction::Commit(_)
            | SpinAction::CommitIfCurrent { .. }
            | SpinAction::CommitDecimal(_)
            | SpinAction::CommitDecimalIfCurrent { .. }
            | SpinAction::StepFromIntegerDraft { .. }
            | SpinAction::StepFromDecimalDraft { .. }
    );
    let step = matches!(
        action,
        SpinAction::Increase
            | SpinAction::Decrease
            | SpinAction::Step(_)
            | SpinAction::StepFromIntegerDraft { .. }
            | SpinAction::StepFromDecimalDraft { .. }
    );
    crate::property::watch_reads(|reads| {
        if !available()? || reads.changed() {
            return Ok(None);
        }
        for &name in SPIN_VIEW_PROPERTIES {
            let used = match name {
                "editable" => commit,
                "decimals" => decimal,
                "decimal-separator" => decimal && commit,
                "step-size" | "wrap" => step,
                _ => true,
            };
            if used
                && (read(name)?.as_ref().map(Value::property_ref) != node.properties.get(name)
                    || reads.changed())
            {
                return Ok(None);
            }
        }
        if !action.try_accepts_current(current)? || reads.changed() {
            return Ok(None);
        }
        Ok(prepare()?.filter(|_| !reads.changed()))
    })
}

#[doc(hidden)]
pub fn spin_view_is_current(
    node: &Node,
    action: SpinAction,
    available: impl FnOnce() -> bool,
    current: impl FnOnce() -> Value,
    mut read: impl FnMut(&str) -> Option<Value>,
) -> bool {
    try_spin_view_is_current(
        node,
        action,
        || Ok::<_, std::convert::Infallible>(available()),
        || Ok(current()),
        |name| Ok(read(name)),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn prepare_spin_view<T>(
    node: &Node,
    action: SpinAction,
    available: impl FnOnce() -> bool,
    current: impl FnOnce() -> Value,
    mut read: impl FnMut(&str) -> Option<Value>,
    prepare: impl FnOnce() -> Option<T>,
) -> Option<T> {
    try_prepare_spin_view(
        node,
        action,
        || Ok::<_, std::convert::Infallible>(available()),
        || Ok(current()),
        |name| Ok(read(name)),
        || Ok(prepare()),
    )
    .unwrap_or_else(|error| match error {})
}

pub fn spin_editable(node: &Node) -> bool {
    is_spin_box(node.kind)
        && node.boolean(Prop::EDITABLE, true)
        && !node.boolean("read-only", false)
}

pub fn spin_text(node: &Node) -> String {
    if node.kind == ItemKind::DoubleSpinBox {
        DecimalSpinRange::from_node(node).display()
    } else {
        SpinRange::from_node(node).value().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_steps_preserve_precision_and_handle_overflow() {
        let mut node = Node::new("SpinBox", None);
        node.write_input("value", i64::MAX - 4);
        node.write_input("maximum", i64::MAX);
        node.write_input("step-size", 3_i64);
        assert_eq!(
            SpinRange::from_node(&node).apply(SpinAction::Increase),
            Some(i64::MAX - 1)
        );
        node.write_input("value", i64::MAX - 1);
        assert_eq!(
            SpinRange::from_node(&node).apply(SpinAction::Increase),
            Some(i64::MAX)
        );
        node.write_input("wrap", true);
        assert_eq!(
            SpinRange::from_node(&node).apply(SpinAction::Increase),
            Some(0)
        );
    }
}
