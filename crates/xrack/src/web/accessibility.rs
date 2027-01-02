//! Project the completed frame, including materialized rows, into DOM semantics.
//! A DOM event must match the current route revision and the captured XRack target.
use super::bindings::{array, put, record};
use crate::{
    AccessibleLive, CheckState, ItemKind, Node, PropertyRef, RangeAction, RowKey, button_text,
    combo_text, group_index,
    layout::{
        Interaction, LayoutNode, Target,
        semantics::{self, Role},
    },
    renderer::{EmbeddedAccessAction, EmbeddedView},
    text_input_value,
};
use std::rc::{Rc, Weak};
use wasm_bindgen::JsValue;

#[derive(Default)]
pub(super) struct Tree {
    generation: u64,
    root: Weak<Node>,
    focus: Option<Target>,
    revision: u32,
    routes: Vec<Route>,
    items: Vec<Vec<(&'static str, Attribute)>>,
}

// Keep the small projection in Rust. A moving cursor or 3D camera can
// invalidate every frame without changing a single accessible value.
#[derive(PartialEq)]
enum Attribute {
    Text(Box<str>),
    Bool(bool),
    Number(f64),
}
impl From<&str> for Attribute {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<bool> for Attribute {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<f64> for Attribute {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
impl From<u32> for Attribute {
    fn from(value: u32) -> Self {
        Self::Number(value.into())
    }
}
impl Attribute {
    fn js(&self) -> JsValue {
        match self {
            Self::Text(value) => value.as_ref().into(),
            Self::Bool(value) => (*value).into(),
            Self::Number(value) => (*value).into(),
        }
    }
}

#[derive(PartialEq)]
struct Route {
    target: Target,
    enabled: bool,
    activate: bool,
    edit: bool,
    range: bool,
}

impl Tree {
    pub fn update(&mut self, view: &EmbeddedView) -> Result<JsValue, JsValue> {
        let Some((frame, input, _)) = view.frame_context() else {
            return Ok(JsValue::UNDEFINED);
        };
        if self.generation == frame.generation()
            && self.root.as_ptr() == Rc::as_ptr(frame.scene())
            && self.focus == input.focused
            && input.editor.is_none()
        {
            return Ok(JsValue::UNDEFINED);
        }
        let mut builder = Builder {
            root: frame.scene(),
            input,
            items: Vec::new(),
            labels: semantics::LabelRelations::default(),
            routes: Vec::new(),
            path: Vec::new(),
        };
        builder.visit(frame.scene(), frame.layout(), None, None, None);
        for (field, label) in builder.labels.pairs() {
            builder.items[field].push(("labelledBy", (label as u32).into()));
        }
        self.root = Rc::downgrade(frame.scene());
        self.focus = input.focused.clone();
        self.generation = frame.generation();
        if self.routes != builder.routes {
            // Never invalidate a queued worker action just because a label changed.
            self.revision = self.revision.wrapping_add(1);
            self.routes = builder.routes;
        } else if self.items == builder.items {
            return Ok(JsValue::UNDEFINED);
        }
        self.items = builder.items;
        let rows = array();
        for attributes in &self.items {
            let item = record();
            for (key, value) in attributes {
                put(&item, key, &value.js())?;
            }
            rows.push(&item);
        }
        let update = record();
        put(&update, "revision", &self.revision.into())?;
        put(&update, "items", &rows)?;
        Ok(update)
    }

