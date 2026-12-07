use navigation_terrain_probe_ui::NavigationTerrainProbe;
use quarry_route_ui::QuarryRoute;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str, file: &str, source: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn bake(live: &Instance, aot: &mut NavigationTerrainProbe, valid: bool, issue: &str) -> TestResult {
    assert_eq!(aot.invoke_bake(), valid);
    assert_eq!(live.invoke("bake", &[])?, Some(valid.into()));
    assert_eq!(aot.get_issue(), issue);
    compare(
        live,
        &[
            ("issue", aot.get_issue().into()),
            ("cells", aot.get_cells().into()),
            ("vertices", aot.get_vertices().into()),
            ("indices", aot.get_indices().into()),
            ("walkable", aot.get_walkable().into()),
            ("portals", aot.get_portals().into()),
        ],
    )
}

fn plan(live: &Instance, aot: &mut NavigationTerrainProbe, from: i64, to: i64) -> TestResult {
    aot.invoke_plan(from, to);
    live.invoke("plan", &[from.into(), to.into()])?;
    compare(
        live,
        &[
            ("found", aot.get_found().into()),
            ("points", aot.get_points().into()),
            ("transfers", aot.get_transfers().into()),
        ],
    )
}

fn select(live: &Instance, aot: &mut NavigationTerrainProbe, index: i64) -> TestResult {
    aot.invoke_select(index);
    live.invoke("select", &[index.into()])?;
    compare(
        live,
        &[
            ("center", Value::Point3D(aot.get_center())),
            ("hole", aot.get_hole().into()),
        ],
    )
}

fn probe() -> TestResult<Instance> {
    interpret(
        "NavigationTerrainProbe",
        "navigation-terrain-probe.xr",
        include_str!("navigation-terrain-probe.xr"),
    )
}

#[test]
fn height_samples_drive_the_mesh_and_invalid_edits_keep_the_last_committed_surface() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTerrainProbe::new();
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!(
        (aot.get_cells(), aot.get_vertices(), aot.get_indices()),
        (2, 6, 12)
    );
    assert_eq!((aot.get_walkable(), aot.get_portals()), (4, 3));
    select(&live, &mut aot, 0)?;
    assert!(!aot.get_hole());
    assert_eq!((aot.get_center().x, aot.get_center().z), (8.0, -2.0));
    assert!((aot.get_center().y - 5.3).abs() < 1e-8);

    plan(&live, &mut aot, 0, 1)?;
    assert!(aot.get_found());
    let points = aot.get_points();
    aot.invoke_drop_height();
    live.invoke("drop-height", &[])?;
    bake(&live, &mut aot, false, "heights")?;
    plan(&live, &mut aot, 0, 1)?;
    assert_eq!(aot.get_points(), points);
    assert_eq!(aot.get_indices(), 12);
    assert!(aot.get_found());

    aot.set_size(0.0);
    live.set("size", 0.0_f64.into())?;
    bake(&live, &mut aot, false, "coordinates")?;
    assert_eq!(aot.get_indices(), 12);
    aot.set_size(2.0);
    live.set("size", 2.0_f64.into())?;

    aot.invoke_empty_terrain();
    live.invoke("empty-terrain", &[])?;
    bake(&live, &mut aot, true, "valid")?;
    assert_eq!(
        (aot.get_vertices(), aot.get_indices(), aot.get_walkable()),
        (0, 0, 0)
    );
    for cell in [0, 1, -1] {
        select(&live, &mut aot, cell)?;
        assert!(aot.get_hole());
    }
    plan(&live, &mut aot, 0, 1)?;
    assert!(!aot.get_found());
    Ok(())
}

