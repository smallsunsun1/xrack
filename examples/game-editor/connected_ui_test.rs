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
            count: -1,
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
            ("count".into(), Value::Int(-1)),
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

#[test]
fn display_density_preserves_logical_picking_and_follows_the_viewport()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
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
    let vm = program.create("ConnectedPlayer")?;
    let mut app = ConnectedPlayer::new();
    let left = Rc::new(RefCell::new(vec![]));
    let right = Rc::new(RefCell::new(vec![]));
    let native = left.clone();
    app.on_pointer(move |p, x, y, _| native.borrow_mut().push((p, x, y)));
    let live = right.clone();
    vm.on_mut("pointer", move |args| {
        let [Value::Int(p), Value::Float(x), Value::Float(y), _] = args else {
            return Err("Missing coordinates".into());
        };
        live.borrow_mut().push((*p, *x, *y));
        Ok(None)
    })?;
    app.set_interactive(true);
    app.set_disconnected(false);
    vm.set("interactive", Value::Bool(true))?;
    vm.set("disconnected", Value::Bool(false))?;
    let size = Size::new(1456., 860.);
    let mut a = UiDriver::headless(app, size);
    let mut b = UiDriver::headless(vm.clone(), size);
    for scale in [1., 2., 1.5, 2.] {
        a.update(|ui| ui.set_device_scale(scale));
        b.update(|ui| ui.set("device-scale", Value::Float(scale)).unwrap());
        let z = a.component().get_frame_scale();
        assert_eq!(vm.get("frame-scale")?, Value::Float(z));
        if scale == 2. {
            assert!(
                (z - 1.4125).abs() < 1e-5,
                "Expected a 1808px raster, got {z}x"
            );
        }
        for phase in [ContactPhase::Down, ContactPhase::Up] {
            let press = || PointerStep {
                contact: 1,
                device: PointerDevice::Mouse,
                button: ContactButton::Primary,
                phase,
                at: [716., 410.],
            };
            a.dispatch_pointer_event(press())?;
            b.dispatch_pointer_event(press())?;
        }
        assert_eq!(*left.borrow(), *right.borrow());
        assert_eq!(left.borrow().len(), 2);
        for &(_, x, y) in left.borrow().iter() {
            assert!(
                (x - 640.).abs() < 1. && (y - 360.).abs() < 1.,
                "Incorrect pick at {x} {y}"
            );
        }
        left.borrow_mut().clear();
        right.borrow_mut().clear();
    }
    a.update(|ui| {
        ui.set_raster_width(1808);
        ui.set_raster_height(1017);
    });
    b.update(|ui| {
        ui.set("raster-width", Value::Int(1808)).unwrap();
        ui.set("raster-height", Value::Int(1017)).unwrap();
    });
    assert_eq!(a.node("raster-label").text("text"), Some("1808 × 1017"));
    assert_eq!(b.node("raster-label").text("text"), Some("1808 × 1017"));
    let initial = a.component().get_frame_scale();
    for expanded in [true, false] {
        a.click("maximize-viewport");
        b.click("maximize-viewport");
        assert_eq!(a.component().get_expanded_view(), expanded);
        assert_eq!(vm.get("expanded-view")?, Value::Bool(expanded));
        assert_eq!(a.component().get_frame_scale() > initial, expanded);
        assert_eq!(
            vm.get("frame-scale")?,
            Value::Float(a.component().get_frame_scale())
        );
    }
    a.resize(Size::new(1920., 1080.));
    b.resize(Size::new(1920., 1080.));
    assert!(a.component().get_frame_scale() > initial);
    assert_eq!(
        vm.get("frame-scale")?,
        Value::Float(a.component().get_frame_scale())
    );
    assert_eq!(
        vm.get("seat-scale")?,
        Value::Float(a.component().get_seat_scale())
    );
    Ok(())
}

