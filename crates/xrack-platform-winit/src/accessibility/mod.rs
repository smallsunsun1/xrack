//! Project the prepared XRack scene into the native accessibility tree.

mod actions;
mod adjustments;
mod collections;
mod parts;
mod role_values;
mod tree;

pub(crate) use adjustments::{
    adjustment, requested_scroll, requested_standalone_scroll, spin_set_value,
    supports_ios_edit_activation, supports_text_value, swipe_scroll_selection,
};
use adjustments::{exact_numeric, scroll_actions};
use collections::{bounds, visible_tree_label};
use role_values::{mirrored_scroll, role};

use crate::accessibility_text::{
    EditorState, IosTextActions, TextDocument, accessible_text_value, project_styled_text,
    project_text, supports_ranges,
};
use accesskit::{
    Action, ActionData, CustomAction, HasPopup, Invalid, Live, Node as AccessibleNode, NodeId,
    Role, ScrollUnit, SortDirection, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use xrack_layout::{
    CalendarGeometry, Interaction, LayoutNode, MenuEntry, MenuPanel, NavigationKey, Rect,
    SearchGeometry, SplitHandleRange, Target, TextPosition, semantics, swipe_view_selection,
    tooltip_text,
};
use xrack_renderer_wgpu::TextSystem;
#[cfg(test)]
use xrack_runtime::InputType;
use xrack_runtime::ItemKind;
use xrack_runtime::{
    AccessibleLive, CalendarAction, CalendarState, CheckState, ControlAction, DecimalSpinRange,
    DialogRole, IndicatorState, ListMetrics, Node, Orientation, RangeAction, RowKey,
    ScrollBarRange, SliderInterval, SliderRange, SpinAction, SpinRange, StandardButtonKind,
    SwipeSide, TextCommand, Tumbler, Value, ViewportHandle, button_text, choice_identity,
    combo_editable, combo_text, decimal_spin_value_after, group_index, indicator_state,
    is_calendar_control, is_spin_box, is_window_overlay, page_indicator_count,
    page_indicator_index, page_indicator_step, spin_editable, spin_text, spin_value_after,
    text_input_value,
};

pub(crate) const EDIT_CELL_ACTION: i32 = 10;
pub(crate) const SAVE_CELL_ACTION: i32 = 11;
pub(crate) const CANCEL_CELL_ACTION: i32 = 12;
pub(crate) const REFRESH_VIEWPORT_ACTION: i32 = 13;
pub(crate) const TABLE_COLUMN_RESIZE_ACTIONS: [(i32, bool, &str); 2] = [
    (14, false, "Decrease column width"),
    (15, true, "Increase column width"),
];
pub(crate) const TABLE_ROW_RESIZE_ACTIONS: [(i32, bool, &str); 2] = [
    (16, false, "Decrease row height"),
    (17, true, "Increase row height"),
];
pub(crate) const SWIPE_DELEGATE_ACTIONS: [(i32, SwipeSide, &str); 3] = [
    (18, SwipeSide::Left, "Show left actions"),
    (19, SwipeSide::Right, "Show right actions"),
    (20, SwipeSide::Closed, "Hide swipe actions"),
];
pub(super) const IOS_TEXT_ACTIONS: [(i32, TextCommand, &str); 6] = [
    (21, TextCommand::SelectAll, "Select All"),
    (22, TextCommand::Copy, "Copy"),
    (23, TextCommand::Cut, "Cut"),
    (24, TextCommand::Paste, "Paste"),
    (25, TextCommand::Undo, "Undo"),
    (26, TextCommand::Redo, "Redo"),
];

const ROOT: NodeId = NodeId(0);
const SCROLL_DIRECTIONS: [Action; 4] = [
    Action::ScrollUp,
    Action::ScrollDown,
    Action::ScrollLeft,
    Action::ScrollRight,
];

pub(crate) const TABLE_ROW_MOVE_ACTIONS: [(i32, NavigationKey, &str); 2] = [
    (0, NavigationKey::Up, "Move row up"),
    (1, NavigationKey::Down, "Move row down"),
];
pub(crate) const TABLE_COLUMN_MOVE_ACTIONS: [(i32, NavigationKey, &str); 2] = [
    (2, NavigationKey::Left, "Move column left"),
    (3, NavigationKey::Right, "Move column right"),
];
pub(crate) const TAB_MOVE_ACTIONS: [(i32, NavigationKey, &str); 4] = [
    (4, NavigationKey::Left, "Move tab left"),
    (5, NavigationKey::Right, "Move tab right"),
    (6, NavigationKey::Up, "Move tab up"),
    (7, NavigationKey::Down, "Move tab down"),
];

fn overlay_row(scene: &Node, path: &[usize]) -> Option<(RowKey, usize)> {
    let mut node = scene;
    let mut row = None;
    for (depth, &index) in path.iter().enumerate() {
        node = node.child_at(index)?;
        if let Some(key) = node.routing_row_key() {
            row = Some((key, depth + 1));
        }
    }
    row
}

#[derive(Clone, Debug)]
pub(crate) enum Route {
    Element {
        target: Target,
        kind: ItemKind,
        standard_kind: Option<StandardButtonKind>,
    },
    SplitHandle {
        target: Target,
        trailing_pane: usize,
        orientation: Orientation,
    },
    TextLink(Target),
    TabClose(Target),
    Choice {
        target: Target,
        session: u64,
        index: usize,
        value: String,
        record: Option<(RowKey, Value)>,
    },
    ControlPart {
        target: Target,
        action: ControlAction,
    },
    TableRowHeader(Target),
    TableColumnHeader {
        target: Target,
        column: usize,
    },
    MenuEntry {
        trigger: Target,
        entry: MenuEntry,
    },
    MenuPanel {
        trigger: Target,
        path: Vec<usize>,
        session: u64,
    },
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Location {
    Static(Vec<usize>),
    Row {
        view: Vec<usize>,
        key: RowKey,
        child: Vec<usize>,
    },
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    location: Location,
    mounted_item: Option<xrack_runtime::MountedItemId>,
    document_revision: i64,
    kind: &'static str,
    id: Option<std::borrow::Cow<'static, str>>,
    option: Option<(usize, String)>,
    row_option: Option<RowKey>,
    text_run: Option<(usize, String)>,
    popup_session: Option<u64>,
    split_handle: Option<(usize, bool)>,
}

impl Key {
    fn element(node: &Node, path: &[usize], row: Option<(RowKey, usize)>) -> Self {
        let location = match row {
            Some((key, depth)) => Location::Row {
                view: if key.has_view_scope() {
                    Vec::new()
                } else {
                    path[..depth - 1].to_vec()
                },
                key,
                child: path[depth..].to_vec(),
            },
            None => Location::Static(path.to_vec()),
        };
        Self {
            location,
            mounted_item: node.mounted_item().map(xrack_runtime::MountedItem::id),
            document_revision: node.text_document_revision(),
            kind: node.kind.name(),
            id: node.element_id_owned(),
            option: node
                .standard_button_kind()
                .map(|kind| (0, kind.label().to_owned())),
            row_option: None,
            text_run: None,
            popup_session: None,
            split_handle: None,
        }
    }
}

#[derive(PartialEq)]
struct PopupState {
    session: u64,
    bounds: Rect,
    first: usize,
    len: usize,
    highlighted: Option<usize>,
}

#[derive(PartialEq)]
struct MenuFrame {
    session: u64,
    path: Vec<usize>,
    bounds: Rect,
    first: usize,
    len: usize,
    highlighted: Option<usize>,
}

struct Frame {
    scene: Rc<Node>,
    layout: Rc<LayoutNode>,
    focus: Option<Target>,
    editor: Option<EditorState>,
    delay: Option<(Target, bool)>,
    popup: Option<PopupState>,
    menu_trigger: Option<Target>,
    menus: Vec<MenuFrame>,
    scale: f64,
}

struct IosListScroll {
    list: NodeId,
    source: NodeId,
    backward: bool,
}

fn ios_list_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView | ItemKind::TreeView
    )
}

