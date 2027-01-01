use std::{rc::Rc, time::Duration};
use xrack::{Component, ComponentExt, Value, layout::Size, ui::*};
use xrack_testing::UiDriver;

#[test]
fn properties_track_reads_independently_without_rebuilding_the_parent() {
    use std::cell::Cell;
    let counts = Rc::new([Cell::new(0), Cell::new(0), Cell::new(0)]);
    let (title, color, width) = (
        State::new("A".to_string()),
        State::new(Color(0xff0011ff)),
        State::new(px(80)),
    );
    let player = State::new((0.25, 0));
    let hp = player.select(|p| p.0);
    let (name, ink, size, calls) = (title.clone(), color.clone(), width.clone(), counts.clone());
    let app = app(move || {
        calls[0].update(|n| n + 1);
        let paint = calls.clone();
        let text = calls.clone();
        Window::new().title(&name).child(
            Rectangle::new()
                .id("panel")
                .width(&size)
                .height(px(80))
                .background(&ink)
                .child(
                    Text::new()
                        .id("label")
                        .width(px(70))
                        .height(px(24))
                        .text(name.map(move |name| {
                            text[1].update(|n| n + 1);
                            format!("Hi {name}")
                        }))
                        .color(ink.map(move |value| {
                            paint[2].update(|n| n + 1);
                            *value
                        })),
                )
                .child(ProgressIndicator::new().id("health").progress(&hp)),
        )
    });
    let mut ui = UiDriver::headless(app, Size::new(300., 160.));
    let old = ui.node("label").clone();
    ui.update(|_| title.set("B".to_string()));
    assert_eq!(old.text("text"), Some("Hi A"));
    assert_eq!(ui.node("label").text("text"), Some("Hi B"));
    assert_eq!(ui.scene().text("title"), Some("B"));
    assert_eq!(counts.each_ref().map(Cell::get), [1, 2, 1]);
    let layout = ui.prepared_frame().layout().clone();
    ui.update(|_| color.set(Color(0x2266aaff)));
    assert_eq!(ui.node("label").color("color"), Some(Color(0x2266aaff)));
    assert!(Rc::ptr_eq(&layout, ui.prepared_frame().layout()));
    player.update(|p| p.1 += 1);
    assert!(!ui.component().scene_dirty());
    ui.update(|_| player.update(|p| p.0 = 0.75));
    assert_eq!(ui.node("health").number("progress"), Some(0.75));
    ui.update(|_| width.set(px(120)));
    assert_eq!(ui.bounds("panel").width, 120.);
    assert!(!Rc::ptr_eq(&layout, ui.prepared_frame().layout()));
    assert_eq!(old.mounted_item(), ui.node("label").mounted_item());
    assert_eq!(counts.each_ref().map(Cell::get), [1, 2, 2]);
}

#[test]
fn bindings_switch_dependencies_and_retire_with_their_branch() {
    let (a, b, choose, shown) = (
        State::new("a"),
        State::new("b"),
        State::new(false),
        State::new(true),
    );
    let (left, right, flag) = (a.clone(), b.clone(), choose.clone());
    let message = binding(move || if flag.get() { right.get() } else { left.get() });
    let region = shown.select(|v| *v).view(move |show| -> Element {
        if *show {
            Text::new().text(message.clone()).into()
        } else {
            Button::new().into()
        }
    });
    let app = app(move || Window::new().child(region.clone()));
    let first = app.render_shared();
    assert_eq!(first.children[0].text("text"), Some("a"));
    choose.set(true);
    assert_eq!(app.render_shared().children[0].text("text"), Some("b"));
    a.set("old");
    assert!(!app.scene_dirty());
    shown.set(false);
    app.render_shared();
    b.set("new");
    assert!(!app.scene_dirty());
    shown.set(true);
    assert_eq!(app.render_shared().children[0].text("text"), Some("new"));
    assert_eq!(first.children[0].text("text"), Some("a"));
}

