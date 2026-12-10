use std::time::Duration;

use squad_relay_ui::{CameraGroupProbe, SquadRelay};
use xrack_interpreter::{Instance, Program};
use xrack_layout::Size;
use xrack_testing::UiDriver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("squad-relay.xr"),
        "examples/beacon-relay/squad-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Probe {
    native: CameraGroupProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: CameraGroupProbe::new(),
            live: interpret("CameraGroupProbe")?,
        })
    }

    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("width-result", self.native.get_width_result()),
            ("height-result", self.native.get_height_result()),
            ("center-x", self.native.get_center_x()),
            ("eye-z", self.native.get_eye_z()),
            ("near", self.native.get_near()),
            ("far", self.native.get_far()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn profile(&mut self, profile: i64) -> TestResult {
        self.native.set_profile(profile);
        self.live.set("profile", profile.into())?;
        Ok(())
    }

    fn snap(&mut self) -> TestResult {
        assert!(self.native.invoke_snap());
        assert_eq!(self.live.invoke("snap", &[])?, Some(true.into()));
        self.compare()
    }

    fn step(&mut self, seconds: f64, accepted: bool) -> TestResult {
        assert_eq!(self.native.invoke_step(seconds), accepted);
        assert_eq!(
            self.live.invoke("step", &[seconds.into()])?,
            Some(accepted.into())
        );
        self.compare()
    }
}

#[test]
fn expansion_keeps_margin_while_the_center_lags_and_zoom_releases_smoothly() -> TestResult {
    let mut probe = Probe::new()?;
    probe.snap()?;
    assert_eq!(probe.native.get_height_result(), 3.0);
    assert_eq!(probe.native.get_width_result(), 6.0);
    assert_eq!(probe.native.get_center_x(), 0.0);

    probe.profile(2)?;
    probe.step(0.25, true)?;
    assert_eq!(probe.native.get_center_x(), 2.0);
    assert_eq!(probe.native.get_width_result(), 10.0);
    assert_eq!(probe.native.get_height_result(), 5.0);
    probe.step(0.25, true)?;
    assert_eq!(probe.native.get_center_x(), 3.0);
    assert!((4.0..5.0).contains(&probe.native.get_height_result()));

    probe.profile(0)?;
    probe.snap()?;
    probe.profile(1)?;
    probe.step(0.5, true)?;
    assert_eq!(probe.native.get_height_result(), 2.5);
    Ok(())
}

#[test]
fn narrow_and_rotated_views_fit_the_group_and_adjust_depth_clips() -> TestResult {
    let mut probe = Probe::new()?;
    probe.native.set_aspect(0.5);
    probe.live.set("aspect", 0.5.into())?;
    probe.snap()?;
    assert_eq!(probe.native.get_height_result(), 12.0);
    assert_eq!(probe.native.get_width_result(), 6.0);

    probe.native.set_aspect(2.0);
    probe.live.set("aspect", 2.0.into())?;
    probe.native.set_rotated(true);
    probe.live.set("rotated", true.into())?;
    probe.snap()?;
    assert!((probe.native.get_height_result() - 6.0).abs() < 1e-9);

    probe.profile(5)?;
    probe.snap()?;
    assert_eq!(probe.native.get_eye_z(), 7.5);
    assert_eq!(probe.native.get_near(), 1.0);
    assert_eq!(probe.native.get_far(), 15.0);
    Ok(())
}

#[test]
fn empty_subjects_and_invalid_extents_preserve_the_last_frame() -> TestResult {
    let mut probe = Probe::new()?;
    probe.snap()?;
    for invalid in [3, 4] {
        probe.profile(invalid)?;
        probe.step(1.0, false)?;
        assert_eq!(probe.native.get_height_result(), 3.0);
        assert_eq!(probe.native.get_width_result(), 6.0);
    }
    probe.profile(0)?;
    probe.native.set_aspect(0.0);
    probe.live.set("aspect", 0.0.into())?;
    probe.step(0.5, false)?;
    assert_eq!(probe.native.get_height_result(), 3.0);
    Ok(())
}

fn both_cameras_frame(native: &SquadRelay, live: &Instance) -> TestResult {
    assert!(native.get_flat_framed());
    assert!(native.get_depth_framed());
    assert_eq!(live.get("flat-framed")?, true.into());
    assert_eq!(live.get("depth-framed")?, true.into());
    assert_eq!(live.get("flat-height")?, native.get_flat_height().into());
    assert_eq!(live.get("depth-height")?, native.get_depth_height().into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn the_rendered_views_keep_both_pilots_visible_after_input() -> TestResult {
    let viewport = Size::new(794.0, 449.0);
    let mut native = UiDriver::headless(SquadRelay::new(), viewport);
    let mut live = UiDriver::headless(interpret("SquadRelay")?, viewport);
    native.advance_frame(Duration::ZERO);
    live.advance_frame(Duration::ZERO);
    for button in [
        "snap-button",
        "spread-button",
        "shift-button",
        "orbit-button",
    ] {
        native.click(button);
        live.click(button);
        both_cameras_frame(native.component(), live.component())?;
    }
    let wide = native.component().get_flat_height();
    assert!(wide > 400.0);
    native.click("spread-button");
    live.click("spread-button");
    let settling = native.component().get_flat_height();
    assert_eq!(settling, wide);
    for _ in 0..24 {
        native.advance_frame(Duration::from_millis(17));
        live.advance_frame(Duration::from_millis(17));
        both_cameras_frame(native.component(), live.component())?;
    }
    assert!(native.component().get_flat_height() < settling);
    Ok(())
}
