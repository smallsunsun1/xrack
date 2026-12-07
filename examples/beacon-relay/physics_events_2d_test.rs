use physics_events_2d_ui::PhysicsEvents2DProbe;
use std::{cell::Cell, rc::Rc};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const INPUT: &str = "examples/beacon-relay/physics-events-2d.xr";
const SOURCE: &str = include_str!("physics-events-2d.xr");

fn setup() -> Result<(PhysicsEvents2DProbe, Instance), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(SOURCE, INPUT, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("PhysicsEvents2DProbe")?;
    let mut aot = PhysicsEvents2DProbe::new();
    assert!(aot.invoke_setup());
    assert_eq!(interpreted.invoke("setup", &[])?, Some(Value::Bool(true)));
    Ok((aot, interpreted))
}

fn parity(aot: &PhysicsEvents2DProbe, interpreted: &Instance) -> TestResult {
    for (name, value) in [
        ("ticks", aot.get_ticks().into()),
        ("circle-enters", aot.get_circle_enters().into()),
        ("circle-exits", aot.get_circle_exits().into()),
        ("box-enters", aot.get_box_enters().into()),
        ("box-exits", aot.get_box_exits().into()),
        ("ignored-enters", aot.get_ignored_enters().into()),
        ("contact-enters", aot.get_contact_enters().into()),
        ("contact-exits", aot.get_contact_exits().into()),
        ("circle-overlap", aot.get_circle_overlap().into()),
        ("touching", aot.get_touching().into()),
        ("mover-position", aot.get_mover_position().into()),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn step(aot: &mut PhysicsEvents2DProbe, interpreted: &Instance) -> TestResult {
    assert!(aot.invoke_advance());
    assert_eq!(interpreted.invoke("advance", &[])?, Some(Value::Bool(true)));
    parity(aot, interpreted)
}

#[test]
fn stationary_sensors_report_crossings_and_resting_contacts_report_once() -> TestResult {
    let (mut aot, interpreted) = setup()?;
    let mut overlapped = false;
    for _ in 0..90 {
        step(&mut aot, &interpreted)?;
        overlapped |= aot.get_circle_overlap();
    }
    assert!(overlapped);
    assert_eq!((aot.get_circle_enters(), aot.get_circle_exits()), (1, 1));
    assert_eq!((aot.get_box_enters(), aot.get_box_exits()), (1, 1));
    assert_eq!(aot.get_ignored_enters(), 0);
    assert_eq!(aot.get_touching(), 1);
    assert_eq!((aot.get_contact_enters(), aot.get_contact_exits()), (1, 0));
    assert!((102.0..106.0).contains(&aot.get_mover_position().x.0));

    assert!(aot.invoke_remove_wall());
    assert_eq!(
        interpreted.invoke("remove-wall", &[])?,
        Some(Value::Bool(true))
    );
    parity(&aot, &interpreted)?;
    assert_eq!(aot.get_touching(), 0);
    assert_eq!(aot.get_contact_exits(), 0);
    for _ in 0..3 {
        step(&mut aot, &interpreted)?;
    }
    assert_eq!(aot.get_contact_exits(), 1);
    Ok(())
}

#[test]
fn removing_an_occupant_reports_one_exit() -> TestResult {
    let (mut aot, interpreted) = setup()?;
    for _ in 0..16 {
        step(&mut aot, &interpreted)?;
    }
    assert!(aot.get_circle_overlap());
    assert_eq!(aot.get_circle_enters(), 1);
    assert!(aot.invoke_remove_mover());
    assert_eq!(
        interpreted.invoke("remove-mover", &[])?,
        Some(Value::Bool(true))
    );
    parity(&aot, &interpreted)?;
    assert!(!aot.get_circle_overlap());
    assert_eq!(aot.get_circle_exits(), 0);
    for _ in 0..3 {
        step(&mut aot, &interpreted)?;
    }
    assert_eq!(aot.get_circle_exits(), 1);
    Ok(())
}

#[test]
fn recursive_stepping_is_rejected_in_dsl_and_during_a_host_callback() -> TestResult {
    let recursive = SOURCE.replace("root.step-observed();", "world.step();");
    let diagnostic = xrack_compiler::prepare_preview(&recursive, INPUT, Default::default())
        .err()
        .ok_or("the compiler accepted a recursive physics step")?;
    assert!(
        diagnostic
            .to_string()
            .contains("cyclic property binding or callback call"),
        "{diagnostic}"
    );

    let (mut aot, interpreted) = setup()?;
    let rejected = Rc::new(Cell::new(false));
    let result = rejected.clone();
    let observer = interpreted.clone();
    interpreted.on(
        "step-observed",
        Rc::new(move |_| {
            let nested = observer
                .invoke("advance", &[])
                .map_err(|err| err.to_string())?;
            result.set(nested == Some(Value::Bool(false)));
            Ok(None)
        }),
    )?;
    let step_result = step(&mut aot, &interpreted);
    interpreted.on("step-observed", Rc::new(|_| Ok(None)))?;
    step_result?;
    assert!(rejected.get());
    assert_eq!(aot.get_ticks(), 1);
    Ok(())
}
