use mirror_relay_ui::MirrorRelay;
use physics_query_2d_ui::PhysicsQueryProbe2D;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Value, Vector2D};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreted(
    source: &str,
    filename: &str,
    name: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn check_hit(instance: &Instance, name: &str, properties: [(&str, Value); 5]) -> TestResult {
    let Value::Record(record) = instance.get(name)? else {
        return Err(format!("{name} did not produce a hit record").into());
    };
    for (field, expected) in properties {
        assert_eq!(record.field(field), Some(&expected), "{name}.{field}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

macro_rules! compare_hit {
    ($instance:expr, $property:literal, $hit:expr) => {{
        let hit = $hit;
        check_hit(
            $instance,
            $property,
            [
                ("body", hit.body.into()),
                ("distance", hit.distance.into()),
                ("position", hit.position.into()),
                ("normal", hit.normal.into()),
                ("sensor", hit.sensor.into()),
            ],
        )
    }};
}

fn check_queries(aot: &PhysicsQueryProbe2D, instance: &Instance) -> TestResult {
    compare_hit!(instance, "ray", aot.get_ray())?;
    compare_hit!(instance, "circle", aot.get_circle())?;
    compare_hit!(instance, "first", aot.get_first())?;
    compare_hit!(instance, "second", aot.get_second())?;
    compare_hit!(instance, "third", aot.get_third())?;
    assert_eq!(instance.get("hit-count")?, Value::Int(aot.get_hit_count()));
    assert_eq!(
        instance.get("overlap-first")?,
        aot.get_overlap_first().into()
    );
    assert_eq!(
        instance.get("overlap-second")?,
        aot.get_overlap_second().into()
    );
    Ok(())
}

#[test]
fn planar_queries_keep_pixel_distances_normals_masks_and_hit_order_in_sync() -> TestResult {
    let mut aot = PhysicsQueryProbe2D::new();
    let instance = interpreted(
        include_str!("physics-query-2d.xr"),
        "examples/beacon-relay/physics-query-2d.xr",
        "PhysicsQueryProbe2D",
    )?;
    aot.invoke_setup();
    instance.invoke("setup", &[])?;
    check_queries(&aot, &instance)?;
    let ray = aot.get_ray();
    let sweep = aot.get_circle();
    assert_eq!((ray.body, sweep.body), (aot.get_wall(), aot.get_wall()));
    assert!((ray.position.x.0 - 130.0).abs() < 0.001);
    assert!((ray.distance.0 - 130.0).abs() < 0.001);
    assert!((sweep.distance.0 - 120.0).abs() < 0.001);
    assert_eq!(ray.normal, Vector2D::new(Length(-1.0), Length(0.0)));
    assert_eq!(
        (aot.get_overlap_first(), aot.get_overlap_second()),
        (aot.get_wall(), 0)
    );

    aot.set_include_sensors(true);
    instance.set("include-sensors", Value::Bool(true))?;
    aot.invoke_survey();
    instance.invoke("survey", &[])?;
    check_queries(&aot, &instance)?;
    assert_eq!(aot.get_hit_count(), 3);
    assert_eq!(
        [
            aot.get_first().body,
            aot.get_second().body,
            aot.get_third().body
        ],
        [aot.get_sensor(), aot.get_wall(), aot.get_target()]
    );
    assert!(aot.get_first().sensor && !aot.get_second().sensor);
    assert_eq!(aot.get_ray().body, aot.get_sensor());
    assert_eq!(
        (aot.get_overlap_first(), aot.get_overlap_second()),
        (aot.get_wall(), aot.get_sensor())
    );

    aot.set_group_mask(4);
    instance.set("group-mask", Value::Int(4))?;
    check_queries(&aot, &instance)?;
    assert_eq!(aot.get_ray().body, aot.get_target());
    assert_eq!(aot.get_overlap_first(), 0);

    aot.set_group_mask(4294967295);
    instance.set("group-mask", Value::Int(4294967295))?;
    aot.set_include_sensors(false);
    instance.set("include-sensors", Value::Bool(false))?;
    aot.set_ignore_body(aot.get_wall());
    instance.set("ignore-body", Value::Int(aot.get_wall()))?;
    check_queries(&aot, &instance)?;
    assert_eq!(aot.get_ray().body, aot.get_target());
    assert_eq!(aot.get_overlap_first(), 0);
    aot.set_distance(Length(50.0));
    instance.set("distance", Length(50.0).into())?;
    check_queries(&aot, &instance)?;
    assert_eq!(aot.get_ray().body, 0);
    aot.set_direction(Vector2D::default());
    instance.set("direction", Vector2D::default().into())?;
    check_queries(&aot, &instance)?;
    assert_eq!(aot.get_circle().body, 0);
    Ok(())
}

fn mirror_parity(aot: &MirrorRelay, instance: &Instance) -> TestResult {
    compare_hit!(instance, "incoming-hit", aot.get_incoming_hit())?;
    compare_hit!(instance, "bounce-hit", aot.get_bounce_hit())?;
    assert_eq!(instance.get("linked")?, Value::Bool(aot.get_linked()));
    Ok(())
}

#[test]
fn the_mirror_reaches_the_sensor_and_a_solid_shutter_interrupts_the_bounce() -> TestResult {
    let mut aot = MirrorRelay::new();
    let instance = interpreted(
        include_str!("mirror-relay.xr"),
        "examples/beacon-relay/mirror-relay.xr",
        "MirrorRelay",
    )?;
    aot.invoke_toggle_power();
    instance.invoke("toggle-power", &[])?;
    mirror_parity(&aot, &instance)?;
    assert_eq!(aot.get_incoming_hit().body, aot.get_mirror_body());
    assert_eq!(aot.get_bounce_hit().body, aot.get_absorber_body());
    assert!(!aot.get_linked());

    aot.invoke_flip_mirror();
    instance.invoke("flip-mirror", &[])?;
    mirror_parity(&aot, &instance)?;
    assert!(aot.get_linked() && aot.get_bounce_hit().sensor);
    assert_eq!(aot.get_bounce_hit().body, aot.get_receiver_body());

    aot.invoke_toggle_shutter();
    instance.invoke("toggle-shutter", &[])?;
    mirror_parity(&aot, &instance)?;
    assert_eq!(aot.get_bounce_hit().body, aot.get_shutter_body());
    assert!(!aot.get_linked() && !aot.get_bounce_hit().sensor);

    aot.invoke_toggle_power();
    instance.invoke("toggle-power", &[])?;
    mirror_parity(&aot, &instance)?;
    assert_eq!(aot.get_incoming_hit().body, 0);
    assert_eq!(aot.get_bounce_hit().body, 0);
    Ok(())
}
