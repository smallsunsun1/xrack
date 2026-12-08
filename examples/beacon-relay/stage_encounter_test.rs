use depot_launch_ui::DepotLaunch;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn pair() -> TestResult<(DepotLaunch, Instance)> {
    let file = "examples/beacon-relay/depot-launch.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("depot-launch.xr"), file, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, file, None)?;
    let live = program.create("DepotLaunch")?;
    let mut native = DepotLaunch::new();
    play(&mut native, &live, "setup")?;
    Ok((native, live))
}

fn check(native: &DepotLaunch, live: &Instance) -> TestResult {
    for (name, value) in [
        ("alive", native.get_alive().into()),
        ("pending", native.get_pending().into()),
        ("ticket", native.get_ticket().into()),
        ("blocked", native.get_blocked().into()),
        ("produced", native.get_produced().into()),
        ("bodies", native.get_bodies().into()),
        ("probe-body", native.get_probe_body().into()),
        ("first-id", Value::String(native.get_first_id().into())),
        ("first-x", native.get_first_x().into()),
        ("last-kind", Value::String(native.get_last_kind().into())),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn play(native: &mut DepotLaunch, live: &Instance, action: &str) -> TestResult {
    match action {
        "setup" => native.invoke_setup(),
        "hold" => native.invoke_hold(),
        "tick" => native.invoke_tick(),
        "move-dock" => native.invoke_move_dock(),
        _ => return Err(format!("unrecognized action {action}").into()),
    }
    live.invoke(action, &[])?;
    check(native, live)
}

fn begin(native: &mut DepotLaunch, live: &Instance, accepted: bool) -> TestResult {
    assert_eq!(native.invoke_begin(), accepted);
    assert_eq!(live.invoke("begin", &[])?, Some(accepted.into()));
    check(native, live)
}

fn retire(
    native: &mut DepotLaunch,
    live: &Instance,
    ticket: i64,
    id: &str,
    accepted: bool,
) -> TestResult {
    assert_eq!(native.invoke_dispose(ticket, id.into()), accepted);
    assert_eq!(
        live.invoke("dispose", &[ticket.into(), Value::String(id.into())])?,
        Some(accepted.into())
    );
    check(native, live)
}

fn probe(native: &mut DepotLaunch, live: &Instance, x: f64, z: f64) -> TestResult<i64> {
    native.invoke_probe(x, z);
    live.invoke("probe", &[x.into(), z.into()])?;
    check(native, live)?;
    Ok(native.get_probe_body())
}

#[test]
fn named_pad_waits_for_space_uses_latest_position_then_retires_real_bodies() -> TestResult {
    let (mut native, live) = pair()?;
    play(&mut native, &live, "hold")?;
    assert!(probe(&mut native, &live, -2.0, -1.0)? > 0);
    begin(&mut native, &live, true)?;
    let ticket = native.get_ticket();
    play(&mut native, &live, "tick")?;
    assert!(native.get_blocked());
    assert_eq!(
        (
            native.get_alive(),
            native.get_pending(),
            native.get_bodies()
        ),
        (0, 3, 0)
    );

    play(&mut native, &live, "hold")?;
    play(&mut native, &live, "tick")?;
    assert!(native.get_blocked());
    assert_eq!(
        (
            native.get_alive(),
            native.get_pending(),
            native.get_bodies()
        ),
        (1, 2, 1)
    );
    assert_eq!(native.get_last_kind(), "carrier");
    assert_eq!(native.get_first_x(), -2.0);
    let actor = native.get_first_id();
    let body = probe(&mut native, &live, -2.0, -1.0)?;
    assert!(body > 0);

    play(&mut native, &live, "move-dock")?;
    play(&mut native, &live, "tick")?;
    assert_eq!(native.get_first_id(), actor);
    assert_eq!(native.get_first_x(), -2.0);
    assert_eq!(probe(&mut native, &live, -2.0, -1.0)?, body);

    retire(&mut native, &live, ticket, &actor, true)?;
    assert_eq!(probe(&mut native, &live, -2.0, -1.0)?, 0);
    play(&mut native, &live, "tick")?;
    assert_eq!(
        (
            native.get_alive(),
            native.get_pending(),
            native.get_bodies()
        ),
        (2, 0, 2)
    );
    assert_eq!(native.get_first_x(), 0.0);
    assert_eq!(native.get_last_kind(), "scout");
    assert!(!native.get_blocked());
    assert!(probe(&mut native, &live, 0.0, -1.0)? > 0);
    assert!(probe(&mut native, &live, 2.0, 1.0)? > 0);

    assert!(native.invoke_cancel());
    assert_eq!(live.invoke("cancel", &[])?, Some(true.into()));
    check(&native, &live)?;
    assert_eq!((native.get_alive(), native.get_bodies()), (0, 0));
    assert_eq!(probe(&mut native, &live, 0.0, -1.0)?, 0);
    assert_eq!(probe(&mut native, &live, 2.0, 1.0)?, 0);
    begin(&mut native, &live, true)?;
    play(&mut native, &live, "tick")?;
    let current = native.get_first_id();
    assert!(native.get_ticket() > ticket);
    retire(&mut native, &live, ticket, &current, false)
}

#[test]
fn a_missing_marker_rejects_the_entire_schedule_without_spawning() -> TestResult {
    let (mut native, live) = pair()?;
    native.set_invalid_plan(true);
    live.set("invalid-plan", true.into())?;
    begin(&mut native, &live, false)?;
    assert_eq!(
        (native.get_ticket(), native.get_alive(), native.get_bodies()),
        (0, 0, 0)
    );
    play(&mut native, &live, "tick")?;
    assert_eq!(native.get_produced(), 0);
    native.set_invalid_plan(false);
    live.set("invalid-plan", false.into())?;
    begin(&mut native, &live, true)?;
    play(&mut native, &live, "tick")?;
    assert_eq!((native.get_alive(), native.get_pending()), (1, 2));
    Ok(())
}
