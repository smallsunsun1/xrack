use survey_reel_ui::SurveyReel;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Both {
    native: UiDriver<SurveyReel>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("survey-reel.xr"),
            "examples/beacon-relay/survey-reel.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("SurveyReel")?;
        live.set("automatic", false.into())?;
        let mut native = SurveyReel::new();
        native.set_automatic(false);
        let size = Size::new(804.0, 436.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("playing", native.get_playing().into()),
            ("paused", native.get_paused().into()),
            ("tick", native.get_tick().into()),
            ("progress", native.get_progress().into()),
            ("map-x", native.get_map_x().into()),
            ("eye-x", native.get_eye_x().into()),
            ("film-zoom", native.get_film_zoom().into()),
            ("film-rotation", native.get_film_rotation().into()),
            ("lens", native.get_lens().into()),
            ("orientation-y", native.get_orientation_y().into()),
            ("player", native.get_player().into()),
            ("cues", Value::String(native.get_cues())),
            ("result", Value::String(native.get_result())),
        ] {
            match (live.get(name)?, expected) {
                (Value::Float(live), Value::Float(native)) => {
                    assert!((live - native).abs() < 1e-10, "{name}: {live} vs {native}");
                }
                (live, native) => assert_eq!(live, native, "{name}"),
            }
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn play(&mut self, accepted: bool) -> TestResult {
        self.native
            .update(|ui| assert_eq!(ui.invoke_play(), accepted));
        let mut result = None;
        self.live.update(|ui| result = Some(ui.invoke("play", &[])));
        assert_eq!(result.ok_or("missing play result")??, Some(accepted.into()));
        self.check()
    }

    fn advance(&mut self, ticks: i64) -> TestResult {
        self.native.update(|ui| ui.invoke_advance(ticks));
        let mut result = None;
        self.live
            .update(|ui| result = Some(ui.invoke("advance", &[ticks.into()])));
        result.ok_or("missing advance result")??;
        self.check()
    }

    fn click(&mut self, id: &str) -> TestResult {
        self.native.try_click(id)?;
        self.live.try_click(id)?;
        self.check()
    }

    fn expect_pose(&self, tick: i64, map_x: f64, eye_x: f64, zoom: f64, lens: f64) {
        let ui = self.native.component();
        assert_eq!(ui.get_tick(), tick);
        assert_eq!(ui.get_map_x(), Length(map_x));
        assert_eq!(ui.get_eye_x(), eye_x);
        assert!((ui.get_film_zoom() - zoom).abs() < 1e-10);
        assert_eq!(ui.get_lens(), lens);
    }
}

#[test]
fn fixed_ticks_blend_both_cameras_cross_cues_and_restore_player_view() -> TestResult {
    let mut both = Both::open()?;
    both.click("move-button")?;
    both.play(true)?;
    let initial_orientation = both.native.component().get_orientation_y();
    both.expect_pose(0, 140.0, -5.0, 1.5, 45.0);
    let _ = both.native.try_click("move-button");
    let _ = both.live.try_click("move-button");
    assert_eq!(both.native.component().get_player(), 1);
    both.check()?;
    both.play(false)?;
    both.advance(-1)?;
    both.advance(15)?;
    both.expect_pose(15, 230.0, -2.5, 1.75, 50.0);
    assert_ne!(
        both.native.component().get_orientation_y(),
        initial_orientation
    );
    both.advance(44)?;
    both.expect_pose(59, 320.0, 0.0, 2.0, 55.0);
    assert_eq!(both.native.component().get_cues(), "Dock Ridge ");
    both.advance(1)?;
    both.expect_pose(60, 506.0, 7.0, 1.8, 45.0);
    both.advance(10)?;
    both.expect_pose(70, 476.9375, 6.0625, 1.675, 45.78125);
    assert_eq!(both.native.component().get_film_rotation(), -8.4375);
    both.advance(i64::MAX)?;
    both.advance(1)?;
    assert_eq!(
        both.native.component().get_cues(),
        "Dock Ridge Tower Overlook "
    );
    assert_eq!(both.native.component().get_result(), "Completed");
    both.expect_pose(100, 345.0, 0.45, 1.0, 47.0);
    both.click("move-button")?;
    assert_eq!(both.native.component().get_player(), 2);
    Ok(())
}

#[test]
fn pause_skip_and_cancel_preserve_cue_boundaries_during_large_steps() -> TestResult {
    let mut both = Both::open()?;
    both.native.update(|ui| ui.set_pause_at_ridge(true));
    both.live
        .update(|ui| assert!(ui.set("pause-at-ridge", true.into()).is_ok()));
    both.play(true)?;
    both.advance(100)?;
    assert!(both.native.component().get_paused());
    both.expect_pose(30, 320.0, 0.0, 2.0, 55.0);
    both.advance(20)?;
    assert_eq!(both.native.component().get_tick(), 30);
    both.click("pause-button")?;
    both.advance(10)?;
    assert_eq!(both.native.component().get_tick(), 40);
    both.click("skip-button")?;
    assert_eq!(both.native.component().get_result(), "Skipped");
    assert_eq!(both.native.component().get_cues(), "Dock Ridge ");
    both.expect_pose(100, 320.0, 0.0, 1.0, 47.0);

    both.play(true)?;
    both.advance(10)?;
    both.click("cancel-button")?;
    both.advance(100)?;
    assert_eq!(both.native.component().get_result(), "Cancelled");
    assert_eq!(both.native.component().get_cues(), "Dock ");
    assert_eq!(both.native.component().get_tick(), 10);
    assert!(!both.native.component().get_playing());
    Ok(())
}

#[test]
fn a_cue_can_cancel_before_later_cues_and_the_next_play_starts_fresh() -> TestResult {
    let mut both = Both::open()?;
    both.native.update(|ui| ui.set_cancel_at_ridge(true));
    both.live
        .update(|ui| assert!(ui.set("cancel-at-ridge", true.into()).is_ok()));
    both.play(true)?;
    both.advance(100)?;
    both.expect_pose(30, 320.0, 0.0, 2.0, 47.0);
    assert_eq!(both.native.component().get_cues(), "Dock Ridge ");
    assert_eq!(both.native.component().get_result(), "Cancelled");
    assert!(!both.native.component().get_playing());
    both.native.update(|ui| ui.set_cancel_at_ridge(false));
    both.live
        .update(|ui| assert!(ui.set("cancel-at-ridge", false.into()).is_ok()));
    both.play(true)?;
    both.expect_pose(0, 140.0, -5.0, 1.5, 45.0);
    both.advance(100)?;
    assert_eq!(
        both.native.component().get_cues(),
        "Dock Ridge Tower Overlook "
    );
    assert_eq!(both.native.component().get_result(), "Completed");
    Ok(())
}

#[test]
fn editing_the_source_during_playback_only_affects_future_starts() -> TestResult {
    let mut both = Both::open()?;
    both.play(true)?;
    let mut replacement = both.native.component().get_shots();
    replacement.remove(0);
    both.native.update(|ui| ui.set_shots(replacement));
    let Value::RecordList(original) = both.live.component().get("shots")? else {
        return Err("missing camera key model".into());
    };
    original.model().remove(0);
    both.advance(100)?;
    assert_eq!(
        both.native.component().get_cues(),
        "Dock Ridge Tower Overlook "
    );
    both.play(false)?;
    assert_eq!(both.native.component().get_tick(), 100);
    both.expect_pose(100, 320.0, 0.0, 1.0, 47.0);
    Ok(())
}
