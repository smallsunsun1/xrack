use switchline_ui::Switchline;
use traffic_graph_probe_ui::TrafficGraphProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn instance(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let prepared = xrack_compiler::prepare_preview(
        source,
        &format!("examples/relay-outpost/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&prepared.module)?.create(name)?)
}

fn game() -> TestResult<(Switchline, Instance)> {
    let mut app = Switchline::new();
    let live = instance(include_str!("switchline.xr"), "switchline.xr", "Switchline")?;
    assert!(app.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    compare(&app, &live)?;
    Ok((app, live))
}

fn compare(app: &Switchline, live: &Instance) -> TestResult {
    for (name, value) in [
        ("blue", Value::Point3D(app.get_blue())),
        ("gold", Value::Point3D(app.get_gold())),
        ("coral", Value::Point3D(app.get_coral())),
        ("ready", app.get_ready().into()),
        ("raised", app.get_raised().into()),
        ("closed", app.get_closed().into()),
        ("revision", app.get_revision().into()),
        ("nodes", app.get_nodes().into()),
        ("links", app.get_links().into()),
        ("frames", app.get_frames().into()),
        ("slot", app.get_slot().into()),
        ("commits", app.get_commits().into()),
        ("waits", app.get_waits().into()),
        ("progress", app.get_progress().into()),
        ("moving", app.get_moving().into()),
        ("pending", app.get_pending().into()),
        ("arrived", app.get_arrived().into()),
        ("reserved", app.get_reserved().into()),
        ("passable", app.get_passable().into()),
        ("blocked", app.get_blocked().into()),
        ("exhausted", app.get_exhausted().into()),
        ("returning", app.get_returning().into()),
    ] {
        assert_eq!(
            live.get(name)?,
            value,
            "{name} on frame {}",
            app.get_frames()
        );
    }
    assert_eq!(app.get_slot(), app.get_commits());
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn toggle(app: &mut Switchline, live: &Instance, ok: bool) -> TestResult {
    assert_eq!(app.invoke_toggle(), ok);
    assert_eq!(live.invoke("toggle", &[])?, Some(ok.into()));
    compare(app, live)
}

fn advance(app: &mut Switchline, live: &Instance, count: usize) -> TestResult {
    for _ in 0..count {
        let before = [app.get_blue(), app.get_gold(), app.get_coral()];
        assert!(
            app.invoke_advance(),
            "stalled after {} frames",
            app.get_frames()
        );
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(app, live)?;
        let after = [app.get_blue(), app.get_gold(), app.get_coral()];
        for (a, b) in before.iter().zip(after) {
            assert!((a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z) <= 0.200001);
        }
        assert!(app.get_nearest() >= 0.46);
    }
    Ok(())
}

#[test]
fn crossing_at_grade_waits_but_a_bridge_allows_simultaneous_passage() -> TestResult {
    for raised in [false, true] {
        let (mut app, live) = game()?;
        if raised {
            assert!(app.invoke_change_height());
            assert_eq!(live.invoke("change-height", &[])?, Some(true.into()));
        }
        advance(&mut app, &live, 8)?;
        assert_eq!(app.get_blue().x > 1., raised);
        assert_eq!(app.get_coral().y > 1., raised);
        assert!(app.get_coral().z > 1.5);
        advance(&mut app, &live, 7)?;
        assert_eq!(app.get_waits(), i64::from(!raised));
        advance(&mut app, &live, 45)?;
        assert!(app.get_reserved());
        assert_eq!(app.get_gold().z, 0.5);
        toggle(&mut app, &live, false)?;
        assert!(!app.get_closed());
        advance(&mut app, &live, 60)?;
        assert!(app.get_arrived());
        assert_eq!(app.get_slot(), 8);
        assert_eq!(
            (app.get_blue().x, app.get_gold().x, app.get_coral().z),
            (6.5, 0.5, 3.)
        );
        assert!(!app.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(false.into()));
        compare(&app, &live)?;
    }
    Ok(())
}

#[test]
fn changing_an_edge_waits_for_the_active_slot_and_a_budget_failure_can_retry() -> TestResult {
    let (mut app, live) = game()?;
    advance(&mut app, &live, 5)?;
    let before = app.get_gold();
    toggle(&mut app, &live, true)?;
    assert_eq!(app.get_gold(), before);
    assert!(app.get_pending());
    assert_eq!((app.get_nodes(), app.get_links()), (8, 6));
    advance(&mut app, &live, 10)?;
    let stopped = app.get_gold();
    assert!(!app.invoke_advance());
    assert_eq!(live.invoke("advance", &[])?, Some(false.into()));
    compare(&app, &live)?;
    assert!(app.get_blocked() && !app.get_pending());
    assert_eq!(app.get_gold(), stopped);
    app.set_search_budget(1);
    live.set("search-budget", 1_i64.into())?;
    toggle(&mut app, &live, true)?;
    assert!(app.get_exhausted() && !app.get_blocked());
    app.set_search_budget(200000);
    live.set("search-budget", 200000_i64.into())?;
    assert!(app.invoke_retry());
    assert_eq!(live.invoke("retry", &[])?, Some(true.into()));
    advance(&mut app, &live, 8)?;
    assert!(app.invoke_reverse());
    assert_eq!(live.invoke("reverse", &[])?, Some(true.into()));
    assert!(app.get_pending() && app.get_returning());
    for _ in 0..140 {
        if app.get_arrived() {
            break;
        }
        advance(&mut app, &live, 1)?;
    }
    assert!(app.get_arrived());
    assert_eq!(
        (app.get_blue().x, app.get_gold().x, app.get_coral().z),
        (0.5, 6.5, 0.)
    );
    Ok(())
}

#[test]
fn direct_query_distinguishes_bad_input_no_path_and_limited_work() -> TestResult {
    let mut app = TrafficGraphProbe::new();
    let live = instance(
        include_str!("traffic-graph-probe.xr"),
        "traffic-graph-probe.xr",
        "TrafficGraphProbe",
    )?;
    for (elevation, spacing, budget, code) in [
        (0., 0.5, 200000, 0),
        (0.5, 0.5, 200000, 1),
        (0.5, 0.51, 200000, 0),
        (0.5, 0., 200000, -2),
        (1., 0.5, 1, -1),
    ] {
        app.set_horizon(1);
        app.set_budget(budget);
        app.set_elevation(elevation);
        app.set_spacing(spacing);
        live.set("horizon", 1_i64.into())?;
        live.set("budget", budget.into())?;
        live.set("elevation", elevation.into())?;
        live.set("spacing", spacing.into())?;
        let bounded = app.get_bounded();
        let paths = app.get_paths();
        assert_eq!(bounded[0], code);
        assert_eq!(paths[0], if budget == 1 { 1 } else { code });
        assert_eq!(live.get("paths")?, Value::IntList(paths));
        assert_eq!(live.get("bounded")?, Value::IntList(bounded));
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn changing_geometry_does_not_teleport_actors_to_renumbered_points() -> TestResult {
    let mut app = TrafficGraphProbe::new();
    let live = instance(
        include_str!("traffic-graph-probe.xr"),
        "traffic-graph-probe.xr",
        "TrafficGraphProbe",
    )?;
    assert!(app.invoke_start());
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));
    assert_eq!(app.get_next(), 1);
    assert!(app.invoke_tick());
    live.invoke("tick", &[])?;
    let before = app.get_courier();
    app.set_end_x(4.);
    app.set_revision(1);
    live.set("end-x", 4.0.into())?;
    live.set("revision", 1_i64.into())?;
    assert!(app.get_pending());
    assert_eq!(app.get_courier(), before);
    for x in [0., 0.5, 1.] {
        assert!(app.invoke_tick());
        assert_eq!(live.invoke("tick", &[])?, Some(true.into()));
        assert_eq!(app.get_courier(), Point3D::new(x, 0., 0.));
        assert_eq!(live.get("courier")?, Value::Point3D(app.get_courier()));
    }
    assert!(!app.invoke_tick());
    assert_eq!(live.invoke("tick", &[])?, Some(false.into()));
    assert!(app.get_invalid() && app.get_needs_placement() && !app.get_finished());
    assert_eq!(live.get("needs-placement")?, true.into());
    assert_eq!(app.get_courier(), Point3D::new(1., 0., 0.));
    assert!(app.invoke_start());
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));
    assert!(!app.get_needs_placement());
    assert_eq!(live.take_error(), None);
    Ok(())
}
