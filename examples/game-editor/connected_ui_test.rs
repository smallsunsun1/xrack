use connected_ui::{ConnectedPlayer, RemoteCall, RemoteField, TreeItem};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use xrack_runtime::{ItemKind, LocaleContext, Node, RecordList, RecordValue, Value};
use xrack_testing::{Size, UiDriver};

fn button(node: &Node, caption: &str) -> Option<Vec<usize>> {
    if node.kind == ItemKind::Button
        && (node.text("text") == Some(caption)
            || node
                .text("accessible-name")
                .is_some_and(|name| name.replace(['\u{2068}', '\u{2069}'], "") == caption))
    {
        return Some(Vec::new());
    }
    node.children.iter().enumerate().find_map(|(i, child)| {
        let mut path = button(child, caption)?;
        path.insert(0, i);
        Some(path)
    })
}

#[test]
fn aot_and_interpreter_dispatch_and_suspend_the_same_controls()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "crates/xrack-game-editor/ui/connected.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../crates/xrack-game-editor/ui/connected.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let locale = LocaleContext::default();
    let vm = program.create_with_locale("ConnectedPlayer", locale.clone())?;
    let mut native = ConnectedPlayer::new_with_locale(locale.clone());
    let calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let observed = calls.clone();
    native.on_action(move |action| observed.borrow_mut().push(action));
    let live_calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let observed = live_calls.clone();
    vm.on_mut("action", move |args| {
        let [Value::String(action)] = args else {
            return Err("missing command".into());
        };
        observed.borrow_mut().push(action.clone());
        Ok(None)
    })?;
    let fields = calls.clone();
    native.on_edit(move |name, _| fields.borrow_mut().push(name));
    let methods = calls.clone();
    native.on_invoke_method(move |name, _| methods.borrow_mut().push(name));
    for callback in ["edit", "invoke-method"] {
        let events = live_calls.clone();
        vm.on_mut(callback, move |args| {
            let [Value::String(name), Value::String(_)] = args else {
                return Err("missing arguments".into());
            };
            events.borrow_mut().push(name.clone());
            Ok(None)
        })?;
    }
    let tree = calls.clone();
    native.on_pick(move |key, mode| tree.borrow_mut().push(format!("{mode}/{key}")));
    let tree = live_calls.clone();
    vm.on_mut("pick", move |args| {
        let [Value::Int(key), Value::String(mode)] = args else {
            return Err("Expected row key and selection mode".into());
        };
        tree.borrow_mut().push(format!("{mode}/{key}"));
        Ok(None)
    })?;
    let ticks = Rc::new(Cell::new(0));
    let t = ticks.clone();
    native.on_pulse(move || t.set(t.get() + 1));
    let live_ticks = Rc::new(Cell::new(0));
    let t = live_ticks.clone();
    vm.on_mut("pulse", move |_| {
        t.set(t.get() + 1);
        Ok(None)
    })?;
    let size = Size::new(1456., 860.);
    let mut a = UiDriver::headless(native, size);
    let mut b = UiDriver::headless(vm.clone(), size);
    for id in ["pause-game", "step-game", "restart-game"] {
        a.click(id);
        b.click(id);
    }
    assert_eq!(&*calls.borrow(), &["pause", "step", "restart"]);
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    assert!(!a.can_hit("copy-draft") && !b.can_hit("copy-draft"));
    locale.set_locale("zh-CN")?;
    a.update(|ui| {
        ui.set_paused(true);
        ui.set_writable(true);
    });
    b.update(|ui| {
        ui.set("paused", Value::Bool(true)).unwrap();
        ui.set("writable", Value::Bool(true)).unwrap();
    });
    assert_eq!(a.node("copy-draft").text("text"), Some("保存副本"));
    assert_eq!(
        a.node("copy-draft").text("text"),
        b.node("copy-draft").text("text")
    );
    a.update(|ui| {
        ui.set_has_focus_object(true);
        ui.set_live(true);
        ui.set_page_count(3);
        ui.set_field_page(1);
    });
    b.update(|ui| {
        ui.set("has-focus-object", Value::Bool(true)).unwrap();
        ui.set("live", Value::Bool(true)).unwrap();
        ui.set("page-count", Value::Int(3)).unwrap();
        ui.set("field-page", Value::Int(1)).unwrap();
    });
    for id in ["next-page", "focus-object"] {
        assert!(a.can_hit(id) && b.can_hit(id), "{id}");
        a.click(id);
        b.click(id);
    }
    assert_eq!(&calls.borrow()[3..], &["next-page", "focus-object"]);
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    a.update(|ui| {
        ui.set_fields(vec![RemoteField {
            key: "enabled".into(),
            label: "Power".into(),
            value: "true".into(),
            cycle: true,
            ..Default::default()
        }]);
        ui.set_calls(vec![RemoteCall {
            name: "reset".into(),
            ..Default::default()
        }]);
    });
    let fields = RecordValue::new(
        "RemoteField",
        [
            ("slot".into(), Value::Int(0)),
            ("key".into(), Value::String("enabled".into())),
            ("label".into(), Value::String("Power".into())),
            ("value".into(), Value::String("true".into())),
            ("range".into(), Value::String(String::new())),
            ("locked".into(), Value::Bool(false)),
            ("cycle".into(), Value::Bool(true)),
        ]
        .into(),
    );
    let methods = RecordValue::new(
        "RemoteCall",
        [
            ("slot".into(), Value::Int(0)),
            ("name".into(), Value::String("reset".into())),
            ("args".into(), Value::String(String::new())),
            ("event".into(), Value::Bool(false)),
        ]
        .into(),
    );
    b.update(|ui| {
        ui.set(
            "fields",
            Value::RecordList(RecordList::new("RemoteField", vec![fields])),
        )
        .unwrap();
        ui.set(
            "calls",
            Value::RecordList(RecordList::new("RemoteCall", vec![methods])),
        )
        .unwrap();
    });
    for text in ["true", "调用"] {
        let left = button(a.scene(), text).unwrap();
        let right = button(b.scene(), text).unwrap();
        a.click_at_path(&left);
        b.click_at_path(&right);
    }
    assert_eq!(&calls.borrow()[5..], &["enabled", "reset"]);
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    a.update(|ui| {
        ui.set_live(false);
        ui.set_can_undo(true);
        ui.set_can_redo(true);
        ui.set_selection_size(2);
        ui.set_tree(vec![TreeItem {
            title: "Branch".into(),
            key: 42,
            branch: true,
            ..Default::default()
        }]);
    });
    let item = RecordValue::new(
        "TreeItem",
        [
            ("slot".into(), Value::Int(0)),
            ("key".into(), Value::Int(42)),
            ("level".into(), Value::Int(0)),
            ("title".into(), Value::String("Branch".into())),
            ("branch".into(), Value::Bool(true)),
            ("folded".into(), Value::Bool(false)),
            ("marked".into(), Value::Bool(false)),
            ("primary".into(), Value::Bool(false)),
        ]
        .into(),
    );
    b.update(|ui| {
        ui.set("live", Value::Bool(false)).unwrap();
        ui.set("can-undo", Value::Bool(true)).unwrap();
        ui.set("can-redo", Value::Bool(true)).unwrap();
        ui.set("selection-size", Value::Int(2)).unwrap();
        ui.set(
            "tree",
            Value::RecordList(RecordList::new("TreeItem", vec![item])),
        )
        .unwrap();
    });
    for caption in ["Branch", "切换选择 Branch", "展开或收起子节点"] {
        let left = button(a.scene(), caption).unwrap_or_else(|| panic!("No AOT {caption}"));
        let right =
            button(b.scene(), caption).unwrap_or_else(|| panic!("No interpreted {caption}"));
        a.click_at_path(&left);
        b.click_at_path(&right);
    }
    for id in [
        "parent-scene",
        "unparent-scene",
        "undo-scene",
        "redo-scene",
        "live-tab",
    ] {
        a.click(id);
        b.click(id);
    }
    assert_eq!(
        &calls.borrow()[7..],
        &[
            "pick/42",
            "toggle/42",
            "fold/42",
            "parent",
            "unparent",
            "undo",
            "redo",
            "live-tab"
        ]
    );
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    a.update(|ui| {
        ui.set_tools_enabled(true);
        ui.set_pair_enabled(true);
    });
    b.update(|ui| {
        ui.set("tools-enabled", Value::Bool(true)).unwrap();
        ui.set("pair-enabled", Value::Bool(true)).unwrap();
    });
    for id in ["open-tools", "open-pair"] {
        a.click(id);
        b.click(id);
    }
    a.update(|ui| ui.set_tools_open(true));
    b.update(|ui| ui.set("tools-open", Value::Bool(true)).unwrap());
    assert!(!a.can_hit("copy-draft") && !b.can_hit("copy-draft"));
    for id in ["publish-tools", "discard-tools"] {
        a.click(id);
        b.click(id);
    }
    a.update(|ui| {
        ui.set_tools_open(false);
        ui.set_pair_open(true);
        ui.set_pair_ready(true);
    });
    b.update(|ui| {
        ui.set("tools-open", Value::Bool(false)).unwrap();
        ui.set("pair-open", Value::Bool(true)).unwrap();
        ui.set("pair-ready", Value::Bool(true)).unwrap();
    });
    for id in ["pair-step", "pair-pause", "pair-stop"] {
        a.click(id);
        b.click(id);
    }
    assert_eq!(
        &calls.borrow()[15..],
        &[
            "workbench",
            "pair",
            "publish-tools",
            "discard-tools",
            "pair-step",
            "pair-pause",
            "pair-stop"
        ]
    );
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    a.update(|ui| ui.set_pair_open(false));
    b.update(|ui| ui.set("pair-open", Value::Bool(false)).unwrap());
    a.update(|ui| {
        ui.set_tools_open(true);
    });
    b.update(|ui| {
        ui.set("tools-open", Value::Bool(true)).unwrap();
    });
    a.click("run-trial");
    b.click("run-trial");
    assert_eq!(calls.borrow().last().unwrap(), "run-trial");
    a.update(|ui| {
        ui.set_tools_open(false);
        ui.set_trial(true);
    });
    b.update(|ui| {
        ui.set("tools-open", Value::Bool(false)).unwrap();
        ui.set("trial", Value::Bool(true)).unwrap();
    });
    for id in ["open-tools", "copy-draft", "open-pair", "restart-game"] {
        assert!(!a.can_hit(id) && !b.can_hit(id));
    }
    a.update(|u| {
        u.set_paused(true);
        u.set_has_earlier(true);
        u.set_has_later(true);
        u.set_trial_index(0);
        u.set_can_keep_pose(true);
    });
    b.update(|u| {
        for key in ["paused", "has-earlier", "has-later", "can-keep-pose"] {
            u.set(key, Value::Bool(true)).unwrap();
        }
        u.set("trial-index", Value::Int(0)).unwrap();
    });
    for id in [
        "trial-record",
        "trial-snapshot",
        "earlier",
        "later",
        "keep-at",
        "keep-look",
    ] {
        assert!(a.can_hit(id) && b.can_hit(id), "{id}");
        a.click(id);
        b.click(id);
        assert_eq!(calls.borrow().last().unwrap(), id);
        assert_eq!(*calls.borrow(), *live_calls.borrow());
    }
    for id in ["edit-trial", "stop-trial"] {
        a.click(id);
        b.click(id);
    }
    assert_eq!(calls.borrow().last().unwrap(), "stop-trial");
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    a.update(|ui| ui.set_trial(false));
    b.update(|ui| ui.set("trial", Value::Bool(false)).unwrap());
    a.click("copy-draft");
    b.click("copy-draft");
    for _ in 0..4 {
        a.advance_frame(Duration::from_millis(20));
        b.advance_frame(Duration::from_millis(20));
    }
    assert!(ticks.get() >= 2);
    assert_eq!(ticks.get(), live_ticks.get());
    a.update(|u| u.set_disconnected(true));
    b.update(|u| u.set("disconnected", Value::Bool(true)).unwrap());
    let before = ticks.get();
    a.advance_frame(Duration::from_millis(150));
    b.advance_frame(Duration::from_millis(150));
    assert_eq!(ticks.get(), before);
    assert_eq!(live_ticks.get(), before);
    a.click("reconnect");
    b.click("reconnect");
    assert_eq!(calls.borrow().last().unwrap(), "reconnect");
    assert_eq!(*calls.borrow(), *live_calls.borrow());
    Ok(())
}
