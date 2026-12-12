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

fn check_save(app: &mut Switchline, live: &Instance) -> TestResult<Vec<String>> {
    let saved = app.invoke_export_save();
    assert_eq!(saved.len(), 33);
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(Value::StringList(saved.clone()))
    );
    Ok(saved)
}

fn reload(saved: &[String]) -> TestResult<(Switchline, Instance)> {
    let mut native = Switchline::new();
    let live = instance(include_str!("switchline.xr"), "switchline.xr", "Switchline")?;
    assert!(native.invoke_import_save(saved.to_vec()));
    assert_eq!(
        live.invoke("import-save", &[Value::StringList(saved.to_vec())])?,
        Some(true.into())
    );
    compare(&native, &live)?;
    assert_eq!(check_save(&mut native, &live)?, saved);
    Ok((native, live))
}

#[test]
fn a_mid_siding_save_keeps_the_reserved_edge_pending_order_and_next_commit() -> TestResult {
    let (mut game, live) = game()?;
    game.invoke_play();
    live.invoke("play", &[])?;
    advance(&mut game, &live, 53)?;
    assert!(game.get_reserved() && game.get_moving());
    assert!(game.invoke_reverse());
    assert_eq!(live.invoke("reverse", &[])?, Some(true.into()));
    let saved = check_save(&mut game, &live)?;
    let (mut cold, reopened) = reload(&saved)?;
    assert!(cold.get_pending() && cold.get_reserved() && cold.get_running());
    assert_eq!(cold.get_commits(), 3);
    toggle(&mut cold, &reopened, false)?;
    for frame in 54..=120 {
        advance(&mut game, &live, 1)?;
        advance(&mut cold, &reopened, 1)?;
        compare(&game, &reopened)?;
        assert_eq!(cold.get_commits(), frame / 15);
        assert_eq!(cold.get_pending(), frame <= 60);
        assert_eq!(cold.get_nearest(), game.get_nearest());
    }
    assert!(cold.get_arrived() && cold.get_returning() && !cold.get_running());
    let final_save = check_save(&mut cold, &reopened)?;
    let (mut finished, restored) = reload(&final_save)?;
    assert!(finished.get_arrived());
    assert!(!finished.invoke_advance());
    assert_eq!(restored.invoke("advance", &[])?, Some(false.into()));
    assert_eq!(finished.get_commits(), 8);
    Ok(())
}

#[test]
fn checkpoint_validation_is_atomic_for_bad_rows_conflicts_and_changed_topology() -> TestResult {
    let (mut game, live) = game()?;
    advance(&mut game, &live, 53)?;
    let saved = check_save(&mut game, &live)?;
    let mut failures = vec![
        saved[..32].to_vec(),
        vec![],
        [saved.clone(), vec![String::new()]].concat(),
    ];
    // Header, slot phase, impossible counter, actor ordering, fabricated
    // current/next reservations, pending goal without a queued order.
    for (i, field) in [
        (0, "other"),
        (1, "skip"),
        (2, "sky"),
        (3, "closed"),
        (4, "closed"),
        (5, "0"),
        (6, "nan"),
        (7, "traffic/2"),
        (8, "blocked"),
        (9, "64"),
        (10, "15"),
        (11, "16"),
        (12, "2"),
        (13, "0"),
        (14, "none"),
        (15, "gold"),
        (16, "9"),
        (17, "1"),
        (18, "2"),
        (19, "0"),
        (20, "1"),
        (21, "blue"),
        (24, "5"),
        (25, "5"),
        (27, "unknown"),
        (31, "-1"),
    ] {
        let mut invalid = saved.clone();
        invalid[i] = field.into();
        failures.push(invalid);
    }
    let mut gate = saved.clone();
    gate[3] = "closed".into();
    gate[14] = "pending".into();
    failures.push(gate);
    for invalid in failures {
        assert!(
            !game.invoke_import_save(invalid.clone()),
            "accepted {invalid:?}"
        );
        assert_eq!(
            live.invoke("import-save", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        assert_eq!(check_save(&mut game, &live)?, saved);
        compare(&game, &live)?;
    }
    advance(&mut game, &live, 67)?;
    assert!(game.get_arrived());
    Ok(())
}

#[test]
fn a_closed_signal_can_be_restored_while_waiting_or_before_the_active_slot_ends() -> TestResult {
    let (mut game, live) = game()?;
    assert!(game.invoke_change_height());
    assert_eq!(live.invoke("change-height", &[])?, Some(true.into()));
    advance(&mut game, &live, 6)?;
    toggle(&mut game, &live, true)?;
    for time in [6, 15] {
        let saved = check_save(&mut game, &live)?;
        let (mut cold, reopened) = reload(&saved)?;
        assert!(cold.get_closed() && cold.get_pending() && cold.get_raised());
        assert!(!cold.get_running());
        advance(&mut cold, &reopened, 15 - time)?;
        assert!(!cold.invoke_advance());
        assert_eq!(reopened.invoke("advance", &[])?, Some(false.into()));
        assert!(cold.get_blocked());
        let blocked = check_save(&mut cold, &reopened)?;
        let (mut stopped, restored) = reload(&blocked)?;
        toggle(&mut stopped, &restored, true)?;
        for _ in 0..180 {
            if stopped.get_arrived() {
                break;
            }
            advance(&mut stopped, &restored, 1)?;
        }
        assert!(stopped.get_arrived());
        if time == 6 {
            advance(&mut game, &live, 9)?;
        }
    }
    Ok(())
}

#[test]
fn traffic_preflight_reads_the_current_map_without_overwriting_live_reservations() -> TestResult {
    let mut game = TrafficGraphProbe::new();
    let live = instance(
        include_str!("traffic-graph-probe.xr"),
        "traffic-graph-probe.xr",
        "TrafficGraphProbe",
    )?;
    assert!(game.invoke_start());
    live.invoke("start", &[])?;
    assert!(game.invoke_tick());
    live.invoke("tick", &[])?;
    let saved = game.invoke_save();
    let payload = Value::StringList(saved.clone());
    assert_eq!(live.invoke("save", &[])?, Some(payload.clone()));
    assert!(game.invoke_tick());
    live.invoke("tick", &[])?;
    let current = game.invoke_save();
    assert_ne!(saved, current);
    for open in [true, false, true] {
        game.set_open(open);
        live.set("open", open.into())?;
        assert_eq!(game.invoke_compatible(saved.clone()), open);
        assert_eq!(
            live.invoke("compatible", std::slice::from_ref(&payload))?,
            Some(open.into())
        );
        if !open {
            assert!(!game.invoke_resume(saved.clone()));
            assert_eq!(
                live.invoke("resume", std::slice::from_ref(&payload))?,
                Some(false.into())
            );
        }
        assert_eq!(game.invoke_save(), current);
        assert_eq!(
            live.invoke("save", &[])?,
            Some(Value::StringList(current.clone()))
        );
    }
    assert!(game.invoke_resume(saved));
    assert_eq!(live.invoke("resume", &[payload])?, Some(true.into()));
    assert_eq!(game.get_courier(), Point3D::new(-0.5, 0., 0.));
    assert_eq!(live.get("courier")?, Value::Point3D(game.get_courier()));
    assert_eq!(live.take_error(), None);
    Ok(())
}
