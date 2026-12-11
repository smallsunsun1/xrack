use gate_dispatch_ui::GateDispatch;
use tile_navigation_probe_ui::TileNavigationProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value, Vector2D};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreter(
    source: &str,
    filename: &str,
    component: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, filename, None)?;
    Ok(program.create(component)?)
}

fn parity<const N: usize>(instance: &Instance, expected: [(&str, Value); N]) -> TestResult {
    for (name, value) in expected {
        assert_eq!(instance.get(name)?, value, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn gate_instances() -> Result<(GateDispatch, Instance), Box<dyn std::error::Error>> {
    let mut aot = GateDispatch::new();
    let instance = interpreter(
        include_str!("gate-dispatch.xr"),
        "examples/beacon-relay/gate-dispatch.xr",
        "GateDispatch",
    )?;
    aot.invoke_dispatch();
    instance.invoke("dispatch", &[])?;
    Ok((aot, instance))
}

fn gate_step(aot: &mut GateDispatch, instance: &Instance) -> TestResult {
    let dt = 1.0 / 60.0;
    let before = aot.get_courier_position();
    aot.invoke_advance(dt);
    instance.invoke("advance", &[dt.into()])?;
    let moved = aot.get_courier_position();
    assert!((moved.x.0 - before.x.0).hypot(moved.y.0 - before.y.0) <= 112.0 * dt + 1e-6);
    parity(
        instance,
        [
            ("courier-position", moved.into()),
            ("courier-cell", aot.get_courier_cell().into()),
            ("gate-occupied", aot.get_gate_occupied().into()),
            ("gate-closed", aot.get_gate_closed().into()),
            ("gate-pending", aot.get_gate_pending().into()),
            ("replanning", aot.get_replanning().into()),
            ("used-bypass", aot.get_used_bypass().into()),
            ("delivered", aot.get_delivered().into()),
        ],
    )
}

#[test]
fn a_gate_closed_mid_leg_replans_and_the_courier_takes_the_bypass() -> TestResult {
    let (mut aot, instance) = gate_instances()?;
    for _ in 0..150 {
        gate_step(&mut aot, &instance)?;
        if aot.get_approaching_gate() && aot.get_courier_position().x.0 > 189.0 {
            break;
        }
    }
    let before = aot.get_courier_position();
    assert!(aot.get_approaching_gate() && !aot.get_gate_occupied());
    assert!((189.0..199.0).contains(&before.x.0));
    aot.invoke_toggle_gate();
    instance.invoke("toggle-gate", &[])?;
    assert!(aot.get_gate_closed() && aot.get_replanning());
    assert_eq!(aot.get_courier_position(), before);
    gate_step(&mut aot, &instance)?;
    assert!(aot.get_courier_position().x.0 < before.x.0);
    for _ in 0..420 {
        gate_step(&mut aot, &instance)?;
        assert_ne!(aot.get_courier_cell(), 29);
        if aot.get_delivered() {
            break;
        }
    }
    assert!(aot.get_delivered() && aot.get_used_bypass());
    Ok(())
}

#[test]
fn a_close_request_waits_for_the_courier_to_clear_the_gate() -> TestResult {
    let (mut aot, instance) = gate_instances()?;
    for _ in 0..150 {
        gate_step(&mut aot, &instance)?;
        if aot.get_gate_occupied() {
            break;
        }
    }
    assert!(aot.get_gate_occupied());
    aot.invoke_toggle_gate();
    instance.invoke("toggle-gate", &[])?;
    assert!(aot.get_gate_pending() && !aot.get_gate_closed());
    let mut saw_gate_cell = false;
    for _ in 0..300 {
        gate_step(&mut aot, &instance)?;
        assert!(!(aot.get_gate_closed() && aot.get_gate_occupied()));
        saw_gate_cell |= aot.get_courier_cell() == 29;
        if aot.get_delivered() {
            break;
        }
    }
    assert!(saw_gate_cell && aot.get_gate_closed() && aot.get_delivered());
    assert!(!aot.get_gate_pending() && !aot.get_used_bypass());
    Ok(())
}

fn probe_step(aot: &mut TileNavigationProbe, instance: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    instance.invoke("advance", &[seconds.into()])?;
    parity(
        instance,
        [
            ("position", aot.get_position().into()),
            ("anchor", aot.get_anchor().into()),
            ("cell", aot.get_cell().into()),
            ("next-cell", aot.get_next_cell().into()),
            ("reachable", aot.get_reachable().into()),
            ("replanning", aot.get_replanning().into()),
            ("overlaps-side", aot.get_overlaps_side().into()),
            ("arrivals", aot.get_arrivals().into()),
            ("last-arrival", aot.get_last_arrival().into()),
        ],
    )
}

#[test]
fn crowd_steps_respect_permits_the_current_route_and_the_box_sweep() -> TestResult {
    let mut aot = TileNavigationProbe::new();
    let live = interpreter(
        include_str!("tile-navigation-probe.xr"),
        "examples/beacon-relay/tile-navigation-probe.xr",
        "TileNavigationProbe",
    )?;
    assert!(aot.invoke_place(3));
    assert_eq!(live.invoke("place", &[3_i64.into()])?, Some(true.into()));
    aot.set_destination(5);
    live.set("destination", 5_i64.into())?;
    aot.set_permit(false);
    live.set("permit", false.into())?;

    let prepare = |aot: &mut TileNavigationProbe| -> Result<i64, Box<dyn std::error::Error>> {
        let ticket = aot.invoke_prepare(0.2);
        assert_eq!(
            live.invoke("prepare", &[0.2_f64.into()])?,
            Some(ticket.into())
        );
        parity(
            &live,
            [
                ("waiting", aot.get_waiting().into()),
                ("preferred", aot.get_preferred().into()),
                ("permit-calls", aot.get_permit_calls().into()),
            ],
        )?;
        Ok(ticket)
    };
    let verify = |aot: &mut TileNavigationProbe,
                  name,
                  ticket: i64,
                  velocity: Vector2D,
                  expected: bool|
     -> TestResult {
        let result = if name == "accepts" {
            aot.invoke_accepts(ticket, velocity)
        } else {
            aot.invoke_apply_motion(ticket, velocity)
        };
        assert_eq!(result, expected, "{name}, {ticket}, {velocity:?}");
        assert_eq!(
            live.invoke(name, &[ticket.into(), velocity.into()])?,
            Some(expected.into())
        );
        parity(&live, [("position", aot.get_position().into())])
    };
    let zero = Vector2D::default();
    let vector = |x, y| Vector2D::new(Length(x), Length(y));
    let start = aot.get_position();
    assert_eq!(prepare(&mut aot)?, 0);
    assert!(aot.get_waiting());
    assert_eq!(aot.get_preferred(), zero);
    verify(&mut aot, "apply-motion", 0, vector(100.0, 0.0), false)?;

    aot.set_permit(true);
    live.set("permit", true.into())?;
    let stale = prepare(&mut aot)?;
    let ticket = prepare(&mut aot)?;
    assert!(stale > 0 && ticket > stale && !aot.get_waiting());
    assert_eq!(aot.get_position(), start);
    verify(&mut aot, "apply-motion", stale, zero, false)?;
    verify(&mut aot, "accepts", ticket, vector(0.0, -100.0), false)?;
    verify(&mut aot, "accepts", ticket, vector(101.0, 0.0), false)?;
    aot.invoke_set_tile(0, 1);
    live.invoke("set-tile", &[0_i64.into(), 1_i64.into()])?;
    verify(&mut aot, "accepts", ticket, vector(0.0, -60.0), false)?;
    let lateral = vector(70.0, 15.0);
    verify(&mut aot, "accepts", ticket, lateral, true)?;
    verify(&mut aot, "apply-motion", ticket, lateral, true)?;
    assert_eq!(aot.get_position(), Point2D::new(Length(34.0), Length(48.0)));
    verify(&mut aot, "apply-motion", ticket, zero, false)?;

    let previous_route = prepare(&mut aot)?;
    assert!(previous_route > ticket);
    aot.set_destination(4);
    live.set("destination", 4_i64.into())?;
    verify(&mut aot, "apply-motion", previous_route, zero, false)?;
    probe_step(&mut aot, &live, 1.0)?;
    assert_eq!(
        (aot.get_anchor(), aot.get_arrivals(), aot.get_permit_calls()),
        (4, 1, 3)
    );
    Ok(())
}

#[test]
fn diagonal_replanning_can_recenter_in_the_already_entered_cell() -> TestResult {
    let mut aot = TileNavigationProbe::new();
    let instance = interpreter(
        include_str!("tile-navigation-probe.xr"),
        "examples/beacon-relay/tile-navigation-probe.xr",
        "TileNavigationProbe",
    )?;
    assert!(!aot.invoke_place(9));
    assert_eq!(
        instance.invoke("place", &[9_i64.into()])?,
        Some(Value::Bool(false))
    );
    assert!(aot.invoke_place(0));
    assert_eq!(
        instance.invoke("place", &[0_i64.into()])?,
        Some(Value::Bool(true))
    );
    aot.set_destination(4);
    instance.set("destination", Value::Int(4))?;

    for cell in [1_i64, 3] {
        aot.invoke_set_tile(cell, 1);
        instance.invoke("set-tile", &[cell.into(), 1_i64.into()])?;
    }
    let start = aot.get_position();
    probe_step(&mut aot, &instance, 0.1)?;
    assert!(!aot.get_reachable());
    assert_eq!(aot.get_position(), start);
    for cell in [1_i64, 3] {
        aot.invoke_set_tile(cell, 0);
        instance.invoke("set-tile", &[cell.into(), 0_i64.into()])?;
    }
    probe_step(&mut aot, &instance, 0.35)?;
    assert_eq!((aot.get_anchor(), aot.get_cell()), (0, 4));
    assert!(!aot.get_overlaps_side());
    aot.invoke_set_tile(1, 1);
    instance.invoke("set-tile", &[1_i64.into(), 1_i64.into()])?;
    assert!(aot.get_replanning());
    assert_eq!(aot.get_next_cell(), 4);
    probe_step(&mut aot, &instance, 0.2)?;
    assert_eq!(aot.get_position(), Point2D::new(Length(60.0), Length(45.0)));
    assert_eq!((aot.get_anchor(), aot.get_arrivals()), (4, 1));
    probe_step(&mut aot, &instance, 0.2)?;
    assert_eq!((aot.get_arrivals(), aot.get_last_arrival()), (1, 4));
    Ok(())
}

#[test]
fn painted_costs_replan_the_2d_agent_without_making_the_tile_solid() -> TestResult {
    let mut aot = TileNavigationProbe::new();
    let instance = interpreter(
        include_str!("tile-navigation-probe.xr"),
        "examples/beacon-relay/tile-navigation-probe.xr",
        "TileNavigationProbe",
    )?;
    assert!(aot.invoke_place(3));
    assert_eq!(
        instance.invoke("place", &[3_i64.into()])?,
        Some(true.into())
    );
    aot.set_destination(5);
    instance.set("destination", 5_i64.into())?;
    assert_eq!(aot.model_route().snapshot(), [3, 4, 5]);
    probe_step(&mut aot, &instance, 0.1)?;
    let before = aot.get_position();
    assert_eq!((aot.get_anchor(), aot.get_cell()), (3, 3));

    aot.invoke_set_cost(4, 10);
    instance.invoke("set-cost", &[4_i64.into(), 10_i64.into()])?;
    assert_eq!(aot.model_route().snapshot(), [3, 1, 5]);
    assert_eq!(instance.get("route")?, Value::IntList(vec![3, 1, 5]));
    assert!(aot.get_replanning());
    probe_step(&mut aot, &instance, 0.05)?;
    assert!(aot.get_position().x.0 < before.x.0);
    for _ in 0..25 {
        probe_step(&mut aot, &instance, 0.05)?;
        assert_ne!(aot.get_anchor(), 4);
    }
    assert_eq!((aot.get_anchor(), aot.get_arrivals()), (5, 1));
    assert!(aot.invoke_place(4));
    assert_eq!(
        instance.invoke("place", &[4_i64.into()])?,
        Some(true.into())
    );
    Ok(())
}
