use ability_probe_ui::AbilityProbe;
use prism_transfer_ui::PrismTransfer;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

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

fn check_probe(live: &Instance, aot: &AbilityProbe) -> TestResult {
    compare(
        live,
        &[
            ("energy", aot.get_energy().into()),
            ("available", aot.get_available().into()),
            ("charges", aot.get_charges().into()),
            ("recharge", aot.get_recharge().into()),
            ("remaining", aot.get_remaining().into()),
            ("ticket", aot.get_ticket().into()),
            ("lockout", aot.get_lockout().into()),
            ("result", aot.get_result().into()),
            ("trace", aot.get_trace().into()),
            ("energy-in-event", aot.get_energy_in_event().into()),
        ],
    )
}

fn request(
    live: &Instance,
    aot: &mut AbilityProbe,
    id: &str,
    mode: i64,
    expected: &str,
) -> TestResult {
    aot.invoke_request(id.into(), mode);
    live.invoke("request", &[id.to_owned().into(), mode.into()])?;
    assert_eq!(aot.get_result(), expected, "{id}");
    check_probe(live, aot)
}

fn tick(live: &Instance, aot: &mut AbilityProbe) -> TestResult {
    aot.invoke_tick();
    live.invoke("tick", &[])?;
    check_probe(live, aot)
}

fn interrupt(live: &Instance, aot: &mut AbilityProbe, ticket: i64, expected: bool) -> TestResult {
    assert_eq!(aot.invoke_interrupt(ticket), expected);
    assert_eq!(
        live.invoke("interrupt", &[ticket.into()])?,
        Some(expected.into())
    );
    check_probe(live, aot)
}

#[test]
fn casts_reserve_energy_and_only_release_after_target_validation() -> TestResult {
    let live = interpret(
        "AbilityProbe",
        "ability-probe.xr",
        include_str!("ability-probe.xr"),
    )?;
    let mut aot = AbilityProbe::new();

    request(&live, &mut aot, "pulse", 0, "unconfigured")?;
    assert!(aot.invoke_configure());
    assert_eq!(live.invoke("configure", &[])?, Some(true.into()));
    request(&live, &mut aot, "unknown", 0, "unknown")?;
    request(&live, &mut aot, "pulse", 3, "invalid-target")?;
    request(&live, &mut aot, "pulse", 2, "started 1")?;
    assert_eq!((aot.get_energy(), aot.get_available()), (7, 4));
    request(&live, &mut aot, "scan", 0, "busy")?;
    interrupt(&live, &mut aot, 0, false)?;
    tick(&live, &mut aot)?;

    aot.set_sight(false);
    live.set("sight", false.into())?;
    tick(&live, &mut aot)?;
    assert_eq!(aot.get_ticket(), 0);
    assert_eq!(
        (aot.get_energy(), aot.get_available(), aot.get_charges()),
        (7, 7, 2)
    );
    assert_eq!(aot.get_trace(), "start:1/3D -2,lost:1/3D -2,");
    request(&live, &mut aot, "pulse", 2, "invalid-target")?;

    aot.set_sight(true);
    live.set("sight", true.into())?;
    request(&live, &mut aot, "pulse", 1, "started 2")?;
    interrupt(&live, &mut aot, 1, false)?;
    interrupt(&live, &mut aot, 2, true)?;
    assert!(
        aot.get_trace()
            .ends_with("start:2/2D 12,interrupt:2/2D 12,")
    );
    assert_eq!(
        (aot.get_energy(), aot.get_available(), aot.get_charges()),
        (7, 7, 2)
    );

    request(&live, &mut aot, "pulse", 2, "started 3")?;
    tick(&live, &mut aot)?;
    assert_eq!(aot.get_remaining(), 1);
    assert!(!aot.invoke_configure());
    assert_eq!(live.invoke("configure", &[])?, Some(false.into()));
    tick(&live, &mut aot)?;
    assert!(aot.get_trace().ends_with("release:3/3D -2,"));
    assert_eq!(aot.get_energy_in_event(), 4);
    assert_eq!(
        (aot.get_energy(), aot.get_charges(), aot.get_recharge()),
        (4, 1, 5)
    );

    request(&live, &mut aot, "scan", 0, "locked")?;
    tick(&live, &mut aot)?;
    request(&live, &mut aot, "pulse", 1, "started 4")?;
    tick(&live, &mut aot)?;
    tick(&live, &mut aot)?;
    assert_eq!(
        (aot.get_energy(), aot.get_charges(), aot.get_recharge()),
        (1, 0, 2)
    );
    tick(&live, &mut aot)?;
    request(&live, &mut aot, "pulse", 1, "no-charge")?;
    tick(&live, &mut aot)?;
    assert_eq!((aot.get_charges(), aot.get_recharge()), (1, 5));
    request(&live, &mut aot, "pulse", 1, "no-energy")?;

    assert_eq!(aot.invoke_refill(i64::MAX), 6);
    assert_eq!(
        live.invoke("refill", &[i64::MAX.into()])?,
        Some(6_i64.into())
    );
    request(&live, &mut aot, "scan", 0, "released 5")?;
    assert_eq!(aot.get_energy(), 5);
    aot.set_malformed(true);
    live.set("malformed", true.into())?;
    assert!(!aot.invoke_configure());
    assert_eq!(live.invoke("configure", &[])?, Some(false.into()));
    assert_eq!(
        (aot.get_energy(), aot.get_charges(), aot.get_recharge()),
        (5, 1, 5)
    );
    check_probe(&live, &aot)
}

