use super::*;
use xrack::{EventResult, KeyEvent, TextClientEvent, layout::Size};
use xrack_testing::UiDriver;

fn exercise<C: xrack::Component>(ui: &mut UiDriver<C>) {
    ui.click_at_path(&[0]);
    assert_eq!(ui.focused(), Some("code"));
    let mut im = xrack::layout::Interaction::default();
    im.focused = ui.input().focused.clone();
    assert!(im.custom_ime_area(ui.scene(), ui.layout()).is_some());
    let editor = ui.node("code");
    assert_eq!(
        xrack::layout::semantics::role(editor, None),
        xrack::layout::semantics::Role::MultilineTextInput
    );
    assert!(im.begin_text_composition(ui.scene(), 41));
    assert!(!im.update_text_composition(ui.scene(), 42, "stale".into()));
    assert!(im.update_text_composition(ui.scene(), 41, "待提交".into()));
    im.focused = None;
    assert_eq!(im.finish_text_composition(ui.scene(), 41), (true, false));
    assert!(editor.send_text_event(TextClientEvent::Cancel));
    assert!(!editor.text_client().unwrap().composing);
    assert_eq!(editor.children.len(), 2);
    assert_eq!(editor.children[0].text("content-slot"), Some("header"));
    assert_eq!(editor.children[1].text("content-slot"), Some("overlay"));
    let text = ui.node("code").text_client().unwrap().text;
    ui.update(|_| {});
    let node = ui.node("code");
    assert!(node.send_text_event(TextClientEvent::Select {
        anchor: 0,
        focus: text.len()
    }));
    assert!(node.send_text_event(TextClientEvent::Preedit {
        text: "输入",
        cursor: Some((3, 3))
    }));
    assert!(node.text_client().unwrap().composing);
    assert_eq!(node.text_client().unwrap().text, text);
    assert!(node.send_text_event(TextClientEvent::Commit("你好")));
    ui.update(|_| {});
    let node = ui.node("code");
    assert_eq!(&*node.text_client().unwrap().text, "你好");
    assert!(!node.send_text_event(TextClientEvent::Select {
        anchor: 1,
        focus: 3
    }));
    assert_eq!(
        ui.dispatch_focus_key(
            &KeyEvent {
                key: "F3".into(),
                ..Default::default()
            },
            true
        ),
        EventResult::Accept
    );
    assert_eq!(
        ui.dispatch_focus_key(
            &KeyEvent {
                key: "F2".into(),
                ..Default::default()
            },
            true
        ),
        EventResult::Accept
    );
}

#[test]
fn editor_round_trip() {
    let _packages = register().unwrap();
    let mut ui = UiDriver::headless(Workspace::new(), Size::new(760., 430.));
    exercise(&mut ui);
    assert_eq!(ui.component().get_draft(), "你好");
    assert_eq!(ui.component().get_column(), 3);
    assert_eq!(ui.component().get_bookmarks(), vec![1]);
    assert!(ui.component().get_received());
    ui.update(|app| app.set_locked(true));
    assert!(
        !ui.node("code")
            .send_text_event(TextClientEvent::Commit("no"))
    );
}

#[test]
#[cfg(xrack_bazel)]
fn live_editor_round_trip() {
    use xrack::Value;
    let _packages = register().unwrap();
    let built = xrack_compiler::prepare_preview(
        include_str!("../app.xr"),
        "examples/code-editor/app.xr",
        Default::default(),
    )
    .unwrap();
    let app = xrack_interpreter::Program::from_module(&built.module)
        .unwrap()
        .create("Workspace")
        .unwrap();
    let mut ui = UiDriver::headless(app, Size::new(760., 430.));
    exercise(&mut ui);
    assert_eq!(
        ui.component().get("draft").unwrap(),
        Value::String("你好".into())
    );
    assert_eq!(ui.component().get("received").unwrap(), Value::Bool(true));
}
