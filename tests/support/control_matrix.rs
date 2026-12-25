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

use xrack_layout::{ActivationKey, Interaction, LayoutNode, Point, Size};
use xrack_testing::ControlSnapshot;

pub const VIEWPORT: Size = Size {
    width: 200.,
    height: 100.,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Hover,
    Pressed,
    Focused,
    Keyboard,
    Disabled,
    Hidden,
    Restored,
}

/// Headers, thumbs and delegates are not necessarily hittable at their center.
pub fn hit_point(
    scene: &Node,
    frame: &LayoutNode,
    input: &Interaction,
    path: &[usize],
) -> Option<Point> {
    if scene.at_path(path)?.kind == ItemKind::ScrollBar {
        let item = frame.at_path(path)?;
        let bar = item.scroll_bars(scene.at_path(path)?).next()?;
        let thumb = item.window_bounds(bar.thumb);
        return Some(Point {
            x: thumb.x + thumb.width * 0.5,
            y: thumb.y + thumb.height * 0.5,
        });
    }
    (0..VIEWPORT.height as usize)
        .step_by(4)
        .flat_map(|y| {
            (0..VIEWPORT.width as usize).step_by(4).map(move |x| Point {
                x: x as f32 + 1.,
                y: y as f32 + 1.,
            })
        })
        .find(|point| {
            input
                .target_at(scene, frame, *point)
                .is_some_and(|t| t.path == path)
        })
}

/// Drive the same real events in headless and pixel tests. The observer can
/// inspect pixels, but cannot manufacture hover, press or focus state.
pub fn exercise<T>(
    kind: ItemKind,
    driver: &mut T,
    mut layout: impl FnMut(&mut T, &Node, &Interaction) -> LayoutNode,
    mut observe: impl FnMut(&mut T, Stage, &Node, &Interaction, ControlSnapshot),
) {
    use Stage::*;
    let original = window(kind);
    let path = target_path(kind);
    let mut input = Interaction::default();
    let mut idle = None;
    for stage in [
        Idle, Hover, Pressed, Focused, Keyboard, Disabled, Hidden, Restored,
    ] {
        let mut scene = original.clone();
        match stage {
            Disabled => {
                scene.children[0].set_property("enabled", false.into());
            }
            Hidden => {
                scene.children[0].set_property("visible", false.into());
            }
            _ => {}
        }
        if matches!(stage, Focused | Restored) {
            input = Interaction::default();
        }
        let frame = layout(driver, &scene, &input);
        input.reconcile(&scene, &frame);
        match stage {
            Hover => {
                let hit = hit_point(&scene, &frame, &input, path)
                    .unwrap_or_else(|| panic!("{kind}: no hit target for {path:?}"));
                input.pointer_move(&scene, &frame, hit);
            }
            Pressed if kind == ItemKind::ScrollBar => {
                assert!(input.scroll_bar_press(&scene, &frame).is_some());
                assert!(input.scroll_bar_captured());
            }
            Pressed => {
                input.pointer_press_in_scene(&scene, &frame);
            }
            Focused => {
                let target = input
                    .accessibility_target(&scene, &frame, path)
                    .unwrap_or_else(|| panic!("{kind}: no accessible target"));
                input.focus_target(&scene, &frame, target);
            }
            Keyboard => input.key_press_with_scene(&scene, ActivationKey::Space),
            Disabled | Hidden => {
                assert!(
                    input
                        .key_release_with_scene(&scene, ActivationKey::Space)
                        .is_none(),
                    "{kind} {stage:?}"
                );
                assert!(input.pointer_release_target().is_none(), "{kind} {stage:?}");
            }
            _ => {}
        }
        let snapshot = ControlSnapshot::read(&scene, &frame, &input, path)
            .unwrap_or_else(|| panic!("{kind}: missing control at {path:?}"));
        let active = !matches!(stage, Disabled | Hidden);
        assert_eq!(snapshot.reachable, active, "{kind} {stage:?}: {snapshot:?}");
        match stage {
            Idle => idle = Some(snapshot),
            Hover if kind != ItemKind::ScrollBar => assert!(snapshot.hovered, "{kind}"),
            Pressed if kind != ItemKind::ScrollBar => assert!(snapshot.pressed, "{kind}"),
            Focused if snapshot.focusable => assert!(snapshot.focused, "{kind}"),
            Disabled | Hidden => {
                assert!(
                    !snapshot.focused && !snapshot.pressed && !snapshot.hovered,
                    "{kind} {stage:?}"
                );
                assert!(!snapshot.choice_open && !snapshot.menu_open && !snapshot.composing);
                assert_eq!(snapshot.clipboard, Default::default(), "{kind}");
            }
            Restored => assert_eq!(Some(snapshot), idle, "{kind} state leaked across restore"),
            _ => {}
        }
        observe(driver, stage, &scene, &input, snapshot);
    }
}
