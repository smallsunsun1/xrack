use crate::{ControlAction, InputRoute, Node, PropertyId as Prop};

impl crate::CheckState {
    /// Compute a toggle while its state and settings still describe the same input.
    #[doc(hidden)]
    pub fn try_prepare_toggle<E>(
        input: Option<InputRoute<'_>>,
        current: impl FnOnce() -> Result<Self, E>,
        tristate: impl FnOnce() -> Result<bool, E>,
    ) -> Result<Option<Self>, E> {
        let route_current = || input.is_none_or(InputRoute::is_current);
        if !route_current() {
            return Ok(None);
        }
        crate::property::watch_reads(|reads| {
            let current = current()?;
            if reads.changed() || !route_current() {
                return Ok(None);
            }
            let next = if let Some(crate::RoutedEvent::Control(ControlAction::SetSwitch(checked))) =
                input.map(InputRoute::event)
            {
                let desired = Self::from(*checked);
                (desired != current).then_some(desired)
            } else {
                Some(current.next(tristate()?))
            };
            Ok(next.filter(|_| !reads.changed() && route_current()))
        })
    }

    #[doc(hidden)]
    pub fn prepare_toggle(
        input: Option<InputRoute<'_>>,
        current: impl FnOnce() -> Self,
        tristate: impl FnOnce() -> bool,
    ) -> Option<Self> {
        Self::try_prepare_toggle(
            input,
            || Ok::<_, std::convert::Infallible>(current()),
            || Ok(tristate()),
        )
        .unwrap_or_else(|error| match error {})
    }
}

/// Sample toggle settings before history, with the same input guard as the write.
#[doc(hidden)]
pub fn try_prepare_row_toggle<E>(
    node: &Node,
    input: crate::InputRoute<'_>,
    tristate: Option<impl FnOnce() -> Result<bool, E>>,
    history: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<bool>, E> {
    try_prepare_row_toggle_matching(node, input, tristate, || true, history)
}

/// Revalidate the displayed field after reading settings and before recording history.
#[doc(hidden)]
pub fn try_prepare_row_toggle_matching<E>(
    node: &Node,
    input: crate::InputRoute<'_>,
    tristate: Option<impl FnOnce() -> Result<bool, E>>,
    field_current: impl FnOnce() -> bool,
    history: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<bool>, E> {
    input.try_prepare(
        || match tristate {
            Some(read) => Ok(read()? == node.boolean(Prop::TRISTATE, false)),
            None => Ok(true),
        },
        || {
            if !field_current() {
                return Ok(None);
            }
            history().map(Some)
        },
    )
}

#[doc(hidden)]
pub fn prepare_row_toggle(
    node: &Node,
    input: crate::InputRoute<'_>,
    tristate: Option<impl FnOnce() -> bool>,
    history: impl FnOnce() -> bool,
) -> Option<bool> {
    prepare_row_toggle_matching(node, input, tristate, || true, history)
}

#[doc(hidden)]
pub fn prepare_row_toggle_matching(
    node: &Node,
    input: crate::InputRoute<'_>,
    tristate: Option<impl FnOnce() -> bool>,
    field_current: impl FnOnce() -> bool,
    history: impl FnOnce() -> bool,
) -> Option<bool> {
    try_prepare_row_toggle_matching(
        node,
        input,
        tristate.map(|read| move || Ok::<_, std::convert::Infallible>(read())),
        field_current,
        || Ok(history()),
    )
    .unwrap_or_else(|error| match error {})
}
