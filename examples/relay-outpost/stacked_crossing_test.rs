use stacked_crossing_ui::StackedCrossing;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Crossing {
    aot: StackedCrossing,
    interpreted: Instance,
}

impl Crossing {
    fn new() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("stacked-crossing.xr"),
            "examples/relay-outpost/stacked-crossing.xr",
            Default::default(),
        )?;
        let interpreted = Program::from_module(&preview.module)?.create("StackedCrossing")?;
        let mut aot = StackedCrossing::new();
        aot.set_automatic(false);
        interpreted.set("automatic", false.into())?;
        Ok(Self { aot, interpreted })
    }

    fn check(&self) -> TestResult {
        for (name, expected) in [
            ("player", self.aot.get_player().into()),
            ("ramp-open", self.aot.get_ramp_open().into()),
            ("moving", self.aot.get_moving().into()),
            ("arrived", self.aot.get_arrived().into()),
            ("unreachable", self.aot.get_unreachable().into()),
        ] {
            assert_eq!(self.interpreted.get(name)?, expected, "{name}");
        }
        assert_eq!(self.interpreted.take_error(), None);
        Ok(())
    }

    fn dispatch(&mut self, upper: bool, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_dispatch(upper), expected, "upper: {upper}");
        assert_eq!(
            self.interpreted.invoke("dispatch", &[upper.into()])?,
            Some(Value::Bool(expected)),
        );
        self.check()
    }

    fn toggle_ramp(&mut self) -> TestResult {
        self.aot.invoke_toggle_ramp();
        self.interpreted.invoke("toggle-ramp", &[])?;
        self.check()
    }

    fn walk_to_dock(&mut self, expected_y: f64, seconds: f64) -> TestResult {
        for _ in 0..480 {
            if !self.aot.get_moving() {
                break;
            }
            self.aot.invoke_advance(seconds);
            self.interpreted.invoke("advance", &[seconds.into()])?;
            self.check()?;
        }
        let arrived = self.aot.get_player();
        assert!(self.aot.get_arrived(), "stopped at {arrived:?}");
        assert!((arrived.x - 2.5).abs() < 0.004);
        assert!(arrived.z.abs() < 0.004);
        assert!((arrived.y - expected_y).abs() < 0.025, "{arrived:?}");
        Ok(())
    }
}

#[test]
fn route_selects_the_requested_dock_height_and_uses_the_ramp() -> TestResult {
    for seconds in [1.0 / 30.0, 1.0 / 60.0] {
        verify_crossing(seconds)?;
    }
    Ok(())
}

fn verify_crossing(seconds: f64) -> TestResult {
    let mut crossing = Crossing::new()?;
    crossing.toggle_ramp()?;
    crossing.dispatch(false, true)?;
    let ground = crossing.aot.get_path();
    assert!(ground.iter().all(|waypoint| waypoint.position.y < 0.45));
    crossing.walk_to_dock(0.4, seconds)?;

    crossing.dispatch(true, false)?;
    assert!(crossing.aot.get_unreachable());
    crossing.toggle_ramp()?;
    assert!(crossing.aot.get_moving());
    let ramp_route = crossing.aot.get_path();
    assert!(ramp_route.iter().any(|waypoint| {
        let point = waypoint.position;
        point.x < 0.0 && point.z > 1.2 && point.y > 0.55 && point.y < 1.9
    }));
    crossing.walk_to_dock(2.0, seconds)?;

    crossing.dispatch(false, true)?;
    crossing.walk_to_dock(0.4, seconds)
}