#[derive(Default)]
pub(crate) struct Projection {
    frame: Option<Frame>,
    ids: BTreeMap<Key, NodeId>,
    routes: BTreeMap<NodeId, Route>,
    scroll_owners: BTreeMap<(NodeId, Action), NodeId>,
    refresh_owners: BTreeMap<NodeId, ViewportHandle>,
    documents: BTreeMap<NodeId, TextDocument>,
    ios_list_scroll: Option<IosListScroll>,
    ios_list_focus: Option<(NodeId, NodeId)>,
    next_id: u64,
}

impl Projection {
    pub fn clear(&mut self) {
        self.frame = None;
        self.ids.clear();
        self.routes.clear();
        self.scroll_owners.clear();
        self.refresh_owners.clear();
        self.documents.clear();
        self.ios_list_scroll = None;
        self.ios_list_focus = None;
    }

    pub fn route(&self, id: NodeId) -> Option<Route> {
        self.routes.get(&id).cloned()
    }

    pub fn route_for_action(&self, id: NodeId, action: Action) -> Option<Route> {
        self.route(self.scroll_owners.get(&(id, action)).copied().unwrap_or(id))
    }

    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn refresh_owner(&self, id: NodeId) -> Option<&ViewportHandle> {
        self.refresh_owners.get(&id)
    }

