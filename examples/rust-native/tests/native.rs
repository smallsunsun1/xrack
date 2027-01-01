use std::{rc::Rc, time::Duration};
use xrack::{Component, ComponentExt, Value, layout::Size, ui::*};
use xrack_rust_native::game;
use xrack_testing::UiDriver;

#[test]
fn play_to_completion_and_restart() {
    let mut driver = UiDriver::headless(game(), Size::new(800., 448.));
    let Some(xrack::PropertyRef::SceneObjects(model)) =
        driver.node("tower").properties.get("model")
    else {
        panic!("missing scene")
    };
    assert_eq!(model.objects().len(), 4);
    driver.click("lock");
    assert_eq!(driver.node("score").text("text"), Some("0  /  4    LOCKED"));
    for level in 1..=4 {
        for _ in 0..60 {
            if driver.node("cursor").length("x").is_some_and(|x| x > 124.) {
                break;
            }
            assert!(driver.advance_tick());
        }
        driver.click("lock");
        assert_eq!(
            driver.node("score").text("text"),
            Some(format!("{level}  /  4    LOCKED").as_str())
        );
    }
    assert!(!driver.advance_tick());
    driver.click("lock");
    assert!(driver.advance_tick());
}

#[test]
fn game_ticks_leave_score_button_and_input_mounts_untouched() {
    let mut ui = UiDriver::headless(game(), Size::new(800., 448.));
    let score = ui.node("score").clone();
    let button = ui.node("lock").clone();
    let field = ui.node("playfield").clone();
    let cursor = ui.bounds("cursor");
    let tower = ui.node("tower").clone();
    for _ in 0..42 {
        assert!(ui.advance_tick());
        assert!(score.shares_storage_with(ui.node("score")));
        assert!(button.shares_storage_with(ui.node("lock")));
        assert!(field.shares_storage_with(ui.node("playfield")));
    }
    assert!(!tower.shares_storage_with(ui.node("tower")));
    assert_ne!(cursor.x, ui.bounds("cursor").x);
    ui.click("lock");
    assert_eq!(ui.node("score").text("text"), Some("1  /  4    LOCKED"));
    assert_eq!(score.text("text"), Some("0  /  4    LOCKED"));
    assert_eq!(button.mounted_item(), ui.node("lock").mounted_item());
}

#[test]
fn edit_and_toggle() {
    let text = State::new(String::new());
    let checked = State::new(false);
    let (t, c) = (text.clone(), checked.clone());
    let mut app = app(move || {
        Window::new()
            .child(LineEdit::new().id("name").link_text(&t))
            .child(
                CheckBox::new()
                    .id("toggle")
                    .y(px(60))
                    .width(px(100))
                    .height(px(40))
                    .link_checked(&c),
            )
            .child(Text::new().id("readout").text(t.get()))
    });
    let before = app.render_shared();
    assert!(Rc::ptr_eq(&before, &app.render_shared()));
    assert!(app.edit_at(&before, &[0], "hello".into()));
    assert_eq!(text.get(), "hello");
    assert!(app.scene_dirty());
    assert!(!app.edit_at(&before, &[0], "stale".into()));
    let mut driver = UiDriver::headless(app, Size::new(320., 160.));
    assert_eq!(driver.node("readout").text("text"), Some("hello"));
    driver.click("toggle");
    assert!(checked.get());
}

#[test]
fn reordered_rows_keep_identity_and_reject_stale_input() {
    let rows = State::new(vec!["first", "second"]);
    let selected = State::new("");
    let (r, s) = (rows.clone(), selected.clone());
    let mut app = app(move || {
        Window::new().children(r.get().into_iter().map(|name| {
            Button::new()
                .id(name)
                .on_clicked(s.action(move |v| *v = name))
        }))
    });
    let before = app.render_shared();
    let id = before.children[0].mounted_item().unwrap().id();
    rows.update(|v| v.reverse());
    assert!(!app.dispatch_at(&before, &[0], "clicked"));
    assert_eq!(selected.get(), "");
    assert_eq!(
        app.render_shared().children[1].mounted_item().unwrap().id(),
        id
    );
    assert!(app.dispatch("first", "clicked"));
    assert_eq!(selected.get(), "first");
    rows.set(vec![]);
    assert!(!app.dispatch("first", "clicked"));
}

