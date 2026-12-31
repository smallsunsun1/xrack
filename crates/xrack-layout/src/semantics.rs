//! Platform-independent accessibility roles, derived from item behavior.
use crate::{Target, input::focusable};
use xrack_runtime::{
    ControlBehavior as Behavior, InputType, ItemKind, Node, RowKey, combo_editable,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Cell,
    CheckBox,
    ComboBox,
    Dialog,
    EditableComboBox,
    Group,
    Image,
    Label,
    List,
    ListBox,
    ListBoxOption,
    ListItem,
    MenuBar,
    MenuItem,
    MultilineTextInput,
    PasswordInput,
    ProgressIndicator,
    RadioButton,
    RadioGroup,
    Row,
    ScrollBar,
    ScrollView,
    SearchInput,
    Slider,
    SpinButton,
    Splitter,
    Switch,
    Tab,
    TabList,
    Table,
    TextInput,
    Toolbar,
    Tree,
    TreeItem,
}

pub fn target(node: &Node, path: &[usize], row: Option<RowKey>) -> Target {
    Target::from_node(path.to_vec(), node, focusable(node), row)
}

/// Hiding a decorative label changes neither painting nor pointer delivery.
pub fn ignored(node: &Node) -> bool {
    matches!(
        node.kind,
        ItemKind::Label | ItemKind::Text | ItemKind::StyledText
    ) && node.boolean("accessible-ignored", false)
}

/// Resolve label relationships using only objects that were actually
/// projected into this platform tree. The label can appear after its field.
/// A weak identity keeps separate instances of a delegate independent.
#[derive(Default)]
pub struct LabelRelations {
    labels: std::collections::BTreeMap<usize, Option<usize>>,
    fields: Vec<(usize, usize)>,
}

impl LabelRelations {
    pub fn record(&mut self, node: &Node, index: usize) {
        if ignored(node) {
            return;
        }
        if let Some(label) = node.accessible_label()
            && node
                .text("accessible-name")
                .is_none_or(|s| s.trim().is_empty())
        {
            self.fields.push((index, label.identity()));
        }
        if matches!(
            node.kind,
            ItemKind::Text | ItemKind::Label | ItemKind::StyledText
        ) && let Some(handle) = node.geometry_target()
            && ["accessible-name", "text"]
                .iter()
                .any(|name| node.text(name).is_some_and(|s| !s.trim().is_empty()))
        {
            // Ambiguous recycled identities must not link across rows.
            self.labels
                .entry(handle.identity())
                .and_modify(|slot| *slot = None)
                .or_insert(Some(index));
        }
    }

    pub fn pairs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.fields.iter().filter_map(|&(field, handle)| {
            self.labels
                .get(&handle)
                .copied()
                .flatten()
                .map(|label| (field, label))
        })
    }
}

