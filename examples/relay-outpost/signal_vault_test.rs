use signal_vault_ui::SignalVault;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Point3D;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Course {
    aot: SignalVault,
    live: Instance,
}

impl Course {
    fn load() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("signal-vault.xr"),
            "examples/relay-outpost/signal-vault.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("SignalVault")?;
        let mut aot = SignalVault::new();
        aot.set_automatic(false);
        live.set("automatic", false.into())?;
        Ok(Self { aot, live })
    }

    fn check(&self) -> TestResult {
        for (name, expected) in [
            ("player", self.aot.get_player().into()),
            ("ceiling", self.aot.get_ceiling().into()),
            ("gate", self.aot.get_gate().into()),
            ("active", self.aot.get_active().into()),
            ("completed", self.aot.get_completed().into()),
            ("recovering", self.aot.get_recovering().into()),
            ("blocked", self.aot.get_blocked().into()),
            ("result", self.aot.get_result().into()),
            ("won", self.aot.get_won().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn attempt(&mut self, expected: bool) -> TestResult {
        assert_eq!(
            self.aot.invoke_attempt(),
            expected,
            "{}",
            self.aot.get_result()
        );
        assert_eq!(self.live.invoke("attempt", &[])?, Some(expected.into()));
        self.check()
    }

    fn advance(&mut self, seconds: f64, axis: f64) -> TestResult {
        self.aot.invoke_advance(seconds, axis);
        self.live
            .invoke("advance", &[seconds.into(), axis.into()])?;
        self.check()
    }

    fn ceiling(&mut self) -> TestResult {
        self.aot.invoke_toggle_ceiling();
        self.live.invoke("toggle-ceiling", &[])?;
        self.check()
    }

    fn gate(&mut self) -> TestResult {
        self.aot.invoke_toggle_gate();
        self.live.invoke("toggle-gate", &[])?;
        self.check()
    }
}

#[test]
fn the_capsule_crosses_the_barrier_and_lands_at_both_step_rates() -> TestResult {
    for dt in [1.0 / 30.0, 1.0 / 60.0] {
        let mut course = Course::load()?;
        let start = course.aot.get_player();
        course.attempt(true)?;
        course.attempt(false)?;
        assert!(course.aot.get_active());
        assert_eq!(course.aot.get_player(), start);
        let mut crossed_above = false;
        for _ in 0..150 {
            if !course.aot.get_active() {
                break;
            }
            course.advance(dt, 0.0)?;
            let point = course.aot.get_player();
            crossed_above |= point.x.abs() < 0.14 && point.y > 1.11;
        }
        let landed = course.aot.get_player();
        assert!(course.aot.get_completed() && crossed_above, "{landed:?}");
        assert!(landed.x >= 0.38);
        assert!((landed.y - start.y).abs() < 1e-6);
        course.advance(0.75, 1.0)?;
        assert!(course.aot.get_won());
    }
    Ok(())
}

#[test]
fn low_ceiling_high_barrier_and_blocked_landing_reject_takeoff() -> TestResult {
    let mut course = Course::load()?;
    let start = course.aot.get_player();
    course.ceiling()?;
    course.attempt(false)?;
    assert_eq!(course.aot.get_result(), "Ceiling blocks takeoff");
    assert_eq!(course.aot.get_player(), start);

    course.ceiling()?;
    course.gate()?;
    course.attempt(false)?;
    assert_eq!(course.aot.get_result(), "Landing path is blocked");
    assert_eq!(course.aot.get_player(), start);

    course.gate()?;
    course.aot.set_barrier_height(1.30);
    course.live.set("barrier-height", 1.30.into())?;
    course.attempt(false)?;
    assert_eq!(course.aot.get_result(), "Barrier is too high to vault");
    assert_eq!(course.aot.get_player(), start);
    Ok(())
}

#[test]
fn a_new_obstacle_interrupts_the_crossing_and_the_capsule_settles() -> TestResult {
    let mut course = Course::load()?;
    course.attempt(true)?;
    course.advance(0.12, 0.0)?;
    course.gate()?;
    let mut settled = false;
    for _ in 0..150 {
        if !course.aot.get_active() {
            break;
        }
        course.advance(1.0 / 60.0, 0.0)?;
        settled |= course.aot.get_recovering();
    }
    let Point3D { x, y, .. } = course.aot.get_player();
    assert!(settled && course.aot.get_blocked());
    assert_eq!(course.aot.get_result(), "Vault interrupted");
    assert!(x <= 0.10001, "capsule crossed the new gate at {x}");
    assert!(
        (y - 1.110022).abs() < 0.001,
        "capsule did not settle at {y}"
    );
    assert!(!course.aot.get_completed());
    Ok(())
}
