//! Metadata emitted by the native planning passes. An absent or unfamiliar
//! update effect must take the normal dependency and layout checks.
use crate::{OperationKind, OperationRef};
use xrack_syntax::item_schema::{PropertyEffect, UpdatePlan};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateEffect {
    Paint,
    Accessibility,
    Unspecified,
}

impl UpdateEffect {
    pub fn can_reuse_layout(self) -> bool {
        matches!(self, Self::Paint | Self::Accessibility)
    }
}

impl OperationRef<'_> {
    pub fn update_effect(self) -> UpdateEffect {
        match self.attribute("xr.update_effect") {
            Some("paint") => UpdateEffect::Paint,
            Some("accessibility") => UpdateEffect::Accessibility,
            _ => UpdateEffect::Unspecified,
        }
    }

    /// Decode trusted planning metadata once per element, before either
    /// backend specializes or folds literal bindings. An unknown guard or a
    /// marker for the wrong declaration cannot grant a layout exemption.
    pub fn element_update_plan(self, planned: bool) -> UpdatePlan {
        if !planned || self.kind() != OperationKind::Element {
            return UpdatePlan::NONE;
        }
        let Some(kind) = self.item_kind() else {
            return UpdatePlan::NONE;
        };
        let mut plan = UpdatePlan::NONE;
        for binding in self.children_of(OperationKind::Bind) {
            let effect = binding.update_effect();
            if effect == UpdateEffect::Unspecified {
                continue;
            }
            let Some(id) = binding.property_id() else {
                continue;
            };
            let rule = id.effect(kind);
            if matches!(
                (rule, effect, binding.attribute("xr.layout_guard")),
                (PropertyEffect::Paint, UpdateEffect::Paint, None)
                    | (
                        PropertyEffect::Accessibility,
                        UpdateEffect::Accessibility,
                        None
                    )
                    | (
                        PropertyEffect::FixedText,
                        UpdateEffect::Paint,
                        Some("fixed-text")
                    )
                    | (
                        PropertyEffect::FixedImage,
                        UpdateEffect::Paint,
                        Some("fixed-image")
                    )
                    | (
                        PropertyEffect::WindowLayer,
                        UpdateEffect::Paint,
                        Some("window-layer")
                    )
            ) {
                plan = plan.with(rule);
            }
        }
        plan
    }

    /// Dense indices belong to a single optimized component. Dynamic mounts
    /// and raw modules never share a property cache across instances.
    pub fn render_slot(self) -> Option<usize> {
        self.integer_attribute("xr.render_slot")
            .and_then(|index| u8::try_from(index).ok())
            .map(usize::from)
    }

    pub fn render_slot_count(self) -> usize {
        self.integer_attribute("xr.render_slots")
            .filter(|count| (1..=256).contains(count))
            .map_or(0, |count| count as usize)
    }

    pub fn is_static_subtree(self) -> bool {
        self.attribute("xr.static_subtree") == Some("true")
    }

    pub fn static_subtree_group(self) -> Option<i64> {
        self.integer_attribute("xr.static_subtree_group")
    }

    pub fn static_repeat_count(self) -> Option<i64> {
        self.integer_attribute("xr.static_repeat_count")
    }

    pub fn planned_fill_instances(self, enabled: bool) -> bool {
        enabled
            && self.kind() == OperationKind::Element
            && self.attribute("xr.repeat_instances") == Some("fill")
            && self.children_of(OperationKind::Repeat).next().is_some()
    }

    pub fn is_empty_repeat(self) -> bool {
        self.attribute("xr.empty_repeat") == Some("true")
    }

    pub fn is_statically_hidden(self) -> bool {
        self.attribute("xr.static_hidden") == Some("true")
    }

    pub fn has_precompiled_path(self) -> bool {
        self.attribute("xr.precompiled_path") == Some("true")
    }

    pub fn cache_callback_default(self) -> bool {
        self.attribute("xr.cache_callback_default") == Some("true")
    }

    pub fn inline_callback_default(self) -> bool {
        self.attribute("xr.inline_callback_default") == Some("true")
    }
}