pub fn role(node: &Node, view: Option<ItemKind>) -> Role {
    if xrack_runtime::is_exclusive_push_option(node) {
        return Role::RadioButton;
    }
    // Shared behavior owns the default semantics. Visual variants and custom
    // content cannot change these roles. Resolve structural parts below.
    match node.kind.behavior() {
        Behavior::PushButton
        | Behavior::DelayButton
        | Behavior::DialogButton
        | Behavior::SwipeDelegate => return Role::Button,
        Behavior::CheckBox => return Role::CheckBox,
        Behavior::Switch => return Role::Switch,
        Behavior::RadioButton => return Role::RadioButton,
        Behavior::RadioGroup => return Role::RadioGroup,
        Behavior::TextEntry if node.is_password() => return Role::PasswordInput,
        Behavior::TextEntry if node.input_type() == InputType::Search => return Role::SearchInput,
        Behavior::TextEntry => return Role::TextInput,
        Behavior::SearchField => return Role::SearchInput,
        Behavior::MultilineEntry => return Role::MultilineTextInput,
        Behavior::ComboBox if combo_editable(node) => return Role::EditableComboBox,
        Behavior::ComboBox => return Role::ComboBox,
        Behavior::Slider | Behavior::Dial => return Role::Slider,
        Behavior::SpinBox | Behavior::DoubleSpinBox => return Role::SpinButton,
        Behavior::TreeView => return Role::Tree,
        Behavior::TableSelection => return Role::Table,
        Behavior::TabOption => return Role::Tab,
        _ => {}
    }
    match node.kind {
        ItemKind::CustomItem if node.text_client().is_some_and(|c| c.multiline) => {
            Role::MultilineTextInput
        }
        ItemKind::CustomItem if node.text_client().is_some() => Role::TextInput,
        ItemKind::CustomItem => match node.custom_role() {
            Some(xrack_runtime::CustomItemRole::Slider(_)) => Role::Slider,
            Some(xrack_runtime::CustomItemRole::Switch(_)) => Role::Switch,
            Some(xrack_runtime::CustomItemRole::CheckBox(_)) => Role::CheckBox,
            Some(xrack_runtime::CustomItemRole::Button) => Role::Button,
            Some(xrack_runtime::CustomItemRole::Image) => Role::Image,
            _ => Role::Group,
        },
        ItemKind::TouchArea => Role::Button,
        ItemKind::StyledText if node.selectable_styled_text() => Role::MultilineTextInput,
        ItemKind::StyledText
            if node
                .styled_text("text")
                .is_some_and(|text| !text.links().is_empty()) =>
        {
            Role::Group
        }
        ItemKind::Text | ItemKind::Label | ItemKind::StyledText => Role::Label,
        ItemKind::Image | ItemKind::Sprite2D | ItemKind::AnimatedImage | ItemKind::MediaPlayer
            if ["accessible-name", "accessible-description"]
                .iter()
                .any(|name| node.text(name).is_some_and(|value| !value.is_empty())) =>
        {
            Role::Image
        }
        ItemKind::RangeThumb => Role::Slider,
        ItemKind::SplitHandle => Role::Splitter,
        ItemKind::ProgressIndicator | ItemKind::Spinner | ItemKind::BusyIndicator => {
            Role::ProgressIndicator
        }
        ItemKind::MenuBar => Role::MenuBar,
        ItemKind::Menu => Role::MenuItem,
        ItemKind::ToolBar => Role::Toolbar,
        ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow => Role::Dialog,
        ItemKind::TabWidget | ItemKind::TabBar => Role::TabList,
        ItemKind::Tumbler | ItemKind::PathView | ItemKind::StandardListView => Role::ListBox,
        ItemKind::ListView | ItemKind::GridView => Role::List,
        ItemKind::ScrollView | ItemKind::Flickable => Role::ScrollView,
        ItemKind::ScrollBar => Role::ScrollBar,
        ItemKind::ListRow if view == Some(ItemKind::TableView) => Role::Row,
        ItemKind::ListRow if view == Some(ItemKind::TreeView) => Role::TreeItem,
        ItemKind::ListRow if view == Some(ItemKind::StandardListView) => Role::ListBoxOption,
        ItemKind::ListRow => Role::ListItem,
        ItemKind::TableCell | ItemKind::TreeCell => Role::Cell,
        _ => Role::Group,
    }
}

/// The native accessibility adapter and contract tests must resolve radio
/// group membership and tri-state values using the same owner and row.
pub fn checked(scene: &Node, path: &[usize], node: &Node) -> Option<xrack_runtime::CheckState> {
    match role(node, None) {
        Role::CheckBox | Role::Switch => Some(node.check_state()),
        Role::RadioButton if node.button_view().group.is_none() => Some(
            path.split_last()
                .is_some_and(|(&index, parent)| {
                    scene.at_path(parent).and_then(xrack_runtime::group_index) == Some(index)
                })
                .into(),
        ),
        Role::RadioButton => Some(node.check_state()),
        Role::Button
            if node.kind.behavior() == Behavior::DelayButton
                || node.boolean("checkable", false) =>
        {
            Some(node.boolean("checked", false).into())
        }
        _ => None,
    }
}

pub fn supports_click(node: &Node) -> bool {
    if node.kind == ItemKind::CustomItem {
        return node
            .custom_role()
            .is_some_and(xrack_runtime::CustomItemRole::activatable);
    }
    matches!(
        node.kind.behavior(),
        Behavior::PushButton
            | Behavior::DelayButton
            | Behavior::GroupBox
            | Behavior::Expander
            | Behavior::DialogButton
            | Behavior::SwipeDelegate
            | Behavior::CheckBox
            | Behavior::Switch
            | Behavior::RadioButton
            | Behavior::ComboBox
            | Behavior::TabOption
    ) || matches!(
        node.kind,
        ItemKind::TouchArea | ItemKind::Menu | ItemKind::ListRow
    )
}
