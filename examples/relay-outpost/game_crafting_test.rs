use crafting_probe_ui::CraftingProbe;
use workshop_relay_ui::WorkshopRelay;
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

fn request(
    aot: &mut CraftingProbe,
    live: &Instance,
    recipe: &str,
    batches: i64,
    apply: bool,
    status: &str,
) -> TestResult {
    aot.invoke_request(recipe.into(), batches, apply);
    live.invoke(
        "request",
        &[recipe.to_owned().into(), batches.into(), apply.into()],
    )?;
    assert_eq!(aot.get_status(), status, "{recipe}, {batches}");
    compare(
        live,
        &[
            ("status", aot.get_status().into()),
            ("ore", aot.get_ore().into()),
            ("wire", aot.get_wire().into()),
            ("tools", aot.get_tools().into()),
            ("cores", aot.get_cores().into()),
            ("slots", aot.get_slots().into()),
            ("changes", aot.get_changes().into()),
            ("receipts", aot.get_receipts().into()),
            ("first-cost", aot.get_first_cost().into()),
            ("tool-count", aot.get_tool_count().into()),
            ("product-count", aot.get_product_count().into()),
        ],
    )
}

#[test]
fn quotes_are_observational_and_batch_crafting_rechecks_the_tool() -> TestResult {
    let live = interpret(
        "CraftingProbe",
        "crafting-probe.xr",
        include_str!("crafting-probe.xr"),
    )?;
    let mut aot = CraftingProbe::new();
    aot.invoke_restock();
    live.invoke("restock", &[])?;

    request(&mut aot, &live, "replace-tool", 1, true, "missing")?;
    assert_eq!(aot.get_tools(), 1);
    assert_eq!(aot.get_changes(), 0);
    request(&mut aot, &live, "core", 2, false, "ready")?;
    assert_eq!(
        (
            aot.get_first_cost(),
            aot.get_tool_count(),
            aot.get_product_count()
        ),
        (4, 1, 2)
    );
    assert_eq!(
        (
            aot.get_ore(),
            aot.get_wire(),
            aot.get_tools(),
            aot.get_cores(),
            aot.get_slots()
        ),
        (4, 2, 1, 0, 3)
    );
    assert_eq!((aot.get_changes(), aot.get_receipts()), (0, 0));

    aot.invoke_remove_tool();
    live.invoke("remove-tool", &[])?;
    request(&mut aot, &live, "core", 2, true, "missing")?;
    assert_eq!((aot.get_ore(), aot.get_wire(), aot.get_cores()), (4, 2, 0));
    assert_eq!((aot.get_changes(), aot.get_receipts()), (1, 0));

    aot.invoke_restock();
    live.invoke("restock", &[])?;
    request(&mut aot, &live, "core", i64::MAX, true, "invalid")?;
    request(&mut aot, &live, "absent", 1, true, "unknown")?;
    aot.set_duplicate(true);
    live.set("duplicate", true.into())?;
    request(&mut aot, &live, "core", 2, true, "invalid")?;
    assert_eq!((aot.get_changes(), aot.get_receipts()), (0, 0));

    aot.set_duplicate(false);
    live.set("duplicate", false.into())?;
    request(&mut aot, &live, "core", 2, true, "crafted")?;
    assert_eq!(
        (
            aot.get_ore(),
            aot.get_wire(),
            aot.get_tools(),
            aot.get_cores(),
            aot.get_slots()
        ),
        (0, 0, 1, 2, 3)
    );
    assert_eq!((aot.get_changes(), aot.get_receipts()), (1, 1));
    Ok(())
}

fn check_workshop(live: &Instance, aot: &WorkshopRelay) -> TestResult {
    compare(
        live,
        &[
            ("ready", aot.get_ready().into()),
            ("unlocked", aot.get_unlocked().into()),
            ("ore", aot.get_ore().into()),
            ("wire", aot.get_wire().into()),
            ("tools", aot.get_tools().into()),
            ("cores", aot.get_cores().into()),
            ("slots", aot.get_slots().into()),
            ("crafted", aot.get_crafted().into()),
            ("inventory-edits", aot.get_inventory_edits().into()),
            ("state", aot.get_state().into()),
        ],
    )
}

#[test]
fn the_workshop_handles_locked_recipes_and_capacity_before_committing() -> TestResult {
    let live = interpret(
        "WorkshopRelay",
        "workshop-relay.xr",
        include_str!("workshop-relay.xr"),
    )?;
    let mut aot = WorkshopRelay::new();
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(aot.get_ready());
    aot.invoke_inspect(true);
    live.invoke("inspect", &[true.into()])?;
    assert_eq!(aot.get_state(), "Blueprint locked");
    check_workshop(&live, &aot)?;

    aot.invoke_unlock();
    live.invoke("unlock", &[])?;
    aot.invoke_inspect(true);
    live.invoke("inspect", &[true.into()])?;
    assert_eq!(aot.get_state(), "Inventory full");
    assert_eq!((aot.get_ore(), aot.get_wire(), aot.get_tools()), (3, 3, 1));
    assert_eq!((aot.get_inventory_edits(), aot.get_crafted()), (0, 0));
    check_workshop(&live, &aot)?;

    aot.invoke_trim_ore();
    live.invoke("trim-ore", &[])?;
    aot.invoke_inspect(false);
    live.invoke("inspect", &[false.into()])?;
    assert_eq!(aot.get_state(), "Ready to craft");
    assert_eq!(aot.get_inventory_edits(), 1);

    aot.invoke_inspect(true);
    live.invoke("inspect", &[true.into()])?;
    assert_eq!(aot.get_state(), "Core assembled");
    assert_eq!(
        (
            aot.get_ore(),
            aot.get_wire(),
            aot.get_tools(),
            aot.get_cores()
        ),
        (0, 1, 1, 1)
    );
    assert_eq!((aot.get_inventory_edits(), aot.get_crafted()), (2, 1));
    check_workshop(&live, &aot)
}
