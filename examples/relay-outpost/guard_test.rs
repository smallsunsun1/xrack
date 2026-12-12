use guard_probe_ui::GuardProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Probe {
    aot: GuardProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        let path = "examples/relay-outpost/guard-probe.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("guard-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
        Ok(Self {
            aot: GuardProbe::new(),
            live: program.create("GuardProbe")?,
        })
    }

    fn check(&self, callback: &str, args: &[HostValue], accepted: bool) -> TestResult {
        assert_eq!(self.live.invoke(callback, args)?, Some(accepted.into()));
        for (name, value) in [
            ("stamina", self.aot.get_stamina().into()),
            ("flat-stamina", self.aot.get_flat_stamina().into()),
            ("parry-left", self.aot.get_parry_left().into()),
            ("break-left", self.aot.get_break_left().into()),
            ("refill-left", self.aot.get_refill_left().into()),
            ("held", self.aot.get_held().into()),
            ("result", self.aot.get_result().into()),
            ("damage", self.aot.get_damage().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert_eq!(self.aot.get_stamina(), self.aot.get_flat_stamina());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn raise(&mut self, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_raise(), accepted);
        self.check("raise", &[], accepted)
    }

    fn advance(&mut self, ticks: i64) -> TestResult {
        assert!(self.aot.invoke_advance(ticks));
        self.check("advance", &[ticks.into()], true)
    }

    fn strike(
        &mut self,
        direction: [f64; 2],
        cost: i64,
        parryable: bool,
        protection: f64,
        outcome: &str,
        damage: i64,
    ) -> TestResult {
        let [x, y] = direction;
        assert!(self.aot.invoke_strike(x, y, cost, parryable, protection));
        self.check(
            "strike",
            &[
                x.into(),
                y.into(),
                cost.into(),
                parryable.into(),
                protection.into(),
            ],
            true,
        )?;
        assert_eq!(self.aot.get_result(), outcome);
        assert_eq!(self.aot.get_damage(), damage);
        Ok(())
    }
}

#[test]
fn only_a_defended_eligible_impact_consumes_the_parry_window() -> TestResult {
    let mut probe = Probe::new()?;
    probe.raise(true)?;
    probe.advance(1)?;
    probe.raise(false)?;
    assert_eq!(probe.aot.get_parry_left(), 2);
    probe.strike([1.0, 0.0], 6, true, 0.2, "Ignored", 0)?;
    probe.strike([-1.0, 0.0], 6, true, 0.0, "Unblocked", 3)?;
    probe.strike([0.0, 0.0], 6, true, 0.0, "Unblocked", 3)?;
    assert_eq!(probe.aot.get_parry_left(), 2);
    let edge = [0.5, 3.0_f64.sqrt() * 0.5];
    probe.strike(edge, 6, true, 0.0, "Parried", 0)?;
    assert_eq!(probe.aot.get_parry_left(), 0);
    assert_eq!(probe.aot.get_stamina(), 4);
    probe.strike([1.0, 0.0], 2, true, 0.0, "Blocked", 1)?;
    assert_eq!(probe.aot.get_stamina(), 2);
    Ok(())
}

#[test]
fn guard_break_is_distinct_from_the_last_affordable_block() -> TestResult {
    let mut probe = Probe::new()?;
    probe.raise(true)?;
    probe.advance(3)?;
    probe.strike([1.0, 0.0], 6, true, 0.0, "Blocked", 1)?;
    assert!(probe.aot.get_held());
    assert_eq!(probe.aot.get_stamina(), 0);
    probe.strike([1.0, 0.0], 1, false, 0.0, "Broken", 3)?;
    assert!(!probe.aot.get_held());
    assert_eq!(probe.aot.get_break_left(), 4);
    probe.raise(false)?;
    probe.advance(5)?;
    assert_eq!(probe.aot.get_break_left(), 0);
    assert_eq!(probe.aot.get_refill_left(), 2);
    probe.raise(false)?;
    probe.advance(2)?;
    assert_eq!(probe.aot.get_stamina(), 6);
    probe.raise(true)?;
    Ok(())
}

#[test]
fn unparryable_and_invalid_impacts_preserve_the_configured_rules() -> TestResult {
    let mut probe = Probe::new()?;
    probe.raise(true)?;
    probe.strike([1.0, 0.0], i64::MIN, true, 0.0, "Invalid", 0)?;
    assert_eq!(probe.aot.get_parry_left(), 3);
    probe.strike([1.0, 0.0], 2, false, 0.0, "Blocked", 1)?;
    assert_eq!(probe.aot.get_parry_left(), 0);
    probe.advance(20)?;
    assert_eq!(probe.aot.get_stamina(), 4);
    assert!(probe.aot.invoke_lower());
    probe.check("lower", &[], true)?;
    probe.advance(2)?;
    assert_eq!(probe.aot.get_stamina(), 4);
    probe.advance(1)?;
    assert_eq!(probe.aot.get_stamina(), 6);
    Ok(())
}
