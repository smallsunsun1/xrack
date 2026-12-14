use std::{rc::Rc, time::Duration};
use xrack::{Component, Value, layout::Size, ui::*};
use xrack_testing::UiDriver;

#[test]
fn nested_views_replace_dependencies_and_share_clean_siblings() {
    use std::cell::Cell;
    let counts = Rc::new([Cell::new(0), Cell::new(0), Cell::new(0), Cell::new(0)]);
    let (a, b, choose_b) = (State::new(1), State::new(10), State::new(false));
    let title = State::new(String::from("initial"));
    let status = {
        let (calls, a, b, flag) = (counts.clone(), a.clone(), b.clone(), choose_b.clone());
        view(move || {
            calls[2].update(|n| n + 1);
            let n = if flag.get() { b.get() } else { a.get() };
            Text::new()
                .id("value")
                .width(px(90))
                .height(px(20))
                .text(n.to_string())
        })
    };
    let panel = {
        let calls = counts.clone();
        view(move || {
            calls[1].update(|n| n + 1);
            Rectangle::new().id("panel").child(status.clone())
        })
    };
    let adjacent = {
        let calls = counts.clone();
        view(move || {
            calls[3].update(|n| n + 1);
            Button::new().id("sibling").text("Other")
        })
    };
    let (calls, state) = (counts.clone(), title.clone());
    let app = app(move || {
        calls[0].update(|n| n + 1);
        Window::new()
            .title(state.get())
            .child(panel.clone())
            .child(adjacent.clone())
    });
    let before = app.render_shared();
    assert!(Rc::ptr_eq(&before, &app.render_shared()));
    assert_eq!(counts.each_ref().map(Cell::get), [1, 1, 1, 1]);
    b.set(11);
    assert!(!app.scene_dirty());
    a.set(2);
    a.set(3);
    assert!(app.scene_dirty());
    let now = app.render_shared();
    assert_eq!(counts.each_ref().map(Cell::get), [1, 1, 2, 1]);
    assert_eq!(now.children.len(), 2);
    assert_eq!(before.children[0].children[0].text("text"), Some("1"));
    assert_eq!(now.children[0].children[0].text("text"), Some("3"));
    assert!(before.children[1].shares_storage_with(&now.children[1]));
    assert!(before.same_frame_inputs(&now));
    choose_b.set(true);
    assert_eq!(
        app.render_shared().find("value").unwrap().text("text"),
        Some("11")
    );
    a.set(4);
    assert!(!app.scene_dirty());
    title.set("changed".into());
    let updated = app.render_shared();
    assert_eq!(updated.text("title"), Some("changed"));
    assert_eq!(counts.each_ref().map(Cell::get), [2, 1, 3, 1]);
    b.set(25);
    assert_eq!(
        app.render_shared().find("value").unwrap().text("text"),
        Some("25")
    );
    assert_eq!(counts.each_ref().map(Cell::get), [2, 1, 4, 1]);
}

#[test]
fn keyed_inline_views_refresh_captures_keep_focus_and_reject_old_input() {
    let rows = State::new(vec![("one", 1), ("two", 2)]);
    let selection = State::new(0);
    let (order, selected) = (rows.clone(), selection.clone());
    let mut app = app(move || {
        Window::new().children(order.get().into_iter().map(|(name, value)| {
            let selected = selected.clone();
            view(move || {
                Button::new()
                    .id(name)
                    .on_clicked(selected.action(move |s| *s = value))
            })
            .key(name)
        }))
    });
    let first = app.render_shared();
    let one = first.children[0].mounted_item().unwrap().clone();
    rows.set(vec![("two", 12), ("one", 11)]);
    let reordered = app.render_shared();
    assert_eq!(one.id(), reordered.children[1].mounted_item().unwrap().id());
    assert_eq!(
        first.children[0].focus_handle(),
        reordered.children[1].focus_handle()
    );
    assert!(!app.dispatch_at(&first, &[0], "clicked"));
    assert!(app.dispatch_at(&reordered, &[1], "clicked"));
    assert_eq!(selection.get(), 11);
    rows.set(vec![("two", 12)]);
    let remaining = app.render_shared();
    assert_eq!(remaining.children.len(), 1);
    assert!(!one.is_live());
    assert!(!app.dispatch_at(&reordered, &[1], "clicked"));
    rows.set(vec![("one", 3)]);
    let remounted = app.render_shared();
    assert_ne!(one.id(), remounted.children[0].mounted_item().unwrap().id());
}