    #[cfg(any(target_os = "ios", test))]
    pub fn follow_ios_list_scroll(&mut self, source: NodeId, action: Action, item: &LayoutNode) {
        let (axis, backward) = match action {
            Action::ScrollUp => (Orientation::Vertical, true),
            Action::ScrollDown => (Orientation::Vertical, false),
            Action::ScrollLeft => (Orientation::Horizontal, true),
            Action::ScrollRight => (Orientation::Horizontal, false),
            _ => return,
        };
        let list = self
            .scroll_owners
            .get(&(source, action))
            .copied()
            .unwrap_or(source);
        self.ios_list_scroll = matches!(self.routes.get(&list), Some(Route::Element { kind, .. })
            if ios_list_kind(*kind))
        .then_some(IosListScroll {
            list,
            source,
            backward: backward ^ item.scroll_axis_reversed(axis),
        });
    }

    fn ios_reading_focus(
        &mut self,
        nodes: &[(NodeId, AccessibleNode)],
        input: &Interaction,
    ) -> Option<NodeId> {
        let find = |id| {
            nodes
                .iter()
                .find_map(|(key, node)| (*key == id).then_some(node))
        };
        self.ios_list_focus = if let Some(scroll) = self.ios_list_scroll.take() {
            find(scroll.list).and_then(|list| {
                let items = list.controls();
                if items.contains(&scroll.source) {
                    return Some((scroll.list, scroll.source));
                }
                let mut rows = items
                    .iter()
                    .copied()
                    .filter(|&id| find(id).is_some_and(|node| node.position_in_set().is_some()));
                let row = if scroll.backward {
                    rows.next_back()
                } else {
                    rows.next()
                };
                row.map(|row| (scroll.list, row))
            })
        } else {
            self.ios_list_focus.filter(|(list, item)| {
                self.frame
                    .as_ref()
                    .is_some_and(|frame| frame.focus == input.focused)
                    && find(*list).is_some_and(|list| list.controls().contains(item))
            })
        };
        self.ios_list_focus.map(|(_, item)| item)
    }

    pub fn text_selection(
        &self,
        id: NodeId,
        selection: accesskit::TextSelection,
        current_value: &str,
    ) -> Option<(usize, TextPosition)> {
        let document = self.documents.get(&id)?;
        if !document.matches_value(&self.frame.as_ref()?.scene, current_value) {
            return None;
        }
        document.decode(selection)
    }

    #[cfg(target_os = "android")]
    pub fn published_utf16_selection(&self, id: NodeId, node: &AccessibleNode) -> Option<[i32; 2]> {
        let value = node.value()?;
        let (anchor, focus) = self.text_selection(id, *node.text_selection()?, value)?;
        let units = |offset| i32::try_from(value.get(..offset)?.encode_utf16().count()).ok();
        Some([units(anchor)?, units(focus.offset)?])
    }

    #[cfg(target_os = "android")]
    pub fn text_selection_from_utf16(
        &self,
        id: NodeId,
        value: &str,
        anchor: usize,
        focus: usize,
    ) -> Option<accesskit::TextSelection> {
        let document = self.documents.get(&id)?;
        if !document.matches_value(&self.frame.as_ref()?.scene, value) {
            return None;
        }
        let offset = |units| crate::text_indices::checked_byte_offset(value, units);
        Some(document.selection_at(
            offset(anchor)?,
            TextPosition {
                offset: offset(focus)?,
                trailing: false,
            },
        ))
    }

