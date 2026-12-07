use crossing_shift_ui::CrossingShift;
use tile_traffic_probe_ui::TileTrafficProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreted(
    source: &str,
    filename: &str,
    component: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, filename, None)?;
    Ok(program.create(component)?)
}

fn probe() -> Result<(TileTrafficProbe, Instance), Box<dyn std::error::Error>> {
    Ok((
        TileTrafficProbe::new(),
        interpreted(
            include_str!("tile-traffic-probe.xr"),
            "examples/beacon-relay/tile-traffic-probe.xr",
            "TileTrafficProbe",
        )?,
    ))
}

fn parity<const N: usize>(instance: &Instance, expected: [(&str, Value); N]) -> TestResult {
    for (name, value) in expected {
        assert_eq!(instance.get(name)?, value, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

#[test]
fn pending_requests_keep_fifo_order_and_withdrawal_removes_only_that_request() -> TestResult {
    let (mut aot, instance) = probe()?;
    for (action, actor, accepted, holder, waiting) in [
        ("request", "", false, "", 0),
        ("request", "one", true, "one", 0),
        ("request", "two", false, "one", 1),
        ("request", "three", false, "one", 2),
        ("request", "two", false, "one", 2),
        ("withdraw", "one", false, "one", 2),
        ("release", "two", false, "one", 2),
        ("withdraw", "two", true, "one", 1),
        ("request", "two", false, "one", 2),
        ("release", "one", true, "three", 1),
        ("request", "three", true, "three", 1),
        ("release", "three", true, "two", 0),
        ("release", "two", true, "", 0),
        ("request", "four", true, "four", 0),
    ] {
        let result = match action {
            "request" => aot.invoke_request(actor.into()),
            "withdraw" => aot.invoke_withdraw(actor.into()),
            "release" => aot.invoke_release(actor.into()),
            _ => return Err(format!("unknown action {action}").into()),
        };
        assert_eq!(result, accepted, "{action} {actor}");
        assert_eq!(
            instance.invoke(action, &[Value::String(actor.into())])?,
            Some(Value::Bool(accepted))
        );
        assert_eq!(aot.get_holder(), holder);
        assert_eq!(aot.get_waiting_count(), waiting);
        parity(
            &instance,
            [
                ("holder", Value::String(holder.into())),
                ("waiting-count", waiting.into()),
            ],
        )?;
    }
    aot.invoke_reset();
    instance.invoke("reset", &[])?;
    parity(
        &instance,
        [
            ("holder", Value::String(aot.get_holder().into())),
            ("waiting-count", aot.get_waiting_count().into()),
        ],
    )?;
    assert!(aot.get_holder().is_empty());
    Ok(())
}

fn step_probe(aot: &mut TileTrafficProbe, instance: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    instance.invoke("advance", &[seconds.into()])?;
    parity(
        instance,
        [
            ("position", aot.get_position().into()),
            ("anchor", aot.get_anchor().into()),
            ("checks", aot.get_checks().into()),
            ("waiting", aot.get_waiting().into()),
        ],
    )
}

#[test]
fn a_started_leg_finishes_and_the_next_leg_waits_for_its_own_permission() -> TestResult {
    let (mut aot, instance) = probe()?;
    assert!(aot.invoke_place(0));
    assert_eq!(
        instance.invoke("place", &[0_i64.into()])?,
        Some(Value::Bool(true))
    );
    aot.set_destination(2);
    instance.set("destination", Value::Int(2))?;
    step_probe(&mut aot, &instance, 0.1)?;
    assert_eq!(aot.get_position(), Point2D::new(Length(30.0), Length(15.0)));
    assert_eq!(aot.get_checks(), 1);

    aot.set_open(false);
    instance.set("open", Value::Bool(false))?;
    step_probe(&mut aot, &instance, 0.31)?;
    assert_eq!((aot.get_anchor(), aot.get_checks()), (1, 1));
    step_probe(&mut aot, &instance, 0.5)?;
    assert!(aot.get_waiting());
    assert_eq!(aot.get_position(), Point2D::new(Length(60.0), Length(15.0)));

    aot.set_open(true);
    instance.set("open", Value::Bool(true))?;
    step_probe(&mut aot, &instance, 0.5)?;
    assert!(!aot.get_waiting());
    assert_eq!((aot.get_anchor(), aot.get_checks()), (2, 3));
    Ok(())
}

fn passage_contains_body(point: Point2D) -> bool {
    point.x.0 + 11.0 > 84.0
        && point.x.0 - 11.0 < 420.0
        && point.y.0 + 11.0 > 126.0
        && point.y.0 - 11.0 < 168.0
}

fn step_crossing(aot: &mut CrossingShift, instance: &Instance) -> TestResult {
    let seconds = 1.0 / 60.0;
    aot.invoke_advance(seconds);
    instance.invoke("advance", &[seconds.into()])?;
    let blue = aot.get_blue_position();
    let gold = aot.get_gold_position();
    if aot.get_blue_anchor() >= 0 && aot.get_gold_anchor() >= 0 {
        assert!((blue.x.0 - gold.x.0).abs() >= 22.0 || (blue.y.0 - gold.y.0).abs() >= 22.0);
    }
    let pass = aot.get_holder();
    if aot.get_blue_anchor() >= 0 && passage_contains_body(blue) {
        assert_eq!(pass, "blue");
    }
    if aot.get_gold_anchor() >= 0 && passage_contains_body(gold) {
        assert_eq!(pass, "gold");
    }
    parity(
        instance,
        [
            ("blue-position", blue.into()),
            ("gold-position", gold.into()),
            ("blue-anchor", aot.get_blue_anchor().into()),
            ("gold-anchor", aot.get_gold_anchor().into()),
            ("blue-waiting", aot.get_blue_waiting().into()),
            ("gold-waiting", aot.get_gold_waiting().into()),
            ("deliveries", aot.get_deliveries().into()),
            ("waiting-count", aot.get_waiting_count().into()),
            ("holder", Value::String(pass.into())),
        ],
    )
}

#[test]
fn two_couriers_pass_in_request_order_without_overlapping() -> TestResult {
    let mut aot = CrossingShift::new();
    let instance = interpreted(
        include_str!("crossing-shift.xr"),
        "examples/beacon-relay/crossing-shift.xr",
        "CrossingShift",
    )?;
    for reverse in [false, true] {
        aot.invoke_reset();
        instance.invoke("reset", &[])?;
        if reverse {
            assert!(aot.invoke_dispatch_gold());
            instance.invoke("dispatch-gold", &[])?;
            for _ in 0..30 {
                step_crossing(&mut aot, &instance)?;
            }
            assert_eq!(aot.get_holder(), "gold");
            assert!(aot.invoke_dispatch_blue());
            instance.invoke("dispatch-blue", &[])?;
        } else {
            aot.invoke_dispatch_both();
            instance.invoke("dispatch-both", &[])?;
        }

        let mut order = Vec::new();
        let mut someone_waited = false;
        for _ in 0..720 {
            step_crossing(&mut aot, &instance)?;
            let owner = aot.get_holder();
            if !owner.is_empty() && order.last().is_none_or(|last| *last != owner) {
                order.push(owner);
            }
            someone_waited |= aot.get_blue_waiting() || aot.get_gold_waiting();
            if aot.get_deliveries() == 2 {
                break;
            }
        }
        assert_eq!(
            order,
            if reverse {
                ["gold", "blue"]
            } else {
                ["blue", "gold"]
            }
        );
        assert!(someone_waited);
        assert_eq!((aot.get_blue_anchor(), aot.get_gold_anchor()), (21, 62));
        assert_eq!((aot.get_deliveries(), aot.get_waiting_count()), (2, 0));
        assert!(aot.get_holder().is_empty());
    }
    Ok(())
}
