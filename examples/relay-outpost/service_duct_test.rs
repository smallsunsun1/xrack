use service_duct_ui::ServiceDuct;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Duct {
    native: ServiceDuct,
    live: Instance,
}

impl Duct {
    fn create() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("service-duct.xr"),
            "examples/relay-outpost/service-duct.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("ServiceDuct")?;
        let mut native = ServiceDuct::new();
        native.set_automatic(false);
        live.set("automatic", false.into())?;
        Ok(Self { native, live })
    }

    fn check(&self) -> TestResult {
        let native = &self.native;
        for (name, value) in [
            ("position", native.get_position().into()),
            ("wants-crouch", native.get_wants_crouch().into()),
            ("crouched", native.get_crouched().into()),
            ("stand-blocked", native.get_stand_blocked().into()),
            ("height-applied", native.get_height_applied().into()),
            ("view-height", native.get_view_height().into()),
            ("feet", native.get_feet().into()),
            ("won", native.get_won().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn toggle(&mut self) -> TestResult {
        self.native.invoke_toggle();
        self.live.invoke("toggle", &[])?;
        self.check()
    }

    fn step(&mut self, seconds: f64, input: f64) -> TestResult {
        self.native.invoke_advance(seconds, input);
        self.live
            .invoke("advance", &[seconds.into(), input.into()])?;
        self.check()
    }

    fn enter_crouched(&mut self) -> TestResult {
        self.step(1.0, 1.0)?;
        assert!(self.native.get_position().x < -1.34);
        let feet = self.native.get_feet();
        self.toggle()?;
        self.step(1.0 / 60.0, 0.0)?;
        assert!(self.native.get_crouched());
        assert!((self.native.get_height_applied() - 0.62).abs() < 1e-6);
        assert!((self.native.get_feet() - feet).abs() < 1e-6);
        self.step(0.95, 1.0)?;
        assert!(self.native.get_position().x.abs() < 0.07);
        Ok(())
    }

    fn walk_to(&mut self, x: f64, seconds: f64) -> TestResult {
        let remaining = x - self.native.get_position().x;
        let speed = if self.native.get_crouched() {
            1.45
        } else {
            2.55
        };
        let ticks = (remaining.abs() / (speed * seconds)).ceil() as usize;
        for _ in 0..ticks {
            let input = ((x - self.native.get_position().x) / (speed * seconds)).clamp(-1.0, 1.0);
            self.step(seconds, input)?;
        }
        Ok(())
    }
}

#[test]
fn standing_requires_clearance_for_the_entire_capsule_and_preserves_the_feet() -> TestResult {
    for seconds in [1.0 / 30.0, 1.0 / 60.0] {
        let mut duct = Duct::create()?;
        duct.enter_crouched()?;
        let feet = duct.native.get_feet();
        duct.toggle()?;
        duct.step(seconds, 0.0)?;
        assert!(duct.native.get_stand_blocked() && duct.native.get_crouched());

        duct.walk_to(1.22, seconds)?;
        duct.step(seconds, 0.0)?;
        assert!(duct.native.get_position().x > 1.15);
        assert!(duct.native.get_stand_blocked() && duct.native.get_crouched());
        assert!((duct.native.get_feet() - feet).abs() < 1e-6);

        duct.walk_to(1.47, seconds)?;
        duct.step(seconds, 0.0)?;
        assert!(!duct.native.get_stand_blocked());
        assert!(!duct.native.get_crouched());
        assert!((duct.native.get_height_applied() - 1.12).abs() < 1e-6);
        assert!((duct.native.get_feet() - feet).abs() < 1e-6);
        assert!((0.62..1.12).contains(&duct.native.get_view_height()));
        duct.step(0.3, 1.0)?;
        assert!(duct.native.get_won());
    }
    Ok(())
}

#[test]
fn raising_the_roof_releases_a_pending_stand_request_in_place() -> TestResult {
    let mut duct = Duct::create()?;
    duct.enter_crouched()?;
    duct.toggle()?;
    duct.step(1.0 / 60.0, 0.0)?;
    assert!(duct.native.get_stand_blocked());
    let old = duct.native.get_position();
    let feet = duct.native.get_feet();

    duct.native.set_roof_clearance(1.40);
    duct.live.set("roof-clearance", 1.40.into())?;
    duct.step(1.0 / 60.0, 0.0)?;
    assert!(!duct.native.get_crouched());
    assert!(!duct.native.get_stand_blocked());
    assert_eq!(duct.native.get_position().x, old.x);
    assert!((duct.native.get_position().y - old.y - 0.25).abs() < 1e-6);
    assert!((duct.native.get_feet() - feet).abs() < 1e-6);
    Ok(())
}
