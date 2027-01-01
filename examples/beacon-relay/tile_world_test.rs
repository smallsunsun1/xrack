use tile_fabric_ui::TileFabric;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Node, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn check(native: &TileFabric, live: &Instance) -> TestResult {
    for (key, value) in [
        ("revision", native.get_revision().into()),
        ("route-length", native.get_route_length().into()),
        ("wall-count", native.get_wall_count().into()),
        ("gate-body", native.get_gate_body().into()),
        ("border-body", native.get_border_body().into()),
        ("neighbor-body", native.get_neighbor_body().into()),
        ("ray-body", native.get_ray_body().into()),
        ("rover", native.get_rover().into()),
        ("rover-x", native.get_rover_x().into()),
        ("changes", native.get_changes().into()),
        ("gate-blocked", native.get_gate_blocked().into()),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(key)?, value, "{key}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn named<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.element_id() == Some(id) {
        return Some(node);
    }
    node.children.iter().find_map(|child| named(child, id))
}

fn view_state(instance: &impl Component, blocked: bool) -> TestResult {
    let scene = instance.render_shared();
    let map = named(&scene, "map").ok_or("2D map was not rendered")?;
    let tile = match map.properties.get("tiles") {
        Some(xrack_runtime::PropertyRef::IntModel(cells)) => cells.row_at(17),
        Some(xrack_runtime::PropertyRef::IntList(cells)) => cells.get(17).copied(),
        _ => None,
    };
    assert_eq!(tile, Some(i64::from(blocked)));
    let view = named(&scene, "view").ok_or("3D view was not rendered")?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing 3D wall model".into());
    };
    let present = model.inspection_nodes().iter().any(|node| {
        let [x, y, z] = node.world_position;
        node.visible && x.abs() < 0.01 && (y - 0.4).abs() < 0.01 && z.abs() < 0.01
    });
    assert_eq!(present, blocked);
    Ok(())
}

fn edit(native: &mut TileFabric, live: &Instance, cell: i64, blocked: bool) -> TestResult {
    native.invoke_edit(cell, blocked);
    live.invoke("edit", &[cell.into(), blocked.into()])?;
    check(native, live)
}

fn probe(native: &mut TileFabric, live: &Instance, cell: i64) -> TestResult<i64> {
    native.invoke_probe(cell);
    live.invoke("probe", &[cell.into()])?;
    check(native, live)?;
    Ok(native.get_ray_body())
}

#[test]
fn one_live_edit_updates_both_views_and_collision_without_replacing_unaffected_bodies() -> TestResult
{
    let source = "examples/beacon-relay/tile-fabric.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("tile-fabric.xr"),
        source,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, source, None)?;
    let live = program.create("TileFabric")?;
    let mut native = TileFabric::new();
    native.invoke_setup();
    live.invoke("setup", &[])?;
    check(&native, &live)?;
    let border = native.get_border_body();
    let rover = native.get_rover();
    let start = native.get_rover_x();
    assert!(border > 0 && rover > 0);
    assert_eq!(border, native.get_neighbor_body());
    assert_eq!(
        (
            native.get_revision(),
            native.get_changes(),
            native.get_route_length(),
            native.get_wall_count()
        ),
        (1, 1, 7, 6)
    );
    let floor = probe(&mut native, &live, 17)?;
    assert!(floor > 0 && floor != border && floor != rover);
    view_state(&native, false)?;
    view_state(&live, false)?;

    edit(&mut native, &live, 17, true)?;
    assert_eq!(native.get_status(), "Wall added");
    assert_eq!(native.get_route_length(), 9);
    assert_eq!(native.get_wall_count(), 7);
    let gate = probe(&mut native, &live, 17)?;
    assert_eq!(gate, native.get_gate_body());
    assert_ne!(gate, floor);
    view_state(&native, true)?;
    view_state(&live, true)?;

    edit(&mut native, &live, 15, true)?;
    assert_eq!(native.get_status(), "Rover occupies this tile");
    assert_eq!(native.get_revision(), 2);
    assert_eq!(native.get_rover_x(), start);
    edit(&mut native, &live, 10, true)?;
    assert_eq!(native.get_status(), "Wall added");
    edit(&mut native, &live, 24, true)?;
    assert_eq!(native.get_status(), "Route must stay open");
    assert_eq!((native.get_revision(), native.get_changes()), (3, 3));
    assert_eq!(probe(&mut native, &live, 24)?, floor);
    assert_eq!(probe(&mut native, &live, 17)?, gate);
    assert_eq!(probe(&mut native, &live, 0)?, border);

    for _ in 0..14 {
        native.invoke_move_rover();
        live.invoke("move-rover", &[])?;
    }
    let stopped = native.get_rover_x();
    assert!(
        (-0.95..-0.65).contains(&stopped),
        "rover should stop at the wall: {stopped}"
    );
    check(&native, &live)?;

    edit(&mut native, &live, 17, false)?;
    assert_eq!(native.get_rover_x(), stopped);
    assert_eq!(native.get_route_length(), 7);
    assert_eq!(native.get_gate_body(), 0);
    assert_eq!(probe(&mut native, &live, 17)?, floor);
    assert_eq!(native.get_border_body(), border);
    assert_eq!(native.get_rover(), rover);
    view_state(&native, false)?;
    view_state(&live, false)?;

    for _ in 0..10 {
        native.invoke_move_rover();
        live.invoke("move-rover", &[])?;
    }
    assert!(
        native.get_rover_x() > 0.55,
        "rover should pass through the open gate"
    );
    check(&native, &live)
}