#[test]
fn only_explicit_links_write_back_and_the_last_setter_wins() {
    use std::cell::Cell;
    let builds = Rc::new(Cell::new(0));
    let field = State::new(String::from("ready"));
    let unused = State::new(String::new());
    let (value, discarded, calls) = (field.clone(), unused.clone(), builds.clone());
    let mut app = app(move || {
        calls.update(|n| n + 1);
        Window::new()
            .child(
                LineEdit::new()
                    .id("editor")
                    .width(px(150))
                    .height(px(32))
                    .text("old")
                    .link_text(&value),
            )
            .child(LineEdit::new().y(px(40)).link_text(&discarded).text(&value))
            .child(
                LineEdit::new()
                    .y(px(80))
                    .link_text(&discarded)
                    .text("fixed"),
            )
            .child(
                LineEdit::new()
                    .y(px(120))
                    .link_text(&discarded)
                    .configure(|node| {
                        node.write_input("text", "configured");
                    }),
            )
    });
    let before = app.render_shared();
    for index in 1..4 {
        assert!(!app.edit_at(&before, &[index], "rejected".into()));
    }
    assert!(unused.get().is_empty());
    unused.set("ignored".into());
    assert!(!app.scene_dirty());
    let mut ui = UiDriver::headless(app, Size::new(240., 180.));
    ui.click("editor");
    ui.fill_focused("written");
    assert_eq!(field.get(), "written");
    assert_eq!(ui.focused(), Some("editor"));
    assert_eq!(ui.scene().children[1].text("text"), Some("written"));
    assert_eq!(ui.scene().children[2].text("text"), Some("fixed"));
    assert_eq!(ui.scene().children[3].text("text"), Some("configured"));
    assert_eq!(
        before.children[0].focus_handle(),
        ui.node("editor").focus_handle()
    );
    assert_eq!(builds.get(), 1);
}

#[test]
fn bound_timers_remain_nonvisual_and_respect_order_and_completion() {
    let running = State::new(false);
    let interval = State::new(100_i64);
    let log = State::new(Vec::new());
    let (enabled, period, hits) = (running.clone(), interval.clone(), log.clone());
    let app = app(move || {
        Window::new()
            .child(
                Timer::new()
                    .interval(10)
                    .running(true)
                    .on_triggered(hits.action(|log| log.push(1))),
            )
            .child(
                Timer::new()
                    .interval(&period)
                    .link_running(&enabled)
                    .on_triggered(hits.action(|log| log.push(2))),
            )
            .child(
                Timer::new()
                    .interval(10)
                    .running(true)
                    .on_triggered(hits.action(|log| log.push(3))),
            )
            .child(Text::new().id("last").visible(&enabled))
    });
    let mut ui = UiDriver::headless(app, Size::new(160., 100.));
    assert_eq!(ui.scene().timers().len(), 2);
    ui.update(|_| {
        running.set(true);
        interval.set(10);
    });
    assert_eq!(ui.scene().timers().len(), 3);
    assert_eq!(ui.scene().children.len(), 1);
    assert!(ui.node("last").boolean("visible", false));
    ui.advance_time(Duration::from_millis(10));
    assert_eq!(log.get(), vec![1, 2, 3]);
    assert!(!running.get());
    assert!(ui.scene().timers().is_empty());
    assert!(!ui.node("last").boolean("visible", true));
}

