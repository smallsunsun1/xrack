use signal_rail_ui::{RouteMotionProbe, SignalRail};
use xrack_interpreter::{Instance, Program};
use xrack_layout::Size;
use xrack_testing::UiDriver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("signal-rail.xr"),
        "examples/beacon-relay/signal-rail.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Probe {
    native: RouteMotionProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: RouteMotionProbe::new(),
            live: interpret("RouteMotionProbe")?,
        })
    }

    fn begin(&mut self, mode: i64, at: f64, direction: i64) -> TestResult {
        assert!(self.native.invoke_begin(mode, at, direction));
        assert_eq!(
            self.live
                .invoke("begin", &[mode.into(), at.into(), direction.into()])?,
            Some(true.into())
        );
        self.compare()
    }

    fn compare(&self) -> TestResult {
        for (key, value) in [
            ("progress", self.native.get_progress()),
            ("progress-in-event", self.native.get_progress_in_event()),
            ("map-length", self.native.get_map_length()),
            ("sample-x", self.native.get_sample_x()),
            ("sample-y", self.native.get_sample_y()),
            ("tangent-x", self.native.get_tangent_x()),
            ("tangent-y", self.native.get_tangent_y()),
        ] {
            assert_eq!(self.live.get(key)?, value.into(), "{key}");
        }
        assert_eq!(
            self.live.get("direction")?,
            self.native.get_direction().into()
        );
        assert_eq!(self.live.get("groups")?, self.native.get_groups().into());
        assert_eq!(self.live.get("active")?, self.native.get_active().into());
        assert_eq!(self.live.get("trace")?, self.native.get_trace().into());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn advance(&mut self, distance: f64, accepted: bool) -> TestResult {
        assert_eq!(self.native.invoke_advance(distance), accepted);
        assert_eq!(
            self.live.invoke("advance", &[distance.into()])?,
            Some(accepted.into())
        );
        self.compare()
    }

    fn trace(&self, expected: &str, progress: f64, direction: i64, groups: i64) {
        assert_eq!(self.native.get_trace(), expected);
        assert_eq!(self.native.get_progress(), progress);
        assert_eq!(self.native.get_progress_in_event(), progress);
        assert_eq!(self.native.get_direction(), direction);
        assert_eq!(self.native.get_groups(), groups);
    }
}

#[test]
fn markers_are_ordered_in_both_directions_and_once_stops_at_the_end() -> TestResult {
    let mut route = Probe::new()?;
    route.begin(1, 0.5, 1)?;
    route.advance(4.0, true)?;
    route.trace("1[+Cw]", 0.0, 1, 1);
    route.advance(20.0, true)?;
    route.trace("1[+ABCw]1[+ABCw]1[+AB.]", 0.5, 1, 3);

    route.begin(1, 0.5, -1)?;
    route.advance(8.0, true)?;
    route.trace("1[-Aw]1[-CB.]", 0.5, -1, 2);

    route.begin(0, 0.25, 1)?;
    route.advance(16.0, true)?;
    route.trace("1[+BC!]", 1.0, 1, 1);
    assert!(!route.native.get_active());
    route.advance(8.0, false)?;
    Ok(())
}

#[test]
fn ping_pong_carries_overshoot_and_compresses_repeated_round_trips() -> TestResult {
    let mut route = Probe::new()?;
    route.begin(2, 0.5, 1)?;
    route.advance(38.0, true)?;
    route.trace("1[+Ct]2[-CBAt+ABCt]1[-C.]", 0.75, -1, 3);
    route.begin(2, 0.0, 1)?;
    route.advance(16_000_002.0, true)?;
    route.trace("1[+ABCt]999999[-CBAt+ABCt]1[-CBAt]1[+A.]", 0.25, 1, 4);
    assert!(!route.native.invoke_reject_markers());
    assert_eq!(
        route.live.invoke("reject-markers", &[])?,
        Some(false.into())
    );
    assert_eq!(route.native.get_progress(), 0.25);
    route.native.set_length(0.0);
    route.live.set("length", 0.0.into())?;
    route.advance(8.0, false)?;
    assert_eq!(route.native.get_progress(), 0.25);
    assert_eq!(route.native.get_groups(), 4);
    Ok(())
}

#[test]
fn a_2d_polyline_uses_distance_and_selects_the_outgoing_tangent_at_corners() -> TestResult {
    let mut route = Probe::new()?;
    assert!(route.native.invoke_prepare_map(true));
    assert_eq!(
        route.live.invoke("prepare-map", &[true.into()])?,
        Some(true.into())
    );
    assert!(!route.native.invoke_prepare_map(false));
    assert_eq!(
        route.live.invoke("prepare-map", &[false.into()])?,
        Some(false.into())
    );
    assert_eq!(route.native.get_map_length(), 70.0);
    for (progress, direction, expected) in [
        (3.0 / 7.0, 1_i64, [30.0, 0.0, 0.0, 1.0]),
        (3.0 / 7.0, -1, [30.0, 0.0, -1.0, 0.0]),
        (0.75, 1, [30.0, 22.5, 0.0, 1.0]),
        (5.0, 1, [30.0, 40.0, 0.0, 1.0]),
    ] {
        route.native.invoke_sample(progress, direction);
        route
            .live
            .invoke("sample", &[progress.into(), direction.into()])?;
        route.compare()?;
        assert_eq!(
            [
                route.native.get_sample_x(),
                route.native.get_sample_y(),
                route.native.get_tangent_x(),
                route.native.get_tangent_y(),
            ],
            expected
        );
    }
    Ok(())
}

#[test]
fn the_map_and_3d_path_follow_the_same_progress_in_both_backends() -> TestResult {
    let viewport = Size::new(794.0, 449.0);
    let mut native_driver = UiDriver::headless(SignalRail::new(), viewport);
    let mut live_driver = UiDriver::headless(interpret("SignalRail")?, viewport);
    for button in ["step-button", "jump-button", "step-button"] {
        native_driver.click(button);
        live_driver.click(button);
        let native = native_driver.component();
        let live = live_driver.component();
        assert_eq!(live.get("progress")?, native.get_progress().into());
        assert_eq!(live.get("direction")?, native.get_direction().into());
        assert_eq!(
            live.get("markers-passed")?,
            native.get_markers_passed().into()
        );
        let map = native.get_map_position();
        let rail = native.get_rail_position();
        assert_eq!(live.get("map-position")?, map.into());
        assert_eq!(live.get("rail-position")?, rail.into());
        assert!(
            (map.x.0 - (175.0 + rail.x * 100.0)).abs() < 1e-3
                && (map.y.0 - (92.0 + rail.z * 100.0)).abs() < 1e-3,
            "progress {} gave map {map:?}, rail {rail:?}",
            native.get_progress()
        );
    }
    assert_eq!(live_driver.component().take_error(), None);
    Ok(())
}