#[test]
fn removed_view_releases_subscriptions_and_timer_even_with_old_snapshots() {
    let shown = State::new(true);
    let tick = State::new(0);
    let (visible, counter) = (shown.clone(), tick.clone());
    let clock = view(move || {
        Timer::new()
            .running(true)
            .repeat(true)
            .interval(10)
            .on_triggered(counter.action(|v| *v += 1))
    });
    let t = tick.clone();
    let status = view(move || Text::new().id("tick").text(t.get().to_string()));
    let app = app(move || {
        let mut win = Window::new();
        if visible.get() {
            win = win.child(clock.clone()).child(status.clone());
        }
        win.child(Button::new().id("last"))
    });
    let mut ui = UiDriver::headless(app, Size::new(300., 160.));
    let first = ui.component().render_shared();
    assert_eq!(first.children.len(), 2);
    assert_eq!(first.timers().len(), 1);
    ui.advance_time(Duration::from_millis(10));
    assert_eq!(ui.node("tick").text("text"), Some("1"));
    ui.update(|_| shown.set(false));
    assert!(first.timers().is_empty());
    assert_eq!(ui.scene().children.len(), 1);
    assert!(ui.scene().timers().is_empty());
    tick.set(21);
    assert!(!ui.component().scene_dirty());
    ui.advance_time(Duration::from_millis(50));
    assert_eq!(tick.get(), 21);
    ui.update(|_| shown.set(true));
    assert_eq!(ui.node("tick").text("text"), Some("21"));
    ui.advance_time(Duration::from_millis(10));
    assert_eq!(tick.get(), 22);
}

#[test]
fn changing_a_spatial_child_recomputes_its_viewport_projection() {
    use xrack::scene3d::{Mesh3D, MeshAsset};
    let mut assets = SceneAssets::default();
    assets
        .meshes
        .insert("ball".into(), MeshAsset::Static(Mesh3D::Sphere));
    assets
        .meshes
        .insert("cube".into(), MeshAsset::Static(Mesh3D::Box));
    let mesh = State::new("ball");
    let key = mesh.clone();
    let model = view(move || Model3D::new().id("model").mesh(key.get()));
    let app = app(move || Window::new().child(SceneView3D::new().child(model.clone())))
        .with_scene_assets(assets);
    let first = app.render_shared();
    mesh.set("cube");
    let second = app.render_shared();
    for (scene, expected) in [(first, Mesh3D::Sphere), (second, Mesh3D::Box)] {
        let Some(Value::SceneObjects(model)) = scene.children[0].properties.get("model") else {
            panic!("missing scene")
        };
        assert_eq!(model.objects()[0].mesh, expected);
    }
}

#[test]
fn unrelated_dynamic_branches_keep_their_ancestors_and_spatial_projection() {
    let label = State::new(0);
    let offset = State::new(0.);
    let (count, x) = (label.clone(), offset.clone());
    let label_view = view(move || Text::new().text(count.get().to_string()));
    let model = view(move || {
        Model3D::new()
            .mesh("primitive:box")
            .position(Point3D::new(x.get(), 0., 0.))
    });
    let app = app(move || {
        Window::new()
            .child(Rectangle::new().id("panel").child(label_view.clone()))
            .child(SceneView3D::new().id("scene").child(model.clone()))
    });
    let initial = app.render_shared();
    label.set(1);
    let text_changed = app.render_shared();
    assert!(initial.children[1].shares_storage_with(&text_changed.children[1]));
    assert!(!initial.children[0].shares_storage_with(&text_changed.children[0]));
    offset.set(2.);
    let model_changed = app.render_shared();
    assert!(text_changed.children[0].shares_storage_with(&model_changed.children[0]));
    assert!(!text_changed.children[1].shares_storage_with(&model_changed.children[1]));
}