#[test]
fn replacing_bound_list_and_mesh_refreshes_only_their_projections() {
    use xrack::scene3d::Mesh3D;
    let rows = State::new(vec!["first".to_string()]);
    let mesh = State::new("primitive:box");
    let (source, key) = (rows.clone(), mesh.clone());
    let app = app(move || {
        Window::new()
            .child(StandardListView::new().model(&source))
            .child(SceneView3D::new().child(Model3D::new().mesh(&key)))
    });
    let a = app.render_shared();
    assert_eq!(a.children[0].list_view().metrics.unwrap().row_count, 1);
    rows.set(vec!["new".into(), "second".into()]);
    let b = app.render_shared();
    assert!(a.children[1].shares_storage_with(&b.children[1]));
    assert_eq!(b.children[0].list_view().metrics.unwrap().row_count, 2);
    assert_eq!(app.list_rows(&[0], 0..1)[0].text("text"), Some("new"));
    mesh.set("primitive:sphere");
    let c = app.render_shared();
    assert!(b.children[0].shares_storage_with(&c.children[0]));
    for (scene, expected) in [(a, Mesh3D::Box), (c, Mesh3D::Sphere)] {
        let Some(xrack::PropertyRef::SceneObjects(model)) =
            scene.children[1].properties.get("model")
        else {
            panic!("missing model")
        };
        assert_eq!(model.objects()[0].mesh, expected);
    }
}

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
        let Some(xrack::PropertyRef::SceneObjects(model)) =
            scene.children[0].properties.get("model")
        else {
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
    let editor = view(move || LineEdit::new().id("editor").link_text(&value));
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
    fn preview(value: State<i32>, mode: UpdateMode) -> App {
        fn fill(width: &i32) -> Color {
            if *width > 80 {
                Color(0xAA4833FF)
            } else {
                Color(0x329E78FF)
            }
        }
        fn paint(
            width: impl IntoBinding<Length>,
            color: impl IntoBinding<Brush>,
            label: impl IntoBinding<String>,
        ) -> Rectangle {
            Rectangle::new()
                .x(px(30))
                .y(px(14))
                .width(width)
                .height(px(40))
                .background(color)
                .child(Text::new().text(label).color(Color(0xffffffff)))
        }
        let window = || {
            Window::new().background(Color(0x141820ff)).child(
                Rectangle::new()
                    .y(px(68))
                    .width(px(180))
                    .height(px(8))
                    .background(Color(0xeecc99ff)),
            )
        };
        let read = |n: &i32| paint(px(*n), fill(n), n.to_string());
        match mode {
            UpdateMode::Full => app(move || window().child(value.read(read))),
            UpdateMode::View => {
                let region = value.view(read);
                app(move || window().child(region.clone()))
            }
            UpdateMode::Property => app(move || {
                window().child(paint(
                    value.map(|n| px(*n)),
                    value.map(fill),
                    value.map(i32::to_string),
                ))
            }),
        }
    }
    let steps = State::new(40);
    let make = |mode| xrack::offscreen_view(preview(steps.clone(), mode), [240, 100], 1.);
    let mut reference = make(UpdateMode::Full)?;
    let mut scoped = make(UpdateMode::View)?;
    let mut properties = make(UpdateMode::Property)?;
    let mut last = Vec::new();
    for width in [40, 72, 104, 40] {
        steps.set(width);
        let a = reference.snapshot()?;
        let b = scoped.snapshot()?;
        let c = properties.snapshot()?;
        assert!(a.rgba != last, "unchanged reference at width {width}");
        assert!(a.rgba == b.rgba, "pixel mismatch at width {width}");
        assert!(a.rgba == c.rgba, "binding pixel mismatch at width {width}");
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
        let Some(xrack::PropertyRef::SceneObjects(model)) =
            frame.children[0].properties.get("model")
        else {
            panic!("missing model")
        };
        assert_eq!(model.objects()[0].mesh, shape);
    }
}

#[test]
fn selections_filter_equal_results_without_hiding_whole_state_writes() {
    use std::cell::Cell;
    use xrack::PropertyTracker;

    // No Clone or PartialEq bound on the source. Both state fields contribute
    // to the derived value, including writes via the action and handler APIs.
    struct Stock {
        online: u32,
        pending: u32,
        tick: u64,
    }
    let data = State::new(Stock {
        online: 1,
        pending: 2,
        tick: 0,
    });
    let calls = Rc::new(Cell::new(0));
    let reads = calls.clone();
    let total = data.select(move |s| {
        reads.update(|n| n + 1);
        s.online + s.pending
    });
    let alias = total.clone();
    let whole = PropertyTracker::new(|| {});
    let field = PropertyTracker::new(|| {});
    data.update(|s| s.tick += 1);
    assert_eq!(calls.get(), 0);
    whole.evaluate(|| data.read(|s| assert_eq!(s.tick, 1)));
    field.evaluate(|| assert_eq!((total.get(), alias.get()), (3, 3)));
    assert_eq!(calls.get(), 1);

    let rebalance = data.action(|s| {
        s.online += 1;
        s.pending -= 1;
    });
    rebalance();
    assert!(whole.is_dirty());
    assert!(!field.is_dirty());
    assert_eq!(calls.get(), 2);
    let receive = data.handler(|s, amount| s.pending += amount);
    receive(5_u32);
    assert!(field.is_dirty());
    field.evaluate(|| assert_eq!(alias.get(), 8));
    assert_eq!(calls.get(), 3);
    data.set(Stock {
        online: 7,
        pending: 1,
        tick: 5,
    });
    assert!(!field.is_dirty());
    data.set(Stock {
        online: 7,
        pending: 0,
        tick: 5,
    });
    assert!(field.is_dirty());
    assert_eq!(total.get(), 7);
}

