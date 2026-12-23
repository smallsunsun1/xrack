use super::activation::try_prepare_action_view;
use crate::InputRoute;

/// Resolve an index only while the control and its options remain current.
#[doc(hidden)]
pub fn try_prepare_index_selection<E>(
    index: usize,
    available: impl FnOnce() -> Result<bool, E>,
    contains: impl FnOnce(i64) -> Result<bool, E>,
    current: impl FnOnce() -> Result<i64, E>,
) -> Result<Option<i64>, E> {
    let Ok(index) = i64::try_from(index) else {
        return Ok(None);
    };
    crate::property::watch_reads(|reads| {
        if !available()? || reads.changed() || !contains(index)? || reads.changed() {
            return Ok(None);
        }
        Ok((current()? != index && !reads.changed()).then_some(index))
    })
}

#[doc(hidden)]
pub fn prepare_index_selection(
    index: usize,
    available: impl FnOnce() -> bool,
    contains: impl FnOnce(i64) -> bool,
    current: impl FnOnce() -> i64,
) -> Option<i64> {
    try_prepare_index_selection(
        index,
        || Ok::<_, std::convert::Infallible>(available()),
        |index| Ok(contains(index)),
        || Ok(current()),
    )
    .unwrap_or_else(|error| match error {})
}

/// Resolve a source row and discard the selection if its projection changes during the cursor read.
#[doc(hidden)]
pub fn try_prepare_source_selection<E>(
    resolve: impl FnOnce() -> Result<Option<usize>, E>,
    current: impl FnOnce() -> Result<i64, E>,
) -> Result<Option<i64>, E> {
    try_prepare_action_view(|| {
        let Some(index) = resolve()?.and_then(|index| i64::try_from(index).ok()) else {
            return Ok(None);
        };
        Ok((current()? != index).then_some(index))
    })
}

#[doc(hidden)]
pub fn prepare_source_selection(
    resolve: impl FnOnce() -> Option<usize>,
    current: impl FnOnce() -> i64,
) -> Option<i64> {
    try_prepare_source_selection(
        || Ok::<_, std::convert::Infallible>(resolve()),
        || Ok(current()),
    )
    .unwrap_or_else(|error| match error {})
}

/// A selection commits only against the route that produced it. Keep reads
/// lazy, finish watching them before writing, then notify exactly once.
pub fn try_apply_index_selection<E>(
    input: InputRoute<'_>,
    index: usize,
    available: impl FnOnce() -> Result<bool, E>,
    count: impl FnOnce() -> Result<i64, E>,
    current: impl FnOnce() -> Result<i64, E>,
    write: impl FnOnce(i64) -> Result<bool, E>,
    notify: impl FnOnce(i64) -> Result<(), E>,
) -> Result<bool, E> {
    let Some(next) = try_prepare_index_selection(index, available, |i| Ok(i < count()?), current)?
    else {
        return Ok(false);
    };
    if !input.is_current() || !write(next)? {
        return Ok(false);
    }
    notify(next)?;
    Ok(true)
}

/// Monomorphized adapter for generated code.
pub fn apply_index_selection(
    input: InputRoute<'_>,
    index: usize,
    available: impl FnOnce() -> bool,
    count: impl FnOnce() -> i64,
    current: impl FnOnce() -> i64,
    write: impl FnOnce(i64) -> bool,
    notify: impl FnOnce(i64),
) -> bool {
    try_apply_index_selection(
        input,
        index,
        || Ok::<_, std::convert::Infallible>(available()),
        || Ok(count()),
        || Ok(current()),
        |i| Ok(write(i)),
        |i| {
            notify(i);
            Ok(())
        },
    )
    .unwrap_or_else(|never| match never {})
}
