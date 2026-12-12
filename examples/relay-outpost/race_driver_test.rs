use race_driver_probe_ui::RaceDriverProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Driver {
    aot: RaceDriverProbe,
    live: Instance,
}

impl Driver {
    fn new(looped: bool) -> TestResult<Self> {
        let path = "examples/relay-outpost/race-driver-probe.xr";
        let artifact = xrack_compiler::prepare_preview(
            include_str!("race-driver-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&artifact.module, path, None)?;
        let mut driver = Self {
            aot: RaceDriverProbe::new(),
            live: program.create("RaceDriverProbe")?,
        };
        assert!(driver.aot.invoke_configure(looped, false));
        driver.check("configure", &[looped.into(), false.into()], true)?;
        Ok(driver)
    }

    fn check(&self, callback: &str, args: &[HostValue], accepted: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(callback, args)?,
            Some(accepted.into()),
            "{callback}"
        );
        for (prop, value) in [
            ("state", self.aot.get_state().into()),
            ("segment", self.aot.get_segment().into()),
            ("loops", self.aot.get_loops().into()),
            ("progress", self.aot.get_progress().into()),
            ("speed", self.aot.get_speed().into()),
            ("target-x", self.aot.get_target_x().into()),
            ("target-y", self.aot.get_target_y().into()),
            ("target-z", self.aot.get_target_z().into()),
            ("steering", self.aot.get_steering().into()),
            ("throttle", self.aot.get_throttle().into()),
            ("brake", self.aot.get_brake().into()),
            ("flat-state", self.aot.get_flat_state().into()),
            ("flat-x", self.aot.get_flat_x().into()),
            ("flat-y", self.aot.get_flat_y().into()),
            ("flat-segment", self.aot.get_flat_segment().into()),
            ("flat-loops", self.aot.get_flat_loops().into()),
            ("flat-speed", self.aot.get_flat_speed().into()),
            ("flat-brake", self.aot.get_flat_brake().into()),
        ] {
            assert_eq!(self.live.get(prop)?, value, "{prop}");
        }
        assert_eq!(self.aot.get_target_x(), self.aot.get_flat_x());
        assert_eq!(self.aot.get_target_z(), self.aot.get_flat_y());
        assert_eq!(self.aot.get_speed(), self.aot.get_flat_speed());
        assert_eq!(self.aot.get_state(), self.aot.get_flat_state());
        assert_eq!(self.aot.get_segment(), self.aot.get_flat_segment());
        assert_eq!(self.aot.get_loops(), self.aot.get_flat_loops());
        assert_eq!(self.aot.get_brake(), self.aot.get_flat_brake());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn advance(
        &mut self,
        x: f64,
        z: f64,
        fx: f64,
        fz: f64,
        speed: f64,
        accepted: bool,
    ) -> TestResult {
        assert_eq!(self.aot.invoke_advance(x, z, fx, fz, speed), accepted);
        self.check(
            "advance",
            &[x.into(), z.into(), fx.into(), fz.into(), speed.into()],
            accepted,
        )
    }

    fn reset(&mut self, segment: i64) -> TestResult {
        assert!(self.aot.invoke_reset(segment));
        self.check("reset", &[segment.into()], true)
    }
}

#[test]
fn looks_across_a_corner_and_brakes_before_the_turn() -> TestResult {
    let mut driver = Driver::new(false)?;
    driver.advance(0.0, 0.0, 0.0, 1.0, 2.0, true)?;
    assert_eq!(driver.aot.get_state(), "Following");
    assert_eq!(
        (driver.aot.get_target_x(), driver.aot.get_target_z()),
        (0.0, 2.0)
    );
    assert_eq!(driver.aot.get_target_y(), 0.4);
    assert!(driver.aot.get_throttle() > 0.0);
    assert_eq!(driver.aot.get_steering(), 0.0);

    driver.advance(0.0, 9.0, 0.0, 1.0, 6.0, true)?;
    assert_eq!(driver.aot.get_segment(), 0);
    assert_eq!(
        (driver.aot.get_target_x(), driver.aot.get_target_z()),
        (1.0, 10.0)
    );
    assert!(driver.aot.get_steering() > 0.0);
    assert!(driver.aot.get_brake() > 0.0);
    assert_eq!(driver.aot.get_throttle(), 0.0);

    driver.advance(1.5, 10.0, 1.0, 0.0, 3.0, true)?;
    assert_eq!(driver.aot.get_segment(), 1);
    assert_eq!(
        (driver.aot.get_target_x(), driver.aot.get_target_z()),
        (3.5, 10.0)
    );
    Ok(())
}

#[test]
fn rejects_a_jump_to_an_unrelated_edge_and_stops_at_the_end() -> TestResult {
    let mut driver = Driver::new(false)?;
    assert!(!driver.aot.invoke_configure(false, true));
    driver.check("configure", &[false.into(), true.into()], false)?;
    driver.advance(9.7, 3.0, 0.0, -1.0, 3.0, true)?;
    assert_eq!(driver.aot.get_state(), "OffLine");
    assert_eq!(driver.aot.get_segment(), 0);
    assert_eq!(driver.aot.get_brake(), 1.0);

    driver.advance(0.0, 2.0, 0.0, 1.0, 1.0, true)?;
    assert_eq!(driver.aot.get_state(), "Following");
    driver.reset(2)?;
    driver.advance(10.0, 0.08, 0.0, -1.0, 3.0, true)?;
    assert_eq!(driver.aot.get_state(), "Following");
    assert_eq!(driver.aot.get_speed(), 0.0);
    assert_eq!(driver.aot.get_brake(), 1.0);
    driver.advance(10.0, 0.02, 0.0, -1.0, 0.0, true)?;
    assert_eq!(driver.aot.get_state(), "Arrived");
    driver.advance(10.0, 0.02, 0.0, 0.0, 0.0, false)?;
    assert_eq!(driver.aot.get_throttle(), 0.0);
    Ok(())
}

#[test]
fn wraps_the_look_ahead_and_counts_a_loop_once() -> TestResult {
    let mut driver = Driver::new(true)?;
    driver.reset(3)?;
    driver.advance(0.8, 0.0, -1.0, 0.0, 2.0, true)?;
    assert!(driver.aot.get_target_x().abs() < 1e-12);
    assert!((driver.aot.get_target_z() - 1.2).abs() < 1e-12);
    assert_eq!(driver.aot.get_loops(), 0);
    driver.advance(0.0, 0.5, 0.0, 1.0, 2.0, true)?;
    assert_eq!(driver.aot.get_segment(), 0);
    assert_eq!(driver.aot.get_loops(), 1);
    driver.advance(0.0, 1.5, 0.0, 1.0, 2.0, true)?;
    assert_eq!(driver.aot.get_loops(), 1);
    Ok(())
}
