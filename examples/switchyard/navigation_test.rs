use navigation_query_ui::NavigationQueryProbe;
use switchyard_ui::Switchyard;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check(aot: &Switchyard, interpreted: &Instance) -> TestResult {
    for (name, expected) in [
        ("position", Value::Point3D(aot.get_position())),
        ("anchor", Value::Int(aot.get_anchor())),
        ("next-node", Value::Int(aot.get_next_node())),
        ("returning", Value::Bool(aot.get_returning())),
        ("reachable", Value::Bool(aot.get_reachable())),
        ("arrived", Value::Bool(aot.get_arrived())),
        ("deliveries", Value::Int(aot.get_deliveries())),
        ("route", Value::IntList(aot.model_route().snapshot())),
    ] {
        assert_eq!(interpreted.get(name)?, expected, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn advance(aot: &mut Switchyard, interpreted: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    interpreted.invoke("advance", &[seconds.into()])?;
    check(aot, interpreted)
}

#[test]
fn edited_links_replan_an_active_drone_on_both_backends() -> TestResult {
    const SOURCE: &str = "examples/switchyard/switchyard.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("switchyard.xr"), SOURCE, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("Switchyard")?;
    let mut aot = Switchyard::new();
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    check(&aot, &interpreted)?;
    assert_eq!(aot.model_route().snapshot(), [0, 1, 2, 3]);

    advance(&mut aot, &interpreted, 1.0)?;
    let junction = aot.get_position();
    assert_eq!(aot.get_anchor(), 1);
    advance(&mut aot, &interpreted, 0.2)?;
    let on_direct_link = aot.get_position();
    assert!(on_direct_link.x > junction.x);
    aot.invoke_set_gate(false);
    interpreted.invoke("set-gate", &[false.into()])?;
    check(&aot, &interpreted)?;
    assert_eq!(aot.model_route().snapshot(), [1, 4, 5, 2, 3]);
    assert!(aot.get_returning());
    assert_eq!(aot.get_next_node(), 1);
    advance(&mut aot, &interpreted, 0.1)?;
    assert!(aot.get_position().x < on_direct_link.x);
    assert_eq!(aot.get_position().y, junction.y);
    advance(&mut aot, &interpreted, 1.0)?;
    assert_eq!(aot.get_position(), junction);

    advance(&mut aot, &interpreted, 2.0)?;
    assert_eq!(aot.get_anchor(), 4);
    let upper = aot.get_position();
    assert!(upper.y > 2.0);
    advance(&mut aot, &interpreted, 0.2)?;
    aot.invoke_set_upper(false);
    interpreted.invoke("set-upper", &[false.into()])?;
    check(&aot, &interpreted)?;
    assert!(!aot.get_reachable());
    assert!(aot.get_returning());
    advance(&mut aot, &interpreted, 1.0)?;
    advance(&mut aot, &interpreted, 1.0)?;
    assert_eq!(aot.get_position(), upper);
    assert_eq!(aot.get_next_node(), -1);

    aot.invoke_set_upper(true);
    interpreted.invoke("set-upper", &[true.into()])?;
    check(&aot, &interpreted)?;
    assert_eq!(aot.model_route().snapshot(), [4, 5, 2, 3]);
    for _ in 0..4 {
        advance(&mut aot, &interpreted, 2.0)?;
    }
    assert!(aot.get_arrived());
    assert_eq!(aot.get_deliveries(), 1);
    Ok(())
}

#[test]
fn structural_links_default_to_two_way_and_query_results_are_detached() -> TestResult {
    const SOURCE: &str = "examples/switchyard/navigation-query.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("navigation-query.xr"),
        SOURCE,
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("NavigationQueryProbe")?;
    let mut aot = NavigationQueryProbe::new();
    assert_eq!(aot.model_reverse_path().snapshot(), [1, 0]);
    assert_eq!(interpreted.get("reverse-path")?, Value::IntList(vec![1, 0]));
    aot.invoke_edit_result();
    interpreted.invoke("edit-result", &[])?;
    assert_eq!(aot.get_independent_first(), 0);
    assert_eq!(interpreted.get("independent-first")?, Value::Int(0));
    aot.invoke_disconnect();
    interpreted.invoke("disconnect", &[])?;
    assert!(aot.model_reverse_path().is_empty());
    assert_eq!(interpreted.get("reverse-path")?, Value::IntList(Vec::new()));
    Ok(())
}
