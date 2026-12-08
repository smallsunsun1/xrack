use overload_bay_ui::OverloadBay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    const PATH: &str = "examples/relay-outpost/overload-bay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("overload-bay.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    Ok(program.create("OverloadBay")?)
}

fn compare(live: &Instance, aot: &OverloadBay) -> TestResult {
    for (name, value) in [
        ("ready", aot.get_ready().into()),
        ("synced", aot.get_synced().into()),
        ("flat-broken", aot.get_flat_broken().into()),
        ("depth-broken", aot.get_depth_broken().into()),
        ("flat-events", aot.get_flat_events().into()),
        ("depth-events", aot.get_depth_events().into()),
        ("flat-load", aot.get_flat_load().into()),
        ("depth-load", aot.get_depth_load().into()),
        ("authored-handle", aot.get_authored_handle().into()),
        ("flat-position", Value::Point2D(aot.get_flat_position())),
        ("depth-position", Value::Point3D(aot.get_depth_position())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn step(live: &Instance, aot: &mut OverloadBay, count: i64) -> TestResult {
    aot.invoke_step(count);
    live.invoke("step", &[count.into()])?;
    compare(live, aot)
}

fn push(live: &Instance, aot: &mut OverloadBay, force: f64) -> TestResult {
    aot.invoke_push(force);
    live.invoke("push", &[force.into()])?;
    step(live, aot, 1)
}

#[test]
fn both_latches_release_once_under_load_and_authored_sync_keeps_the_gap_open() -> TestResult {
    let live = interpret()?;
    let mut aot = OverloadBay::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    compare(&live, &aot)?;
    assert!(aot.get_ready());
    let old_handle = aot.get_authored_handle();
    assert!(old_handle > 0);

    step(&live, &mut aot, 12)?;
    push(&live, &mut aot, 160.0)?;
    assert!(
        (0.15..1.0).contains(&aot.get_flat_load()),
        "{}",
        aot.get_flat_load()
    );
    assert!(
        (0.15..1.0).contains(&aot.get_depth_load()),
        "{}",
        aot.get_depth_load()
    );
    assert!(!aot.get_flat_broken() && !aot.get_depth_broken());
    assert_eq!((aot.get_flat_events(), aot.get_depth_events()), (0, 0));

    push(&live, &mut aot, 1200.0)?;
    assert!(aot.get_flat_broken() && aot.get_depth_broken());
    assert_eq!((aot.get_flat_events(), aot.get_depth_events()), (1, 1));
    assert!(aot.get_flat_load() > 1.0 && aot.get_depth_load() > 1.0);
    assert_eq!(aot.get_authored_handle(), 0);
    aot.invoke_sync_rig();
    live.invoke("sync-rig", &[])?;
    assert!(aot.get_synced());
    assert_eq!(aot.get_authored_handle(), 0);
    compare(&live, &aot)?;

    step(&live, &mut aot, 84)?;
    assert!(aot.get_flat_position().y.0 > 130.0);
    assert!(aot.get_depth_position().y < 0.6);
    assert_eq!((aot.get_flat_events(), aot.get_depth_events()), (1, 1));
    aot.invoke_start();
    live.invoke("start", &[])?;
    assert!(aot.get_authored_handle() > old_handle);
    assert_eq!((aot.get_flat_events(), aot.get_depth_events()), (0, 0));
    compare(&live, &aot)
}
