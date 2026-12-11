use formation_relay_ui::{FormationProbe, FormationRelay, UnitOrdersProbe};
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("formation-relay.xr"),
        "examples/beacon-relay/formation-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Probe {
    native: FormationProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: FormationProbe::new(),
            live: interpret("FormationProbe")?,
        })
    }

    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("count", self.native.get_count()),
            ("first-slot", self.native.get_first_slot()),
            ("second-slot", self.native.get_second_slot()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        for (name, value) in [
            ("first-x", self.native.get_first_x()),
            ("first-z", self.native.get_first_z()),
            ("third-x", self.native.get_third_x()),
            ("third-z", self.native.get_third_z()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn rule(&mut self, rule: i64) -> TestResult {
        self.native.set_rule(rule);
        self.live.set("rule", rule.into())?;
        Ok(())
    }

    fn assign(&mut self, duplicate: bool, expected: &str) -> TestResult {
        assert_eq!(self.native.invoke_assign(duplicate), expected);
        assert_eq!(
            self.live.invoke("assign", &[duplicate.into()])?,
            Some(expected.to_owned().into())
        );
        self.compare()
    }
}

#[test]
fn matching_uses_total_travel_instead_of_taking_the_first_actors_nearest_slot() -> TestResult {
    let mut probe = Probe::new()?;
    probe.assign(false, "planned")?;
    assert_eq!(probe.native.get_count(), 2);
    // A can go slightly farther right so B can keep its slot on the left.
    assert_eq!(probe.native.get_first_slot(), 1);
    assert_eq!(probe.native.get_second_slot(), 0);
    assert_eq!(probe.native.get_first_x(), 1.0);
    Ok(())
}

#[test]
fn eligibility_constraints_and_failed_plans_preserve_prior_orders() -> TestResult {
    let mut probe = Probe::new()?;
    probe.rule(1)?;
    probe.assign(false, "planned")?;
    assert_eq!(probe.native.get_first_slot(), 0);
    assert_eq!(probe.native.get_second_slot(), 1);

    probe.rule(2)?;
    probe.assign(false, "blocked")?;
    assert_eq!(probe.native.get_first_slot(), 0);
    assert_eq!(probe.native.get_second_slot(), 1);
    probe.assign(true, "invalid")?;
    assert_eq!(probe.native.get_count(), 2);
    assert!(probe.native.invoke_reject_collapsed());
    assert_eq!(
        probe.live.invoke("reject-collapsed", &[])?,
        Some(true.into())
    );
    probe.compare()?;
    assert_eq!(probe.native.get_first_slot(), 0);
    assert_eq!(probe.native.get_second_slot(), 1);
    Ok(())
}

#[test]
fn a_rotated_grid_centers_its_partial_row() -> TestResult {
    let mut probe = Probe::new()?;
    assert!(probe.native.invoke_rotate_grid());
    assert_eq!(probe.live.invoke("rotate-grid", &[])?, Some(true.into()));
    probe.compare()?;
    assert_eq!(probe.native.get_count(), 3);
    assert!((probe.native.get_first_x() - 1.0).abs() < 1e-12);
    assert!((probe.native.get_first_z() + 1.0).abs() < 1e-12);
    assert!((probe.native.get_third_x() + 1.0).abs() < 1e-12);
    assert!(probe.native.get_third_z().abs() < 1e-12);
    Ok(())
}

struct Relay {
    native: FormationRelay,
    live: Instance,
}

impl Relay {
    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("lead-x", self.native.get_lead_x()),
            ("lead-z", self.native.get_lead_z()),
            ("lead-goal-x", self.native.get_lead_goal_x()),
            ("wing-goal-x", self.native.get_wing_goal_x()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.get("moving")?, self.native.get_moving().into());
        assert_eq!(self.live.get("status")?, self.native.get_status().into());
        assert_eq!(
            self.live.get("pending-count")?,
            self.native.get_pending_count().into()
        );
        assert_eq!(
            self.live.get("arrivals")?,
            self.native.get_arrivals().into()
        );
        assert_eq!(
            self.live.get("orders-issued")?,
            self.native.get_orders_issued().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn rally(&mut self, east: bool, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_rally(east), expected);
        assert_eq!(
            self.live.invoke("rally", &[east.into()])?,
            Some(expected.into())
        );
        self.compare()
    }

    fn settle(&mut self) -> TestResult {
        for _ in 0..3 {
            self.native.invoke_advance(120);
            self.live.invoke("advance", &[120_i64.into()])?;
            self.compare()?;
        }
        assert!(!self.native.get_moving());
        Ok(())
    }
}

#[test]
fn appended_formations_reach_west_before_moving_to_east() -> TestResult {
    let mut relay = Relay {
        native: FormationRelay::new(),
        live: interpret("FormationRelay")?,
    };
    relay.native.set_realtime(false);
    relay.live.set("realtime", false.into())?;
    relay.rally(false, true)?;
    let west = relay.native.get_lead_goal_x();
    relay.native.set_appending(true);
    relay.live.set("appending", true.into())?;
    relay.rally(true, true)?;
    assert_eq!(relay.native.get_pending_count(), 8);
    assert_eq!(relay.native.get_lead_goal_x(), west);

    let mut reached_west = false;
    for _ in 0..360 {
        if !relay.native.get_moving() {
            break;
        }
        relay.native.invoke_advance(1);
        relay.live.invoke("advance", &[1_i64.into()])?;
        relay.compare()?;
        if !reached_west && relay.native.get_lead_goal_x() != west {
            assert!((relay.native.get_lead_x() - west).abs() < 1e-6);
            reached_west = true;
        }
        if reached_west && relay.native.get_arrivals() < 4 {
            assert!((relay.native.get_lead_x() - west).abs() < 1e-6);
        }
    }
    assert!(reached_west);
    assert_eq!(relay.native.get_pending_count(), 0);
    assert_eq!(relay.native.get_arrivals(), 8);
    assert!(relay.native.get_lead_x() > 0.0);
    Ok(())
}

struct Orders {
    native: UnitOrdersProbe,
    live: Instance,
}

impl Orders {
    fn new() -> TestResult<Self> {
        let mut result = Self {
            native: UnitOrdersProbe::new(),
            live: interpret("UnitOrdersProbe")?,
        };
        let initialized = result.native.invoke_roster(0);
        result.check("roster", &[0_i64.into()], initialized, true)?;
        let issued = result.native.invoke_first_orders();
        result.check("first-orders", &[], issued, true)?;
        Ok(result)
    }

    fn check(&self, name: &str, args: &[HostValue], native: bool, expected: bool) -> TestResult {
        assert_eq!(native, expected, "{name}");
        assert_eq!(
            self.live.invoke(name, args)?,
            Some(expected.into()),
            "{name}"
        );
        for (name, value) in [
            ("first-a", self.native.get_first_a()),
            ("first-b", self.native.get_first_b()),
            ("pending", self.native.get_pending()),
            ("pending-at-event", self.native.get_pending_at_event()),
            ("a-at-event", self.native.get_a_at_event()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(
            self.live.get("destination-a")?,
            self.native.get_destination_a().into()
        );
        assert_eq!(self.live.get("ready-a")?, self.native.get_ready_a().into());
        assert_eq!(self.live.get("ready-b")?, self.native.get_ready_b().into());
        assert_eq!(self.live.get("trace")?, self.native.get_trace().into());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn complete(&mut self, unit: &str, ticket: i64, arrived: bool, expected: bool) -> TestResult {
        let result = self.native.invoke_complete(unit.into(), ticket, arrived);
        self.check(
            "complete",
            &[unit.to_owned().into(), ticket.into(), arrived.into()],
            result,
            expected,
        )
    }

    fn issue_a(&mut self, x: f64, append: bool, expected: bool) -> TestResult {
        let result = self.native.invoke_issue_a(x, append);
        self.check("issue-a", &[x.into(), append.into()], result, expected)
    }
}

#[test]
fn each_unit_owns_its_fifo_and_only_its_current_ticket_can_finish() -> TestResult {
    let mut orders = Orders::new()?;
    orders.issue_a(3.0, true, true)?;
    assert_eq!(orders.native.get_pending(), 3);
    orders.complete("a", 3, true, false)?;
    orders.complete("a", 2, true, false)?;
    orders.complete("b", 2, true, true)?;
    assert_eq!(orders.native.get_first_a(), 1);
    assert_eq!(orders.native.get_first_b(), 0);
    orders.complete("a", 1, false, true)?;
    assert_eq!(orders.native.get_first_a(), 3);
    assert_eq!(orders.native.get_a_at_event(), 3);
    assert_eq!(orders.native.get_pending_at_event(), 1);
    orders.complete("a", 1, true, false)?;
    let cancelled = orders.native.invoke_cancel("a".into());
    orders.check("cancel", &["a".to_owned().into()], cancelled, true)?;
    orders.complete("a", 3, true, false)?;
    assert_eq!(orders.native.get_pending(), 0);
    assert_eq!(
        orders.native.get_trace(),
        "b#2:arrived;a#1:failed;a#3:cancelled;"
    );
    Ok(())
}

#[test]
fn coordinated_batches_wait_for_every_surviving_member() -> TestResult {
    let mut orders = Orders::new()?;
    let queued = orders.native.invoke_together();
    orders.check("together", &[], queued, true)?;
    orders.complete("a", 1, true, true)?;
    assert_eq!(orders.native.get_first_a(), 3);
    assert!(!orders.native.get_ready_a());
    assert!(orders.native.get_ready_b());
    orders.complete("a", 3, true, false)?;
    orders.complete("b", 2, true, true)?;
    assert!(orders.native.get_ready_a());
    assert!(orders.native.get_ready_b());
    orders.complete("a", 3, true, true)?;
    assert!(orders.native.get_ready_b());
    orders.complete("b", 4, true, true)?;

    let issued = orders.native.invoke_first_orders();
    orders.check("first-orders", &[], issued, true)?;
    let queued = orders.native.invoke_together();
    orders.check("together", &[], queued, true)?;
    orders.complete("a", 5, true, true)?;
    assert!(!orders.native.get_ready_a());
    let cancelled = orders.native.invoke_cancel("b".into());
    orders.check("cancel", &["b".to_owned().into()], cancelled, true)?;
    assert!(orders.native.get_ready_a());
    assert_eq!(orders.native.get_first_a(), 7);
    orders.complete("a", 7, true, true)?;
    assert_eq!(orders.native.get_pending(), 0);
    Ok(())
}

#[test]
fn replacement_and_roster_changes_retire_tickets_without_partial_batches() -> TestResult {
    let mut orders = Orders::new()?;
    orders.issue_a(3.0, true, true)?;
    for duplicate in [false, true] {
        let result = orders.native.invoke_invalid_batch(duplicate);
        orders.check("invalid-batch", &[duplicate.into()], result, false)?;
    }
    orders.issue_a(f64::NAN, false, false)?;
    assert_eq!(orders.native.get_pending(), 3);
    assert!(orders.native.get_trace().is_empty());

    orders.issue_a(4.0, false, true)?;
    assert_eq!(orders.native.get_first_a(), 4);
    assert_eq!(orders.native.get_a_at_event(), 4);
    assert_eq!(orders.native.get_pending_at_event(), 2);
    assert_eq!(orders.native.get_first_b(), 2);
    orders.complete("a", 1, true, false)?;
    let reordered = orders.native.invoke_roster(1);
    orders.check("roster", &[1_i64.into()], reordered, true)?;
    let duplicate = orders.native.invoke_roster(3);
    orders.check("roster", &[3_i64.into()], duplicate, false)?;
    assert_eq!(orders.native.get_pending(), 2);

    let removed = orders.native.invoke_roster(2);
    orders.check("roster", &[2_i64.into()], removed, true)?;
    let rejoined = orders.native.invoke_roster(0);
    orders.check("roster", &[0_i64.into()], rejoined, true)?;
    orders.issue_a(5.0, true, true)?;
    assert_eq!(orders.native.get_first_a(), 5);
    assert_eq!(orders.native.get_first_b(), 2);
    orders.complete("a", 4, true, false)?;
    assert_eq!(
        orders.native.get_trace(),
        "a#1:superseded;a#3:superseded;a#4:removed;"
    );
    Ok(())
}

#[test]
fn a_blocked_rally_retains_the_previous_formation_and_a_pair_gets_its_own_order() -> TestResult {
    let mut relay = Relay {
        native: FormationRelay::new(),
        live: interpret("FormationRelay")?,
    };
    relay.native.set_realtime(false);
    relay.live.set("realtime", false.into())?;
    relay.rally(false, true)?;
    assert_eq!(relay.native.get_orders_issued(), 4);
    relay.settle()?;
    let west_goal = relay.native.get_lead_goal_x();
    let wing_goal = relay.native.get_wing_goal_x();
    assert!((relay.native.get_lead_x() - west_goal).abs() < 0.001);
    assert!(relay.native.get_lead_z() < 0.0);

    relay.native.invoke_toggle_barrier();
    relay.live.invoke("toggle-barrier", &[])?;
    relay.rally(true, false)?;
    assert_eq!(relay.native.get_orders_issued(), 4);
    assert_eq!(relay.native.get_lead_goal_x(), west_goal);
    relay.native.invoke_toggle_barrier();
    relay.live.invoke("toggle-barrier", &[])?;
    relay.native.invoke_toggle_grid();
    relay.live.invoke("toggle-grid", &[])?;
    relay.native.invoke_toggle_pair();
    relay.live.invoke("toggle-pair", &[])?;
    relay.rally(true, true)?;
    assert_eq!(relay.native.get_orders_issued(), 6);
    assert_eq!(relay.native.get_wing_goal_x(), wing_goal);
    relay.settle()?;
    assert!(relay.native.get_lead_x() > 0.0);
    Ok(())
}
