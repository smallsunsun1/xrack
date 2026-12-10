use lift_relay_ui::LiftRelay;
use navigation_traversal_probe_ui::{NavigationCostProbe3D, NavigationTraversalProbe};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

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

fn probe() -> TestResult<Instance> {
    interpret(
        "NavigationTraversalProbe",
        "navigation-traversal-probe.xr",
        include_str!("navigation-traversal-probe.xr"),
    )
}

fn check(live: &Instance, aot: &NavigationTraversalProbe) -> TestResult {
    compare(
        live,
        &[
            ("found", aot.get_found().into()),
            ("faces", aot.get_faces().into()),
            ("crossings", aot.get_crossings().into()),
            ("edges", aot.get_edges().into()),
            ("first-link", aot.get_first_link().into()),
            ("first-reversed", aot.get_first_reversed().into()),
            ("departure", Value::Point3D(aot.get_departure())),
            ("arrival", Value::Point3D(aot.get_arrival())),
            ("waiting", aot.get_waiting().into()),
            ("ticket", aot.get_ticket().into()),
            ("pending-id", aot.get_pending_id().into()),
            ("position", Value::Point3D(aot.get_position())),
            ("notifications", aot.get_notifications().into()),
            ("ground-ticket", aot.get_ground_ticket().into()),
            ("ground-position", Value::Point3D(aot.get_ground_position())),
            (
                "ground-notifications",
                aot.get_ground_notifications().into(),
            ),
            ("issue", aot.get_issue().into()),
        ],
    )
}

fn bake(live: &Instance, aot: &mut NavigationTraversalProbe, accepted: bool) -> TestResult {
    assert_eq!(aot.invoke_bake(), accepted);
    assert_eq!(live.invoke("bake", &[])?, Some(accepted.into()));
    check(live, aot)
}

fn plan(
    live: &Instance,
    aot: &mut NavigationTraversalProbe,
    back: bool,
    onward: bool,
) -> TestResult {
    aot.invoke_plan(back, onward);
    live.invoke("plan", &[back.into(), onward.into()])?;
    check(live, aot)
}

fn advance(live: &Instance, aot: &mut NavigationTraversalProbe) -> TestResult {
    aot.invoke_advance();
    live.invoke("advance", &[])?;
    check(live, aot)
}

fn complete(
    live: &Instance,
    aot: &mut NavigationTraversalProbe,
    ticket: i64,
    accepted: bool,
) -> TestResult {
    assert_eq!(aot.invoke_complete(ticket), accepted);
    assert_eq!(
        live.invoke("complete", &[ticket.into()])?,
        Some(accepted.into())
    );
    check(live, aot)
}

#[test]
fn routing_keeps_the_selected_link_identity_and_direction() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTraversalProbe::new();
    bake(&live, &mut aot, true)?;
    assert_eq!(aot.get_edges(), 3);

    plan(&live, &mut aot, false, false)?;
    assert!(aot.get_found());
    assert_eq!((aot.get_faces(), aot.get_crossings()), (2, 1));
    assert_eq!(aot.get_first_link(), "direct");
    assert!(!aot.get_first_reversed());

    plan(&live, &mut aot, true, false)?;
    assert_eq!(aot.get_first_link(), "service");
    assert!(aot.get_first_reversed());
    assert_eq!((aot.get_departure().y, aot.get_arrival().y), (1.0, 0.0));

    aot.set_prefer_service(true);
    live.set("prefer-service", true.into())?;
    bake(&live, &mut aot, true)?;
    plan(&live, &mut aot, false, false)?;
    assert_eq!(aot.get_first_link(), "service");

    aot.set_bad_id(true);
    live.set("bad-id", true.into())?;
    bake(&live, &mut aot, false)?;
    assert_eq!(aot.get_issue(), "link");
    plan(&live, &mut aot, false, false)?;
    assert_eq!(aot.get_first_link(), "service");

    aot.set_bad_id(false);
    live.set("bad-id", false.into())?;
    aot.set_prefer_service(false);
    live.set("prefer-service", false.into())?;
    aot.set_lost_dock(true);
    live.set("lost-dock", true.into())?;
    bake(&live, &mut aot, true)?;
    assert_eq!(aot.get_edges(), 2);
    plan(&live, &mut aot, false, false)?;
    assert_eq!(aot.get_first_link(), "service");

    aot.set_close(true);
    live.set("close", true.into())?;
    bake(&live, &mut aot, true)?;
    plan(&live, &mut aot, false, false)?;
    assert!(!aot.get_found());
    assert_eq!(aot.get_edges(), 0);
    Ok(())
}