#[test]
fn large_connected_tree_tracks_visible_rows_and_scrolls_to_last_object()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = ConnectedPlayer::new();
    let items = (0..2000)
        .map(|slot| TreeItem {
            slot,
            key: 10000 + slot,
            title: format!("Actor {slot}"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    app.set_tree(items);
    let chosen = Rc::new(Cell::new(-1));
    let capture = chosen.clone();
    app.on_pick(move |key, _| capture.set(key));
    app.set_disconnected(false);
    app.set_paused(true);
    let start = std::time::Instant::now();
    let mut driver = UiDriver::headless(app, Size::new(1456., 860.));
    let cold = start.elapsed();
    let mut measurements = Vec::new();
    for i in 0..12 {
        let start = std::time::Instant::now();
        driver.update(|app| app.set_tick(i));
        measurements.push(start.elapsed().as_micros());
    }
    fn count(node: &Node) -> usize {
        usize::from(
            node.kind == ItemKind::Button
                && node
                    .text("accessible-name")
                    .is_some_and(|t| t.starts_with("Actor ")),
        ) + node.children.iter().map(|n| count(n)).sum::<usize>()
    }
    let rows = count(driver.node("scene-list"));
    measurements.sort_unstable();
    eprintln!(
        "Outliner: {cold:?} cold, {rows} rows, median {} us, max {} us",
        measurements[6], measurements[11]
    );
    assert!(
        (18..=21).contains(&rows),
        "Unexpected visible row count {rows}"
    );
    assert!(button(driver.scene(), "Actor 1999").is_none());
    assert!(driver.scroll("scene-list", xrack_testing::Point { x: 0., y: 62000. }));
    let path = button(driver.scene(), "Actor 1999").unwrap();
    driver.click_at_path(&path);
    assert_eq!(chosen.get(), 11999);

    let source = "crates/xrack-game-editor/ui/connected.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../crates/xrack-game-editor/ui/connected.xr"),
        source,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        source,
        catalog,
    )?;
    let live = program.create("ConnectedPlayer")?;
    let data = driver
        .component()
        .get_tree()
        .into_iter()
        .map(|item| {
            RecordValue::new(
                "TreeItem",
                [
                    ("slot".into(), Value::Int(item.slot)),
                    ("key".into(), Value::Int(item.key)),
                    ("title".into(), Value::String(item.title)),
                    ("level".into(), Value::Int(0)),
                    ("branch".into(), Value::Bool(false)),
                    ("folded".into(), Value::Bool(false)),
                    ("marked".into(), Value::Bool(false)),
                    ("primary".into(), Value::Bool(false)),
                ]
                .into(),
            )
        })
        .collect();
    live.set("tree", Value::RecordList(RecordList::new("TreeItem", data)))?;
    live.set("paused", Value::Bool(true))?;
    live.set("disconnected", Value::Bool(false))?;
    let picked = Rc::new(Cell::new(-1));
    let callback = picked.clone();
    live.on_mut("pick", move |args| {
        let [Value::Int(key), Value::String(mode)] = args else {
            return Err("Missing selection".into());
        };
        assert_eq!(mode, "pick");
        callback.set(*key);
        Ok(None)
    })?;
    let mut vm = UiDriver::headless(live, Size::new(1456., 860.));
    assert_eq!(count(vm.node("scene-list")), rows);
    assert!(vm.scroll("scene-list", xrack_testing::Point { x: 0., y: 62000. }));
    let path = button(vm.scene(), "Actor 1999").unwrap();
    vm.click_at_path(&path);
    assert_eq!(chosen.get(), picked.get());
    Ok(())
}

