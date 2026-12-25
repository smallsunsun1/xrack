//! Resolve a key once, after the host has handled IME and system shortcuts.
//! Hosts with native window effects consume the typed result directly.
use super::{
    ControlInput, Interaction, LayoutNode, NavigationKey, Node, RangeInput, RowSelection,
    ScrollBarUpdate, SplitResize,
};
use xrack_runtime::{Component, KeyModifiers};

pub enum NavigationAction {
    Control(ControlInput),
    Range(RangeInput),
    Scroll(ScrollBarUpdate),
    Split(SplitResize),
    Relayout,
    Consumed,
}

impl NavigationAction {
    /// Apply to a headless component. A consumed key can leave state unchanged.
    pub fn apply(self, component: &mut impl Component, scene: &Node) -> bool {
        match self {
            Self::Control(input) => component.control_at(scene, &input.path, input.action),
            Self::Range(input) => component.adjust_range_at(scene, &input.path, input.action),
            Self::Scroll(update) => update.apply(component, scene),
            Self::Split(resize) => resize.apply(component, scene),
            Self::Relayout => true,
            Self::Consumed => false,
        }
    }
}

impl ScrollBarUpdate {
    pub fn apply(self, component: &mut impl Component, scene: &Node) -> bool {
        match self {
            Self::Unchanged => false,
            Self::ViewportMoved => true,
            Self::Range(input) => component.adjust_range_at(scene, &input.path, input.action),
        }
    }
}

impl SplitResize {
    pub fn apply(self, component: &mut impl Component, scene: &Node) -> bool {
        if let Some(sizes) = &self.sizes {
            component.resize_split_sizes_at(scene, &self.path, sizes)
        } else {
            component.resize_split_at(scene, &self.path, &self.weights)
        }
    }
}

impl Interaction {
    pub fn focused_tree_or_split(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.tree_has_focus(scene, layout)
            || self
                .focused
                .as_ref()
                .and_then(|target| scene.interactive_at_path(&target.path))
                .is_some_and(|node| node.kind == xrack_runtime::ItemKind::SplitHandle)
    }

    pub fn accepts_navigation(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.focused_tree_or_split(scene, layout)
            || self
                .focused
                .as_ref()
                .and_then(|target| scene.interactive_at_path(&target.path))
                .is_some_and(|node| node.kind.accepts_navigation())
    }

    /// Preserve native precedence. A handler can mutate focus or selection,
    /// so stop at the first match even if the component rejects the write.
    pub fn navigate(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
        modifiers: KeyModifiers,
        pressed: bool,
    ) -> Option<NavigationAction> {
        use NavigationAction as Action;
        if !pressed {
            return self
                .slider_key(scene, layout, key, false)
                .map(Action::Range);
        }
        if modifiers.primary
            && modifiers.shift
            && !modifiers.alt
            && let Some(action) = self.tab_move_key(scene, layout, key)
        {
            return Some(action.map_or(Action::Consumed, Action::Control));
        }
        if modifiers.alt
            && !(modifiers.shift || modifiers.control || modifiers.meta)
            && let Some(action) = self.table_row_move_key(scene, layout, key)
        {
            return Some(Action::Control(action));
        }
        if let Some(update) = self.scroll_bar_key(scene, layout, key) {
            return Some(Action::Scroll(update));
        }
        if let Some(resize) = self.split_key(scene, layout, key) {
            return Some(Action::Split(resize));
        }
        if let Some(input) = self.slider_key(scene, layout, key, true) {
            return Some(Action::Range(input));
        }
        if self.calendar_page_key(scene, layout, key) {
            return Some(Action::Relayout);
        }
        if (modifiers.primary || modifiers.control || modifiers.meta)
            && !modifiers.alt
            && matches!(key, NavigationKey::Home | NavigationKey::End)
            && let Some(corner) =
                self.table_corner(scene, layout, key == NavigationKey::End, modifiers.shift)
        {
            return Some(Action::Control(corner));
        }
        let selection = RowSelection::from_modifiers(modifiers, true);
        self.tree_key_with_selection(scene, layout, key, selection)
            .or_else(|| self.list_key_with_selection(scene, layout, key, selection))
            .or_else(|| self.group_key(scene, layout, key))
            .or_else(|| self.focused_item_key(scene, layout, key))
            .or_else(|| self.tumbler_key(scene, layout, key))
            .or_else(|| self.swipe_delegate_key(scene, layout, key))
            .or_else(|| self.swipe_key(scene, layout, key))
            .map(Action::Control)
            .or_else(|| {
                (matches!(
                    key,
                    NavigationKey::Up
                        | NavigationKey::Down
                        | NavigationKey::PageUp
                        | NavigationKey::PageDown
                ) && self.focused_tree_or_split(scene, layout))
                .then_some(Action::Consumed)
            })
    }
}
