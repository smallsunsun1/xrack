use trigger_relay_ui::TriggerRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn compare(aot: &TriggerRelay, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("planar-events", Value::String(aot.get_planar_events())),
        ("spatial-events", Value::String(aot.get_spatial_events())),
        ("planar-steps", aot.get_planar_steps().into()),
        ("spatial-steps", aot.get_spatial_steps().into()),
        ("planar-active", aot.get_planar_active().into()),
        ("spatial-active", aot.get_spatial_active().into()),
        ("planar-checkpoint", aot.get_planar_checkpoint().into()),
        ("spatial-checkpoint", aot.get_spatial_checkpoint().into()),
        ("repeated", aot.get_repeated().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn a_fixed_step_batch_delivers_exits_and_entries_in_order_once_in_both_worlds() -> TestResult {
    let file = "examples/relay-outpost/trigger-relay.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("trigger-relay.xr"),
        file,
        Default::default(),
    )?;
    let live = Program::from_module(&prepared.module)?.create("TriggerRelay")?;
    let mut aot = TriggerRelay::new();

    for batched in [true, false] {
        aot.invoke_reset();
        live.invoke("reset", &[])?;
        assert_eq!(aot.get_planar_events(), "A+");
        assert_eq!(aot.get_spatial_events(), "A+");
        assert_eq!(aot.get_planar_active(), 1);
        assert_eq!(aot.get_spatial_active(), 1);
        assert_eq!(aot.get_planar_steps(), 1);
        assert_eq!(aot.get_spatial_steps(), 1);
        assert!(!aot.get_planar_checkpoint());
        assert!(!aot.get_spatial_checkpoint());
        compare(&aot, &live)?;

        aot.invoke_advance(0.0);
        live.invoke("advance", &[0.0_f64.into()])?;
        aot.invoke_repeat_delivery();
        live.invoke("repeat-delivery", &[])?;
        assert_eq!(aot.get_repeated(), 0);
        assert_eq!(aot.get_planar_steps(), 1);
        assert_eq!(aot.get_spatial_steps(), 1);
        compare(&aot, &live)?;

        if batched {
            aot.invoke_advance(0.9);
            live.invoke("advance", &[0.9_f64.into()])?;
        } else {
            for _ in 0..18 {
                aot.invoke_step();
                live.invoke("step", &[])?;
                compare(&aot, &live)?;
            }
        }
        assert_eq!(aot.get_planar_events(), "A+ · A− · B+ · B−");
        assert_eq!(aot.get_spatial_events(), "A+ · A− · B+ · B−");
        assert_eq!(aot.get_planar_active(), 0);
        assert_eq!(aot.get_spatial_active(), 0);
        assert_eq!(aot.get_planar_steps(), 19);
        assert_eq!(aot.get_spatial_steps(), 19);
        assert!(aot.get_planar_checkpoint());
        assert!(aot.get_spatial_checkpoint());
        compare(&aot, &live)?;

        aot.invoke_repeat_delivery();
        live.invoke("repeat-delivery", &[])?;
        assert_eq!(aot.get_repeated(), 0);
        assert_eq!(aot.get_planar_events(), "A+ · A− · B+ · B−");
        assert_eq!(aot.get_spatial_events(), "A+ · A− · B+ · B−");
        compare(&aot, &live)?;
    }
    Ok(())
}
