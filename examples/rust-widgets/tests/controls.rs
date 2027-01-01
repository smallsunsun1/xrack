use rust_widgets::{controls::*, dashboard};
use std::{cell::Cell, rc::Rc};
use xrack::{Component, ComponentExt, layout::Size, ui::*};
use xrack_testing::{ContactPhase, PointerDevice, PointerStep, UiDriver};

#[test]
fn native_children_of_named_slots_keep_their_handlers_and_refresh_the_chart() {
    let mut driver = UiDriver::headless(dashboard(), Size::new(820., 360.));
    assert_eq!(driver.node("hull").text("text"), Some("100%"));
    let previous = driver.node("trend").mounted_item().unwrap().id();
    let heading = driver.node("heading").clone();
    let chart = driver.node("trend").clone();
    let action = driver.node("impact").clone();
    driver.click("impact");
    assert!(heading.shares_storage_with(driver.node("heading")));
    assert!(action.shares_storage_with(driver.node("impact")));
    assert!(!chart.shares_storage_with(driver.node("trend")));
    assert_ne!(driver.node("hull").text("text"), Some("100%"));
    assert_eq!(driver.node("trend").mounted_item().unwrap().id(), previous);
    for _ in 0..14 {
        if driver.node("impact").text("text") == Some("Reset hull") {
            break;
        }
        driver.click("impact");
    }
    let reset = driver.node("impact");
    assert_eq!(reset.text("text"), Some("Reset hull"));
    assert!(!action.shares_storage_with(reset));
    assert_eq!(action.mounted_item(), reset.mounted_item());
    driver.click("impact");
    assert_eq!(driver.node("hull").text("text"), Some("100%"));
    assert_eq!(driver.node("impact").text("text"), Some("Simulate impact"));
    assert!(!driver.node("trend").children.is_empty());
}

#[test]
fn embedded_navigation_routes_back_to_the_correct_instance_and_rejects_stale_paths() {
    let make = || {
        let mut ui = AdaptiveListDetail::builder()
            .viewport_width(px(390))
            .split_at(px(640))
            .build();
        ui.invoke_show_detail();
        ui
    };
    let first = make();
    let second = make();
    let switch = State::new(false);
    let flag = switch.clone();
    let (a, b) = (first.clone(), second.clone());
    let app = app_for_pages(move || if flag.get() { b.clone() } else { a.clone() });
    let mut driver = UiDriver::headless(app, Size::new(390., 460.));
    let path = driver.find_path("back-button").unwrap();
    let snapshot = driver.component().render_shared();
    driver.update(|app| {
        switch.set(true);
        assert!(!app.dispatch_at(&snapshot, &path, "clicked"));
    });
    assert!(first.get_detail_open() && second.get_detail_open());
    driver.click("back-button");
    assert!(first.get_detail_open());
    assert!(!second.get_detail_open());
}

fn app_for_pages(f: impl Fn() -> AdaptiveListDetail + 'static) -> App {
    app(move || {
        Window::new().width(px(390)).height(px(460)).child(
            f().view()
                .id("detail-host")
                .width(px(390))
                .height(px(460))
                .list(Button::new().id("open"))
                .detail(Text::new().id("result").text("Selected")),
        )
    })
}

#[test]
fn input_capture_reaches_nested_aot_items_and_signals_fire_once() -> Result<(), String> {
    let pad = TouchActionButton2D::builder()
        .label("Boost")
        .diameter(px(80))
        .build();
    let count = Rc::new(Cell::new(0));
    let presses = count.clone();
    let _listener = pad
        .pressed()
        .connect(move |_| presses.set(presses.get() + 1));
    let button = pad.clone();
    let mut driver = UiDriver::headless(
        app(move || {
            Window::new()
                .width(px(160))
                .height(px(160))
                .child(button.view().id("pad").x(px(20)).y(px(20)))
        }),
        Size::new(160., 160.),
    );
    for phase in [ContactPhase::Down, ContactPhase::Move, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Touch,
            phase,
            at: [60., 60.],
            button: Default::default(),
        })?;
        assert_eq!(pad.get_held(), phase != ContactPhase::Up);
    }
    assert_eq!(count.get(), 1);
    assert_eq!((pad.get_press_count(), pad.get_release_count()), (1, 1));
    Ok(())
}

