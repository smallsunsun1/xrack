//! Platform-independent accessibility roles, derived from item behavior.
use crate::{Target, input::focusable};
use xrack_runtime::{InputType, ItemKind, Node, RowKey, combo_editable};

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

pub fn role(node: &Node, view: Option<ItemKind>) -> Role {
    if xrack_runtime::is_exclusive_push_option(node) {
        return Role::RadioButton;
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
        ItemKind::Button
        | ItemKind::ToolButton
        | ItemKind::RoundButton
        | ItemKind::DelayButton
        | ItemKind::DialogButton
        | ItemKind::TouchArea
        | ItemKind::SwipeDelegate => Role::Button,
        ItemKind::CheckBox => Role::CheckBox,
        ItemKind::Switch => Role::Switch,
        ItemKind::RadioButton => Role::RadioButton,
        ItemKind::RadioGroup => Role::RadioGroup,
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
        ItemKind::TextInput | ItemKind::LineEdit if node.is_password() => Role::PasswordInput,
        ItemKind::TextInput | ItemKind::LineEdit if node.input_type() == InputType::Search => {
            Role::SearchInput
        }
        ItemKind::TextInput | ItemKind::LineEdit => Role::TextInput,
        ItemKind::SearchField => Role::SearchInput,
        ItemKind::TextEdit | ItemKind::TextArea => Role::MultilineTextInput,
        ItemKind::ComboBox if combo_editable(node) => Role::EditableComboBox,
        ItemKind::ComboBox => Role::ComboBox,
        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb => Role::Slider,
        ItemKind::SplitHandle => Role::Splitter,
        ItemKind::SpinBox | ItemKind::DoubleSpinBox => Role::SpinButton,
        ItemKind::ProgressIndicator | ItemKind::Spinner | ItemKind::BusyIndicator => {
            Role::ProgressIndicator
        }
        ItemKind::MenuBar => Role::MenuBar,
        ItemKind::Menu => Role::MenuItem,
        ItemKind::ToolBar => Role::Toolbar,
        ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow => Role::Dialog,
        ItemKind::TabWidget | ItemKind::TabBar => Role::TabList,
        ItemKind::Tab | ItemKind::TabButton => Role::Tab,
        ItemKind::Tumbler | ItemKind::PathView | ItemKind::StandardListView => Role::ListBox,
        ItemKind::ListView | ItemKind::GridView => Role::List,
        ItemKind::ScrollView | ItemKind::Flickable => Role::ScrollView,
        ItemKind::ScrollBar => Role::ScrollBar,
        ItemKind::TableView => Role::Table,
        ItemKind::TreeView => Role::Tree,
        ItemKind::ListRow if view == Some(ItemKind::TableView) => Role::Row,
        ItemKind::ListRow if view == Some(ItemKind::TreeView) => Role::TreeItem,
        ItemKind::ListRow if view == Some(ItemKind::StandardListView) => Role::ListBoxOption,
        ItemKind::ListRow => Role::ListItem,
        ItemKind::TableCell | ItemKind::TreeCell => Role::Cell,
        _ => Role::Group,
    }
}

pub fn supports_click(node: &Node) -> bool {
    if node.kind == ItemKind::CustomItem {
        return node
            .custom_role()
            .is_some_and(xrack_runtime::CustomItemRole::activatable);
    }
    matches!(
        node.kind,
        ItemKind::Button
            | ItemKind::ToolButton
            | ItemKind::RoundButton
            | ItemKind::DelayButton
            | ItemKind::GroupBox
            | ItemKind::Expander
            | ItemKind::DialogButton
            | ItemKind::TouchArea
            | ItemKind::SwipeDelegate
            | ItemKind::CheckBox
            | ItemKind::Switch
            | ItemKind::RadioButton
            | ItemKind::ComboBox
            | ItemKind::Menu
            | ItemKind::Tab
            | ItemKind::TabButton
            | ItemKind::ListRow
    )
}