    pub fn dispatch(
        &self,
        view: &mut EmbeddedView,
        revision: u32,
        index: u32,
        action: &str,
        value: &str,
    ) -> bool {
        if revision != self.revision {
            return false;
        }
        let Some(route) = self.routes.get(index as usize).filter(|r| r.enabled) else {
            return false;
        };
        let action = match action {
            "activate" if route.activate => EmbeddedAccessAction::Activate,
            "focus" if route.target.focusable => EmbeddedAccessAction::Focus,
            "edit" if route.edit => EmbeddedAccessAction::Edit(value),
            "increase" if route.range => EmbeddedAccessAction::Range(RangeAction::Increase),
            "decrease" if route.range => EmbeddedAccessAction::Range(RangeAction::Decrease),
            "set" if route.range => {
                let Some(number) = value.parse::<f64>().ok().filter(|n| n.is_finite()) else {
                    return false;
                };
                EmbeddedAccessAction::Range(RangeAction::SetValue(number))
            }
            _ => return false,
        };
        view.accessibility_action(route.target.clone(), action)
    }
}

struct Builder<'a> {
    root: &'a Node,
    input: &'a Interaction,
    items: Vec<Vec<(&'static str, Attribute)>>,
    labels: semantics::LabelRelations,
    routes: Vec<Route>,
    path: Vec<usize>,
}

impl Builder<'_> {
    fn visit(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        parent: Option<u32>,
        view: Option<ItemKind>,
        row: Option<RowKey>,
    ) {
        let Some(bounds) = layout
            .tab_header
            .or_else(|| layout.visible.then_some(layout.bounds))
        else {
            return;
        };
        if matches!(
            node.kind,
            ItemKind::Tooltip | ItemKind::StandardListItem | ItemKind::ScrollIndicator
        ) || semantics::ignored(node)
        {
            return;
        }
        let rect = layout.visible_window_bounds(bounds);
        let visible = rect.width > 0. && rect.height > 0.;
        if !visible && !layout.allows_overflow() {
            return;
        }
        let row = node.routing_row_key().or(row);
        let role = semantics::role(node, view);
        let named = node
            .text("accessible-name")
            .filter(|s| !s.trim().is_empty());
        let description = node.text("accessible-description");
        let parent = if visible && (role != Role::Group || named.is_some() || description.is_some())
        {
            let target = semantics::target(node, &self.path, row);
            let focused = self.input.focused.as_ref() == Some(&target);
            let activate = semantics::supports_click(node);
            let edit = matches!(
                role,
                Role::TextInput
                    | Role::SearchInput
                    | Role::MultilineTextInput
                    | Role::EditableComboBox
            ) && !node.text_read_only();
            let range = role == Role::Slider;
            let mut item = Vec::with_capacity(6);
            let mut set = |key: &'static str, value: Attribute| item.push((key, value));
            if let Some(parent) = parent {
                set("parent", parent.into());
            }
            let heading = node
                .int("accessible-heading-level")
                .filter(|n| (1..=6).contains(n) && role == Role::Label);
            let aria = if heading.is_some() {
                "heading"
            } else {
                dom_role(role)
            };
            set("role", aria.into());
            let label = named.or_else(|| match role {
                Role::Button | Role::Switch | Role::RadioButton | Role::CheckBox => {
                    Some(button_text(node))
                }
                Role::Label => node
                    .styled_text("text")
                    .map(|s| s.text())
                    .or_else(|| node.text("text")),
                Role::TextInput
                | Role::SearchInput
                | Role::PasswordInput
                | Role::MultilineTextInput => node.text("placeholder-text"),
                Role::Tab | Role::MenuItem | Role::ListBoxOption | Role::Cell => {
                    node.text("text").or_else(|| node.text("title"))
                }
                Role::Image => description,
                _ => node.text("title"),
            });
            if let Some(label) = label {
                set("name", label.into());
            }
            if let Some(text) = description {
                set("description", text.into());
            }
            if let Some(level) = heading {
                set("level", (level as u32).into());
            }
            match node.properties.get("accessible-live") {
                Some(PropertyRef::AccessibleLive(AccessibleLive::Polite)) => {
                    set("live", "polite".into())
                }
                Some(PropertyRef::AccessibleLive(AccessibleLive::Assertive)) => {
                    set("live", "assertive".into())
                }
                _ => {}
            }
            if !layout.enabled {
                set("disabled", true.into());
            }
            if focused {
                set("focused", true.into());
            }
            if target.focusable {
                set("focusable", true.into());
            }
            if activate {
                set("activate", true.into());
            }
            if edit {
                set("editable", true.into());
            }
            match role {
                Role::CheckBox => set(
                    "checked",
                    match node.check_state() {
                        CheckState::Checked => "true",
                        CheckState::Unchecked => "false",
                        CheckState::PartiallyChecked => "mixed",
                    }
                    .into(),
                ),
                Role::Switch | Role::RadioButton => {
                    let checked = if role == Role::RadioButton && node.button_view().group.is_none()
                    {
                        self.path.split_last().is_some_and(|(&index, parent)| {
                            self.root.at_path(parent).and_then(group_index) == Some(index)
                        })
                    } else {
                        node.check_state() == CheckState::Checked
                    };
                    set("checked", checked.into());
                }
                Role::Button if node.boolean("checkable", false) => {
                    set("pressed", node.boolean("checked", false).into())
                }
                Role::Tab | Role::ListBoxOption | Role::TreeItem => set(
                    "selected",
                    node.boolean("selected", node.boolean("checked", false))
                        .into(),
                ),
                Role::PasswordInput => set("password", true.into()),
                Role::TextInput
                | Role::SearchInput
                | Role::MultilineTextInput
                | Role::EditableComboBox
                    if !node.is_password() =>
                {
                    if role == Role::MultilineTextInput {
                        set("multiline", true.into());
                    }
                    if focused {
                        set("value", self.input.editor_value(node).as_ref().into());
                    } else {
                        set("value", text_input_value(node).into());
                    }
                }
                Role::ComboBox => set("value", combo_text(node).into()),
                Role::Slider if node.kind == ItemKind::CustomItem => {
                    let range = xrack_runtime::SliderRange::from_node(node);
                    set("min", range.minimum().into());
                    set("max", range.maximum().into());
                    set("now", range.value().into());
                }
                Role::Slider | Role::ProgressIndicator | Role::SpinButton | Role::ScrollBar => {
                    for (key, property, default) in [
                        ("min", "minimum", 0.),
                        ("max", "maximum", 100.),
                        ("now", "value", 0.),
                    ] {
                        set(key, node.number(property).unwrap_or(default).into());
                    }
                }
                _ => {}
            }
            let id = self.items.len() as u32;
            self.labels.record(node, self.items.len());
            self.items.push(item);
            self.routes.push(Route {
                target,
                enabled: layout.enabled,
                activate,
                edit,
                range,
            });
            Some(id)
        } else {
            parent
        };
        let view = match node.kind {
            ItemKind::ListView
            | ItemKind::GridView
            | ItemKind::StandardListView
            | ItemKind::TableView
            | ItemKind::TreeView => Some(node.kind),
            _ => view,
        };
        for (index, child) in node.materialized_children() {
            if let Some(child_layout) = layout.child_at(index) {
                self.path.push(index);
                self.visit(child, child_layout, parent, view, row);
                self.path.pop();
            }
        }
    }
}

fn dom_role(role: Role) -> &'static str {
    match role {
        Role::Button => "button",
        Role::CheckBox => "checkbox",
        Role::RadioButton => "radio",
        Role::Switch => "switch",
        Role::RadioGroup => "radiogroup",
        Role::Label => "text",
        Role::Image => "img",
        Role::Group | Role::ScrollView => "group",
        Role::PasswordInput | Role::TextInput | Role::MultilineTextInput => "textbox",
        Role::SearchInput => "searchbox",
        Role::ComboBox | Role::EditableComboBox => "combobox",
        Role::Slider => "slider",
        Role::SpinButton => "spinbutton",
        Role::ProgressIndicator => "progressbar",
        Role::MenuBar => "menubar",
        Role::MenuItem => "menuitem",
        Role::Toolbar => "toolbar",
        Role::Dialog => "dialog",
        Role::Tab => "tab",
        Role::TabList => "tablist",
        Role::ListBox => "listbox",
        Role::List => "list",
        Role::Table => "table",
        Role::Tree => "tree",
        Role::Row => "row",
        Role::TreeItem => "treeitem",
        Role::ListBoxOption => "option",
        Role::ListItem => "listitem",
        Role::Cell => "cell",
        Role::Splitter => "separator",
        Role::ScrollBar => "scrollbar",
    }
}
