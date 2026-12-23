//! Shared ownership and input rules for replaceable control parts.
use crate::builtins::ItemKind;

#[derive(Clone, Copy, Debug)]
pub struct ControlPart {
    pub owners: &'static [ItemKind],
    pub description: &'static str,
    /// Pure artwork delegates hit testing and accessibility to its owner.
    pub artwork: bool,
}

impl ControlPart {
    pub fn accepts(self, owner: ItemKind) -> bool {
        self.owners
            .contains(&owner.delegate_base().unwrap_or(owner))
    }
}

macro_rules! parts {
    ($($part:ident ($artwork:literal, [$($owner:ident),+], $help:literal);)+) => {
        impl ItemKind {
            pub const fn control_part(self) -> Option<ControlPart> {
                match self {
                    $(Self::$part => Some(ControlPart {
                        owners: &[$(Self::$owner),+],
                        description: $help,
                        artwork: $artwork,
                    }),)+
                    _ => None,
                }
            }

            pub const fn part_owner_names(self) -> &'static [&'static str] {
                match self {
                    $(Self::$part => &[$(stringify!($owner)),+],)+
                    _ => &[],
                }
            }
        }
    };
}

parts! {
    ControlBackground(true, [Button, ToolButton, RoundButton, DelayButton, DialogButton, ComboBox], "background artwork underneath the control's content");
    ButtonContent(true, [Button, ToolButton, RoundButton, DelayButton, TabButton, DialogButton], "replacement button label and icon");
    EmptyState(false, [ListView, GridView, StandardListView, TableView, StandardTableView, TreeView], "content shown when the view has no rows");
    SliderHandle(true, [Slider], "artwork for the slider handle");
    RangeLowerHandle(true, [RangeSlider], "artwork for the lower handle");
    RangeUpperHandle(true, [RangeSlider], "artwork for the upper handle");
    ProgressTrack(true, [ProgressIndicator], "artwork laid out over the whole progress track");
    ProgressFill(true, [ProgressIndicator], "artwork resized and positioned by the current progress");
    ScrollTrack(true, [ScrollBar, ScrollIndicator], "artwork covering the resolved scrollbar track");
    ScrollThumb(true, [ScrollBar, ScrollIndicator], "artwork following the actual scrollbar thumb");
    ToggleIndicator(true, [CheckBox, RadioButton, Switch], "replacement toggle indicator");
    SwitchThumb(true, [Switch], "switch thumb laid out at the current drag position");
    SpinUpIndicator(true, [SpinBox, DoubleSpinBox], "increment button artwork");
    SpinDownIndicator(true, [SpinBox, DoubleSpinBox], "decrement button artwork");
    ComboContent(true, [ComboBox], "replacement content for the selected value of a ComboBox");
    ComboIndicator(true, [ComboBox], "dropdown artwork at the trailing edge of a ComboBox");
    ComboOption(false, [ComboBox], "visual template for a visible option in a ComboBox");
    ComboPopup(true, [ComboBox], "style the option list or supply an interactive replacement popup");
    TumblerOption(false, [Tumbler], "visual template for a visible row in a Tumbler");
    PathViewOption(false, [PathView], "visual template for an item on a PathView");
    TreeDisclosure(true, [TreeRow], "branch disclosure artwork driven by the TreeView");
    SectionHeader(false, [ListView, StandardListView], "visual template for each section heading in a list");
    SelectionStartHandle(true, [TableView, StandardTableView], "artwork at the leading corner of a table selection");
    SelectionEndHandle(true, [TableView, StandardTableView], "artwork at the trailing corner of a table selection");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_agree_with_the_public_vocabulary_and_delegate_owners() {
        for part in ItemKind::language_items() {
            let Some(spec) = part.control_part() else {
                continue;
            };
            assert!(!spec.owners.is_empty() && !spec.description.is_empty());
            for owner in ItemKind::language_items() {
                let base = owner.delegate_base().unwrap_or(owner);
                assert_eq!(
                    spec.accepts(owner),
                    part.part_owner_names().contains(&base.name())
                );
            }
        }
        assert!(
            ItemKind::ButtonContent
                .control_part()
                .unwrap()
                .accepts(ItemKind::ItemDelegate)
        );
        assert!(
            !ItemKind::ControlBackground
                .control_part()
                .unwrap()
                .accepts(ItemKind::ListView)
        );
    }
}