#[test]
fn strong_handles_share_changes_and_independent_constructors_do_not() {
    let health = GameHealth::builder()
        .spawn_health(80)
        .spawn_shield(15)
        .build();
    let mut player = health.clone();
    let received = Rc::new(Cell::new(0));
    let count = received.clone();
    let _listener = health.damaged().connect(move |report| {
        assert_eq!(report.outcome, DamageOutcome::Hit);
        count.set(count.get() + 1);
    });
    let report = player.invoke_apply_damage(20, DamageMode::ShieldFirst, "test".into());
    assert_eq!(health.get_state(), report.remaining);
    let native: xrack::world::GameHealthState = report.remaining.into();
    assert_eq!(native.health, 75);
    assert_eq!(native.health, health.get_state().health);
    assert_eq!(received.get(), 1);
    assert_eq!(GameHealth::new().get_state().health, 100);
    assert!(GameInput::new().invoke_has(6, 2));
}

#[test]
fn models_camera_and_replay_are_typed_rust_values() {
    let key = |time, value| CurveKey {
        time,
        value,
        curve: TrackCurve::Linear,
        ..Default::default()
    };
    let mut track = FloatTrack::builder()
        .keys(vec![key(0., 10.), key(1., 30.)])
        .build();
    track.set_time(0.25);
    assert_eq!(track.get_value(), 15.);
    let mut camera = FollowCamera3D::builder()
        .target(Point3D::new(4., 2., 8.))
        .target_height(1.)
        .build();
    camera.invoke_snap();
    assert_eq!(camera.get_pivot_position(), Point3D::new(4., 3., 8.));
    let input = GameInputFrame {
        pressed: 2,
        ..Default::default()
    };
    let mut replay = GameReplay::builder().capacity(10).build();
    replay.invoke_record();
    for _ in 0..3 {
        assert!(replay.invoke_advance(input.clone()).available);
    }
    let runs = replay.invoke_snapshot();
    assert_eq!(runs.len(), 1);
    assert!(replay.invoke_can_load(runs, 60));
    assert!(replay.invoke_play());
    assert_eq!(
        replay.invoke_advance(GameInputFrame::default()).input,
        input
    );
}

#[test]
fn split_panes_compose_typed_children_and_update_visibility() {
    let mut split = GameSplitScreen::builder()
        .mode(SplitScreenMode::Split)
        .transition_seconds(0.)
        .build();
    let view = split.clone();
    let app = app(move || {
        Window::new().child(
            view.view()
                .width(px(500))
                .height(px(200))
                .primary(Text::new().id("one"))
                .secondary(Text::new().id("two")),
        )
    });
    let previous = app.render_shared();
    split.invoke_advance(1.);
    assert!(split.get_split());
    assert!(app.scene_dirty());
    assert!(!Rc::ptr_eq(&app.render_shared(), &previous));
    let driver = UiDriver::headless(app, Size::new(500., 200.));
    assert_eq!(driver.node("two").element_id(), Some("two"));
}

#[test]
fn constructors_share_typed_records_and_bind_to_native_state() {
    let width = State::new(px(520));
    let detail = AdaptiveListDetail::builder().viewport_width(&width).build();
    assert!(!detail.get_expanded());
    width.set(px(900));
    assert!(detail.get_expanded());

    let distance = State::new(4.);
    let mut orbit = OrbitCameraController::builder()
        .link_distance(&distance)
        .build();
    distance.set(8.);
    assert_eq!(orbit.get_distance(), 8.);
    orbit.set_distance(2.);
    assert_eq!(distance.get(), 2.);

    // A later read-only assignment also replaces a previously linked writer.
    let source = State::new(3.);
    let mut read_only = OrbitCameraController::builder()
        .link_distance(&distance)
        .distance(source.map(|distance| distance * 2.))
        .build();
    assert_eq!(read_only.get_distance(), 6.);
    source.set(4.);
    assert_eq!(read_only.get_distance(), 8.);
    read_only.set_distance(12.);
    assert_eq!(distance.get(), 2.);
    assert_eq!(source.get(), 4.);

    let model = State::new((4_i64, false));
    let capacity = model.select(|v| v.0);
    let mut queue = GameTickScheduler::builder().capacity(&capacity).build();
    assert_eq!(queue.get_capacity(), 4);
    model.update(|v| v.0 = 8);
    assert_eq!(queue.get_capacity(), 8);
    let mut replay = GameCommandReplay::new();
    let cmd = GameCommand {
        name: "mark".into(),
        value: GameCommandValue::Index(7),
    };
    assert_eq!(queue.invoke_schedule(cmd.clone(), 1, 0), 1);
    replay.invoke_record();
    assert!(replay.invoke_submit(queue.get_next().command));
    assert!(replay.invoke_record_tick());
    assert!(replay.invoke_play());
    assert_eq!(replay.invoke_next().commands.snapshot(), vec![cmd]);
}