#[test]
fn a_view_can_switch_between_a_timer_and_a_widget_without_shifting_other_slots() {
    let hidden = State::new(true);
    let value = State::new(0);
    let (flag, count) = (hidden.clone(), value.clone());
    let switching = view(move || -> Element {
        if flag.get() {
            Timer::new().running(true).interval(10).into()
        } else {
            Text::new().id("visible").into()
        }
    });
    let last = view(move || Text::new().id("end").text(count.get().to_string()));
    let app = app(move || Window::new().child(switching.clone()).child(last.clone()));
    let first = app.render_shared();
    assert_eq!(first.children.len(), 1);
    assert_eq!(first.timers().len(), 1);
    hidden.set(false);
    value.set(2);
    let second = app.render_shared();
    assert!(second.timers().is_empty());
    assert_eq!(second.children.len(), 2);
    assert_eq!(second.children[1].text("text"), Some("2"));
    hidden.set(true);
    value.set(3);
    let third = app.render_shared();
    assert_eq!(third.children.len(), 1);
    assert_eq!(third.children[0].text("text"), Some("3"));
    assert_eq!(first.children[0].text("text"), Some("0"));
}

#[test]
fn clean_timer_is_not_rearmed_by_a_sibling_or_parent_change() {
    let hits = State::new(0);
    let tick = hits.clone();
    let timer = view(move || {
        Timer::new()
            .running(true)
            .interval(10)
            .on_triggered(tick.action(|n| *n += 1))
    });
    let text = hits.clone();
    let status = view(move || Text::new().text(text.get().to_string()));
    let phase = State::new(0);
    let title = phase.clone();
    let app = app(move || {
        Window::new()
            .title(title.get().to_string())
            .child(timer.clone())
            .child(status.clone())
    });
    let mut ui = UiDriver::headless(app, Size::new(240., 80.));
    ui.advance_time(Duration::from_millis(15));
    assert_eq!(hits.get(), 1);
    assert!(ui.scene().timers().is_empty());
    for n in 1..5 {
        ui.update(|_| phase.set(n));
        ui.advance_time(Duration::from_millis(15));
        assert_eq!(hits.get(), 1);
    }
}