    pub fn update(
        &mut self,
        scene: &Rc<Node>,
        layout: &Rc<LayoutNode>,
        input: &Interaction,
        scale: f64,
        text_system: Option<&TextSystem>,
    ) -> Option<TreeUpdate> {
        self.update_tree(
            scene,
            layout,
            input,
            scale,
            text_system,
            cfg!(target_os = "ios"),
        )
    }

    fn update_tree(
        &mut self,
        scene: &Rc<Node>,
        layout: &Rc<LayoutNode>,
        input: &Interaction,
        scale: f64,
        text_system: Option<&TextSystem>,
        ios: bool,
    ) -> Option<TreeUpdate> {
        let editor = EditorState::focused(scene, input, ios);
        let delay = input
            .delay_accessibility()
            .map(|(target, ready)| (target.clone(), ready));
        let popup = input.choice_menu(scene, layout).map(|menu| PopupState {
            session: menu.session(),
            bounds: menu.bounds,
            first: menu.first,
            len: menu.rows.len(),
            highlighted: menu.highlighted,
        });
        let menu_panels = input.menu_panels(scene, layout);
        let menu_trigger = input.menu_trigger().cloned();
        let menus: Vec<_> = menu_panels
            .iter()
            .map(|panel| MenuFrame {
                session: panel.session(),
                path: panel.path().to_vec(),
                bounds: panel.bounds,
                first: panel.row_index(0),
                len: panel.rows.len(),
                highlighted: panel.highlighted,
            })
            .collect();
        if self.frame.as_ref().is_some_and(|frame| {
            Rc::ptr_eq(&frame.scene, scene)
                && Rc::ptr_eq(&frame.layout, layout)
                && self.ios_list_scroll.is_none()
                && frame.focus == input.focused
                && frame.editor == editor
                && frame.delay == delay
                && frame.popup == popup
                && frame.menu_trigger == menu_trigger
                && frame.menus == menus
                && frame.scale == scale
                && self
                    .documents
                    .values()
                    .all(|document| document.scroll_matches(input))
        }) {
            return None;
        }

        let mut builder = Builder {
            scene,
            layout,
            input,
            scale,
            text_system,
            ios,
            ios_text_actions: editor.as_ref().and_then(|editor| editor.ios_actions),
            previous_ids: &self.ids,
            next_id: &mut self.next_id,
            ids: BTreeMap::new(),
            routes: BTreeMap::new(),
            scroll_owners: BTreeMap::new(),
            refresh_viewports: BTreeMap::new(),
            documents: BTreeMap::new(),
            nodes: Vec::new(),
            labels: semantics::LabelRelations::default(),
            radio_groups: Vec::new(),
            lists: Vec::new(),
            ios_overlay: Vec::new(),
            focus: ROOT,
        };
        let mut children = if let Some(path) = input.dialog_layers(layout).next_back() {
            scene
                .at_path(path)
                .zip(layout.at_path(path))
                .and_then(|(node, item)| {
                    builder.visit(
                        node,
                        item,
                        &mut path.to_vec(),
                        overlay_row(scene, path),
                        None,
                    )
                })
                .into_iter()
                .collect()
        } else if scene.kind == ItemKind::Window {
            builder.children(scene, layout, &mut Vec::new(), None, None, &mut Vec::new())
        } else {
            builder
                .visit(scene, layout, &mut Vec::new(), None, None)
                .into_iter()
                .collect()
        };
        for path in input.overlay_layers(layout) {
            if !input.allows_popup(layout, path) {
                continue;
            }
            if let Some((node, item)) = scene.at_path(path).zip(layout.at_path(path))
                && !node.is_modal()
                && let Some(id) = builder.visit(
                    node,
                    item,
                    &mut path.to_vec(),
                    overlay_row(scene, path),
                    None,
                )
            {
                children.push(id);
            }
        }
        let refresh_owners = if ios {
            builder.expose_ios_scroll_actions(&mut children)
        } else {
            BTreeMap::new()
        };
        if let Some(trigger) = &menu_trigger {
            children.extend(builder.menu_popup(&menu_panels, trigger));
        }
        children.extend(builder.radio_groups.iter().copied());
        if ios && builder.focus == ROOT {
            builder.focus_calendar_cancel_if_needed();
        }
        children.extend(builder.ios_overlay);
        let mut root = AccessibleNode::new(Role::Window);
        root.set_label(
            scene
                .text("accessible-name")
                .or_else(|| scene.text("title"))
                .unwrap_or("XRack"),
        );
        if let Some(description) = scene.text("accessible-description") {
            root.set_description(description);
        }
        root.set_bounds(bounds(layout.bounds, scale));
        root.set_children(children);
        builder.nodes.push((ROOT, root));
        for (field, label) in builder.labels.pairs() {
            let id = builder.nodes[label].0;
            builder.nodes[field].1.push_labelled_by(id);
        }

        let Builder {
            nodes,
            focus,
            ids,
            routes,
            scroll_owners,
            documents,
            ..
        } = builder;
        // A VoiceOver page scroll advances reading focus without changing keyboard focus.
        let focus = if ios && popup.is_none() && menu_trigger.is_none() {
            self.ios_reading_focus(&nodes, input).unwrap_or(focus)
        } else {
            self.ios_list_scroll = None;
            self.ios_list_focus = None;
            focus
        };
        let update = TreeUpdate {
            nodes,
            tree: Some(TreeInfo {
                toolkit_name: Some("XRack".into()),
                toolkit_version: Some(env!("CARGO_PKG_VERSION").into()),
                ..TreeInfo::new(ROOT)
            }),
            tree_id: TreeId::ROOT,
            focus,
        };
        self.ids = ids;
        self.routes = routes;
        self.scroll_owners = scroll_owners;
        self.refresh_owners = refresh_owners;
        self.documents = documents;
        self.frame = Some(Frame {
            scene: scene.clone(),
            layout: layout.clone(),
            focus: input.focused.clone(),
            editor,
            delay,
            popup,
            menu_trigger,
            menus,
            scale,
        });
        Some(update)
    }
}

