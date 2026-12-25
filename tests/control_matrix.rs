//! Shared fixture for the input and offscreen state matrices.
use xrack_runtime::{ItemKind, Length, Node, ScrollBarPolicy, TumblerItems, VecModel};

pub fn controls() -> impl Iterator<Item = ItemKind> {
    use ItemKind::*;
    ItemKind::language_items().filter(|k| {
        k.is_focus_target()
            || k.delegate_base().is_some()
            || matches!(
                k,
                TouchArea | TableCell | TreeCell | RangeSlider | SplitHandle | Menu
            )
    })
}

pub fn target_path(kind: ItemKind) -> &'static [usize] {
    use ItemKind::*;
    match kind {
        RangeSlider | Menu | Tab | TabButton | RadioGroup | Loader => &[0, 0, 0],
        SplitHandle => &[0, 0, 2],
        _ => &[0, 0],
    }
}

pub fn window(kind: ItemKind) -> Node {
    use ItemKind::*;
    let base = match kind {
        StandardButton => Button,
        SplitHandle => SplitView,
        _ => kind.delegate_base().unwrap_or(kind),
    };
    let mut child = Node::new(base, Some("subject"));
    if kind.delegate_base().is_some() {
        child.set_property("__item-delegate", true.into());
    }
    child.set_property("width", Length(180.).into());
    child.set_property("height", Length(64.).into());
    match base {
        // Non-editable tree cells deliberately route pointer input to the row.
        TableCell | TreeCell => {
            child.set_property("editable", true.into());
            child.set_property("text", "Entry".to_string().into());
        }
        SplitView => {
            child.children.extend([
                Node::new(Rectangle, Some("left")),
                Node::new(Rectangle, Some("right")),
            ]);
            child.add_split_handles();
        }
        Loader => child.children.push(Node::new(Button, Some("loaded"))),
        RadioGroup => child.children.push(Node::new(RadioButton, Some("radio"))),
        Menu => {
            child.set_property("title", "File".to_string().into());
            let mut entry = Node::new(MenuItem, None);
            entry.set_property("text", "Open".to_string().into());
            child.children.push(entry);
        }
        Tab => {
            child.set_property("title", "Page".to_string().into());
        }
        Button if kind == StandardButton => {
            child.set_property("kind", xrack_runtime::StandardButtonKind::Ok.into());
        }
        GroupBox => {
            child.set_property("checkable", true.into());
            child.set_property("checked", true.into());
        }
        PageIndicator => {
            child.set_property("interactive", true.into());
            child.set_property("count", 3_i64.into());
        }
        ScrollBar => {
            child.set_property("size", 0.25_f64.into());
            child.set_property("interactive", true.into());
            child.set_property("policy", ScrollBarPolicy::AlwaysOn.into());
        }
        PathView | Tumbler => {
            child.set_tumbler_source(Some(TumblerItems::new(VecModel::from(vec![
                "One".to_string(),
                "Two".to_string(),
            ]))));
            child.set_property("current-index", 0_i64.into());
        }
        RangeSlider => {
            child.set_property("lower-value", 25_f64.into());
            child.set_property("upper-value", 75_f64.into());
            child.add_range_thumbs();
        }
        StyledText => {
            child.set_property("selectable", true.into());
        }
        _ => {}
    }
    let mut group = Node::new(Rectangle, Some("owner"));
    group.set_property("width", Length(180.).into());
    group.set_property("height", Length(64.).into());
    let owner = match kind {
        Menu => Some(MenuBar),
        Tab => Some(TabWidget),
        TabButton => Some(TabBar),
        _ => None,
    };
    if let Some(container) = owner {
        let mut host = Node::new(container, None);
        host.set_property("width", Length(180.).into());
        host.set_property("height", Length(64.).into());
        host.children.push(child);
        group.children.push(host);
    } else {
        group.children.push(child);
    }
    let mut window = Node::new(Window, None);
    window.children.push(group);
    window
}
