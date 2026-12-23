use crate::{InputRoute, ItemKind, Node};

/// A swipe may reveal a panel only if it was visible in the displayed scene
/// and is still visible after reading the live open side.
#[doc(hidden)]
pub fn try_prepare_swipe_side<E>(
    node: &Node,
    side: SwipeSide,
    input: InputRoute<'_>,
    current: impl FnOnce() -> Result<SwipeSide, E>,
    panel_visible: impl FnOnce(ItemKind) -> Result<bool, E>,
) -> Result<bool, E> {
    crate::property::watch_reads(|reads| {
        if !input.is_current()
            || !node.accepts_swipe_side(current()?, side)
            || reads.changed()
            || !input.is_current()
        {
            return Ok(false);
        }
        if let Some(panel) = side.panel()
            && !panel_visible(panel)?
        {
            return Ok(false);
        }
        Ok(!reads.changed() && input.is_current())
    })
}

#[doc(hidden)]
pub fn prepare_swipe_side(
    node: &Node,
    side: SwipeSide,
    input: InputRoute<'_>,
    current: impl FnOnce() -> SwipeSide,
    panel_visible: impl FnOnce(ItemKind) -> bool,
) -> bool {
    try_prepare_swipe_side(
        node,
        side,
        input,
        || Ok::<_, std::convert::Infallible>(current()),
        |panel| Ok(panel_visible(panel)),
    )
    .unwrap_or_else(|error| match error {})
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwipeSide {
    #[default]
    Closed,
    Left,
    Right,
}

impl SwipeSide {
    pub fn panel(self) -> Option<ItemKind> {
        match self {
            Self::Closed => None,
            Self::Left => Some(ItemKind::SwipeLeft),
            Self::Right => Some(ItemKind::SwipeRight),
        }
    }

    #[doc(hidden)]
    pub fn full_swipe_property(self) -> Option<&'static str> {
        match self {
            Self::Closed => None,
            Self::Left => Some("full-swipe-left"),
            Self::Right => Some("full-swipe-right"),
        }
    }
}
