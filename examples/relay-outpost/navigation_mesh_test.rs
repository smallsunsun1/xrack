use ramp_junction_ui::{NavigationMeshProbe, RampJunction};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    const PATH: &str = "examples/relay-outpost/ramp-junction.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("ramp-junction.xr"),
        PATH,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn bake(live: &Instance, aot: &mut NavigationMeshProbe, expected: bool, issue: &str) -> TestResult {
    assert_eq!(aot.invoke_bake(), expected);
    assert_eq!(live.invoke("bake", &[])?, Some(expected.into()));
    assert_eq!(aot.get_issue(), issue);
    compare(
        live,
        &[
            ("issue", aot.get_issue().into()),
            ("walkable", aot.get_walkable().into()),
            ("portals", aot.get_portals().into()),
        ],
    )
}

fn path(live: &Instance, aot: &mut NavigationMeshProbe, reverse: bool) -> TestResult<Vec<Point3D>> {
    aot.invoke_plan(reverse);
    live.invoke("plan", &[reverse.into()])?;
    compare(
        live,
        &[
            ("found", aot.get_found().into()),
            ("faces", aot.get_faces().into()),
            ("points", aot.get_points().into()),
        ],
    )?;

    (0..aot.get_points())
        .map(|index| {
            aot.invoke_read(index);
            live.invoke("read", &[index.into()])?;
            let point = aot.get_sample();
            compare(live, &[("sample", Value::Point3D(point))])?;
            Ok(point)
        })
        .collect()
}

fn check_surface(point: Point3D) {
    let epsilon = 1e-8;
    assert!((-epsilon..=4.0 + epsilon).contains(&point.x), "{point:?}");
    assert!((-epsilon..=4.0 + epsilon).contains(&point.z), "{point:?}");
    assert!(
        point.x >= 2.0 - epsilon || point.z <= 2.0 + epsilon,
        "{point:?}"
    );
    assert!(
        (point.y - (point.x * 0.5 - 1.0).max(0.0)).abs() < epsilon,
        "{point:?}"
    );
}

#[test]
fn corridor_turns_around_the_inner_corner_and_follows_the_ramp_height() -> TestResult {
    let live = interpret("NavigationMeshProbe")?;
    let mut aot = NavigationMeshProbe::new();
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!((aot.get_walkable(), aot.get_portals()), (6, 5));

    let corner = Point3D::new(2.0, 0.0, 2.0);
    let old = path(&live, &mut aot, false)?;
    for reverse in [false, true] {
        let route = path(&live, &mut aot, reverse)?;
        assert!(aot.get_found());
        assert_eq!(aot.get_faces(), 5);
        assert!(route.contains(&corner), "{route:?}");
        let mut planar_distance = 0.0;
        for pair in route.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            planar_distance += (b.x - a.x).hypot(b.z - a.z);
            for step in 0..=16 {
                let factor = f64::from(step) / 16.0;
                check_surface(Point3D::new(
                    a.x + (b.x - a.x) * factor,
                    a.y + (b.y - a.y) * factor,
                    a.z + (b.z - a.z) * factor,
                ));
            }
        }
        let shortest = 1.6_f64.hypot(0.35) + 0.4_f64.hypot(1.7);
        assert!(
            (planar_distance - shortest).abs() < 1e-8,
            "{planar_distance}: {route:?}"
        );
    }

    for (fault, issue) in [(1, "triangle"), (2, "edge"), (3, "edge")] {
        aot.set_fault(fault);
        live.set("fault", fault.into())?;
        bake(&live, &mut aot, false, issue)?;
        assert_eq!(path(&live, &mut aot, false)?, old);
    }

    aot.set_fault(0);
    live.set("fault", 0_i64.into())?;
    aot.set_all_walkable(false);
    live.set("all-walkable", false.into())?;
    bake(&live, &mut aot, true, "empty")?;
    assert_eq!((aot.get_walkable(), aot.get_portals()), (0, 0));
    assert!(path(&live, &mut aot, false)?.is_empty());
    Ok(())
}

