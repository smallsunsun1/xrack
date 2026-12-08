use impact_probe_ui::ImpactProbe;
use impact_yard_ui::ImpactYard;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{PhysicsContact3D, Point3D, Value, Vector3D};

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

fn contact(body: i64, magnitude: f64, x: f64) -> PhysicsContact3D {
    PhysicsContact3D {
        body,
        position: Point3D::new(x, 0.0, 0.0),
        normal: Vector3D::new(0.0, 1.0, 0.0),
        impulse: Vector3D::new(0.0, magnitude, 0.0),
        normal_impulse: magnitude,
    }
}

fn submit(
    aot: &mut ImpactProbe,
    live: &Instance,
    tick: i64,
    samples: &[PhysicsContact3D],
    expected: i64,
) -> TestResult {
    aot.set_sample_step(tick);
    aot.set_samples(samples.to_vec().into());
    live.set("sample-step", tick.into())?;
    live.set(
        "samples",
        Value::PhysicsContact3DList(samples.to_vec().into()),
    )?;
    assert_eq!(aot.invoke_deliver(), expected, "step {tick}");
    assert_eq!(live.invoke("deliver", &[])?, Some(expected.into()));
    compare(
        live,
        &[
            ("events", aot.get_events().into()),
            ("latches", aot.get_latches().into()),
            ("first-body", aot.get_first_body().into()),
            ("first-x", aot.get_first_x().into()),
            ("first-strength", aot.get_first_strength().into()),
            ("last-receiver", aot.get_last_receiver().into()),
        ],
    )
}

#[test]
fn contacts_are_merged_rearmed_and_delivered_once_per_fresh_sample() -> TestResult {
    let live = interpret(
        "ImpactProbe",
        "impact-probe.xr",
        include_str!("impact-probe.xr"),
    )?;
    let mut aot = ImpactProbe::new();
    aot.set_blocked_id(7);
    live.set("blocked-id", 7_i64.into())?;
    submit(
        &mut aot,
        &live,
        1,
        &[
            contact(3, 1.3, 1.0),
            contact(3, 2.5, 4.0),
            contact(3, 2.5, 5.0),
            contact(4, 3.5, 8.0),
            contact(5, 10.0, 1.0),
            contact(7, 10.0, 1.0),
            contact(8, f64::NAN, 1.0),
            contact(9, 3.0, f64::INFINITY),
        ],
        2,
    )?;
    assert_eq!(aot.get_first_body(), 3);
    assert_eq!(aot.get_first_x(), 4.0);
    assert_eq!(aot.get_first_strength(), 2.5);
    assert_eq!(aot.get_latches(), 2);

    submit(&mut aot, &live, 1, &[contact(8, 9.0, 0.0)], 0)?;
    submit(&mut aot, &live, 0, &[], 0)?;
    assert_eq!(aot.get_events(), 2);
    assert_eq!(aot.get_first_body(), 3);

    submit(&mut aot, &live, 5, &[contact(3, 2.0, 0.0)], 0)?;
    assert_eq!(
        aot.get_latches(),
        2,
        "a skipped batch counts as one quiet sample"
    );
    submit(
        &mut aot,
        &live,
        6,
        &[contact(3, 2.1, 0.0), contact(4, 0.5, 0.0)],
        0,
    )?;
    assert_eq!(aot.get_latches(), 1);
    submit(&mut aot, &live, 7, &[contact(4, 3.5, 0.0)], 1)?;
    submit(&mut aot, &live, 8, &[contact(3, 2.7, 0.0)], 0)?;
    submit(&mut aot, &live, 9, &[], 0)?;
    submit(&mut aot, &live, 10, &[], 0)?;
    assert_eq!(aot.get_latches(), 0);
    submit(&mut aot, &live, 11, &[contact(3, 2.0, 0.0)], 1)?;

    aot.set_receiver(6);
    live.set("receiver", 6_i64.into())?;
    submit(&mut aot, &live, 1, &[contact(3, 2.0, 0.0)], 1)?;
    assert_eq!(aot.get_last_receiver(), 6);
    aot.set_release(2.0);
    live.set("release", 2.0_f64.into())?;
    submit(&mut aot, &live, 2, &[contact(4, 3.0, 0.0)], 0)?;
    aot.set_release(0.5);
    live.set("release", 0.5_f64.into())?;
    submit(&mut aot, &live, 2, &[contact(4, 3.0, 0.0)], 1)?;
    assert_eq!(aot.get_events(), 6);
    Ok(())
}

fn check_yard(live: &Instance, aot: &ImpactYard) -> TestResult {
    compare(
        live,
        &[
            ("ready", aot.get_ready().into()),
            ("flat-impacts", aot.get_flat_impacts().into()),
            ("depth-impacts", aot.get_depth_impacts().into()),
            ("flat-health", aot.get_flat_health().into()),
            ("depth-health", aot.get_depth_health().into()),
            ("flat-peak", aot.get_flat_peak().into()),
            ("depth-peak", aot.get_depth_peak().into()),
            ("flat-position", Value::Point2D(aot.get_flat_position())),
            ("depth-position", Value::Point3D(aot.get_depth_position())),
        ],
    )
}

#[test]
fn soft_landings_leave_health_intact_and_hard_landings_damage_once() -> TestResult {
    let live = interpret(
        "ImpactYard",
        "impact-yard.xr",
        include_str!("impact-yard.xr"),
    )?;
    let mut aot = ImpactYard::new();

    for (high, hits) in [(false, 0), (true, 1), (true, 2)] {
        let previous = (aot.get_flat_health(), aot.get_depth_health());
        aot.invoke_drop(high);
        live.invoke("drop", &[high.into()])?;
        assert!(aot.get_ready());
        aot.invoke_advance(180);
        live.invoke("advance", &[180_i64.into()])?;
        check_yard(&live, &aot)?;
        assert_eq!(
            (aot.get_flat_impacts(), aot.get_depth_impacts()),
            (hits, hits)
        );

        if high {
            assert!(aot.get_flat_peak() >= 0.55 && aot.get_depth_peak() >= 0.55);
            assert!(aot.get_flat_health() < previous.0 && aot.get_depth_health() < previous.1);
        } else {
            assert_eq!((aot.get_flat_health(), aot.get_depth_health()), previous);
        }

        aot.invoke_advance(240);
        live.invoke("advance", &[240_i64.into()])?;
        assert_eq!(
            (aot.get_flat_impacts(), aot.get_depth_impacts()),
            (hits, hits)
        );
        check_yard(&live, &aot)?;
    }
    Ok(())
}