struct Builder<'a> {
    scene: &'a Node,
    layout: &'a LayoutNode,
    input: &'a Interaction,
    scale: f64,
    text_system: Option<&'a TextSystem>,
    ios: bool,
    ios_text_actions: Option<IosTextActions>,
    previous_ids: &'a BTreeMap<Key, NodeId>,
    next_id: &'a mut u64,
    ids: BTreeMap<Key, NodeId>,
    routes: BTreeMap<NodeId, Route>,
    scroll_owners: BTreeMap<(NodeId, Action), NodeId>,
    refresh_viewports: BTreeMap<NodeId, Option<ViewportHandle>>,
    documents: BTreeMap<NodeId, TextDocument>,
    nodes: Vec<(NodeId, AccessibleNode)>,
    labels: semantics::LabelRelations,
    radio_groups: Vec<NodeId>,
    lists: Vec<NodeId>,
    ios_overlay: Vec<NodeId>,
    focus: NodeId,
}

/// One prepared node, shared by semantic projection and action routing.
/// Its path and row identity must refer to the same layout snapshot.
#[derive(Clone, Copy)]
struct AccessibleItem<'a> {
    node: &'a Node,
    item: &'a LayoutNode,
    path: &'a [usize],
    row: Option<(RowKey, usize)>,
    role: Role,
    id: NodeId,
    split: Option<SplitHandleRange>,
}

struct RoleInfo<'a> {
    view: Option<ItemKind>,
    heading: Option<(usize, &'a str)>,
    description: Option<&'a str>,
    page_count: Option<usize>,
    primary_pane: Option<(&'a Node, Vec<usize>)>,
}

struct Actions<'a> {
    accessible: &'a mut AccessibleNode,
    children: &'a mut Vec<NodeId>,
    siblings: &'a mut Vec<NodeId>,
    text_editor: bool,
    ios_container: bool,
    ios_cell_editing: bool,
    page_adjustments: [bool; 2],
}

pub(crate) use xrack_layout::semantics::supports_click;

// Every integer in this interval survives a round trip through f64.
// Beyond it, accept decimal strings so an already rounded number cannot
// overwrite a neighbouring i64 value.
const MAX_SAFE_INTEGER: i64 = (1_i64 << 53) - 1;

pub(crate) enum Adjustment {
    Range(RangeAction),
    Control(ControlAction),
}

#[cfg(test)]
mod tests;
