use formation_relay_ui::{FormationProbe, FormationRelay};
use xrack_interpreter::{Instance, Program};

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
