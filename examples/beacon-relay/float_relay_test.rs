use float_relay_ui::FloatRelay;
use xrack_interpreter::{Instance, Program};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn advance(
    native: &mut FloatRelay,
    live: &Instance,
    count: usize,
    prepare_twice: bool,
) -> TestResult {
    for _ in 0..count {
        if prepare_twice {
            native.invoke_prepare_fluid();
            live.invoke("prepare-fluid", &[])?;
        }
        native.invoke_step();
        live.invoke("step", &[])?;
        assert_eq!(live.get("planar-wet")?, native.get_planar_wet().into());
        assert_eq!(live.get("spatial-wet")?, native.get_spatial_wet().into());
        assert_eq!(
            live.get("planar-position")?,
            native.get_planar_position().into()
        );
        assert_eq!(
            live.get("spatial-position")?,
            native.get_spatial_position().into()
        );
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn both_backends_float_with_current_then_fall_when_the_basin_drains() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("float-relay.xr"),
        "examples/beacon-relay/float-relay.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("FloatRelay")?;
    let mut native = FloatRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_drop();
    live.invoke("drop", &[])?;
    assert!(native.get_running());
    advance(&mut native, &live, 300, true)?;
    for wet in [native.get_planar_wet(), native.get_spatial_wet()] {
        assert!(
            (0.31..0.44).contains(&wet),
            "expected near equilibrium, got {wet}"
        );
    }
    let planar = native.get_planar_position();
    let spatial = native.get_spatial_position();
    assert!(planar.y.0 < 156.0);
    assert!(spatial.y > -0.12);

    native.set_current(true);
    live.set("current", true.into())?;
    advance(&mut native, &live, 40, false)?;
    assert!(native.get_planar_position().x.0 > planar.x.0 + 18.0);
    assert!(native.get_spatial_position().x > spatial.x + 0.18);

    native.set_drained(true);
    live.set("drained", true.into())?;
    advance(&mut native, &live, 80, false)?;
    assert_eq!(native.get_planar_wet(), 0.0);
    assert_eq!(native.get_spatial_wet(), 0.0);
    assert!(native.get_planar_position().y.0 > 225.0);
    assert!(native.get_spatial_position().y < -0.75);

    native.set_drained(false);
    live.set("drained", false.into())?;
    advance(&mut native, &live, 150, false)?;
    assert!(native.get_planar_position().y.0 < 180.0);
    assert!(native.get_spatial_position().y > -0.4);
    Ok(())
}