#[test]
fn fixed_cost_links_compete_with_in_face_walking_and_keep_the_previous_bake() -> TestResult {
    let live = interpret(
        "NavigationCostProbe3D",
        "navigation-traversal-probe.xr",
        include_str!("navigation-traversal-probe.xr"),
    )?;
    let mut aot = NavigationCostProbe3D::new();
    let bake = |app: &mut NavigationCostProbe3D, accepted: bool| -> TestResult {
        assert_eq!(app.invoke_bake(), accepted);
        assert_eq!(live.invoke("bake", &[])?, Some(accepted.into()));
        assert_eq!(live.get("links")?, app.get_links().into());
        Ok(())
    };
    let plan = |app: &mut NavigationCostProbe3D,
                back: bool,
                selected: &str,
                reversed: bool|
     -> TestResult {
        app.invoke_plan(back);
        live.invoke("plan", &[back.into()])?;
        assert!(app.get_found());
        assert_eq!(app.get_faces(), 1);
        assert_eq!(app.get_transfers(), i64::from(!selected.is_empty()));
        assert_eq!(app.get_selected(), selected);
        assert_eq!(app.get_reversed(), reversed);
        compare(
            &live,
            &[
                ("found", app.get_found().into()),
                ("faces", app.get_faces().into()),
                ("transfers", app.get_transfers().into()),
                ("selected", app.get_selected().into()),
                ("reversed", app.get_reversed().into()),
            ],
        )
    };

    bake(&mut aot, true)?;
    assert_eq!(aot.get_links(), 2);
    plan(&mut aot, false, "near", false)?;
    plan(&mut aot, true, "near", true)?;

    aot.set_near_cost(120.0);
    live.set("near-cost", 120.0.into())?;
    bake(&mut aot, true)?;
    plan(&mut aot, false, "service", false)?;
    plan(&mut aot, true, "", false)?;

    aot.set_wrong_id(true);
    live.set("wrong-id", true.into())?;
    bake(&mut aot, false)?;
    plan(&mut aot, false, "service", false)?;
    aot.set_wrong_id(false);
    live.set("wrong-id", false.into())?;

    aot.set_near_cost(-1.0);
    live.set("near-cost", (-1.0).into())?;
    bake(&mut aot, false)?;
    plan(&mut aot, false, "service", false)?;

    aot.set_fixed(false);
    live.set("fixed", false.into())?;
    bake(&mut aot, true)?;
    assert_eq!(aot.get_links(), 0);
    plan(&mut aot, false, "", false)?;
    Ok(())
}

#[test]
fn per_query_exclusions_preserve_the_baked_mesh_and_apply_in_both_directions() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTraversalProbe::new();
    bake(&live, &mut aot, true)?;
    for (back, id, expected) in [(false, "direct", "service"), (true, "service", "")] {
        let avoiding = vec![id.to_owned()];
        aot.invoke_plan_avoiding(back, avoiding.clone());
        live.invoke("plan-avoiding", &[back.into(), Value::StringList(avoiding)])?;
        check(&live, &aot)?;
        assert_eq!(aot.get_found(), !expected.is_empty());
        assert_eq!(aot.get_first_link(), expected);
        assert_eq!(aot.get_edges(), 3);
    }
    plan(&live, &mut aot, false, false)?;
    assert_eq!(aot.get_first_link(), "direct");

    let live = interpret(
        "NavigationCostProbe3D",
        "navigation-traversal-probe.xr",
        include_str!("navigation-traversal-probe.xr"),
    )?;
    let mut aot = NavigationCostProbe3D::new();
    assert!(aot.invoke_bake());
    assert_eq!(live.invoke("bake", &[])?, Some(true.into()));
    let avoiding = vec!["near".to_owned()];
    aot.invoke_plan_avoiding(false, avoiding.clone());
    live.invoke(
        "plan-avoiding",
        &[false.into(), Value::StringList(avoiding)],
    )?;
    assert_eq!(aot.get_selected(), "service");
    assert_eq!(live.get("selected")?, aot.get_selected().into());
    aot.invoke_plan(false);
    live.invoke("plan", &[false.into()])?;
    assert_eq!(aot.get_selected(), "near");
    assert_eq!(live.get("selected")?, aot.get_selected().into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn chained_transfers_wait_and_replanning_invalidates_old_tickets() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTraversalProbe::new();
    bake(&live, &mut aot, true)?;
    plan(&live, &mut aot, false, true)?;
    assert_eq!((aot.get_faces(), aot.get_crossings()), (3, 2));

    advance(&live, &mut aot)?;
    assert!(aot.get_waiting());
    assert_eq!(aot.get_pending_id(), "direct");
    let first = aot.get_ticket();
    assert!(first > 0);
    assert_eq!(aot.get_position(), aot.get_departure());
    assert_eq!(aot.get_notifications(), 1);
    assert!(!aot.invoke_reject_bad_route());
    assert_eq!(live.invoke("reject-bad-route", &[])?, Some(false.into()));
    advance(&live, &mut aot)?;
    assert_eq!((aot.get_ticket(), aot.get_notifications()), (first, 1));
    complete(&live, &mut aot, first + 1, false)?;
    complete(&live, &mut aot, first, true)?;
    assert_eq!(aot.get_position(), aot.get_arrival());

    advance(&live, &mut aot)?;
    assert_eq!(aot.get_pending_id(), "onward");
    let second = aot.get_ticket();
    assert!(second > first);
    complete(&live, &mut aot, first, false)?;
    plan(&live, &mut aot, false, true)?;
    complete(&live, &mut aot, second, false)?;
    advance(&live, &mut aot)?;
    let third = aot.get_ticket();
    assert!(third > second);

    assert!(aot.invoke_cancel(third));
    assert_eq!(live.invoke("cancel", &[third.into()])?, Some(true.into()));
    complete(&live, &mut aot, third, false)?;
    advance(&live, &mut aot)?;
    assert!(!aot.get_waiting());
    assert!(!aot.get_arrived());
    Ok(())
}

