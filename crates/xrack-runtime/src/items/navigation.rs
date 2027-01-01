use super::{ItemView, ItemViewState, ModelViewState, Node, NodeChanges, SceneFeature};
use crate::{ControlBehavior, ItemKind, StackSnapshot, SwipePreview};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLayout {
    Tabs,
    Swipe,
    Stack,
    StackLayout,
}
pub struct PageView(pub PageLayout);
pub struct SplitView;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StackViewState {
    pub snapshot: Option<Arc<StackSnapshot>>,
    pub swipe_preview: Option<Box<SwipePreview>>,
    pub model: ModelViewState,
}
impl StackViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        snapshot: None,
        swipe_preview: None,
        model: ModelViewState { stamp: None },
    };
}
impl ItemView<StackViewState> for PageView {
    const SUBTREE_FEATURES: bool = true;
    fn features(state: &StackViewState) -> u32 {
        // Only list preparation visits the separate swipe scene.
        let Some((_, page)) = state.swipe_preview.as_ref().and_then(|p| p.page.as_ref()) else {
            return 0;
        };
        let mut bits = SceneFeature::ListPreparation as u32;
        if page.contains_scene_feature(SceneFeature::VirtualList) {
            bits |= SceneFeature::VirtualList as u32;
        }
        bits
    }
    fn changes<const FULL: bool>(a: &StackViewState, b: &StackViewState) -> NodeChanges {
        // The same route with different arguments is a different entry, just
        // as in StackTransition. A revision alone never changes the page size.
        let (page_changed, snapshot_changed) = match (&a.snapshot, &b.snapshot) {
            (None, None) => (false, false),
            (Some(x), Some(y)) if Arc::ptr_eq(x, y) => (false, false),
            (Some(x), Some(y)) => (!x.same_current_entry(y), FULL && x != y),
            _ => (true, true),
        };
        let mut changes = NodeChanges::geometry(page_changed || a.swipe_preview != b.swipe_preview);
        if FULL {
            changes.input = changes.measure || snapshot_changed || a.model != b.model;
            changes.accessibility = changes.input;
            changes.paint |= snapshot_changed;
        }
        changes
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SplitViewState {
    pub weights: Option<Arc<[Option<f32>]>>,
    pub fill_pane: Option<&'static str>,
    pub fill_index: Option<usize>,
    pub sizes: Option<Arc<[Option<f32>]>>,
}
impl SplitViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        weights: None,
        fill_pane: None,
        fill_index: None,
        sizes: None,
    };
}
impl ItemView<SplitViewState> for SplitView {
    fn changes<const FULL: bool>(a: &SplitViewState, b: &SplitViewState) -> NodeChanges {
        NodeChanges::geometry(a != b)
    }
}

impl Node {
    /// Revision of the specific model that produced this item's input targets.
    pub fn model_stamp(&self) -> Option<(u64, u64)> {
        match self.item_view_state() {
            _ if self.kind == ItemKind::ComboBox => {
                self.combo_box_properties()?.model.as_deref()?.stamp()
            }
            ItemViewState::Stack(s) => s.model.stamp,
            _ => self.list_view().model.stamp,
        }
    }

    pub fn set_model_stamp(&mut self, stamp: Option<(u64, u64)>) {
        if stamp == self.model_stamp() {
            return;
        }
        match self.kind.behavior() {
            // Choice snapshots install labels and the source stamp atomically.
            ControlBehavior::ComboBox => {}
            ControlBehavior::SwipeView | ControlBehavior::StackView | ControlBehavior::TabGroup => {
                self.stack_view_mut().model.stamp = stamp
            }
            _ if self.kind == ItemKind::StackLayout => self.stack_view_mut().model.stamp = stamp,
            _ => self.list_view_mut().model.stamp = stamp,
        }
    }
}

impl super::rules::ItemRules for PageView {
    fn features(&self, _: &Node) -> u32 {
        SceneFeature::PageTransition as u32
    }
}

impl Node {
    #[doc(hidden)]
    pub fn swipe_preview_mut(&mut self) -> Option<&mut SwipePreview> {
        self.stack_view().swipe_preview.as_ref()?;
        self.stack_view_mut().swipe_preview.as_deref_mut()
    }
}
