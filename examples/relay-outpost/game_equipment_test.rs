use equipment_probe_ui::EquipmentProbe;
use loadout_relay_ui::LoadoutRelay;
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

fn probe_check(aot: &EquipmentProbe, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("status", aot.get_status().into()),
            ("left", aot.get_left().into()),
            ("right", aot.get_right().into()),
            ("red", aot.get_red().into()),
            ("blue", aot.get_blue().into()),
            ("slots", aot.get_slots().into()),
            ("gear-count", aot.get_gear_count().into()),
            ("power", aot.get_power().into()),
            ("boosted", aot.get_boosted().into()),
            ("bag-events", aot.get_bag_events().into()),
            ("gear-events", aot.get_gear_events().into()),
            ("observed-left", aot.get_observed_left().into()),
            ("observed-stock", aot.get_observed_stock().into()),
        ],
    )
}

fn equip(
    aot: &mut EquipmentProbe,
    live: &Instance,
    slot: &str,
    item: &str,
    expected: &str,
) -> TestResult {
    aot.invoke_equip(slot.into(), item.into());
    live.invoke("equip", &[slot.to_owned().into(), item.to_owned().into()])?;
    assert_eq!(aot.get_status(), expected);
    probe_check(aot, live)
}

#[test]
fn blocked_operations_preserve_both_models_and_a_slot_swap_uses_no_extra_stock() -> TestResult {
    let live = interpret(
        "EquipmentProbe",
        "equipment-probe.xr",
        include_str!("equipment-probe.xr"),
    )?;
    let mut aot = EquipmentProbe::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    equip(&mut aot, &live, "none", "red", "slot")?;
    equip(&mut aot, &live, "left", "absent", "item")?;
    equip(&mut aot, &live, "left", "plate", "incompatible")?;
    equip(&mut aot, &live, "left", "red", "applied")?;
    equip(&mut aot, &live, "right", "blue", "applied")?;
    assert_eq!(aot.get_power(), 19.5);
    aot.invoke_surge();
    live.invoke("surge", &[])?;
    assert_eq!(aot.get_boosted(), 45.0);
    probe_check(&aot, &live)?;
    equip(&mut aot, &live, "left", "red", "unchanged")?;
    assert_eq!((aot.get_gear_events(), aot.get_bag_events()), (2, 2));
    aot.invoke_fill();
    live.invoke("fill", &[])?;
    assert_eq!(aot.get_slots(), 2);

    aot.set_red_add(4.0);
    live.set("red-add", 4.0_f64.into())?;
    assert_eq!(aot.get_power(), 19.5);
    aot.set_blue_locked(true);
    live.set("blue-locked", true.into())?;
    aot.invoke_swap();
    live.invoke("swap", &[])?;
    assert_eq!(aot.get_status(), "locked");
    assert_eq!((aot.get_gear_events(), aot.get_bag_events()), (2, 3));
    probe_check(&aot, &live)?;

    aot.set_blue_locked(false);
    live.set("blue-locked", false.into())?;
    aot.invoke_swap();
    live.invoke("swap", &[])?;
    assert_eq!(aot.get_status(), "applied");
    assert_eq!(
        (aot.get_left().as_str(), aot.get_right().as_str()),
        ("blue", "red")
    );
    assert_eq!(aot.get_power(), 22.5);
    assert_eq!((aot.get_gear_events(), aot.get_bag_events()), (3, 3));
    assert_eq!(aot.get_observed_left(), "blue");
    assert_eq!(aot.get_observed_stock(), 0);

    equip(&mut aot, &live, "left", "red", "missing")?;
    aot.invoke_duplicate();
    live.invoke("duplicate", &[])?;
    assert_eq!(aot.get_status(), "invalid");
    aot.invoke_clear_loadout();
    live.invoke("clear-loadout", &[])?;
    assert_eq!(aot.get_status(), "full");
    assert_eq!((aot.get_gear_events(), aot.get_bag_events()), (3, 3));
    assert_eq!(aot.get_gear_count(), 2);
    probe_check(&aot, &live)?;

    aot.invoke_empty_pack();
    live.invoke("empty-pack", &[])?;
    aot.invoke_clear_loadout();
    live.invoke("clear-loadout", &[])?;
    assert_eq!(aot.get_status(), "applied");
    assert_eq!(
        (
            aot.get_slots(),
            aot.get_gear_count(),
            aot.get_red(),
            aot.get_blue()
        ),
        (2, 0, 1, 1)
    );
    assert_eq!(aot.get_power(), 10.0);
    assert_eq!(aot.get_observed_stock(), 1);
    probe_check(&aot, &live)
}

#[test]
fn a_full_pack_can_swap_drive_modules_and_change_the_rovers_movement() -> TestResult {
    let live = interpret(
        "LoadoutRelay",
        "loadout-relay.xr",
        include_str!("loadout-relay.xr"),
    )?;
    let mut aot = LoadoutRelay::new();
    let check = |aot: &LoadoutRelay| {
        compare(
            &live,
            &[
                ("drive", aot.get_drive().into()),
                ("guard", aot.get_guard().into()),
                ("speed", aot.get_speed().into()),
                ("shield", aot.get_shield().into()),
                ("distance", aot.get_distance().into()),
                ("slots", aot.get_slots().into()),
                ("boosts", aot.get_boosts().into()),
                ("starters", aot.get_starters().into()),
                ("changes", aot.get_changes().into()),
                ("status", aot.get_status().into()),
            ],
        )
    };

    aot.invoke_start();
    live.invoke("start", &[])?;
    assert!(aot.get_ready());
    assert_eq!(aot.get_speed(), 2.5);
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_distance(), 1.25);
    aot.invoke_fill();
    live.invoke("fill", &[])?;
    aot.invoke_remove_drive();
    live.invoke("remove-drive", &[])?;
    assert_eq!(aot.get_status(), "Pack full");
    assert_eq!((aot.get_slots(), aot.get_changes()), (3, 0));
    check(&aot)?;

    aot.invoke_change_drive("boost".into());
    live.invoke("change-drive", &["boost".to_owned().into()])?;
    assert_eq!(aot.get_drive(), "boost");
    assert_eq!(
        (aot.get_slots(), aot.get_starters(), aot.get_boosts()),
        (3, 1, 0)
    );
    assert_eq!(aot.get_speed(), 4.5);
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_distance(), 3.5);
    aot.invoke_install_plate();
    live.invoke("install-plate", &[])?;
    assert_eq!(aot.get_shield(), 4.0);
    assert_eq!(aot.get_changes(), 2);
    check(&aot)
}