#[test]
fn a_rectangular_level_reuses_grid_vertices_and_connects_shared_edges() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTerrainProbe::new();
    let (columns, rows) = (32_i64, 24_i64);
    aot.invoke_flat_grid(columns, rows);
    live.invoke("flat-grid", &[columns.into(), rows.into()])?;
    bake(&live, &mut aot, true, "valid")?;
    let cells = columns * rows;
    assert_eq!(aot.get_cells(), cells);
    assert_eq!(aot.get_vertices(), (columns + 1) * (rows + 1));
    assert_eq!(aot.get_indices(), cells * 6);
    assert_eq!(
        aot.get_portals(),
        cells + (columns - 1) * rows + columns * (rows - 1)
    );
    plan(&live, &mut aot, 0, cells - 1)?;
    assert!(aot.get_found());
    select(&live, &mut aot, cells - 1)?;
    assert_eq!(aot.get_center().y, 5.0);
    Ok(())
}

#[test]
fn a_terrain_link_connects_a_cut_without_filling_its_geometry() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTerrainProbe::new();
    aot.invoke_split_terrain();
    live.invoke("split-terrain", &[])?;
    bake(&live, &mut aot, true, "valid")?;
    plan(&live, &mut aot, 0, 2)?;
    assert!(!aot.get_found());
    assert_eq!(aot.get_indices(), 12);

    aot.set_bridge(true);
    live.set("bridge", true.into())?;
    bake(&live, &mut aot, true, "valid")?;
    plan(&live, &mut aot, 0, 2)?;
    assert!(aot.get_found());
    assert_eq!(aot.get_transfers(), 1);
    assert_eq!(aot.get_indices(), 12);
    Ok(())
}

fn check_quarry(live: &Instance, aot: &QuarryRoute) -> TestResult {
    compare(
        live,
        &[
            ("found", aot.get_found().into()),
            ("arrived", aot.get_arrived().into()),
            ("gate-hole", aot.get_gate_hole().into()),
            ("gate-rendered", aot.get_gate_rendered().into()),
            ("triangle-count", aot.get_triangle_count().into()),
            ("route-length", aot.get_route_length().into()),
            ("position", Value::Point3D(aot.get_position())),
        ],
    )
}

#[test]
fn cutting_a_tile_updates_the_drawable_mesh_and_reroutes_the_cart() -> TestResult {
    let live = interpret(
        "QuarryRoute",
        "quarry-route.xr",
        include_str!("quarry-route.xr"),
    )?;
    let mut aot = QuarryRoute::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    check_quarry(&live, &aot)?;
    assert!(aot.get_found() && aot.get_gate_rendered() && !aot.get_gate_hole());
    assert_eq!(aot.get_triangle_count(), 26);
    let direct = 4.0_f64.hypot(4.0 * 0.22);
    assert!(
        (aot.get_route_length() - direct).abs() < 1e-8,
        "{}",
        aot.get_route_length()
    );

    aot.invoke_toggle(7);
    live.invoke("toggle", &[7_i64.into()])?;
    check_quarry(&live, &aot)?;
    assert!(aot.get_found() && aot.get_gate_hole() && !aot.get_gate_rendered());
    assert_eq!(aot.get_triangle_count(), 24);
    assert!(aot.get_route_length() > direct + 1.0);

    for _ in 0..20 {
        aot.invoke_advance(0.2);
        live.invoke("advance", &[0.2_f64.into()])?;
        let point = aot.get_position();
        assert!((point.y - (point.x * 0.22 + point.z * 0.06)).abs() < 1e-8);
        assert!(!(2.0 < point.x && point.x < 3.0 && 1.0 < point.z && point.z < 2.0));
        check_quarry(&live, &aot)?;
        if aot.get_arrived() {
            break;
        }
    }
    assert!(aot.get_arrived());

    aot.invoke_toggle(10);
    live.invoke("toggle", &[10_i64.into()])?;
    check_quarry(&live, &aot)?;
    assert!(!aot.get_found());
    aot.invoke_toggle(7);
    live.invoke("toggle", &[7_i64.into()])?;
    assert!(aot.get_found() && aot.get_gate_rendered());
    assert!((aot.get_route_length() - direct).abs() < 1e-8);
    check_quarry(&live, &aot)
}