#[test]
fn once_timer_stops_and_unmounted_timer_is_cancelled() {
    let running = State::new(true);
    let fires = State::new(0);
    let (r, f) = (running.clone(), fires.clone());
    let app = app(move || {
        let root = Window::new().child(
            Timer::new()
                .interval(10)
                .link_running(&r)
                .on_triggered(f.action(|v| *v += 1)),
        );
        if r.get() {
            root.child(
                Timer::new()
                    .interval(50)
                    .running(true)
                    .on_triggered(f.action(|v| *v += 100)),
            )
        } else {
            root
        }
    });
    let mut driver = UiDriver::headless(app, Size::new(160., 120.));
    driver.advance_time(Duration::from_millis(10));
    assert!(!running.get());
    driver.advance_time(Duration::from_millis(100));
    assert_eq!(fires.get(), 1);
}

#[test]
fn camera_collision_reports_only_transitions() {
    let contacts = State::new(Vec::new());
    let (enters, exits) = (contacts.clone(), contacts.clone());
    let x = State::new(0);
    let app = app(move || {
        Window::new()
            .child(
                GameClock::new()
                    .running(true)
                    .steps_per_second(60)
                    .on_step({
                        let x = x.clone();
                        move |_, _, tick| x.set(tick * 20)
                    }),
            )
            .child(
                Camera2D::new()
                    .width(px(240))
                    .height(px(100))
                    .child(
                        Area2D::new()
                            .id("gate")
                            .x(px(40))
                            .width(px(40))
                            .height(px(20))
                            .monitorable(false)
                            .on_area_entered({
                                let e = enters.clone();
                                move |tag, handle| e.update(|v| v.push((true, tag, handle)))
                            })
                            .on_area_exited({
                                let e = exits.clone();
                                move |tag, handle| e.update(|v| v.push((false, tag, handle)))
                            }),
                    )
                    .child(
                        Area2D::new()
                            .id("runner")
                            .x(px(x.get() as f64))
                            .width(px(10))
                            .height(px(10))
                            .area_tag("runner")
                            .monitoring(false),
                    ),
            )
    });
    let mut driver = UiDriver::headless(app, Size::new(240., 100.));
    for _ in 0..6 {
        assert!(driver.advance_tick());
    }
    let events = contacts.get();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events[0].2 > 0);
    assert_eq!(events[0], (true, "runner".into(), events[1].2));
    assert_eq!(events[1], (false, "runner".into(), events[0].2));
}

#[test]
#[ignore = "requires a GPU adapter"]
fn render_game() -> Result<(), String> {
    let mut view = xrack::offscreen_view(game(), [800, 448], 1.)?;
    let shot = view.snapshot()?;
    if let Some(path) = std::env::var_os("XRACK_RUST_CAPTURE") {
        shot.save_png(path)?;
    }
    let pixels = shot
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(i, c)| i % 800 < 400 && c[2] > 100)
        .count();
    assert!(
        pixels > 2000,
        "3D board is empty, {pixels} non-background pixels"
    );
    Ok(())
}

#[test]
fn clicking_a_projected_plate_uses_the_runtime_pick() {
    let mut driver = UiDriver::headless(game(), Size::new(800., 448.));
    let board = driver.node("tower").geometry_handle().unwrap();
    let point = Point2D::new(px(208), px(224));
    assert!(!board.scene_view().pick(point).is_empty());
    assert!(
        board
            .scene_view()
            .pick(Point2D::new(px(4), px(4)))
            .is_empty()
    );
    for _ in 0..42 {
        assert!(driver.advance_tick());
    }
    use xrack_testing::{ContactPhase, PointerDevice, PointerStep};
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver
            .dispatch_pointer_event(PointerStep {
                phase,
                contact: 1,
                device: PointerDevice::Mouse,
                at: [208., 224.],
                button: Default::default(),
            })
            .unwrap();
    }
    assert_eq!(driver.node("score").text("text"), Some("1  /  4    LOCKED"));
}

