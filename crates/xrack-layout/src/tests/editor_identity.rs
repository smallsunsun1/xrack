use super::*;
use std::rc::Rc;
use xrack_runtime::ItemMounts;

#[derive(Default)]
struct Document(String);
impl Component for Document {
    xrack_runtime::component_capabilities!(InputRouter);

    fn render(&self) -> Node {
        Node::hidden()
    }
    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
}
impl xrack_runtime::capabilities::InputRouter for Document {
    fn edit_at(&mut self, _: &Node, _: &[usize], value: String) -> bool {
        self.0 = value;
        true
    }
}
fn editor(owner: &ItemMounts, nested: bool, text: &str, input: &Interaction) -> PreparedFrame {
    let mut root = node("Window", "root");
    let mut edit = node("LineEdit", "editor");
    edit.write_input("text", text.to_string());
    length(&mut edit, "width", 120.);
    length(&mut edit, "height", 28.);
    edit.set_item_mount(owner, "editor");
    if nested {
        let mut group = node("VerticalLayout", "tools");
        group.push_child(edit);
        root.push_child(group);
    } else {
        root.push_child(edit);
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
fn changing_only_the_document_revision_clears_history_and_retained_selection() {
    let mut input = Interaction::default();
    let mut doc = Document("old".into());
    let owner = ItemMounts::default();
    let frame = |revision: i64, value: &str, input: &Interaction| {
        let mut field = node("TextArea", "editor");
        field.write_input("text", value.to_owned());
        field.write_input("document-revision", revision);
        field.write_input("persistent-selection", true);
        field.set_item_mount(&owner, "editor");
        length(&mut field, "width", 210.);
        length(&mut field, "height", 90.);
        let mut root = node("Window", "root");
        root.push_child(field);
        let size = Size::new(240., 180.);
        FrameCache::default().prepare(Rc::new(root), size, input, |scene| {
            let layout = layout_with_input(&scene, size, &mut Text, input);
            (scene, layout)
        })
    };
    let initial = frame(1, &doc.0, &input);
    focus(&mut input, &initial);
    assert!(input.edit_text(
        &mut doc,
        initial.scene(),
        EditAction::ReplaceAll("相同🙂"),
        EditSource::Keyboard,
        web_time::Instant::now()
    ));
    let first = frame(1, &doc.0, &input);
    input.sync_editor(first.scene());
    input
        .editor
        .as_mut()
        .unwrap()
        .apply_multiline(&doc.0, EditAction::SelectAll);
    let paste = TextEditContext::capture(&input, first.scene()).unwrap();
    assert!(input.begin_text_composition(first.scene(), 7));
    assert!(input.update_text_composition(first.scene(), 7, "候选".into()));
    let next = frame(2, &doc.0, &input);
    input.reconcile_frame(&next, None);
    input.sync_editor(next.scene());
    assert!(!input.text_composition_active());
    assert!(!paste.is_current(&input, next.scene()));
    assert_eq!(
        input.finish_text_composition(next.scene(), 7),
        (false, false)
    );
    assert!(input.editor.as_ref().unwrap().selection(&doc.0).is_empty());
    assert!(!input.replay_text_edit(&mut doc, next.scene(), false));
    assert_eq!(doc.0, "相同🙂");
    input
        .editor
        .as_mut()
        .unwrap()
        .apply_multiline(&doc.0, EditAction::SelectAll);
    input.clear_focus();
    let third = frame(3, &doc.0, &input);
    focus(&mut input, &third);
    assert!(input.editor.as_ref().unwrap().selection(&doc.0).is_empty());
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
