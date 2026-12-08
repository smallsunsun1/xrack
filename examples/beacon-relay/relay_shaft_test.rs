use relay_shaft_ui::RelayShaft;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D};
use xrack_testing::{Size, UiDriver};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Shaft {
    aot: UiDriver<RelayShaft>,
    live: UiDriver<Instance>,
}

impl Shaft {
    fn create() -> Result<Self, Box<dyn std::error::Error>> {
        const FILE: &str = "examples/beacon-relay/relay-shaft.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("relay-shaft.xr"),
            FILE,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
        let live = program.create("RelayShaft")?;
        let mut aot = RelayShaft::new();
        aot.set_automatic(false);
        live.set("automatic", false.into())?;
        let viewport = Size::new(824.0, 468.0);
        Ok(Self {
            aot: UiDriver::headless(aot, viewport),
            live: UiDriver::headless(live, viewport),
        })
    }

    fn check(&self) -> TestResult {
        let aot = self.aot.component();
        let live = self.live.component();
        for (name, expected) in [
            ("position", aot.get_position().into()),
            ("velocity", aot.get_velocity().into()),
            ("climbing", aot.get_climbing().into()),
            ("on-floor", aot.get_on_floor().into()),
            ("hit-ceiling", aot.get_hit_ceiling().into()),
            ("jumps", aot.get_jumps().into()),
            ("hatch-open", aot.get_hatch_open().into()),
            ("won", aot.get_won().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn advance(&mut self, seconds: f64, x: f64, y: f64, jump: bool) -> TestResult {
        self.aot.update(|ui| ui.invoke_advance(seconds, x, y, jump));
        let mut result = None;
        self.live.update(|ui| {
            result = Some(ui.invoke(
                "advance",
                &[seconds.into(), x.into(), y.into(), jump.into()],
            ));
        });
        assert_eq!(result.ok_or("missing advance result")??, None);
        self.check()
    }

    fn hatch(&mut self, accepted: bool) -> TestResult {
        self.aot
            .update(|ui| assert_eq!(ui.invoke_toggle_hatch(), accepted));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke("toggle-hatch", &[])));
        assert_eq!(
            result.ok_or("missing hatch result")??,
            Some(accepted.into())
        );
        self.check()
    }

    fn reset(&mut self) -> TestResult {
        self.aot.update(RelayShaft::invoke_reset);
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke("reset", &[])));
        assert_eq!(result.ok_or("missing reset result")??, None);
        self.check()
    }

    fn feet(&self) -> f64 {
        self.aot.component().get_position().y.0 + 13.0
    }

    fn enter_lower_ladder(&mut self) -> TestResult {
        self.advance(0.75, 1.0, 0.0, false)?;
        assert!((self.aot.component().get_position().x.0 - 192.0).abs() < 1e-6);
        assert_eq!(self.feet(), 264.0);
        self.advance(0.3, 0.0, -1.0, false)?;
        assert_eq!(self.aot.component().get_climbing(), "lower");
        assert!(!self.aot.component().get_on_floor());
        Ok(())
    }
}

#[test]
fn ladders_cross_one_way_decks_and_respect_the_solid_hatch() -> TestResult {
    let mut shaft = Shaft::create()?;
    shaft.enter_lower_ladder()?;
    let held = shaft.aot.component().get_position();
    shaft.advance(0.2, 0.0, 0.0, false)?;
    assert_eq!(shaft.aot.component().get_position(), held);
    shaft.advance(0.7, 0.0, -1.0, false)?;
    assert_eq!(shaft.feet(), 168.0);
    assert!(shaft.aot.component().get_on_floor());
    assert_eq!(shaft.aot.component().get_climbing(), "");

    shaft.advance(1.25, 1.0, 0.0, false)?;
    shaft.advance(1.0, 0.0, -1.0, false)?;
    assert_eq!(shaft.aot.component().get_climbing(), "shaft");
    assert!(shaft.aot.component().get_hit_ceiling());
    assert_eq!(shaft.feet(), 146.0);
    shaft.hatch(true)?;
    shaft.advance(0.3, 0.0, -1.0, false)?;
    assert!(shaft.feet() < 120.0 && shaft.feet() > 96.0);
    shaft.hatch(false)?;
    shaft.advance(0.5, 0.0, -1.0, false)?;
    assert_eq!(shaft.feet(), 72.0);
    assert!(shaft.aot.component().get_on_floor());
    assert_eq!(shaft.aot.component().get_climbing(), "");

    shaft.advance(1.2, 0.0, 1.0, false)?;
    assert!(shaft.feet() > 168.0 && shaft.feet() < 264.0);
    assert_eq!(shaft.aot.component().get_climbing(), "shaft");
    shaft.advance(1.0, 0.0, 1.0, false)?;
    assert_eq!(shaft.feet(), 264.0);
    assert!(shaft.aot.component().get_on_floor());
    Ok(())
}

#[test]
fn jumping_releases_the_ladder_until_climb_input_is_released() -> TestResult {
    let mut shaft = Shaft::create()?;
    shaft.enter_lower_ladder()?;
    let before = shaft.feet();
    shaft.advance(1.0 / 60.0, 0.0, -1.0, true)?;
    assert_eq!(shaft.aot.component().get_jumps(), 1);
    assert_eq!(shaft.aot.component().get_climbing(), "");
    assert!(shaft.feet() < before);
    shaft.advance(1.0 / 60.0, 0.0, -1.0, false)?;
    assert_eq!(shaft.aot.component().get_climbing(), "");
    assert!(shaft.aot.component().get_velocity().y.0 < -200.0);
    shaft.advance(1.0 / 60.0, 0.0, 0.0, false)?;
    shaft.advance(1.0 / 60.0, 0.0, -1.0, false)?;
    assert_eq!(shaft.aot.component().get_climbing(), "lower");
    shaft.reset()?;
    let position = shaft.aot.component().get_position();
    assert_eq!(position, Point2D::new(Length(72.0), Length(251.0)));
    assert_eq!(shaft.aot.component().get_climbing(), "");
    assert_eq!(shaft.aot.component().get_jumps(), 0);
    Ok(())
}
