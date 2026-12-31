use crate::*;
use xrack_layout::{TextMeasurer, layout};
use xrack_runtime::{DialogRole, Length, Value};

struct Dialogs {
    root: Node,
    rejected: Vec<String>,
}

impl Component for Dialogs {
    fn render(&self) -> Node {
        self.root.clone()
    }

    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }

    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        match action {
            ControlAction::Dialog(DialogRole::Reject) => self.rejected.push(
                scene
                    .at_path(path)
                    .unwrap()
                    .element_id()
                    .unwrap()
                    .to_owned(),
            ),
            ControlAction::Popup(false) => {}
            _ => return false,
        }
        let mut node = &mut self.root;
        for &slot in path {
            node = &mut node.children[slot];
        }
        node.properties.insert("open", false.into());
        true
    }
}

struct Measure;

impl TextMeasurer for Measure {
    fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
        Size::new(90.0, 20.0)
    }
}

fn prepare<C: Component>(app: &mut Application<C>) {
    app.set_test_scene(app.component.render_shared());
    let frame = Rc::new(layout(
        app.frame.scene(),
        Size::new(400.0, 700.0),
        &mut Measure,
    ));
    app.input.reconcile(app.frame.scene(), &frame);
    app.set_test_layout(frame);
}

fn back_event(state: ElementState, repeat: bool) -> KeyEvent {
    KeyEvent {
        logical_key: Key::Named(NamedKey::BrowserBack),
        unmodified_key: Key::Named(NamedKey::BrowserBack),
        text: None,
        state,
        repeat,
    }
}

fn back<C: Component>(app: &mut Application<C>, state: ElementState, repeat: bool) {
    assert!(app.android_back_key(&back_event(state, repeat)));
    prepare(app);
}

fn dialog(id: &'static str, child: Node) -> Node {
    let mut dialog = Node::new("Dialog", Some(id));
    dialog.properties.insert("open", true.into());
    dialog.properties.insert("width", Length(320.0).into());
    dialog.properties.insert("height", Length(250.0).into());
    dialog.children.push(child);
    dialog
}

#[test]
fn dispatcher_back_ignores_native_keys_before_and_after_commit() {
    use xrack_runtime::{StackNavigation, StackState};

    const PAGES: [&str; 2] = ["home", "order"];
    struct Orders(StackState);

    impl Component for Orders {
        fn render(&self) -> Node {
            let mut root = Node::new("Window", None);
            let mut stack = Node::new("StackView", Some("orders"));
            stack.stack_view_mut().snapshot = Some(self.0.snapshot(&PAGES, || "home".into()));
            stack.properties.insert("width", Length(300.0).into());
            stack.properties.insert("height", Length(400.0).into());
            stack
                .children
                .extend(PAGES.map(|id| Node::new("StackPage", Some(id))));
            stack.children[1]
                .children
                .push(Node::new("Button", Some("related")));
            root.children.push(stack);
            root
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }

        fn control_at(&mut self, _: &Node, _: &[usize], action: ControlAction) -> bool {
            let ControlAction::StackBack { revision } = action else {
                return false;
            };
            self.0.navigate(
                &PAGES,
                || "home".into(),
                Some(revision),
                StackNavigation::Pop,
                |_| {},
            )
        }
    }

    for dispatcher_first in [false, true] {
        let stack = StackState::default();
        for id in ["81", "57"] {
            assert!(stack.navigate(
                &PAGES,
                || "home".into(),
                None,
                StackNavigation::PushWithArgument("order", id),
                |_| {}
            ));
        }
        let mut app = Application::new(Orders(stack), LocalExecutor::new(|| {}));
        prepare(&mut app);
        let focus = |app: &mut Application<Orders>| {
            let (scene, layout) = app.frame.prepared().unwrap().parts();
            let button = app
                .input
                .accessibility_target(scene, layout, &[0, 1, 0])
                .unwrap();
            app.input.focus_target(scene, layout, button);
        };
        focus(&mut app);
        let current =
            |app: &Application<Orders>| app.component.0.snapshot(&PAGES, || "home".into());
        let down = back_event(ElementState::Pressed, false);
        let up = back_event(ElementState::Released, false);
        // A cancelled gesture must leave both layers open.
        app.android_key_input(&down, true);
        app.android_key_input(&up, true);
        assert_eq!(current(&app).current_argument(), "57");
        if dispatcher_first {
            back(&mut app, ElementState::Pressed, false);
        }
        app.android_key_input(&down, true);
        app.android_key_input(&back_event(ElementState::Pressed, true), true);
        app.android_key_input(&up, true);
        if !dispatcher_first {
            back(&mut app, ElementState::Pressed, false);
        }
        assert_eq!(current(&app).current_argument(), "81");
        // Hosts without a dispatcher still use the native input queue.
        focus(&mut app);
        app.android_key_input(&down, false);
        app.android_key_input(&up, false);
        assert_eq!(current(&app).current(), Some("home"));
    }
}

