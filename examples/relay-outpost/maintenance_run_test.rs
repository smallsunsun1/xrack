use maintenance_run_ui::MaintenanceRun;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Run {
    native: MaintenanceRun,
    live: Instance,
}

impl Run {
    fn create() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("maintenance-run.xr"),
            "examples/relay-outpost/maintenance-run.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("MaintenanceRun")?;
        let mut native = MaintenanceRun::new();
        native.set_automatic(false);
        live.set("automatic", false.into())?;
        Ok(Self { native, live })
    }

    fn check(&self) -> TestResult {
        let native = &self.native;
        for (name, value) in [
            ("character", native.get_character().into()),
            ("center", native.get_center().into()),
            ("feet", native.get_feet().into()),
            ("grounded", native.get_grounded().into()),
            ("wants-crouch", native.get_wants_crouch().into()),
            ("crouched", native.get_crouched().into()),
            ("stand-blocked", native.get_stand_blocked().into()),
            ("roof-raised", native.get_roof_raised().into()),
            ("jumps", native.get_jumps().into()),
            ("won", native.get_won().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn step(&mut self, direction: f64, jump: bool) -> TestResult {
        self.native.invoke_advance(direction, jump);
        self.live
            .invoke("advance", &[direction.into(), jump.into()])?;
        self.check()
    }

    fn toggle(&mut self) -> TestResult {
        self.native.invoke_toggle();
        self.live.invoke("toggle", &[])?;
        self.check()
    }

    fn try_to_stand_in_the_duct(&mut self) -> TestResult<i64> {
        for _ in 0..53 {
            self.step(1.0, false)?;
        }
        assert!(self.native.get_center().x < -1.4);
        assert!(self.native.get_grounded());
        let character = self.native.get_character();
        let feet = self.native.get_feet();

        self.toggle()?;
        self.native.invoke_change_stance();
        self.live.invoke("change-stance", &[])?;
        self.check()?;
        assert_eq!(self.native.get_character(), character);
        assert!(self.native.get_crouched() && self.native.get_grounded());
        assert!((self.native.get_feet() - feet).abs() < 1e-6);
        self.step(0.0, false)?;
        for _ in 0..44 {
            self.step(1.0, false)?;
        }
        assert!(self.native.get_center().x.abs() < 0.5);
        self.toggle()?;
        self.step(0.0, false)?;
        assert!(self.native.get_stand_blocked() && self.native.get_crouched());
        assert_eq!(self.native.get_character(), character);
        Ok(character)
    }
}

#[test]
fn the_same_native_character_crouches_stands_and_jumps_to_the_relay() -> TestResult {
    let mut run = Run::create()?;
    let character = run.try_to_stand_in_the_duct()?;
    for _ in 0..110 {
        run.step(1.0, false)?;
        if !run.native.get_crouched() && run.native.get_center().x > 1.54 {
            break;
        }
    }
    assert!(!run.native.get_crouched() && !run.native.get_stand_blocked());
    assert!(run.native.get_grounded());
    assert!(run.native.get_center().x > 1.54);
    run.step(1.0, true)?;
    for _ in 0..100 {
        if run.native.get_won() {
            break;
        }
        run.step(1.0, false)?;
    }
    assert!(run.native.get_won(), "{:?}", run.native.get_center());
    assert_eq!(run.native.get_character(), character);
    assert_eq!(run.native.get_jumps(), 1);
    Ok(())
}

#[test]
fn replacing_the_roof_allows_standing_before_the_next_physics_step() -> TestResult {
    let mut run = Run::create()?;
    let character = run.try_to_stand_in_the_duct()?;
    let before = run.native.get_center();
    let feet = run.native.get_feet();
    run.native.invoke_raise_roof();
    run.live.invoke("raise-roof", &[])?;
    run.native.invoke_change_stance();
    run.live.invoke("change-stance", &[])?;
    run.check()?;
    assert!(!run.native.get_crouched() && !run.native.get_stand_blocked());
    assert_eq!(run.native.get_character(), character);
    assert_eq!(run.native.get_center().x, before.x);
    assert!((run.native.get_feet() - feet).abs() < 1e-6);
    assert!((run.native.get_center().y - before.y - 0.33).abs() < 1e-6);
    Ok(())
}
