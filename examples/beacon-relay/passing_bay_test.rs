use passing_bay_ui::PassingBay;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn observe(aot: &PassingBay, live: &Instance) -> TestResult {
    for (name, value) in [
        ("status", aot.get_status().into()),
        ("azure-cell", aot.get_azure_cell().into()),
        ("amber-cell", aot.get_amber_cell().into()),
        ("tick", aot.get_tick().into()),
        ("waits", aot.get_waits().into()),
        ("delivered", aot.get_delivered().into()),
        ("returned", aot.get_returned().into()),
        ("moving", aot.get_moving().into()),
        ("motion-progress", aot.get_motion_progress().into()),
        ("reroute-pending", aot.get_reroute_pending().into()),
        ("bay-reserved", aot.get_bay_reserved().into()),
        ("azure-position", aot.get_azure_position().into()),
        ("amber-position", aot.get_amber_position().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn components() -> Result<(PassingBay, Instance), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/passing-bay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("passing-bay.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("PassingBay")?;
    let mut aot = PassingBay::new();
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    observe(&aot, &live)?;
    Ok((aot, live))
}

fn frame(aot: &mut PassingBay, live: &Instance, accepted: bool) -> TestResult {
    assert_eq!(aot.invoke_frame(), accepted);
    assert_eq!(live.invoke("frame", &[])?, Some(accepted.into()));
    observe(aot, live)
}

#[test]
fn replanning_then_passing_preserves_both_couriers_in_aot_and_interpreter() -> TestResult {
    let (mut aot, live) = components()?;
    assert_eq!(aot.get_status(), "Route ready");

    assert!(aot.invoke_toggle_bay());
    assert_eq!(live.invoke("toggle-bay", &[])?, Some(true.into()));
    assert_eq!(aot.get_status(), "No route in the horizon");
    assert!(!aot.invoke_advance());
    assert_eq!(live.invoke("advance", &[])?, Some(false.into()));
    observe(&aot, &live)?;

    aot.set_search_budget(1);
    live.set("search-budget", HostValue::Int(1))?;
    assert!(aot.invoke_toggle_bay());
    assert_eq!(live.invoke("toggle-bay", &[])?, Some(true.into()));
    assert_eq!(aot.get_status(), "Search limit reached");
    observe(&aot, &live)?;
    assert_eq!((aot.get_azure_cell(), aot.get_amber_cell()), (8, 12));

    aot.set_search_budget(200_000);
    live.set("search-budget", HostValue::Int(200_000))?;
    assert!(aot.invoke_replan());
    assert_eq!(live.invoke("replan", &[])?, Some(true.into()));
    let mut in_bay = false;
    for _ in 0..9 {
        if aot.get_delivered() {
            break;
        }
        let earlier = (aot.get_azure_cell(), aot.get_amber_cell());
        assert!(aot.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        observe(&aot, &live)?;
        let next = (aot.get_azure_cell(), aot.get_amber_cell());
        assert_ne!(next.0, next.1);
        assert_ne!(next, (earlier.1, earlier.0));
        if next.0 == 3 || next.1 == 3 {
            in_bay = true;
            assert!(!aot.invoke_toggle_bay());
            assert_eq!(live.invoke("toggle-bay", &[])?, Some(false.into()));
            observe(&aot, &live)?;
        }
    }
    assert!(in_bay && aot.get_delivered());
    assert!(aot.get_waits() > 0);
    Ok(())
}

#[test]
fn movement_interpolates_and_applies_the_latest_goal_after_the_reserved_slot() -> TestResult {
    let (mut aot, live) = components()?;
    let initial = (aot.get_azure_position(), aot.get_amber_position());
    for _ in 0..3 {
        frame(&mut aot, &live, true)?;
    }
    assert_eq!(aot.get_tick(), 0);
    assert!(aot.get_moving());
    assert_eq!(aot.get_motion_progress(), 0.25);
    assert_eq!((aot.get_azure_cell(), aot.get_amber_cell()), (8, 12));
    let midway = (aot.get_azure_position(), aot.get_amber_position());
    assert_ne!(midway, initial);

    for _ in 0..3 {
        assert!(aot.invoke_reverse());
        assert_eq!(live.invoke("reverse", &[])?, Some(true.into()));
        assert!(aot.get_reroute_pending());
        assert_eq!((aot.get_azure_position(), aot.get_amber_position()), midway);
        observe(&aot, &live)?;
    }
    for _ in 0..9 {
        frame(&mut aot, &live, true)?;
    }
    assert_eq!(aot.get_tick(), 1);
    assert!(!aot.get_moving());
    assert!(aot.get_reroute_pending());
    assert_ne!((aot.get_azure_cell(), aot.get_amber_cell()), (8, 12));

    assert!(aot.invoke_advance());
    assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
    observe(&aot, &live)?;
    assert!(aot.get_returned());
    assert_eq!((aot.get_azure_cell(), aot.get_amber_cell()), (8, 12));
    assert_eq!(
        (aot.get_azure_position(), aot.get_amber_position()),
        initial
    );
    assert_eq!(aot.get_tick(), 2);
    frame(&mut aot, &live, false)?;
    Ok(())
}

#[test]
fn a_map_edit_waits_for_the_active_slot_and_protects_the_next_cell() -> TestResult {
    let (mut aot, live) = components()?;
    frame(&mut aot, &live, true)?;
    assert!(aot.invoke_toggle_bay());
    assert_eq!(live.invoke("toggle-bay", &[])?, Some(true.into()));
    assert!(aot.get_reroute_pending());
    assert!(aot.invoke_advance());
    assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
    observe(&aot, &live)?;
    let committed = (aot.get_azure_cell(), aot.get_amber_cell());
    frame(&mut aot, &live, false)?;
    assert_eq!(aot.get_status(), "No route in the horizon");
    assert_eq!((aot.get_azure_cell(), aot.get_amber_cell()), committed);

    assert!(aot.invoke_toggle_bay());
    assert_eq!(live.invoke("toggle-bay", &[])?, Some(true.into()));
    let mut reserved_before_entry = false;
    for _ in 0..108 {
        if aot.get_delivered() {
            break;
        }
        frame(&mut aot, &live, true)?;
        if aot.get_bay_reserved() && aot.get_azure_cell() != 3 && aot.get_amber_cell() != 3 {
            reserved_before_entry = true;
            assert!(!aot.invoke_toggle_bay());
            assert_eq!(live.invoke("toggle-bay", &[])?, Some(false.into()));
        }
    }
    assert!(aot.get_delivered());
    assert!(reserved_before_entry);
    Ok(())
}