#[test]
fn separate_placements_of_the_same_view_do_not_share_mounts() {
    let field = State::new(String::new());
    let value = field.clone();
    let editor = view(move || LineEdit::new().id("editor").bind_text(&value));
    let mut app = app(move || Window::new().child(editor.clone()).child(editor.clone()));
    let first = app.render_shared();
    let ids = |scene: &xrack::Node| {
        scene
            .children
            .iter()
            .map(|node| node.mounted_item().unwrap().id())
            .collect::<Vec<_>>()
    };
    let initial = ids(&first);
    assert_ne!(initial[0], initial[1]);
    assert!(app.edit_at(&first, &[1], "shared".into()));
    let second = app.render_shared();
    assert_eq!(initial, ids(&second));
    assert_eq!(field.get(), "shared");
    assert!(
        second
            .children
            .iter()
            .all(|node| node.text("text") == Some("shared"))
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn local_frames_match_full_rebuilds_pixel_for_pixel() -> Result<(), String> {
    fn preview(value: State<i32>, local: bool) -> App {
        let paint = move || {
            Rectangle::new()
                .x(px(30))
                .y(px(14))
                .width(px(value.get()))
                .height(px(40))
                .background(if value.get() > 80 {
                    Color(0xAA4833FF)
                } else {
                    Color(0x329E78FF)
                })
                .child(
                    Text::new()
                        .text(value.get().to_string())
                        .color(Color(0xffffffff)),
                )
        };
        let window = || {
            Window::new().background(Color(0x141820ff)).child(
                Rectangle::new()
                    .y(px(68))
                    .width(px(180))
                    .height(px(8))
                    .background(Color(0xeecc99ff)),
            )
        };
        if local {
            let region = view(paint);
            app(move || window().child(region.clone()))
        } else {
            app(move || window().child(paint()))
        }
    }
    let steps = State::new(40);
    let mut reference = xrack::offscreen_view(preview(steps.clone(), false), [240, 100], 1.)?;
    let mut scoped = xrack::offscreen_view(preview(steps.clone(), true), [240, 100], 1.)?;
    let mut last = Vec::new();
    for width in [40, 72, 104, 40] {
        steps.set(width);
        let a = reference.snapshot()?;
        let b = scoped.snapshot()?;
        assert!(a.rgba != last, "unchanged reference at width {width}");
        assert!(a.rgba == b.rgba, "pixel mismatch at width {width}");
        last = a.rgba;
    }
    Ok(())
}

#[test]
fn replacing_assets_reprojects_without_losing_neighboring_mounts() {
    use xrack::scene3d::{Mesh3D, MeshAsset};
    let assets = |mesh| {
        let mut assets = SceneAssets::default();
        assets
            .meshes
            .insert("model".into(), MeshAsset::Static(mesh));
        assets
    };
    let board = view(|| SceneView3D::new().child(Model3D::new().mesh("model")));
    let app = app(move || {
        Window::new()
            .child(board.clone())
            .child(Button::new().id("action"))
    })
    .with_scene_assets(assets(Mesh3D::Sphere));
    let before = app.render_shared();
    let app = app.with_scene_assets(assets(Mesh3D::Box));
    let after = app.render_shared();
    assert!(after.children[1].shares_storage_with(&before.children[1]));
    for (frame, shape) in [(before, Mesh3D::Sphere), (after, Mesh3D::Box)] {
        let Some(Value::SceneObjects(model)) = frame.children[0].properties.get("model") else {
            panic!("missing model")
        };
        assert_eq!(model.objects()[0].mesh, shape);
    }
}

// Measure the CPU path through UiDriver, including preparation and reconciliation.
// Both modes produce the same nodes, fixed bounds and monotonically changing text.
#[test]
#[ignore = "local timing probe, run with --ignored --nocapture"]
fn time_local_status_updates() {
    use std::time::Instant;
    fn panel() -> Rectangle {
        Rectangle::new()
            .id("panel")
            .width(px(800))
            .height(px(480))
            .children((0..512).map(|i| {
                Text::new()
                    .x(px(i % 32 * 24))
                    .y(px(i / 32 * 26))
                    .width(px(22))
                    .height(px(22))
                    .text(format!("{i}"))
            }))
    }
    fn status(i: i32) -> Text {
        Text::new()
            .id("status")
            .width(px(160))
            .height(px(24))
            .y(px(484))
            .text(i.to_string())
    }
    for local in [false, true] {
        let count = State::new(0);
        let n = count.clone();
        let app = if local {
            let readout = view(move || status(n.get()));
            app(move || Window::new().child(panel()).child(readout.clone()))
        } else {
            app(move || Window::new().child(panel()).child(status(n.get())))
        };
        let mut driver = UiDriver::headless(app, Size::new(800., 540.));
        let layout = driver.prepared_frame().layout().clone();
        let mut elapsed = Vec::new();
        for i in 1..=330 {
            let start = Instant::now();
            driver.update(|_| count.set(i));
            let nanos = start.elapsed().as_nanos();
            if i > 30 {
                elapsed.push(nanos);
            }
            assert_eq!(driver.scene().children[0].children.len(), 512);
            assert_eq!(
                driver.scene().children[1].text("text"),
                Some(i.to_string().as_str())
            );
            assert!(Rc::ptr_eq(&layout, driver.prepared_frame().layout()));
        }
        println!("native local={local} ns={elapsed:?}");
    }
}