#[test]
fn dormant_selections_resample_lazily_and_drop_their_captures() {
    use std::cell::Cell;
    #[derive(PartialEq)]
    struct Name(String);
    let state = State::new(String::from("before"));
    let calls = Rc::new(Cell::new(0));
    let reads = calls.clone();
    let selected = state.select(move |s| {
        reads.update(|n| n + 1);
        Name(s.clone())
    });
    let show = State::new(true);
    let visible = show.clone();
    let app = app(move || {
        let message = if visible.get() {
            selected.read(|name| name.0.clone())
        } else {
            "empty".into()
        };
        Window::new().child(Text::new().text(message))
    });
    assert_eq!(app.render_shared().children[0].text("text"), Some("before"));
    show.set(false);
    let hidden = app.render_shared();
    state.set("intermediate".into());
    state.set("latest".into());
    assert!(!app.scene_dirty());
    assert_eq!(calls.get(), 1);
    assert!(Rc::ptr_eq(&hidden, &app.render_shared()));
    show.set(true);
    assert_eq!(app.render_shared().children[0].text("text"), Some("latest"));
    assert_eq!(calls.get(), 2);
    drop(app);
    assert_eq!(Rc::strong_count(&calls), 1);
    state.set("detached".into());
    assert_eq!(calls.get(), 2);
}

#[test]
fn selected_views_keep_subscriptions_separate_and_see_consistent_siblings() {
    use std::cell::Cell;
    let data = State::new((100, 25, 0));
    let health = data.select(|g| g.0);
    let gold = data.select(|g| g.1);
    let counts = Rc::new([Cell::new(0), Cell::new(0)]);
    let a = counts.clone();
    let b = counts.clone();
    let hp = view(move || {
        a[0].update(|n| n + 1);
        Text::new().id("hp").text(health.get().to_string())
    });
    let coins = view(move || {
        b[1].update(|n| n + 1);
        Text::new().id("gold").text(gold.get().to_string())
    });
    let app = app(move || Window::new().child(hp.clone()).child(coins.clone()));
    let first = app.render_shared();
    for tick in 1..=120 {
        data.update(|g| g.2 = tick);
        assert!(!app.scene_dirty());
        assert!(Rc::ptr_eq(&first, &app.render_shared()));
    }
    data.update(|g| g.1 += 1);
    let next = app.render_shared();
    assert!(first.children[0].shares_storage_with(&next.children[0]));
    assert_eq!(next.children[1].text("text"), Some("26"));
    assert_eq!(counts.each_ref().map(Cell::get), [1, 2]);
    data.update(|g| {
        g.0 -= 10;
        g.1 += 5;
    });
    let last = app.render_shared();
    assert_eq!(last.children[0].text("text"), Some("90"));
    assert_eq!(last.children[1].text("text"), Some("31"));
    assert_eq!(counts.each_ref().map(Cell::get), [2, 3]);
    assert_eq!(first.children[0].text("text"), Some("100"));
}

// Measure the CPU path through UiDriver, including preparation and reconciliation.
#[derive(Copy, Clone, Debug)]
enum UpdateMode {
    Full,
    View,
    Property,
}

// All modes produce the same nodes, fixed bounds and monotonically changing text.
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
    fn status(text: impl IntoBinding<String>) -> Text {
        Text::new()
            .id("status")
            .width(px(160))
            .height(px(24))
            .y(px(484))
            .text(text)
    }
    for mode in [UpdateMode::Full, UpdateMode::View, UpdateMode::Property] {
        let count = State::new(0);
        let n = count.clone();
        let app = match mode {
            UpdateMode::Full => app(move || {
                Window::new()
                    .child(panel())
                    .child(status(n.get().to_string()))
            }),
            UpdateMode::View => {
                let readout = view(move || status(n.get().to_string()));
                app(move || Window::new().child(panel()).child(readout.clone()))
            }
            UpdateMode::Property => app(move || {
                Window::new()
                    .child(panel())
                    .child(status(n.map(i32::to_string)))
            }),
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
        println!("native mode={mode:?} ns={elapsed:?}");
    }
}
