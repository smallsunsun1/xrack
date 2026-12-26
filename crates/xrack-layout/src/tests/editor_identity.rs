use super::*;
use std::rc::Rc;
use xrack_runtime::ItemMounts;

#[derive(Default)]
struct Document(String);
impl Component for Document {
    fn render(&self) -> Node {
        Node::hidden()
    }
    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
    fn edit_at(&mut self, _: &Node, _: &[usize], value: String) -> bool {
        self.0 = value;
        true
    }
}
fn editor(owner: &ItemMounts, nested: bool, text: &str, input: &Interaction) -> PreparedFrame {
    let mut root = node("Window", "root");
    let mut edit = node("LineEdit", "editor");
    edit.properties.insert("text", text.to_string().into());
    length(&mut edit, "width", 120.);
    length(&mut edit, "height", 28.);
    edit.set_item_mount(owner, "editor");
    if nested {
        let mut group = node("VerticalLayout", "tools");
        group.children.push(edit);
        root.children.push(group);
    } else {
        root.children.push(edit);
    }
    let size = Size::new(240., 180.);
    FrameCache::default().prepare(Rc::new(root), size, input, |s| {
        let layout = layout_with_input(&s, size, &mut Text, input);
        (s, layout)
    })
}
fn focus(input: &mut Interaction, frame: &PreparedFrame) {
    let scene = frame.scene();
    let t = Target::from_node(vec![0], &scene.children[0], true, None);
    input.focus_target(scene, frame.layout(), t);
    input.sync_editor(scene);
}
#[test]
fn history_moves_with_the_mount_and_never_leaks_into_the_same_slot() {
    let owner = ItemMounts::default();
    let mut input = Interaction::default();
    let mut doc = Document("original".into());
    let before = editor(&owner, false, &doc.0, &input);
    focus(&mut input, &before);
    assert!(input.edit_text(
        &mut doc,
        before.scene(),
        EditAction::ReplaceAll("updated"),
        EditSource::Keyboard,
        web_time::Instant::now()
    ));
    let current = editor(&owner, false, &doc.0, &input);
    input.sync_editor(current.scene());
    input.editor.as_mut().unwrap().set_selection(
        &doc.0,
        1,
        TextPosition {
            offset: 4,
            trailing: false,
        },
    );
    let moved = editor(&owner, true, &doc.0, &input);
    input.reconcile_frame(&moved, None);
    input.sync_editor(moved.scene());
    assert_eq!(input.focused.as_ref().unwrap().path, [0, 0]);
    assert_eq!(input.editor.as_ref().unwrap().selection(&doc.0), 1..4);
    assert!(input.replay_text_edit(&mut doc, moved.scene(), false));
    assert_eq!(doc.0, "original");
    let back = editor(&owner, false, &doc.0, &input);
    input.reconcile_frame(&back, None);
    input.sync_editor(back.scene());
    assert!(input.replay_text_edit(&mut doc, back.scene(), true));
    assert_eq!(doc.0, "updated");
    let replacement = ItemMounts::default();
    let another = editor(&replacement, false, &doc.0, &input);
    input.reconcile_frame(&another, None);
    focus(&mut input, &another);
    assert!(!input.replay_text_edit(&mut doc, another.scene(), false));
    assert_eq!(doc.0, "updated");
}
