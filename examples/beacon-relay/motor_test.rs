use motor_probe_ui::MotorProbe;
use xrack_interpreter::Program;
use xrack_runtime::Value;

#[test]
fn motor_observes_only_committed_steps_in_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    let path = "examples/beacon-relay/motor-probe.xr";
    let source =
        xrack_compiler::prepare_preview(include_str!("motor-probe.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, path, None)?;
    let live = program.create("MotorProbe")?;
    let mut aot = MotorProbe::new();
    for name in [
        "planar", "airborne", "spatial", "samples", "contacts", "fades", "skeleton", "gesture",
        "fit-leg",
    ] {
        let result = match name {
            "planar" => aot.invoke_planar(),
            "airborne" => aot.invoke_airborne(),
            "spatial" => aot.invoke_spatial(),
            "samples" => aot.invoke_samples(),
            "contacts" => aot.invoke_contacts(),
            "fades" => aot.invoke_fades(),
            "skeleton" => aot.invoke_skeleton(),
            "gesture" => aot.invoke_gesture(),
            "fit-leg" => aot.invoke_fit_leg(),
            _ => unreachable!(),
        };
        assert!(result, "AOT {name}, events {}", aot.get_events());
        assert_eq!(
            live.invoke(name, &[])?,
            Some(true.into()),
            "interpreter {name}"
        );
        assert_eq!(live.get("events")?, Value::Int(aot.get_events()));
        assert_eq!(live.get("reentered")?, Value::Bool(false));
        assert_eq!(live.take_error(), None);
    }
    assert_eq!(live.get("total")?, Value::Int(9));
    assert_eq!(aot.get_total(), 9);
    let warm = xrack_runtime::update_profile::measure(|| {
        for _ in 0..5 {
            assert_eq!(aot.get_total(), 9);
        }
    })
    .ok_or("missing update profile")?;
    assert_eq!(warm.property_evaluations, 0);
    assert!(warm.property_cache_hits >= 5);
    let rows = aot.model_numbers();
    assert_eq!(rows.snapshot(), [2, 3]);
    assert!(rows.set_row(0, 4));
    live.set("numbers", Value::IntList(vec![4, 3]))?;
    assert_eq!(aot.get_total(), 13);
    assert_eq!(live.get("total")?, Value::Int(13));
    Ok(())
}