#[test]
fn prism_transfers_compose_abilities_with_a_timed_effect_in_both_views() -> TestResult {
    let live = interpret(
        "PrismTransfer",
        "prism-transfer.xr",
        include_str!("prism-transfer.xr"),
    )?;
    let mut aot = PrismTransfer::new();
    let run = |aot: &mut PrismTransfer, action: fn(&mut PrismTransfer), name: &str| -> TestResult {
        action(aot);
        live.invoke(name, &[])?;
        compare(
            &live,
            &[
                ("delivered", aot.get_delivered().into()),
                ("energy", aot.get_energy().into()),
                ("available", aot.get_available().into()),
                ("charges", aot.get_charges().into()),
                ("recharge", aot.get_recharge().into()),
                ("ticket", aot.get_ticket().into()),
                ("windup", aot.get_windup().into()),
                ("notice", aot.get_notice().into()),
                ("last-target", aot.get_last_target().into()),
            ],
        )
    };
    run(&mut aot, PrismTransfer::invoke_reset, "reset")?;
    run(&mut aot, PrismTransfer::invoke_link_flat, "link-flat")?;
    run(
        &mut aot,
        PrismTransfer::invoke_toggle_shield,
        "toggle-shield",
    )?;
    for _ in 0..3 {
        run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    }
    assert_eq!(aot.get_notice(), "Shield broke the link");
    assert_eq!(
        (aot.get_delivered(), aot.get_energy(), aot.get_charges()),
        (0, 7, 2)
    );

    run(
        &mut aot,
        PrismTransfer::invoke_toggle_shield,
        "toggle-shield",
    )?;
    run(&mut aot, PrismTransfer::invoke_prime, "prime")?;
    run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    run(&mut aot, PrismTransfer::invoke_link_depth, "link-depth")?;
    for _ in 0..3 {
        run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    }
    assert_eq!(aot.get_last_target(), "3D target");
    assert_eq!(
        (aot.get_delivered(), aot.get_energy(), aot.get_charges()),
        (2, 3, 1)
    );

    run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    run(&mut aot, PrismTransfer::invoke_link_flat, "link-flat")?;
    for _ in 0..3 {
        run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    }
    assert_eq!(aot.get_last_target(), "2D target");
    assert_eq!((aot.get_delivered(), aot.get_charges()), (3, 0));

    for _ in 0..6 {
        run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    }
    run(&mut aot, PrismTransfer::invoke_link_depth, "link-depth")?;
    for _ in 0..3 {
        run(&mut aot, PrismTransfer::invoke_advance, "advance")?;
    }
    assert_eq!(aot.get_notice(), "Prism charged");
    assert_eq!(aot.get_delivered(), 4);
    Ok(())
}