#[test]
fn back_closes_the_choice_then_one_dialog_per_physical_gesture() {
    let mut choice = Node::new("ComboBox", Some("choice"));
    choice.properties.insert("width", Length(180.0).into());
    choice.properties.insert("height", Length(44.0).into());
    choice.properties.insert(
        "model",
        Value::StringList(vec!["First".into(), "Second".into()]),
    );
    let mut root = Node::new("Window", None);
    root.children.push(dialog("outer", dialog("inner", choice)));
    let mut app = Application::new(
        Dialogs {
            root,
            rejected: Vec::new(),
        },
        LocalExecutor::new(|| {}),
    );
    prepare(&mut app);
    let frame = app.frame.layout().unwrap();
    let target = app
        .input
        .accessibility_target(app.frame.scene(), frame, &[0, 0, 0])
        .unwrap();
    assert!(
        app.input
            .open_choice_at_pointer(app.frame.scene(), frame, target)
    );
    assert!(app.input.choice_open());

    back(&mut app, ElementState::Pressed, false);
    assert!(!app.input.choice_open());
    assert!(app.component.rejected.is_empty());
    for state in [ElementState::Pressed, ElementState::Released] {
        back(&mut app, state, true);
        assert!(app.component.rejected.is_empty());
    }

    back(&mut app, ElementState::Pressed, false);
    assert_eq!(app.component.rejected, ["inner"]);
    back(&mut app, ElementState::Released, false);
    back(&mut app, ElementState::Pressed, true);
    assert_eq!(app.component.rejected, ["inner"]);

    app.component.root.children[0]
        .properties
        .insert("close-on-escape", false.into());
    prepare(&mut app);
    back(&mut app, ElementState::Pressed, false);
    assert_eq!(app.component.rejected, ["inner"]);
    app.component.root.children[0]
        .properties
        .insert("close-on-escape", true.into());
    prepare(&mut app);
    back(&mut app, ElementState::Pressed, false);
    assert_eq!(app.component.rejected, ["inner", "outer"]);
}

#[test]
fn a_nonmodal_popup_can_block_back_without_falling_through() {
    let mut popup = Node::new("PopupWindow", Some("popup"));
    for (name, value) in [("open", true), ("modal", false), ("close-on-escape", false)] {
        popup.properties.insert(name, value.into());
    }
    popup.properties.insert("width", Length(200.0).into());
    popup.properties.insert("height", Length(160.0).into());
    let mut root = Node::new("Window", None);
    root.children.push(popup);
    let mut app = Application::new(
        Dialogs {
            root,
            rejected: Vec::new(),
        },
        LocalExecutor::new(|| {}),
    );
    prepare(&mut app);
    assert!(app.frame.layout().unwrap().dialog_paths().is_empty());
    assert_eq!(app.frame.layout().unwrap().overlay_paths(), [vec![0]]);
    back(&mut app, ElementState::Pressed, false);
    assert!(app.component.root.children[0].boolean("open", false));
    app.component.root.children[0]
        .properties
        .insert("close-on-escape", true.into());
    prepare(&mut app);
    back(&mut app, ElementState::Pressed, false);
    assert!(!app.component.root.children[0].boolean("open", true));
    assert!(app.component.rejected.is_empty());
}
