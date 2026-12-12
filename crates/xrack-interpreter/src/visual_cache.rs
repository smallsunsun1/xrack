use crate::VisualSlot;
use std::collections::HashMap;
use xrack_mlir::OperationKind;
use xrack_mlir::{
    OperationRef, ValueRef, VisualCacheGroup, VisualCacheKey, scene_children, visual_cache_operand,
};
use xrack_resources::visual::indexed_visual_bindings;
use xrack_syntax::builtins::ItemKind;

type Scope<'m> = Option<&'m str>;
type Key<'m> = VisualCacheKey<ValueRef<'m>>;

#[derive(Default)]
pub(crate) struct VisualBindings<'m> {
    slots: HashMap<(Scope<'m>, Key<'m>), VisualSlot>,
    planned: HashMap<VisualCacheGroup, VisualSlot>,
    next_slot: usize,
    use_visual_plan: bool,
}

pub(crate) fn repeat_scope(element: OperationRef<'_>) -> &str {
    element
        .attribute("key")
        .or_else(|| element.attribute("id"))
        .unwrap_or_default()
}

impl<'m> VisualBindings<'m> {
    pub(crate) fn new(root: OperationRef<'m>, use_visual_plan: bool) -> Self {
        let mut bindings = Self {
            use_visual_plan,
            ..Self::default()
        };
        bindings.index_scene(root, None);
        bindings.index_component_bindings(root);
        bindings
    }

    pub(crate) fn slot(&self, binding: OperationRef<'m>, scope: Scope<'m>) -> Option<VisualSlot> {
        let key = Key::for_binding(binding, self.use_visual_plan)?;
        self.slots
            .get(&(
                if key.uses_component_scope() {
                    None
                } else {
                    scope
                },
                key,
            ))
            .copied()
    }

    fn index(&mut self, binding: OperationRef<'m>, scope: Scope<'m>) {
        if visual_cache_operand(binding, self.use_visual_plan).is_none() {
            return;
        }
        let Some(key) = Key::for_binding(binding, self.use_visual_plan) else {
            return;
        };
        // Repeat invariants are allocated in the component's state.
        if scope.is_some() && key.uses_component_scope() {
            return;
        }
        if !self.slots.contains_key(&(scope, key)) {
            let slot = match key {
                Key::Operand(_) | Key::Initializer(_) => self.allocate(None),
                Key::Planned(group) => self.planned_slot(group),
            };
            self.slots.insert((scope, key), slot);
        }
    }

    fn allocate(&mut self, group: Option<VisualCacheGroup>) -> VisualSlot {
        let index = self.next_slot;
        self.next_slot += 1;
        VisualSlot { index, group }
    }

    pub(crate) fn planned_slot(&mut self, group: VisualCacheGroup) -> VisualSlot {
        if let Some(&slot) = self.planned.get(&group) {
            return slot;
        }
        let slot = self.allocate(Some(group));
        self.planned.insert(group, slot);
        slot
    }

    fn empty_repeat(&self, element: OperationRef<'m>) -> bool {
        self.use_visual_plan
            && element
                .children()
                .any(|child| child.kind() == OperationKind::Repeat && child.is_empty_repeat())
    }

    fn index_scene(&mut self, element: OperationRef<'m>, scope: Scope<'m>) {
        if self.empty_repeat(element) || self.use_visual_plan && element.is_static_subtree() {
            return;
        }
        let scope = if element
            .children()
            .any(|child| child.kind() == OperationKind::Repeat)
        {
            Some(repeat_scope(element))
        } else {
            scope
        };
        for binding in indexed_visual_bindings(element) {
            self.index(binding, scope);
        }
        for child in scene_children(element) {
            self.index_scene(child, scope);
        }
    }

    fn index_component_bindings(&mut self, element: OperationRef<'m>) {
        if self.empty_repeat(element) {
            return;
        }
        // Action and timer definitions are outside the ordinary scene slots.
        if matches!(
            element.item_kind(),
            Some(
                ItemKind::Action | ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock
            )
        ) {
            self.index_scene(element, None);
        }
        for child in element.children() {
            if matches!(
                child.kind(),
                OperationKind::Element | OperationKind::Instance
            ) {
                self.index_component_bindings(child);
            } else if self.use_visual_plan
                && matches!(
                    child.kind(),
                    OperationKind::Bind | OperationKind::LayoutBind | OperationKind::ShowIf
                )
                && matches!(
                    VisualCacheGroup::for_binding(child),
                    Some(VisualCacheGroup::RepeatInvariant(_))
                )
            {
                self.index(child, None);
            }
        }
    }
}
