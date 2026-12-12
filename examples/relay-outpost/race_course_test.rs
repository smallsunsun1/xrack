use race_course_probe_ui::RaceCourseProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Race {
    aot: RaceCourseProbe,
    live: Instance,
}

impl Race {
    fn new(laps: i64, swapped: bool) -> TestResult<Self> {
        let path = "examples/relay-outpost/race-course-probe.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("race-course-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
        let mut race = Self {
            aot: RaceCourseProbe::new(),
            live: program.create("RaceCourseProbe")?,
        };
        assert!(race.aot.invoke_setup(laps, swapped, false));
        race.check("setup", &[laps.into(), swapped.into(), false.into()], true)?;
        Ok(race)
    }

    fn check(&self, callback: &str, args: &[HostValue], expected: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(callback, args)?,
            Some(expected.into()),
            "{callback}"
        );
        for (prop, value) in [
            ("next", self.aot.get_next().into()),
            ("flat-next", self.aot.get_flat_next().into()),
            ("elapsed", self.aot.get_elapsed().into()),
            ("flat-elapsed", self.aot.get_flat_elapsed().into()),
            ("lap-time", self.aot.get_lap_time().into()),
            ("best-time", self.aot.get_best_time().into()),
            ("best-lap", self.aot.get_best_lap().into()),
            ("laps", self.aot.get_laps().into()),
            ("finished", self.aot.get_finished().into()),
            ("backwards", self.aot.get_backwards().into()),
            ("flat-backwards", self.aot.get_flat_backwards().into()),
            ("trace", self.aot.get_trace().into()),
            ("flat-trace", self.aot.get_flat_trace().into()),
            ("reentered", self.aot.get_reentered().into()),
        ] {
            assert_eq!(self.live.get(prop)?, value, "{prop}");
        }
        assert_eq!(self.live.take_error(), None);
        assert!(!self.aot.get_reentered());
        Ok(())
    }

    fn start(&mut self, z: f64, y: f64, time: f64) -> TestResult {
        assert!(self.aot.invoke_start(z, y, time));
        self.check("start", &[z.into(), y.into(), time.into()], true)
    }

    fn teleport(&mut self, z: f64, time: f64) -> TestResult {
        assert!(self.aot.invoke_teleport(z, time));
        self.check("teleport", &[z.into(), time.into()], true)
    }

    fn advance(&mut self, x: f64, y: f64, z: f64, time: f64, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_advance(x, y, z, time), accepted);
        self.check(
            "advance",
            &[x.into(), y.into(), z.into(), time.into()],
            accepted,
        )
    }
}

#[test]
fn sweeps_multiple_gates_and_measures_laps_at_the_crossing_instant() -> TestResult {
    let mut race = Race::new(2, false)?;
    race.start(0., 0., 10.)?;
    race.advance(0., 0., 5., 15., true)?;
    assert_eq!(race.aot.get_trace(), "AB");
    assert_eq!(race.aot.get_flat_trace(), "AB");
    assert_eq!(race.aot.get_laps(), 1);
    assert_eq!(race.aot.get_lap_time(), 4.);
    assert_eq!(race.aot.get_elapsed(), 5.);

    race.teleport(0., 20.)?;
    assert_eq!(race.aot.get_trace(), "AB");
    race.advance(0., 0., 8., 24., true)?;
    assert!(race.aot.get_finished());
    assert_eq!(race.aot.get_trace(), "ABAB");
    assert_eq!(race.aot.get_elapsed(), 12.);
    assert_eq!(race.aot.get_flat_elapsed(), 12.);
    assert_eq!(race.aot.get_lap_time(), 8.);
    assert_eq!(race.aot.get_best_lap(), 4.);
    assert_eq!(race.aot.get_best_time(), 12.);
    race.advance(0., 0., 9., 28., false)?;

    race.start(0., 0., 30.)?;
    assert_eq!(race.aot.get_best_time(), 12.);
    race.advance(0., 0., 8., 34., true)?;
    race.teleport(0., 34.)?;
    race.advance(0., 0., 8., 38., true)?;
    assert_eq!(race.aot.get_best_time(), 6.);
    assert_eq!(race.aot.get_best_lap(), 2.);
    Ok(())
}

#[test]
fn early_and_reverse_crossings_cannot_advance_the_route() -> TestResult {
    let mut race = Race::new(1, true)?;
    race.start(0., 0., 0.)?;
    race.advance(0., 0., 5., 5., true)?;
    assert_eq!(race.aot.get_trace(), "A");
    assert_eq!(race.aot.get_next(), "B");
    assert_eq!(race.aot.get_flat_next(), "B");
    assert!(!race.aot.invoke_setup(1, false, true));
    race.check("setup", &[1_i64.into(), false.into(), true.into()], false)?;
    race.advance(0., 0., 1., 9., true)?;
    assert!(race.aot.get_backwards());
    assert!(race.aot.get_flat_backwards());
    assert_eq!(race.aot.get_trace(), "A");
    race.advance(0., 0., 3., 8., false)?;
    race.advance(0., 0., 2., 10., true)?;
    assert!(race.aot.get_finished());
    assert!(!race.aot.get_backwards());
    assert_eq!(race.aot.get_flat_trace(), "AB");
    Ok(())
}

#[test]
fn gate_width_and_height_bound_crossings() -> TestResult {
    let mut race = Race::new(1, false)?;
    race.start(0., 0., 0.)?;
    race.advance(6., 0., 6., 6., true)?;
    assert_eq!(race.aot.get_trace(), "A");
    assert_eq!(race.aot.get_flat_trace(), "A");
    assert_eq!(race.aot.get_next(), "B");

    race.start(0., 2., 0.)?;
    race.advance(0., 2., 6., 6., true)?;
    assert_eq!(race.aot.get_trace(), "");
    assert_eq!(race.aot.get_flat_trace(), "AB");
    assert!(!race.aot.get_finished());
    Ok(())
}