#[test]
fn default_slot_and_callbacks_run_inside_the_original_component() {
    let covered = State::new(0);
    let listener = covered.clone();
    let mut commits = 0;
    let mut transition = GameSceneTransition::builder()
        .automatic(false)
        .cover_seconds(0.2)
        .on_covered(move |_, ticket| listener.set(ticket))
        .on_commit(move |target, _| {
            commits += 1;
            commits == 1 && target == "next"
        })
        .build();
    let mounted = transition.clone();
    let app = app(move || {
        Window::new().child(
            mounted
                .view()
                .width(px(400))
                .height(px(200))
                .child(Button::new().id("inside").text("Play")),
        )
    });
    let driver = UiDriver::headless(app, Size::new(400., 200.));
    assert_eq!(driver.node("inside").text("text"), Some("Play"));
    let ticket = transition.invoke_request("next".into());
    assert!(ticket > 0);
    transition.invoke_advance(0.2);
    assert_eq!(covered.get(), ticket);
    assert!(transition.invoke_ready(ticket));
    transition.invoke_advance(1.);
    assert!(!transition.get_busy());
}

#[test]
fn nested_frame_animation_advances_and_stops_with_its_parent() {
    let mut curtain = GameSceneTransition::builder().cover_seconds(0.04).build();
    let mounted = curtain.clone();
    assert!(curtain.invoke_request("dock".into()) > 0);
    let mut driver = UiDriver::headless(
        app(move || Window::new().child(&mounted)),
        Size::new(320., 180.),
    );
    for _ in 0..5 {
        driver.advance_frame(std::time::Duration::from_millis(20));
    }
    assert_eq!(curtain.get_phase(), SceneTransitionPhase::Loading);
    assert_eq!(curtain.get_curtain_opacity(), 1.);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn render_dashboard() -> Result<(), String> {
    let mut app = dashboard();
    for _ in 0..5 {
        assert!(app.dispatch("impact", "clicked"));
    }
    let mut host = xrack::offscreen_view(app, [820, 360], 1.)?;
    let image = host.snapshot()?;
    if let Some(path) = std::env::var_os("XRACK_WIDGET_CAPTURE") {
        image.save_png(path)?;
    }
    let pixels = image.rgba.as_chunks::<4>().0;
    let dark = pixels
        .iter()
        .enumerate()
        .filter(|(i, p)| i % 820 < 224 && p[0] < 48 && p[2] > 48)
        .count();
    let chart = pixels
        .iter()
        .enumerate()
        .filter(|(i, p)| i % 820 > 224 && p[0] < 105 && p[1] > 140 && p[2] > 115)
        .count();
    assert!(
        dark > 30000 && chart > 400,
        "missing dashboard content ({dark}, {chart})"
    );
    Ok(())
}

#[test]
fn mounted_aot_inside_a_view_updates_independently_and_keeps_routes() {
    let root_reads = Rc::new(Cell::new(0));
    let calls = root_reads.clone();
    let mut pages = AdaptiveListDetail::builder()
        .viewport_width(px(390))
        .split_at(px(640))
        .build();
    pages.invoke_show_detail();
    let offset = State::new(px(0));
    let message = State::new("selected");
    let (x, text) = (offset.clone(), message.clone());
    let placements = Rc::new(Cell::new(0));
    let builds = placements.clone();
    let mounted = pages.clone();
    let region = view(move || {
        builds.update(|n| n + 1);
        mounted
            .view()
            .id("detail-host")
            .x(&x)
            .width(px(390))
            .height(px(460))
            .detail(Text::new().id("slot-label").text(&text))
    });
    let mut ui = UiDriver::headless(
        app(move || {
            calls.update(|n| n + 1);
            Window::new()
                .width(px(390))
                .height(px(460))
                .child(region.clone())
        }),
        Size::new(390., 460.),
    );
    let before = ui.node("detail-host").clone();
    ui.update(|_| {
        offset.set(px(3));
        message.set("moved");
    });
    assert_eq!(ui.node("detail-host").length("x"), Some(3.));
    assert_eq!(ui.node("slot-label").text("text"), Some("moved"));
    assert_eq!(before.length("x"), Some(0.));
    assert_eq!(placements.get(), 1);
    assert_eq!(before.mounted_item(), ui.node("detail-host").mounted_item());
    ui.click("back-button");
    assert!(!pages.get_detail_open());
    ui.update(|_| pages.invoke_show_detail());
    assert!(pages.get_detail_open());
    assert_eq!(root_reads.get(), 1);
    assert_eq!(before.mounted_item(), ui.node("detail-host").mounted_item());
    ui.click("back-button");
    assert!(!pages.get_detail_open());
}
