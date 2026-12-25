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

#[test]
fn composition_rejects_same_editor_selection_change() {
    let _packages = register().unwrap();
    let mut ui = UiDriver::headless(Workspace::new(), Size::new(760., 430.));
    ui.click_at_path(&[0]);
    let mut input = xrack::layout::Interaction::default();
    input.focused = ui.input().focused.clone();
    let node = ui.node("code");
    assert!(node.send_text_event(TextClientEvent::Select {
        anchor: 0,
        focus: 1
    }));
    assert!(input.begin_text_composition(ui.scene(), 11));
    assert!(input.update_text_composition(ui.scene(), 11, "拼".into()));
    assert!(node.send_text_event(TextClientEvent::Select {
        anchor: 1,
        focus: 0
    }));
    assert_eq!(input.finish_text_composition(ui.scene(), 11), (true, false));
}

#[test]
fn composition_rejects_external_document_change_with_same_caret() {
    let _packages = register().unwrap();
    let mut ui = UiDriver::headless(Workspace::new(), Size::new(760., 430.));
    ui.click_at_path(&[0]);
    let mut input = xrack::layout::Interaction::default();
    input.focused = ui.input().focused.clone();
    assert!(ui.node("code").send_text_event(TextClientEvent::Select {
        anchor: 0,
        focus: 0
    }));
    assert!(input.begin_text_composition(ui.scene(), 12));
    assert!(input.update_text_composition(ui.scene(), 12, "输入".into()));
    ui.update(|app| app.set_draft("外部更新".into()));
    assert_eq!(ui.node("code").text_client().unwrap().focus, 0);
    assert_eq!(input.finish_text_composition(ui.scene(), 12), (true, false));
}

fn composition_contract<C: xrack::Component>(
    ui: &mut UiDriver<C>,
    set_text: impl Fn(&mut C, &str),
) {
    ui.click_at_path(&[0]);
    let select_start = |ui: &UiDriver<C>| {
        assert!(ui.node("code").send_text_event(TextClientEvent::Select {
            anchor: 0,
            focus: 0
        }));
    };
    select_start(ui);
    assert!(ui.begin_composition(1));
    assert!(ui.update_composition(1, "候选"));
    assert!(ui.begin_composition(2));
    assert!(ui.update_composition(2, "拼音"));
    assert!(!ui.finish_composition(1, "过期"));
    assert!(ui.node("code").text_client().unwrap().composing);
    assert!(ui.finish_composition(2, "中文"));
    let client = ui.node("code").text_client().unwrap();
    assert!(!client.composing);
    assert!(client.text.starts_with("中文"));
    assert!(!ui.finish_composition(2, "重复"));
    select_start(ui);
    assert!(ui.begin_composition(3));
    assert!(ui.update_composition(3, "待选"));
    assert!(ui.finish_composition(3, ""));
    assert!(!ui.node("code").text_client().unwrap().composing);
    assert_eq!(ui.node("code").text_client().unwrap().text, client.text);

    // A delayed commit must not become valid again when a document changes
    // away and back to the same value and caret before the next input event.
    let mut delayed = xrack::layout::Interaction::default();
    delayed.focused = ui.input().focused.clone();
    assert!(delayed.begin_text_composition(ui.scene(), 4));
    ui.update(|app| set_text(app, "临时内容"));
    ui.update(|app| set_text(app, &client.text));
    let restored = ui.node("code").text_client().unwrap();
    assert_eq!(restored.text, client.text);
    assert_eq!((restored.anchor, restored.focus), (0, 0));
    assert_ne!(restored.revision, client.revision);
    assert_eq!(
        delayed.finish_text_composition(ui.scene(), 4),
        (true, false)
    );
    assert!(ui.begin_composition(5));
    assert!(ui.update_composition(5, "前缀"));
    ui.update(|app| set_text(app, "新文档"));
    assert!(!ui.finish_composition(5, "旧提交"));
    assert_eq!(&*ui.node("code").text_client().unwrap().text, "新文档");
    assert!(ui.begin_composition(6));
    assert!(ui.update_composition(6, "后台"));
    ui.set_application_state(xrack_testing::ApplicationState::Background);
    assert!(!ui.node("code").text_client().unwrap().composing);
    ui.set_application_state(xrack_testing::ApplicationState::Active);
    assert!(!ui.finish_composition(6, "过期"));
    assert_eq!(&*ui.node("code").text_client().unwrap().text, "新文档");
}

#[test]
fn custom_editor_ime_transactions() {
    let _packages = register().unwrap();
    let mut ui = UiDriver::headless(Workspace::new(), Size::new(760., 430.));
    composition_contract(&mut ui, |app, text| app.set_draft(text.into()));
}

#[cfg(xrack_bazel)]
#[test]
fn interpreted_custom_editor_ime_transactions() {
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
    composition_contract(&mut ui, |app, text| {
        app.set("draft", xrack::Value::String(text.into())).unwrap();
    });
}
