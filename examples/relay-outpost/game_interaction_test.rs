use airlock_relay_ui::AirlockRelay;
use interaction_probe_ui::InteractionProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpret(
    text: &str,
    file: &str,
    component: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let file = format!("examples/relay-outpost/{file}");
    let prepared = xrack_compiler::prepare_preview(text, &file, Default::default())?;
    Ok(Program::from_module(&prepared.module)?.create(component)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn airlock_properties(aot: &AirlockRelay, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("spatial", aot.get_spatial().into()),
            ("station", aot.get_station().into()),
            ("facing-right", aot.get_facing_right().into()),
            ("shutters-closed", aot.get_shutters_closed().into()),
            ("cells", aot.get_cells().into()),
            ("cell-recovered", aot.get_cell_recovered().into()),
            ("door-open", aot.get_door_open().into()),
            ("selected", aot.get_selected().into()),
            ("holding", aot.get_holding().into()),
            ("progress", aot.get_progress().into()),
        ],
    )
}

#[test]
fn the_airlock_checks_sight_and_cancels_a_stale_hold_before_using_the_cell() -> TestResult {
    for spatial in [false, true] {
        let mut aot = AirlockRelay::new();
        let live = interpret(
            include_str!("airlock-relay.xr"),
            "airlock-relay.xr",
            "AirlockRelay",
        )?;

        if spatial {
            aot.invoke_switch_view();
            live.invoke("switch-view", &[])?;
        } else {
            aot.invoke_move_station(0);
            live.invoke("move-station", &[0_i64.into()])?;
        }
        assert_eq!(aot.get_selected(), "cell");
        airlock_properties(&aot, &live)?;

        aot.invoke_toggle_shutters();
        live.invoke("toggle-shutters", &[])?;
        assert!(aot.get_selected().is_empty());
        assert!(!aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(false.into()));
        aot.invoke_move_station(1);
        live.invoke("move-station", &[1_i64.into()])?;
        assert_eq!(aot.get_station(), 0);
        assert_eq!(aot.get_cells(), 0);
        airlock_properties(&aot, &live)?;

        aot.invoke_toggle_shutters();
        live.invoke("toggle-shutters", &[])?;
        assert_eq!(aot.get_selected(), "cell");
        assert!(!aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(false.into()));
        aot.invoke_release_use();
        live.invoke("release-use", &[])?;
        assert!(aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(true.into()));
        assert!(aot.get_cell_recovered());
        assert_eq!(aot.get_cells(), 1);
        assert!(!aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(false.into()));
        aot.invoke_release_use();
        live.invoke("release-use", &[])?;
        airlock_properties(&aot, &live)?;

        aot.invoke_move_station(3);
        live.invoke("move-station", &[3_i64.into()])?;
        assert_eq!(aot.get_selected(), "airlock");
        aot.invoke_turn();
        live.invoke("turn", &[])?;
        assert!(aot.get_selected().is_empty());
        aot.invoke_turn();
        live.invoke("turn", &[])?;
        assert_eq!(aot.get_selected(), "airlock");

        assert!(aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(true.into()));
        assert!(!aot.invoke_advance_use(0.3));
        assert_eq!(
            live.invoke("advance-use", &[0.3_f64.into()])?,
            Some(false.into())
        );
        assert_eq!(aot.get_progress(), 0.5);
        airlock_properties(&aot, &live)?;

        aot.invoke_toggle_shutters();
        live.invoke("toggle-shutters", &[])?;
        assert!(!aot.get_holding());
        assert!(aot.get_selected().is_empty());
        assert_eq!(aot.get_progress(), 0.0);
        aot.invoke_toggle_shutters();
        live.invoke("toggle-shutters", &[])?;
        assert_eq!(aot.get_selected(), "airlock");
        assert!(!aot.invoke_advance_use(1.0));
        assert_eq!(
            live.invoke("advance-use", &[1.0_f64.into()])?,
            Some(false.into())
        );
        assert!(!aot.get_door_open());
        aot.invoke_release_use();
        live.invoke("release-use", &[])?;

        assert!(aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(true.into()));
        aot.invoke_move_station(-2);
        live.invoke("move-station", &[(-2_i64).into()])?;
        assert!(!aot.get_holding());
        assert!(aot.get_selected().is_empty());
        aot.invoke_move_station(2);
        live.invoke("move-station", &[2_i64.into()])?;
        aot.invoke_release_use();
        live.invoke("release-use", &[])?;
        airlock_properties(&aot, &live)?;

        assert!(aot.invoke_press_use());
        assert_eq!(live.invoke("press-use", &[])?, Some(true.into()));
        assert!(aot.invoke_advance_use(0.6));
        assert_eq!(
            live.invoke("advance-use", &[0.6_f64.into()])?,
            Some(true.into())
        );
        airlock_properties(&aot, &live)?;
        assert!(aot.get_door_open());
        assert_eq!(aot.get_cells(), 0);
        assert!(aot.get_selected().is_empty());
    }
    Ok(())
}