#[test]
fn search_uses_shared_live_and_suggestion_order() {
    let query = State::new(String::new());
    let events = State::new(Vec::<String>::new());
    let (q, e) = (query.clone(), events.clone());
    let mut app = app(move || {
        ApplicationWindow::new().child(
            SearchField::new()
                .link_text(&q)
                .suggestions(vec!["Rust".into()])
                .live(true)
                .on_edited(e.handler(|v, text| v.push(format!("edit {text}"))))
                .on_selected(e.handler(|v, text| v.push(format!("select {text}"))))
                .on_search_triggered(e.handler(|v, text| v.push(format!("search {text}")))),
        )
    });
    let frame = app.render_shared();
    assert!(frame.application_window);
    assert!(app.edit_at(&frame, &[0], "Ru".into()));
    assert!(app.control_at(&app.render_shared(), &[0], xrack::ControlAction::Select(0)));
    assert_eq!(query.get(), "Rust");
    assert_eq!(
        events.get(),
        [
            "edit Ru",
            "search Ru",
            "edit Rust",
            "select Rust",
            "search Rust"
        ]
    );
}

#[test]
fn unrelated_redraw_does_not_rearm_timer() {
    let fires = State::new(0);
    let f = fires.clone();
    let app = app(move || {
        Window::new()
            .child(
                Timer::new()
                    .interval(10)
                    .running(true)
                    .on_triggered(f.action(|v| *v += 1)),
            )
            .child(Text::new().text(f.get().to_string()))
    });
    let mut driver = UiDriver::headless(app, Size::new(160., 120.));
    for _ in 0..4 {
        driver.advance_time(Duration::from_millis(15));
    }
    assert_eq!(fires.get(), 1);
}

#[test]
fn named_mesh_uses_shared_scene_assets() {
    use xrack::scene3d::{Mesh3D, MeshAsset};
    let mut assets = SceneAssets::default();
    assets
        .meshes
        .insert("token".into(), MeshAsset::Static(Mesh3D::Sphere));
    let app = app(|| {
        Window::new().child(SceneView3D::new().child(Model3D::new().id("sphere").mesh("token")))
    })
    .with_scene_assets(assets);
    let frame = app.render_shared();
    let Some(xrack::PropertyRef::SceneObjects(scene)) = frame.children[0].properties.get("model")
    else {
        panic!("missing scene")
    };
    assert_eq!(scene.objects()[0].mesh, Mesh3D::Sphere);
}

#[test]
fn controller_and_keyboard_share_game_state() {
    let value = State::new(0);
    let (pad, key) = (value.clone(), value.clone());
    let mut app = app(move || {
        let pad = pad.clone();
        let key = key.clone();
        Window::new()
            .on_gamepad_changed(move |device, _, _, _, _, _, _| pad.set(device))
            .child(FocusScope::new().id("keys").on_key_pressed(move |e| {
                if e.key == "Enter" {
                    key.update(|v| *v += 1);
                    EventResult::Accept
                } else {
                    EventResult::Reject
                }
            }))
    });
    assert!(app.accepts_gamepad());
    app.gamepad_changed(xrack::GamepadEvent::disconnected(7));
    assert_eq!(value.get(), 7);
    let key = xrack::KeyEvent {
        key: "Enter".to_owned(),
        ..Default::default()
    };
    let frame = app.render_shared();
    assert_eq!(
        app.key_event_at(&frame, &[0], xrack::KeyPhase::Pressed, &key),
        EventResult::Accept
    );
    assert_eq!(value.get(), 8);
}

#[test]
fn virtual_list_renders_requested_rows_and_rejects_an_old_selection() {
    let model = xrack::VecModel::from((0..1000).map(|i| format!("row {i}")).collect::<Vec<_>>());
    let selected = State::new(-1_i64);
    let (rows, index) = (model.clone(), selected.clone());
    let mut app = app(move || {
        Window::new().child(
            StandardListView::new()
                .width(px(240))
                .height(px(100))
                .id("queue")
                .model(rows.clone())
                .link_current_index(&index),
        )
    });
    let first = app.render_shared();
    assert_eq!(
        first.children[0].list_view().metrics.unwrap().row_count,
        1000
    );
    let cells = app.list_rows(&[0], 700..704);
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[1].text("text"), Some("row 701"));
    assert!(model.insert(0, "priority".to_owned()));
    assert!(!app.control_at(&first, &[0], xrack::ControlAction::Select(701)));
    assert_eq!(
        app.list_rows(&[0], 701..702)[0].text("text"),
        Some("row 700")
    );
    assert!(app.control_at(
        &app.render_shared(),
        &[0],
        xrack::ControlAction::Select(701)
    ));
    assert_eq!(selected.get(), 701);
}

