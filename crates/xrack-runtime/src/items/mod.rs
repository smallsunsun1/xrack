//! Runtime half of the built-in items. The same descriptors implement
//! layout::Item in xrack-layout. This layer has no renderer or layout dependency.
use crate::{Node, NodeChanges, SceneFeature};
use std::rc::Rc;

mod controls;
mod graphics;
mod navigation;
mod rows;
mod rules;

pub use controls::*;
pub use graphics::*;
pub use navigation::*;
pub use rows::*;
pub(crate) use rules::{
    Comparison, LayoutComparison, affects_features, can_skip_clipped_group, features,
    independent_height,
};

/// One component owns each payload and the rules for comparing two snapshots.
/// FULL=false is the measurement-only path. Skip expensive visual comparisons there.
pub(crate) trait ItemView<S> {
    /// Set when a write can add or remove a feature of the subtree.
    const SUBTREE_FEATURES: bool = false;

    fn changes<const FULL: bool>(old: &S, new: &S) -> NodeChanges;

    fn features(_state: &S) -> u32 {
        0
    }
}

impl NodeChanges {
    pub(crate) fn geometry(changed: bool) -> Self {
        Self {
            measure: changed,
            paint: changed,
            ..Self::default()
        }
    }

    pub(crate) fn merge(&mut self, delta: Self) {
        self.measure |= delta.measure;
        self.transform |= delta.transform;
        self.clip |= delta.clip;
        self.input |= delta.input;
        self.paint |= delta.paint;
        self.accessibility |= delta.accessibility;
    }
}

/// Only one family is active. Small states fit inside the node, while a
/// shared allocation for a larger variant has exactly that variant's size.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ItemViewState {
    #[default]
    Empty,
    List(Rc<ListViewState>),
    Table(Rc<TableViewState>),
    Tree(Rc<TreeViewState>),
    Row(Rc<TableRowState>),
    Cell(TableCellState),
    Stack(Rc<StackViewState>),
    Split(Rc<SplitViewState>),
    Button(Rc<ButtonViewState>),
    RadioGroup(RadioGroupState),
    Editor(EditorViewState),
    Canvas(Rc<CanvasViewState>),
    Media(MediaViewState),
    Repeat(RepeatViewState),
}

trait Slot<T> {
    fn write(&mut self) -> &mut T;
    fn shared(&self, other: &Self) -> bool;
}

impl<T> Slot<T> for T {
    fn write(&mut self) -> &mut T {
        self
    }
    fn shared(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl<T: Clone> Slot<T> for Rc<T> {
    fn write(&mut self) -> &mut T {
        Rc::make_mut(self)
    }
    fn shared(&self, other: &Self) -> bool {
        Rc::ptr_eq(self, other)
    }
}

// Exhaustive matches below require an owner and an invalidation policy
// for every variant. The same accessors serve inline and shared states.
macro_rules! item_views {
    ($($variant:ident($state:ident) => $owner:ty, $read:ident, $vis:vis $edit:ident;)*) => {
        impl ItemViewState {
            pub(crate) fn shared_with(&self, other: &Self) -> bool {
                match (self, other) {
                    (Self::Empty, Self::Empty) => true,
                    $(
                        (Self::$variant(a), Self::$variant(b)) => Slot::<$state>::shared(a, b),
                    )*
                    _ => false,
                }
            }

            pub(crate) fn contributes_features(&self) -> bool {
                match self {
                    Self::Empty => false,
                    $(Self::$variant(_) => <$owner as ItemView<$state>>::SUBTREE_FEATURES,)*
                }
            }

            pub(crate) fn features(&self) -> u32 {
                match self {
                    Self::Empty => 0,
                    $(Self::$variant(state) => <$owner as ItemView<$state>>::features(state),)*
                }
            }

            pub(crate) fn changes<const FULL: bool>(&self, other: &Self) -> NodeChanges {
                match (self, other) {
                    (Self::Empty, Self::Empty) => NodeChanges::default(),
                    $(
                        (Self::$variant(a), Self::$variant(b)) => {
                            <$owner as ItemView<$state>>::changes::<FULL>(a, b)
                        }
                        (Self::$variant(a), Self::Empty) => {
                            <$owner as ItemView<$state>>::changes::<FULL>(a, $state::EMPTY)
                        }
                        (Self::Empty, Self::$variant(b)) => {
                            <$owner as ItemView<$state>>::changes::<FULL>($state::EMPTY, b)
                        }
                    )*
                    _ => NodeChanges {
                        input: true,
                        accessibility: true,
                        ..NodeChanges::geometry(true)
                    },
                }
            }
        }

        impl Node {
            $(
                #[inline]
                pub fn $read(&self) -> &$state {
                    match self.item_view_state() {
                        ItemViewState::$variant(state) => state,
                        _ => $state::EMPTY,
                    }
                }

                #[doc(hidden)]
                $vis fn $edit(&mut self) -> &mut $state {
                    let invalidate = <$owner as ItemView<$state>>::SUBTREE_FEATURES
                        || self.item_view_state().contributes_features();
                    let slot = self.edit_item_view(invalidate);
                    if !matches!(slot, ItemViewState::$variant(_)) {
                        *slot = ItemViewState::$variant(Default::default());
                    }
                    match slot {
                        ItemViewState::$variant(state) => Slot::<$state>::write(state),
                        _ => unreachable!("the view was initialized above"),
                    }
                }
            )*
        }
    };
}

item_views! {
    List(ListViewState) => Rows, plain_list_view, pub plain_list_view_mut;
    Table(TableViewState) => Rows, table_view, pub table_view_mut;
    Tree(TreeViewState) => Rows, tree_view, pub tree_view_mut;
    Row(TableRowState) => TableRow, table_row, pub(crate) table_row_mut;
    Cell(TableCellState) => TableCell, cell_view, pub cell_view_mut;
    Stack(StackViewState) => PageView, stack_view, pub stack_view_mut;
    Split(SplitViewState) => SplitView, split_view, pub split_view_mut;
    Button(ButtonViewState) => ButtonStyle, button_view, pub button_view_mut;
    RadioGroup(RadioGroupState) => RadioGroup, radio_view, pub radio_view_mut;
    Editor(EditorViewState) => TextInput, editor_view, pub editor_view_mut;
    Canvas(CanvasViewState) => Rectangle, canvas_view, pub canvas_view_mut;
    Media(MediaViewState) => Media, media_view, pub media_view_mut;
    Repeat(RepeatViewState) => InlineRepeat, repeat_view, pub repeat_view_mut;
}

impl Node {
    /// The active view snapshot. Fonts, animation declarations, and live
    /// instance handles are shared independently of this state.
    #[inline]
    pub fn item_view_state(&self) -> &ItemViewState {
        &self.metadata.item
    }
}

#[cfg(test)]
mod tests;
