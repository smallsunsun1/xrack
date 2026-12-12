use grid_courier_ui::GridCourier;
use navigation_grid_probe_ui::NavigationGridProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/relay-outpost/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn compare(instance: &Instance, values: &[(&str, Value)]) -> TestResult {
    for (name, value) in values {
        assert_eq!(instance.get(name)?, *value, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn probe() -> TestResult<(NavigationGridProbe, Instance)> {
    Ok((
        NavigationGridProbe::new(),
        interpret(
            include_str!("navigation-grid-probe.xr"),
            "navigation-grid-probe.xr",
            "NavigationGridProbe",
        )?,
    ))
}

fn bake(native: &mut NavigationGridProbe, live: &Instance, accepted: bool) -> TestResult {
    assert_eq!(native.invoke_bake(), accepted);
    assert_eq!(live.invoke("bake", &[])?, Some(Value::Bool(accepted)));
    compare(
        live,
        &[
            ("points", native.get_points().into()),
            ("edges", native.get_edges().into()),
            ("left", native.get_left().into()),
            ("right", native.get_right().into()),
            ("middle", native.get_middle().into()),
            ("outside", native.get_outside().into()),
            ("route", native.get_route().into()),
            ("probe", Value::PhysicsHit3D(native.get_probe())),
        ],
    )
}

fn check_plan(
    native: &mut NavigationGridProbe,
    live: &Instance,
    x: f64,
    goal: f64,
    count: i64,
) -> TestResult {
    assert_eq!(native.invoke_plan(x, goal), count, "from {x} to {goal}");
    assert_eq!(
        live.invoke("plan", &[x.into(), goal.into()])?,
        Some(count.into())
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn precise_routes_check_connectivity_ground_support_and_clearance() -> TestResult {
    let (mut native, live) = probe()?;
    check_plan(&mut native, &live, -1.4, 1.6, 0)?;
    for setup in ["make-gap", "make-roof", "make-lintel"] {
        match setup {
            "make-gap" => native.invoke_make_gap(),
            "make-roof" => native.invoke_make_roof(),
            _ => native.invoke_make_lintel(),
        }
        live.invoke(setup, &[])?;
        bake(&mut native, &live, true)?;
        check_plan(&mut native, &live, -1.4, 1.6, 0)?;
        check_plan(&mut native, &live, -1.4, -1.4, 1)?;
        check_plan(&mut native, &live, -1.4, 2.0, 0)?;
    }
    native.invoke_make_ramp(24.0);
    live.invoke("make-ramp", &[24.0.into()])?;
    bake(&mut native, &live, true)?;
    check_plan(&mut native, &live, -1.4, 1.6, 1)?;
    native.set_cell_size(0.75);
    live.set("cell-size", 0.75.into())?;
    check_plan(&mut native, &live, -1.4, 1.6, 0)?;
    Ok(())
}

#[test]
fn smoothing_cannot_skip_a_narrow_missing_seam_when_a_bypass_exists() -> TestResult {
    let (mut native, live) = probe()?;
    native.invoke_make_gap();
    live.invoke("make-gap", &[])?;
    native.invoke_add_bypass();
    live.invoke("add-bypass", &[])?;
    native.set_rows(2);
    live.set("rows", 2_i64.into())?;
    bake(&mut native, &live, true)?;
    assert_eq!(native.get_route(), 6);
    // Neither the midpoint nor the evenly spaced samples land inside the
    // 0.06-wide opening. The shortcut must still cross the X=0 seam on land.
    check_plan(&mut native, &live, -1.25, 1.62, 2)?;
    check_plan(&mut native, &live, 1.62, -1.25, 2)?;
    check_plan(&mut native, &live, -1.25, -0.38, 1)?;
    Ok(())
}

#[test]
fn the_bake_rejects_a_gap_between_nodes_and_a_ceiling_over_a_walkable_cell() -> TestResult {
    let (mut native, live) = probe()?;
    native.invoke_make_gap();
    live.invoke("make-gap", &[])?;
    bake(&mut native, &live, true)?;
    assert_eq!((native.get_points(), native.get_edges()), (4, 2));
    assert_eq!((native.get_left(), native.get_right()), (0, 3));
    assert_eq!(native.get_outside(), -1);
    assert_eq!(native.get_route(), 0);

    native.set_cell_size(0.0);
    live.set("cell-size", 0.0.into())?;
    bake(&mut native, &live, false)?;
    assert_eq!(
        (native.get_points(), native.get_left(), native.get_right()),
        (4, 0, 3)
    );
    native.set_cell_size(1.0);
    live.set("cell-size", 1.0.into())?;
    native.invoke_make_roof();
    live.invoke("make-roof", &[])?;
    bake(&mut native, &live, true)?;
    assert_eq!((native.get_points(), native.get_edges()), (3, 1));
    assert_eq!(native.get_middle(), -1);
    assert_eq!(native.get_route(), 0);

    // The midpoint's lower floor has clearance, but the agent walks the straight edge.
    native.invoke_make_lintel();
    live.invoke("make-lintel", &[])?;
    bake(&mut native, &live, true)?;
    assert_eq!((native.get_points(), native.get_edges()), (4, 2));
    assert_eq!(native.get_route(), 0);
    Ok(())
}

#[test]
fn shallow_ramps_connect_and_steep_surfaces_are_excluded() -> TestResult {
    let (mut native, live) = probe()?;
    native.invoke_make_ramp(24.0);
    live.invoke("make-ramp", &[24.0.into()])?;
    bake(&mut native, &live, true)?;
    assert!(native.get_probe().body > 0);
    assert_eq!(
        (native.get_points(), native.get_edges(), native.get_route()),
        (4, 3, 4)
    );

    native.invoke_make_ramp(68.0);
    live.invoke("make-ramp", &[68.0.into()])?;
    bake(&mut native, &live, true)?;
    assert!(native.get_probe().body > 0);
    assert!(native.get_probe().normal.y < 0.65);
    assert_eq!((native.get_points(), native.get_edges()), (0, 0));
    Ok(())
}

fn compare_courier(native: &GridCourier, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("point-count", native.get_point_count().into()),
            ("link-count", native.get_link_count().into()),
            ("route-length", native.get_route_length().into()),
            ("gate-closed", native.get_gate_closed().into()),
            ("detour", native.get_detour().into()),
            ("moving", native.get_moving().into()),
            ("delivered", native.get_delivered().into()),
            (
                "courier-position",
                Value::Point3D(native.get_courier_position()),
            ),
        ],
    )
}

#[test]
fn a_gate_between_samples_removes_edges_and_the_courier_follows_the_detour() -> TestResult {
    let mut native = GridCourier::new();
    let live = interpret(
        include_str!("grid-courier.xr"),
        "grid-courier.xr",
        "GridCourier",
    )?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_scan();
    live.invoke("scan", &[])?;
    compare_courier(&native, &live)?;
    let sampled = native.get_point_count();
    let direct = native.get_route_length();
    let edges = native.get_link_count();
    assert_eq!(sampled, 56);
    assert_eq!(direct, 8);
    assert!(!native.get_detour());

    native.invoke_toggle_gate();
    live.invoke("toggle-gate", &[])?;
    compare_courier(&native, &live)?;
    assert_eq!(native.get_point_count(), sampled);
    assert_eq!(native.get_link_count(), edges - 1);
    assert!(native.get_route_length() > direct && native.get_detour());

    native.invoke_dispatch();
    live.invoke("dispatch", &[])?;
    for _ in 0..240 {
        native.invoke_advance(0.05);
        live.invoke("advance", &[0.05.into()])?;
        compare_courier(&native, &live)?;
        let point = native.get_courier_position();
        if point.x.abs() < 0.36 {
            assert!(
                point.z.abs() > 2.5,
                "the courier crossed the closed gate at {point:?}"
            );
        }
        if native.get_delivered() {
            break;
        }
    }
    assert!(native.get_delivered());
    native.invoke_toggle_gate();
    live.invoke("toggle-gate", &[])?;
    compare_courier(&native, &live)?;
    assert_eq!(native.get_route_length(), direct);
    assert!(!native.get_detour());
    Ok(())
}
