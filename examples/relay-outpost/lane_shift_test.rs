use dynamic_grid_probe_ui::DynamicGridProbe;
use lane_shift_ui::LaneShift;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn program() -> TestResult<Program> {
    let source = xrack_compiler::prepare_preview(
        include_str!("lane-shift.xr"),
        "examples/relay-outpost/lane-shift.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&source.module)?)
}

fn compare(native: &LaneShift, live: &Instance) -> TestResult {
    for (name, value) in [
        ("ready", native.get_ready().into()),
        ("steps", native.get_steps().into()),
        ("paused", native.get_paused().into()),
        ("launched", native.get_launched().into()),
        ("waiting", native.get_waiting().into()),
        ("arrived", native.get_arrived().into()),
        ("occupied", native.get_occupied().into()),
        ("complete", native.get_complete().into()),
        ("revision", native.get_revision().into()),
        ("plans", native.get_plans().into()),
        ("replans", native.get_replans().into()),
        ("bypass-closed", native.get_bypass_closed().into()),
        ("express-closed", native.get_express_closed().into()),
        ("blue-position", Value::Point3D(native.get_blue_position())),
        ("gold-position", Value::Point3D(native.get_gold_position())),
        ("diversions", native.get_diversions().into()),
        ("closest", native.get_closest().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name} at {}", native.get_steps());
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn toggle(native: &mut LaneShift, live: &Instance, gate: i64, expected: bool) -> TestResult {
    assert_eq!(native.invoke_toggle(gate), expected);
    assert_eq!(
        live.invoke("toggle", &[gate.into()])?,
        Some(expected.into())
    );
    compare(native, live)
}

fn advance(native: &mut LaneShift, live: &Instance, count: usize) -> TestResult {
    for _ in 0..count {
        if native.get_complete() {
            break;
        }
        assert!(native.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        assert!(native.get_closest() >= 0.5);
        compare(native, live)?;
    }
    Ok(())
}

#[test]
fn stopped_couriers_resume_on_a_new_route_and_yield_at_the_crossing() -> TestResult {
    let mut native = LaneShift::new();
    let live = program()?.create("LaneShift")?;
    assert!(native.invoke_launch());
    assert_eq!(live.invoke("launch", &[])?, Some(true.into()));
    toggle(&mut native, &live, -1, false)?;
    toggle(&mut native, &live, 2, false)?;
    advance(&mut native, &live, 17)?;
    assert_eq!((native.get_revision(), native.get_plans()), (1, 2));
    toggle(&mut native, &live, 1, true)?;
    assert_eq!(native.get_replans(), 2);
    advance(&mut native, &live, 13)?;
    assert!(native.get_blue_position().z < 4. && native.get_gold_position().z < 4.);
    toggle(&mut native, &live, 0, true)?;
    assert_eq!(native.get_waiting(), 2);
    let before = (native.get_blue_position(), native.get_gold_position());
    advance(&mut native, &live, 10)?;
    assert_eq!((native.get_revision(), native.get_plans()), (3, 6));
    assert_eq!(
        (native.get_blue_position(), native.get_gold_position()),
        before
    );
    toggle(&mut native, &live, 0, true)?;
    assert_eq!(native.get_waiting(), 0);
    assert_eq!(native.get_replans(), 4);
    let mut crossed = [false; 2];
    for _ in 0..200 {
        if native.get_complete() {
            break;
        }
        advance(&mut native, &live, 1)?;
        for (i, pos) in [native.get_blue_position(), native.get_gold_position()]
            .iter()
            .enumerate()
        {
            if (pos.x - 6.).abs() < 0.13 {
                crossed[i] = true;
                assert!(pos.z < 2.16, "courier crossed the closed express lane");
            }
        }
    }
    assert_eq!(crossed, [true, true]);
    assert!(native.get_complete() && native.get_diversions() > 0);
    assert_eq!((native.get_revision(), native.get_plans()), (4, 8));
    assert!(native.get_blue_position().x > 10.4 && native.get_gold_position().x < 1.6);
    Ok(())
}

#[test]
fn a_gate_cannot_close_on_an_actor_and_a_sampled_route_does_not_dirty_the_scene() -> TestResult {
    let mut game = LaneShift::new();
    let live = program()?.create("LaneShift")?;
    assert!(game.invoke_launch());
    live.invoke("launch", &[])?;
    for _ in 0..3 {
        advance(&mut game, &live, 1)?;
        // Model.at on a by-value list parameter used to invalidate every
        // parent scene again as soon as the function returned.
        let native_frame = game.render_shared();
        let live_frame = live.try_render()?;
        assert!(!game.scene_dirty(), "AOT did not settle");
        assert!(!live.scene_dirty(), "interpreter did not settle");
        assert!(std::rc::Rc::ptr_eq(&native_frame, &game.render_shared()));
        assert!(std::rc::Rc::ptr_eq(&live_frame, &live.try_render()?));
    }
    advance(&mut game, &live, 54)?;
    toggle(&mut game, &live, 1, false)?;
    assert!(game.get_occupied() && !game.get_express_closed());
    assert_eq!((game.get_revision(), game.get_plans()), (1, 2));
    advance(&mut game, &live, 120)?;
    assert!(game.get_complete() && !game.get_occupied());
    assert_eq!(game.get_replans(), 0);
    assert!(game.get_diversions() > 0);
    Ok(())
}

#[test]
fn reloading_a_paused_closure_preserves_the_destinations_and_rejects_unsafe_poses() -> TestResult {
    let program = program()?;
    let mut native = LaneShift::new();
    let live = program.create("LaneShift")?;
    assert!(native.invoke_launch());
    live.invoke("launch", &[])?;
    advance(&mut native, &live, 17)?;
    toggle(&mut native, &live, 1, true)?;
    advance(&mut native, &live, 7)?;
    toggle(&mut native, &live, 0, true)?;
    native.invoke_play();
    live.invoke("play", &[])?;
    let saved = native.invoke_export_save();
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(Value::StringList(saved.clone()))
    );
    let mut game = LaneShift::new();
    let restored = program.create("LaneShift")?;
    assert!(game.invoke_import_save(saved.clone()));
    assert_eq!(
        restored.invoke("import-save", &[Value::StringList(saved.clone())])?,
        Some(true.into())
    );
    compare(&game, &restored)?;
    assert_eq!(game.get_steps(), 24);
    assert_eq!(game.get_waiting(), 2);
    assert!(game.get_paused());
    assert!(!game.invoke_advance());
    assert_eq!(restored.invoke("advance", &[])?, Some(false.into()));
    assert_eq!(game.invoke_export_save(), saved);
    for (index, value) in [
        (0, "other"),
        (1, "ready"),
        (3, "missing"),
        (4, "6"),
        (5, "nan"),
        (8, "-1"),
        (9, "999"),
        (10, "0.1"),
        (11, "-1"),
    ] {
        let mut invalid = saved.clone();
        invalid[index] = value.into();
        assert!(!game.invoke_import_save(invalid.clone()), "field {index}");
        assert_eq!(
            restored.invoke("import-save", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        compare(&game, &restored)?;
        assert_eq!(game.invoke_export_save(), saved);
    }
    toggle(&mut game, &restored, 0, true)?;
    assert_eq!(game.get_replans(), 4);
    game.invoke_play();
    restored.invoke("play", &[])?;
    advance(&mut game, &restored, 190)?;
    assert!(game.get_complete());
    let delivered = game.invoke_export_save();
    assert!(game.invoke_import_save(delivered.clone()));
    assert_eq!(
        restored.invoke("import-save", &[Value::StringList(delivered)])?,
        Some(true.into())
    );
    assert!(game.get_complete());
    compare(&game, &restored)?;
    Ok(())
}

fn check_grid(
    grid: &mut DynamicGridProbe,
    live: &Instance,
    expected: (bool, i64, i64, bool),
) -> TestResult {
    let (ok, revision, count, allowed) = expected;
    assert_eq!(grid.invoke_sample(), ok);
    assert_eq!(live.invoke("sample", &[])?, Some(ok.into()));
    assert_eq!(
        (
            grid.get_ready(),
            grid.get_revision(),
            grid.get_count(),
            grid.get_allowed()
        ),
        expected
    );
    for (name, value) in [
        ("revision", revision.into()),
        ("ready", ok.into()),
        ("count", count.into()),
        ("allowed", allowed.into()),
        ("last", Value::Point3D(grid.get_last())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    if count > 0 {
        let last = grid.get_last();
        assert_eq!((last.x, last.z), (5.6, 1.5));
        assert!(last.y.abs() < 1e-5);
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn grid_sync_tracks_only_relevant_bodies_and_recovers_after_invalid_settings() -> TestResult {
    let prepared = xrack_compiler::prepare_preview(
        include_str!("dynamic-grid-probe.xr"),
        "examples/relay-outpost/dynamic-grid-probe.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&prepared.module)?.create("DynamicGridProbe")?;
    let mut grid = DynamicGridProbe::new();
    grid.invoke_setup();
    live.invoke("setup", &[])?;
    check_grid(&mut grid, &live, (true, 1, 2, true))?;
    for (z, angle, expected) in [
        (6.5, 0., (true, 1, 2, true)), // still outside the deck
        (1.5, 0., (true, 2, 0, false)),
        (1.5, 90., (true, 3, 3, false)),
        (1.5, 90., (true, 3, 3, false)), // same body, same transform
        (1.55, 90., (true, 4, 3, false)),
    ] {
        assert!(grid.invoke_place(z, angle));
        assert_eq!(
            live.invoke("place", &[z.into(), angle.into()])?,
            Some(true.into())
        );
        check_grid(&mut grid, &live, expected)?;
    }
    for (index, expected) in [(3, (true, 5, 2, true)), (1, (true, 6, 3, false))] {
        assert!(grid.invoke_group(index));
        assert_eq!(live.invoke("group", &[index.into()])?, Some(true.into()));
        check_grid(&mut grid, &live, expected)?;
    }
    grid.invoke_remove();
    live.invoke("remove", &[])?;
    check_grid(&mut grid, &live, (true, 7, 2, true))?;
    grid.set_spacing(0.);
    live.set("spacing", 0.0.into())?;
    check_grid(&mut grid, &live, (false, 7, 0, false))?;
    grid.set_spacing(1.);
    live.set("spacing", 1.0.into())?;
    check_grid(&mut grid, &live, (true, 8, 2, true))?;
    grid.set_geometry(1);
    live.set("geometry", 1_i64.into())?;
    check_grid(&mut grid, &live, (true, 9, 2, true))?;
    check_grid(&mut grid, &live, (true, 9, 2, true))?;
    Ok(())
}
