//! Metadata emitted by the native planning passes. An absent or unfamiliar
//! update effect must take the normal dependency and layout checks.
use crate::OperationRef;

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

    pub fn is_static_subtree(self) -> bool {
        self.attribute("xr.static_subtree") == Some("true")
    }

    pub fn static_subtree_group(self) -> Option<i64> {
        self.integer_attribute("xr.static_subtree_group")
    }

    pub fn static_repeat_count(self) -> Option<i64> {
        self.integer_attribute("xr.static_repeat_count")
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