#[test]
fn the_ground_follower_accepts_only_the_current_ticket_at_the_landing() -> TestResult {
    let live = probe()?;
    let mut aot = NavigationTraversalProbe::new();
    bake(&live, &mut aot, true)?;
    plan(&live, &mut aot, false, false)?;

    let departure = aot.get_departure();
    let start = Point3D::new(0.7, 0.0, 0.7);
    for (feet, accepted) in [(departure, false), (start, true)] {
        assert_eq!(aot.invoke_follow_ground(feet), accepted);
        assert_eq!(
            live.invoke("follow-ground", &[Value::Point3D(feet)])?,
            Some(accepted.into())
        );
        check(&live, &aot)?;
    }
    let above_departure = Point3D::new(departure.x, departure.y + 0.5, departure.z);
    for (feet, notifications) in [(above_departure, 0), (departure, 1), (departure, 1)] {
        aot.invoke_observe_ground(feet);
        live.invoke("observe-ground", &[Value::Point3D(feet)])?;
        assert_eq!(aot.get_ground_position(), feet);
        assert_eq!(aot.get_ground_notifications(), notifications);
        check(&live, &aot)?;
    }

    let ticket = aot.get_ground_ticket();
    assert!(ticket > 0);
    let arrival = aot.get_arrival();
    let feet = Point3D::new(arrival.x + 0.015, arrival.y + 0.02, arrival.z);
    for (id, actual, accepted) in [
        (ticket + 1, feet, false),
        (ticket, departure, false),
        (ticket, feet, true),
        (ticket, feet, false),
    ] {
        assert_eq!(aot.invoke_complete_ground(id, actual), accepted);
        assert_eq!(
            live.invoke("complete-ground", &[id.into(), Value::Point3D(actual)])?,
            Some(accepted.into())
        );
        check(&live, &aot)?;
    }
    assert_eq!(aot.get_ground_position(), feet);
    assert_eq!(aot.get_ground_ticket(), 0);
    Ok(())
}

#[test]
fn lift_relays_a_custom_animation_between_two_floor_sections() -> TestResult {
    let live = interpret("LiftRelay", "lift-relay.xr", include_str!("lift-relay.xr"))?;
    let mut aot = LiftRelay::new();
    let check_lift = |aot: &LiftRelay| {
        compare(
            &live,
            &[
                ("found", aot.get_found().into()),
                ("waiting", aot.get_waiting().into()),
                ("active-link", aot.get_active_link().into()),
                ("ticket", aot.get_ticket().into()),
                ("requests", aot.get_requests().into()),
                ("completions", aot.get_completions().into()),
                ("position", Value::Point3D(aot.get_position())),
                ("arrived", aot.get_arrived().into()),
            ],
        )
    };

    aot.invoke_plan();
    live.invoke("plan", &[])?;
    assert!(aot.get_found());
    aot.invoke_advance(2.0);
    live.invoke("advance", &[2.0_f64.into()])?;
    assert!(aot.get_waiting());
    assert_eq!(aot.get_position(), Point3D::new(-0.73, 0.0, 0.0));
    check_lift(&aot)?;

    aot.invoke_board();
    live.invoke("board", &[])?;
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_position(), Point3D::new(0.0, 0.8, 0.0));
    check_lift(&aot)?;
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_completions(), 1);
    assert!(!aot.get_waiting());
    aot.invoke_advance(2.0);
    live.invoke("advance", &[2.0_f64.into()])?;
    assert!(aot.get_arrived());
    assert_eq!(aot.get_position(), Point3D::new(2.38, 1.6, 0.0));
    check_lift(&aot)?;

    aot.invoke_reverse_route();
    live.invoke("reverse-route", &[])?;
    assert!(!aot.get_found());
    check_lift(&aot)?;
    aot.invoke_toggle_direction();
    live.invoke("toggle-direction", &[])?;
    assert!(aot.get_found());
    check_lift(&aot)?;
    aot.invoke_toggle_gate();
    live.invoke("toggle-gate", &[])?;
    assert!(!aot.get_found());
    check_lift(&aot)
}