#[test]
fn drop_area_receives_the_runtime_payload() {
    let received = State::new(String::new());
    let sink = received.clone();
    let mut app = app(move || {
        Window::new().child(DropArea::new().on_files_dropped({
            let sink = sink.clone();
            move |files| sink.set(files.row(0).unwrap_or_default())
        }))
    });
    let paths = vec!["terrain.glb".to_owned()];
    assert!(app.drag_event_at(
        &app.render_shared(),
        &[0],
        &xrack::DragEvent::FilesDropped(paths.into())
    ));
    assert_eq!(received.get(), "terrain.glb");
}

#[test]
fn slider_rechecks_limits_before_committing() {
    use xrack::RangeAction;
    let limit = State::new(100.);
    let value = State::new(0.);
    let (hi, v) = (limit.clone(), value.clone());
    let mut app = app(move || {
        Window::new().child(Slider::new().minimum(0.).maximum(hi.get()).link_value(&v))
    });
    let frame = app.render_shared();
    limit.set(200.);
    assert!(!app.adjust_range_at(&frame, &[0], RangeAction::SetFraction(0.5)));
    assert_eq!(value.get(), 0.);
    assert!(app.adjust_range_at(&app.render_shared(), &[0], RangeAction::SetFraction(0.5)));
    assert_eq!(value.get(), 100.);
}

#[test]
fn native_properties_reuse_layout_without_skipping_the_new_scene() {
    use xrack::layout::FrameReason;
    let phase = State::new(0);
    let current = phase.clone();
    let view = app(move || {
        let step = current.get();
        Window::new().child(
            Rectangle::new()
                .id("panel")
                .width(px(if step >= 3 { 130 } else { 80 }))
                .height(px(48))
                .background(if step == 0 {
                    Color(0x223344ff)
                } else {
                    Color(0x112233ff)
                })
                .configure(|node| {
                    node.write_input(
                        "accessible-name",
                        String::from(if step >= 2 { "updated" } else { "panel" }),
                    );
                })
                .child(
                    Text::new()
                        .id("status")
                        .width(px(70))
                        .height(px(20))
                        .text(format!("Step {step}")),
                ),
        )
    });
    let mut ui = UiDriver::headless(view, Size::new(300., 160.));
    let first_layout = ui.prepared_frame().layout().clone();
    let original = ui.node("panel").clone();
    ui.update(|_| phase.set(1));
    let painted = ui.node("panel").clone();
    let delta = original.changes_to(&painted);
    assert!(delta.paint && !delta.measure);
    assert_eq!(ui.node("status").text("text"), Some("Step 1"));
    assert!(Rc::ptr_eq(&first_layout, ui.prepared_frame().layout()));
    ui.update(|_| phase.set(2));
    let delta = painted.changes_to(ui.node("panel"));
    assert!(delta.accessibility && !delta.paint && !delta.measure);
    assert_eq!(ui.node("panel").text("accessible-name"), Some("updated"));
    assert_eq!(ui.prepared_frame().reason(), FrameReason::CompatibleScene);
    assert!(Rc::ptr_eq(&first_layout, ui.prepared_frame().layout()));
    ui.update(|_| phase.set(3));
    assert_eq!(ui.bounds("panel").width, 130.);
    assert!(!Rc::ptr_eq(&first_layout, ui.prepared_frame().layout()));
}

#[test]
fn editable_combo_uses_the_same_selection_and_draft_order_as_xr() {
    let index = State::new(0i64);
    let text = State::new(String::from("red"));
    let log = State::new(Vec::<String>::new());
    let (i, draft, events) = (index.clone(), text.clone(), log.clone());
    let mut app = app(move || {
        Window::new().child(
            ComboBox::new()
                .editable(true)
                .model(vec!["red".into(), "blue".into()])
                .link_current_index(&i)
                .link_edit_text(&draft)
                .on_selected(events.handler(|out, label| out.push(format!("selected {label}"))))
                .on_accepted(events.handler(|out, text| out.push(format!("accepted {text}")))),
        )
    });
    let scene = app.render_shared();
    assert!(app.control_at(&scene, &[0], xrack::ControlAction::Select(1)));
    assert_eq!((index.get(), text.get()), (1, "blue".into()));
    assert!(!app.control_at(&scene, &[0], xrack::ControlAction::AcceptComboText));
    text.set("red".into());
    assert!(app.control_at(
        &app.render_shared(),
        &[0],
        xrack::ControlAction::AcceptComboText
    ));
    assert_eq!(index.get(), 0);
    assert_eq!(log.get(), ["selected blue", "accepted red"]);
}