#[test]
fn a_hold_retains_its_identity_and_ranking_prefers_priority_then_distance() -> TestResult {
    let mut aot = InteractionProbe::new();
    let live = interpret(
        include_str!("interaction-probe.xr"),
        "interaction-probe.xr",
        "InteractionProbe",
    )?;
    for reverse in [false, true] {
        aot.set_reverse(reverse);
        live.set("reverse", reverse.into())?;
        aot.invoke_refresh();
        live.invoke("refresh", &[])?;
        assert_eq!(aot.get_selected(), "alpha");
        compare(&live, &[("selected", Value::String("alpha".into()))])?;
    }

    assert!(aot.invoke_press());
    assert_eq!(live.invoke("press", &[])?, Some(true.into()));
    assert!(!aot.invoke_advance(0.25));
    live.invoke("advance", &[0.25_f64.into()])?;
    aot.set_urgent(true);
    live.set("urgent", true.into())?;
    aot.invoke_refresh();
    live.invoke("refresh", &[])?;
    assert_eq!(aot.get_selected(), "alpha");
    assert!(aot.get_holding());
    compare(
        &live,
        &[
            ("selected", Value::String("alpha".into())),
            ("progress", 0.25_f64.into()),
        ],
    )?;

    aot.set_obscured(true);
    live.set("obscured", true.into())?;
    assert!(!aot.invoke_advance(1.0));
    assert_eq!(
        live.invoke("advance", &[1.0_f64.into()])?,
        Some(false.into())
    );
    assert!(!aot.get_holding());
    assert_eq!(aot.get_selected(), "alarm");
    assert!(!aot.invoke_press());
    assert_eq!(live.invoke("press", &[])?, Some(false.into()));
    aot.invoke_release();
    live.invoke("release", &[])?;
    assert!(aot.invoke_press());
    assert_eq!(live.invoke("press", &[])?, Some(true.into()));
    assert!(!aot.invoke_press());
    assert_eq!(live.invoke("press", &[])?, Some(false.into()));
    assert_eq!(aot.get_dispatched(), "alarm;");

    aot.set_urgent(false);
    live.set("urgent", false.into())?;
    aot.set_obscured(false);
    live.set("obscured", false.into())?;
    aot.set_nearer(true);
    live.set("nearer", true.into())?;
    aot.invoke_refresh();
    live.invoke("refresh", &[])?;
    assert_eq!(aot.get_selected(), "beta");

    aot.set_spatial(true);
    live.set("spatial", true.into())?;
    aot.invoke_refresh();
    live.invoke("refresh", &[])?;
    assert!(aot.get_selected().is_empty());
    compare(
        &live,
        &[
            ("selected", Value::String(String::new())),
            ("progress", 0.0_f64.into()),
            ("dispatched", Value::String("alarm;".into())),
        ],
    )
}
