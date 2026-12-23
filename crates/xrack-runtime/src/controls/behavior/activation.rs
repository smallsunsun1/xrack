use crate::InputRoute;

/// Return a pending checked update only while the activation bindings remain current.
#[doc(hidden)]
pub fn try_prepare_action_activation<E>(
    enabled: impl FnOnce() -> Result<bool, E>,
    checkable: impl FnOnce() -> Result<bool, E>,
    checked: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<Option<bool>>, E> {
    crate::property::watch_reads(|reads| {
        if !enabled()? || reads.changed() {
            return Ok(None);
        }
        let checkable = checkable()?;
        if reads.changed() {
            return Ok(None);
        }
        let next = if checkable { Some(!checked()?) } else { None };
        Ok((!reads.changed()).then_some(next))
    })
}

#[doc(hidden)]
pub fn prepare_action_activation(
    enabled: impl FnOnce() -> bool,
    checkable: impl FnOnce() -> bool,
    checked: impl FnOnce() -> bool,
) -> Option<Option<bool>> {
    try_prepare_action_activation(
        || Ok::<_, std::convert::Infallible>(enabled()),
        || Ok(checkable()),
        || Ok(checked()),
    )
    .unwrap_or_else(|error| match error {})
}

/// Read the next expansion state while the group and its input route remain current.
#[doc(hidden)]
pub fn try_prepare_group_box_toggle<E>(
    input: Option<InputRoute<'_>>,
    checkable: impl FnOnce() -> Result<bool, E>,
    checked: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<bool>, E> {
    if input.is_some_and(|input| !input.is_current()) {
        return Ok(None);
    }
    Ok(
        try_prepare_action_activation(|| Ok(true), checkable, checked)?
            .flatten()
            .filter(|_| input.is_none_or(InputRoute::is_current)),
    )
}

#[doc(hidden)]
pub fn prepare_group_box_toggle(
    input: Option<InputRoute<'_>>,
    checkable: impl FnOnce() -> bool,
    checked: impl FnOnce() -> bool,
) -> Option<bool> {
    try_prepare_group_box_toggle(
        input,
        || Ok::<_, std::convert::Infallible>(checkable()),
        || Ok(checked()),
    )
    .unwrap_or_else(|error| match error {})
}

/// Resolve a toggle or explicit expansion without acting on an old input route.
#[doc(hidden)]
pub fn try_prepare_expander_change<E>(
    input: Option<InputRoute<'_>>,
    requested: Option<bool>,
    expanded: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<bool>, E> {
    if input.is_some_and(|input| !input.is_current()) {
        return Ok(None);
    }
    crate::property::watch_reads(|reads| {
        let current = expanded()?;
        let next = requested.unwrap_or(!current);
        Ok(
            (next != current && !reads.changed() && input.is_none_or(InputRoute::is_current))
                .then_some(next),
        )
    })
}

#[doc(hidden)]
pub fn prepare_expander_change(
    input: Option<InputRoute<'_>>,
    requested: Option<bool>,
    expanded: impl FnOnce() -> bool,
) -> Option<bool> {
    try_prepare_expander_change(input, requested, || {
        Ok::<_, std::convert::Infallible>(expanded())
    })
    .unwrap_or_else(|error| match error {})
}

/// Resolve an activation target without allowing bindings to invalidate it mid-read.
#[doc(hidden)]
pub fn try_prepare_action_view<T, E>(
    read: impl FnOnce() -> Result<Option<T>, E>,
) -> Result<Option<T>, E> {
    crate::property::watch_reads(|reads| Ok(read()?.filter(|_| !reads.changed())))
}

#[doc(hidden)]
pub fn prepare_action_view<T>(read: impl FnOnce() -> Option<T>) -> Option<T> {
    try_prepare_action_view(|| Ok::<_, std::convert::Infallible>(read()))
        .unwrap_or_else(|error| match error {})
}