#[test]
fn cargo_scene_actions_match_and_freeze_while_switching() -> Result<(), Box<dyn std::error::Error>>
{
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
    let vm = program.create("ConnectedPlayer")?;
    let mut ui = ConnectedPlayer::new();
    let events = Rc::new(RefCell::new(Vec::new()));
    let left = events.clone();
    ui.on_action(move |cmd| left.borrow_mut().push(cmd));
    let right = events.clone();
    vm.on_mut("action", move |args| {
        if let [Value::String(cmd)] = args {
            right.borrow_mut().push(cmd.clone());
        }
        Ok(None)
    })?;
    ui.set_cargo_project(true);
    ui.set_dirty(true);
    ui.set_paused(true);
    ui.set_writable(true);
    ui.set_selection_size(1);
    ui.set_types(vec!["Orbit".into()]);
    for prop in ["cargo-project", "dirty", "paused", "writable"] {
        vm.set(prop, Value::Bool(true))?;
    }
    vm.set("selection-size", Value::Int(1))?;
    vm.set("types", Value::StringList(vec!["Orbit".into()]))?;
    let mut a = UiDriver::headless(ui, Size::new(1456., 860.));
    let mut b = UiDriver::headless(vm.clone(), Size::new(1456., 860.));
    for (id, cmd) in [
        ("save-level", "save"),
        ("save-levels", "save-all"),
        ("attach-component", "add-component"),
        ("detach-component", "remove-component"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            [cmd, cmd]
        );
    }
    a.update(|ui| ui.set_review_open(true));
    b.update(|v| v.set("review-open", Value::Bool(true)).unwrap());
    for (id, cmd) in [
        ("choose-local", "review-local"),
        ("choose-disk", "review-disk"),
        ("review-close", "review-cancel"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            [cmd, cmd]
        );
    }
    a.update(|ui| ui.set_review_open(false));
    b.update(|v| v.set("review-open", Value::Bool(false)).unwrap());
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    a.update(|ui| {
        ui.set_standard_tools(true);
        ui.set_group_index(1);
        ui.set_clip_duration(60.);
    });
    b.update(|v| {
        v.set("standard-tools", Value::Bool(true)).unwrap();
        v.set("group-index", Value::Int(1)).unwrap();
        v.set("clip-duration", Value::Float(60.)).unwrap();
    });
    a.click("edit-visual");
    b.click("edit-visual");
    assert_eq!(
        events.borrow_mut().drain(..).collect::<Vec<_>>(),
        ["timeline", "timeline"]
    );
    for (mode, target, start, end) in [
        (1, "track-drag", [70., 60.], [200., 60.]),
        (2, "area-drag", [252., 138.], [272., 148.]),
    ] {
        a.update(|ui| {
            ui.set_detector_width(100.);
            ui.set_detector_depth(100.);
            ui.set_tool_mode(mode);
        });
        b.update(|v| {
            v.set("detector-width", Value::Float(100.)).unwrap();
            v.set("detector-depth", Value::Float(100.)).unwrap();
        });
        b.update(|v| v.set("tool-mode", Value::Int(mode)).unwrap());
        let bounds = a.bounds(target);
        assert_eq!(bounds, b.bounds(target));
        for (phase, pos) in [
            (ContactPhase::Down, start),
            (ContactPhase::Move, end),
            (ContactPhase::Up, end),
        ] {
            let step = PointerStep {
                contact: 1,
                device: PointerDevice::Mouse,
                phase,
                at: [bounds.x + pos[0], bounds.y + pos[1]],
                button: ContactButton::Primary,
            };
            a.dispatch_pointer_event(step)?;
            b.dispatch_pointer_event(step)?;
        }
        if mode == 1 {
            assert_eq!(a.component().get_clip_start(), 20.);
            assert_eq!(vm.get("clip-start")?, Value::Float(20.));
        } else {
            assert_eq!(a.component().get_detector_x(), 20.);
            assert_eq!(vm.get("detector-z")?, Value::Float(10.));
            for (phase, x) in [
                (ContactPhase::Down, 322.),
                (ContactPhase::Move, 342.),
                (ContactPhase::Up, 342.),
            ] {
                let step = PointerStep {
                    contact: 2,
                    device: PointerDevice::Touch,
                    phase,
                    at: [bounds.x + x, bounds.y + 148.],
                    button: ContactButton::Primary,
                };
                a.dispatch_pointer_event(step)?;
                b.dispatch_pointer_event(step)?;
            }
            assert_eq!(a.component().get_detector_width(), 140.);
            assert_eq!(vm.get("detector-width")?, Value::Float(140.));
        }
        a.click("apply-tool");
        b.click("apply-tool");
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            ["tool-apply", "tool-apply"]
        );
    }
    a.update(|ui| ui.set_tool_mode(0));
    b.update(|v| v.set("tool-mode", Value::Int(0)).unwrap());
    a.update(|ui| ui.set_switching(true));
    b.update(|v| v.set("switching", Value::Bool(true)).unwrap());
    assert!(!a.can_hit("save-level") && !b.can_hit("save-level"));
    Ok(())
}