#[test]
fn projection_respects_distance_and_baking_applies_portal_and_slope_filters() -> TestResult {
    let live = interpret("NavigationMeshProbe")?;
    let mut aot = NavigationMeshProbe::new();
    bake(&live, &mut aot, true, "valid")?;
    let above = Point3D::new(2.4, 1.0, 3.7);
    for (tolerance, expected) in [(0.4, false), (1.0, true)] {
        aot.invoke_project(above, tolerance);
        live.invoke("project", &[Value::Point3D(above), tolerance.into()])?;
        assert_eq!(aot.get_valid_location(), expected);
        compare(
            &live,
            &[
                ("valid-location", expected.into()),
                ("located-face", aot.get_located_face().into()),
                ("projected", Value::Point3D(aot.get_projected())),
            ],
        )?;
    }
    let projected = aot.get_projected();
    assert!((projected.x - 2.72).abs() < 1e-8, "{projected:?}");
    assert!((projected.y - 0.36).abs() < 1e-8, "{projected:?}");
    check_surface(projected);

    aot.set_width_limit(2.2);
    live.set("width-limit", 2.2_f64.into())?;
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!(aot.get_portals(), 3);
    assert!(path(&live, &mut aot, false)?.is_empty());

    aot.set_width_limit(0.0);
    live.set("width-limit", 0.0_f64.into())?;
    aot.set_slope(20.0);
    live.set("slope", 20.0_f64.into())?;
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!((aot.get_walkable(), aot.get_portals()), (2, 1));
    assert!(path(&live, &mut aot, false)?.is_empty());
    Ok(())
}

#[test]
fn junction_follower_walks_on_the_surface_and_replans_after_a_gate_changes() -> TestResult {
    let live = interpret("RampJunction")?;
    let mut aot = RampJunction::new();
    aot.invoke_replan();
    live.invoke("replan", &[])?;
    assert!(aot.get_found());
    assert!(aot.get_path_count() >= 3);

    for _ in 0..24 {
        aot.invoke_advance(0.17);
        live.invoke("advance", &[0.17_f64.into()])?;
        check_surface(aot.get_position());
        compare(
            &live,
            &[
                ("position", Value::Point3D(aot.get_position())),
                ("arrived", aot.get_arrived().into()),
            ],
        )?;
        if aot.get_arrived() {
            break;
        }
    }
    assert!(aot.get_arrived());
    assert!((aot.get_position().y - 0.2).abs() < 1e-8);

    for expected in [false, true] {
        aot.invoke_toggle_gate();
        live.invoke("toggle-gate", &[])?;
        assert_eq!(aot.get_found(), expected);
        compare(
            &live,
            &[
                ("found", expected.into()),
                ("portal-count", aot.get_portal_count().into()),
                ("path-count", aot.get_path_count().into()),
            ],
        )?;
    }
    Ok(())
}

#[test]
fn coincident_floor_plans_stay_disconnected_without_a_shared_edge() -> TestResult {
    let live = interpret("NavigationMeshProbe")?;
    let mut aot = NavigationMeshProbe::new();
    aot.set_upper_deck(true);
    live.set("upper-deck", true.into())?;
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!((aot.get_walkable(), aot.get_portals()), (8, 6));

    let lower = Point3D::new(0.6, 0.0, 0.4);
    let upper = Point3D::new(0.6, 2.0, 0.4);
    let above = Point3D::new(0.6, 2.1, 0.4);
    aot.invoke_project(above, 0.2);
    live.invoke("project", &[Value::Point3D(above), 0.2_f64.into()])?;
    assert_eq!(aot.get_located_face(), 6);
    compare(
        &live,
        &[
            ("located-face", 6_i64.into()),
            ("projected", Value::Point3D(upper)),
        ],
    )?;

    for (goal, found, points) in [(upper, false, 0_i64), (lower, true, 1_i64)] {
        aot.invoke_plan_between(lower, goal);
        live.invoke(
            "plan-between",
            &[Value::Point3D(lower), Value::Point3D(goal)],
        )?;
        assert_eq!(aot.get_found(), found);
        assert_eq!(aot.get_points(), points);
        compare(&live, &[("found", found.into()), ("points", points.into())])?;
    }
    Ok(())
}
