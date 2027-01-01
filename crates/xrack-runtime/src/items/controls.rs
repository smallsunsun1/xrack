use super::{
    ItemView, Node, NodeChanges, SceneFeature,
    rules::{Comparison, ItemRules, Key},
};
use crate::{
    ActionKey, ButtonGroupMembership, CustomItemUpdate, PropertyId as Id,
    controls::behavior::RadioOptionBlock,
};
use std::rc::Rc;
use xrack_syntax::item_schema::PropertyEffect;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Push,
    Dialog,
    Tool,
    Round,
    Delay,
}
pub struct RadioGroup;
pub struct ComboBox;
pub struct TextInput;
pub struct Slider {
    pub interval: bool,
}
pub struct Progress;
pub struct Native;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ButtonViewState {
    pub action: Option<ActionKey>,
    pub group: Option<ButtonGroupMembership>,
}
impl ButtonViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        action: None,
        group: None,
    };
}
impl ItemView<ButtonViewState> for ButtonStyle {
    fn changes<const FULL: bool>(a: &ButtonViewState, b: &ButtonViewState) -> NodeChanges {
        // Menu placement distinguishes action buttons from ordinary content.
        let mut changes = NodeChanges::geometry(a.action.is_some() != b.action.is_some());
        if FULL {
            changes.input = a != b;
            changes.accessibility = changes.input;
            changes.paint |= a.group != b.group;
        }
        changes
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadioGroupState {
    pub(crate) blocks: Option<Rc<Vec<RadioOptionBlock>>>,
}
impl RadioGroupState {
    pub(super) const EMPTY: &'static Self = &Self { blocks: None };
}
impl ItemView<RadioGroupState> for RadioGroup {
    fn changes<const FULL: bool>(a: &RadioGroupState, b: &RadioGroupState) -> NodeChanges {
        NodeChanges {
            input: FULL && a != b,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorViewState {
    pub(crate) editable_styled_text: bool,
}
impl EditorViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        editable_styled_text: false,
    };
}
impl ItemView<EditorViewState> for TextInput {
    fn changes<const FULL: bool>(a: &EditorViewState, b: &EditorViewState) -> NodeChanges {
        NodeChanges {
            input: a != b,
            accessibility: a != b,
            ..NodeChanges::geometry(a != b)
        }
    }
}

impl ItemRules for TextInput {
    fn features(&self, node: &Node) -> u32 {
        if node.link_document().is_some() {
            SceneFeature::TextLinks as u32
        } else {
            0
        }
    }
    fn feature_input(&self, id: Id) -> bool {
        matches!(id, Id::TEXT | Id::STYLED_CONTENT | Id::INPUT_TYPE)
    }
}
impl ItemRules for ComboBox {
    fn input_changes(&self, c: &Comparison<'_>) -> NodeChanges {
        let (Some(a), Some(b)) = (
            c.before.combo_box_properties(),
            c.after.combo_box_properties(),
        ) else {
            return NodeChanges {
                input: true,
                accessibility: true,
                ..Default::default()
            };
        };
        // Swapping a string model can preserve every pixel while invalidating
        // pressed rows and accessible actions. Selected text is frozen here.
        let changed = !std::ptr::eq(a, b) && a != b;
        NodeChanges {
            input: changed,
            accessibility: changed,
            ..Default::default()
        }
    }

    fn features(&self, node: &Node) -> u32 {
        if crate::is_font_family_choice(node) {
            SceneFeature::FontFamilyChoice as u32
        } else {
            0
        }
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::FONT_PICKER_FIELD
    }
}
impl ItemRules for Slider {
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        (key.id() == Some(Id::VALUE) && c.before.children.is_empty() && c.after.children.is_empty())
            .then_some(false)
    }
}
impl ItemRules for Progress {
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        (key.id() == Some(Id::PROGRESS)
            && c.before.children.is_empty()
            && c.after.children.is_empty())
        .then_some(false)
    }
}
impl Native {
    pub(super) fn paint_only(before: &Node, after: &Node) -> bool {
        before.text(Id::IMPLEMENTATION) == after.text(Id::IMPLEMENTATION)
            && (before.widget_inputs() != after.widget_inputs()
                || [Id::DATA, Id::REVISION]
                    .into_iter()
                    .any(|id| before.properties.get(id) != after.properties.get(id)))
            && before.custom_item().is_some_and(|item| {
                item.update_effects(before.custom_item_data(), after.custom_item_data())
                    == CustomItemUpdate::Paint
            })
    }
}
impl ItemRules for Native {
    fn features(&self, _: &Node) -> u32 {
        SceneFeature::CustomItem as u32
    }
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        match key.id() {
            Some(Id::DATA | Id::REVISION) if c.custom_paint => Some(false),
            None if c.custom_paint && key.name() == crate::scene::widget::INPUTS => Some(false),
            None if key.name() == "__custom-paint-revision" => Some(false),
            _ => None,
        }
    }
}
