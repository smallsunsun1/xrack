use std::time::Duration;

use tempo_relay_ui::{GameTimeProbe, MotionBatchProbe, TempoRelay};
use xrack_interpreter::{Instance, Program};
use xrack_layout::Size;
use xrack_testing::UiDriver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("tempo-relay.xr"),
        "examples/beacon-relay/tempo-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct TimedRelay {
    native: UiDriver<TempoRelay>,
    live: UiDriver<Instance>,
}

impl TimedRelay {
    fn new() -> TestResult<Self> {
        let viewport = Size::new(794.0, 444.0);
        Ok(Self {
            native: UiDriver::headless(TempoRelay::new(), viewport),
            live: UiDriver::headless(interpret("TempoRelay")?, viewport),
        })
    }

    fn compare(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        assert_eq!(native.get_flat_step(), native.get_depth_step());
        for (name, value) in [
            ("flat-step", native.get_flat_step()),
            ("depth-step", native.get_depth_step()),
            ("unscaled-tick", native.get_unscaled_tick()),
            ("play-tick", native.get_play_tick()),
            ("checkpoint-tick", native.get_checkpoint_tick()),
            ("impacts-ended", native.get_impacts_ended()),
        ] {
            assert_eq!(live.get(name)?, value.into(), "{name}");
        }
        for (name, value) in [
            ("menu-open", native.get_menu_open()),
            ("impact-active", native.get_impact_active()),
            ("slow-active", native.get_slow_active()),
        ] {
            assert_eq!(live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(live.get("scale")?, native.get_scale().into());
        assert_eq!(live.get("flat-pose")?, native.get_flat_pose().into());
        assert_eq!(live.get("depth-pose")?, native.get_depth_pose().into());
        assert_eq!(live.get("flat-angle")?, native.get_flat_angle().into());
        assert_eq!(
            live.get("depth-orientation")?,
            native.get_depth_orientation().into()
        );
        assert_eq!(live.get("flat-spin")?, native.get_flat_spin().into());
        assert_eq!(live.get("depth-spin")?, native.get_depth_spin().into());
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn frames(&mut self, count: usize) -> TestResult {
        for _ in 0..count {
            self.native.advance_frame(Duration::from_millis(34));
            self.live.advance_frame(Duration::from_millis(34));
            self.compare()?;
        }
        Ok(())
    }

    fn click(&mut self, target: &str) -> TestResult {
        self.native.click(target);
        self.live.click(target);
        self.compare()
    }
}

#[test]
fn menu_and_impact_pause_expire_independently_for_both_physics_worlds() -> TestResult {
    let mut relay = TimedRelay::new()?;
    relay.frames(4)?;
    assert!(relay.native.component().get_flat_step() > 0);
    relay.click("slow-button")?;
    relay.frames(6)?;
    assert!((relay.native.component().get_scale() - 0.35).abs() < 1e-5);

    relay.click("impact-button")?;
    relay.click("menu-button")?;
    let stopped = relay.native.component().get_flat_step();
    let started = relay.native.component().get_unscaled_tick();
    relay.frames(8)?;
    assert!(relay.native.component().get_impact_active());
    assert_eq!(relay.native.component().get_flat_step(), stopped);
    relay.frames(12)?;
    let state = relay.native.component();
    assert!(state.get_unscaled_tick() >= started + 18);
    assert_eq!(state.get_impacts_ended(), 1);
    assert!(!state.get_impact_active());
    assert!(state.get_menu_open());
    assert_eq!(state.get_flat_step(), stopped);

    relay.click("menu-button")?;
    relay.frames(10)?;
    let resumed = relay.native.component().get_flat_step() - stopped;
    assert!((1..10).contains(&resumed), "slow steps: {resumed}");
    relay.click("slow-button")?;
    relay.frames(10)?;
    assert!(relay.native.component().get_flat_step() - stopped - resumed > resumed);
    relay.click("reset-button")?;
    assert_eq!(relay.native.component().get_flat_step(), 0);
    assert_eq!(relay.native.component().get_unscaled_tick(), 0);
    relay.frames(4)?;
    assert!(relay.native.component().get_flat_step() > 0);
    assert_eq!(relay.native.component().get_scale(), 1.0);
    Ok(())
}

#[test]
fn retry_restores_both_bodies_and_the_game_tick_while_the_menu_stays_paused() -> TestResult {
    let mut relay = TimedRelay::new()?;
    relay.frames(5)?;
    relay.click("save-button")?;
    let saved = relay.native.component();
    let seed = saved.get_checkpoint_tick();
    let flat = saved.get_flat_pose();
    let depth = saved.get_depth_pose();
    let flat_angle = saved.get_flat_angle();
    let depth_orientation = saved.get_depth_orientation();
    let spin = saved.get_depth_spin();
    assert!(seed > 0);
    assert_eq!(saved.get_play_tick(), seed);

    relay.frames(8)?;
    relay.click("menu-button")?;
    let paused = relay.native.component();
    let later = paused.get_play_tick();
    let physical = paused.get_flat_step();
    let wall = paused.get_unscaled_tick();
    assert!(later > seed);
    assert_ne!(paused.get_flat_pose(), flat);
    assert_ne!(paused.get_depth_pose(), depth);
    assert_ne!(paused.get_flat_angle(), flat_angle);
    assert_ne!(paused.get_depth_orientation(), depth_orientation);
    relay.click("impact-button")?;
    assert!(relay.native.component().get_flat_spin() > spin);

    relay.click("retry-button")?;
    relay.frames(4)?;
    let restored = relay.native.component();
    assert!(restored.get_menu_open());
    assert_eq!(restored.get_play_tick(), seed);
    assert_eq!(restored.get_flat_pose(), flat);
    assert_eq!(restored.get_depth_pose(), depth);
    assert!((restored.get_flat_angle() - flat_angle).abs() < 1e-4);
    for (actual, expected) in restored
        .get_depth_orientation()
        .components()
        .into_iter()
        .zip(depth_orientation.components())
    {
        assert!((actual - expected).abs() < 1e-6);
    }
    assert!((restored.get_flat_spin() - spin).abs() < 1e-5);
    assert!((restored.get_depth_spin() - spin).abs() < 1e-5);
    assert_eq!(restored.get_flat_step(), physical);
    assert!(restored.get_unscaled_tick() > wall);

    relay.frames(20)?;
    relay.click("menu-button")?;
    relay.frames(4)?;
    let playing = relay.native.component();
    let new_ticks = playing.get_play_tick() - seed;
    assert!(new_ticks > 0);
    assert_eq!(playing.get_flat_step(), physical + new_ticks);
    let expected_travel = new_ticks as f64 / 60.0;
    assert!((playing.get_flat_pose().x - flat.x - expected_travel).abs() < 1e-5);
    assert!((playing.get_depth_pose().x - depth.x - expected_travel).abs() < 1e-5);

    relay.click("retry-button")?;
    assert_eq!(relay.native.component().get_play_tick(), seed);
    assert_eq!(relay.native.component().get_depth_pose(), depth);
    relay.click("reset-button")?;
    assert_eq!(relay.native.component().get_play_tick(), 0);
    assert_eq!(relay.native.component().get_checkpoint_tick(), -1);
    Ok(())
}

#[test]
fn missing_body_rejects_a_multi_body_checkpoint_in_both_backends() -> TestResult {
    let mut native = MotionBatchProbe::new();
    let live = interpret("MotionBatchProbe")?;
    native.invoke_start();
    live.invoke("start", &[])?;
    native.invoke_move();
    live.invoke("move", &[])?;
    assert!(native.invoke_retry());
    assert_eq!(live.invoke("retry", &[])?, Some(true.into()));
    assert_eq!(native.get_first_x(), -2.0);
    assert_eq!(native.get_second_x(), 2.0);
    assert_eq!(live.get("first-x")?, (-2.0).into());
    assert_eq!(live.get("second-x")?, 2.0.into());

    native.invoke_move();
    live.invoke("move", &[])?;
    native.invoke_remove_second();
    live.invoke("remove-second", &[])?;
    assert!(!native.invoke_retry());
    assert_eq!(live.invoke("retry", &[])?, Some(false.into()));
    assert_eq!(native.get_first_x(), -4.0);
    assert_eq!(live.get("first-x")?, (-4.0).into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

struct Probe {
    native: GameTimeProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: GameTimeProbe::new(),
            live: interpret("GameTimeProbe")?,
        })
    }

    fn compare(&self) -> TestResult {
        assert_eq!(self.live.get("scale")?, self.native.get_scale().into());
        assert_eq!(self.live.get("paused")?, self.native.get_paused().into());
        assert_eq!(self.live.get("count")?, self.native.get_count().into());
        assert_eq!(self.live.get("tick")?, self.native.get_tick().into());
        assert_eq!(self.live.get("batch")?, self.native.get_batch().into());
        assert_eq!(
            self.live.get("count-at-notification")?,
            self.native.get_count_at_notification().into()
        );
        assert_eq!(
            self.live.get("scale-at-notification")?,
            self.native.get_scale_at_notification().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn acquire(&mut self, reason: &str, scale: f64, ticks: i64) -> TestResult<String> {
        let ticket = self.native.invoke_acquire(reason.into(), scale, ticks);
        assert_eq!(
            self.live.invoke(
                "acquire",
                &[reason.to_owned().into(), scale.into(), ticks.into()]
            )?,
            Some(ticket.clone().into())
        );
        self.compare()?;
        Ok(ticket.to_string())
    }

    fn release(&mut self, ticket: &str, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_release(ticket.into()), expected);
        assert_eq!(
            self.live.invoke("release", &[ticket.to_owned().into()])?,
            Some(expected.into())
        );
        self.compare()
    }

    fn advance(&mut self, tick: i64, accepted: bool) -> TestResult {
        assert_eq!(self.native.invoke_advance(tick), accepted);
        assert_eq!(
            self.live.invoke("advance", &[tick.into()])?,
            Some(accepted.into())
        );
        self.compare()
    }
}

#[test]
fn simultaneous_expirations_publish_the_remaining_limit_before_callbacks() -> TestResult {
    let mut probe = Probe::new()?;
    let slow = probe.acquire("sludge", 0.5, 0)?;
    let impact = probe.acquire("impact", 0.0, 4)?;
    probe.advance(1, true)?;
    let stun = probe.acquire("stun", 0.25, 3)?;
    probe.advance(1, false)?;
    probe.advance(0, false)?;
    assert!(probe.native.get_paused());
    probe.advance(9, true)?;
    assert_eq!(probe.native.get_batch(), "impact;stun;");
    assert_eq!(probe.native.get_count_at_notification(), 1);
    assert_eq!(probe.native.get_scale_at_notification(), 0.5);
    assert_eq!(probe.native.get_scale(), 0.5);
    probe.release(&impact, false)?;
    probe.release(&stun, false)?;
    probe.release(&slow, true)?;
    assert_eq!(probe.native.get_scale(), 1.0);
    Ok(())
}

#[test]
fn invalid_deadlines_and_old_tickets_leave_new_holds_intact() -> TestResult {
    let mut probe = Probe::new()?;
    let stale = probe.acquire("menu", 0.0, 0)?;
    probe.advance(i64::MAX - 1, true)?;
    assert!(probe.acquire("overflow", 0.0, 2)?.is_empty());
    assert!(probe.acquire("invalid", f64::NAN, 0)?.is_empty());
    assert_eq!(probe.native.get_count(), 1);
    assert!(probe.native.invoke_reset());
    assert_eq!(probe.live.invoke("reset", &[])?, Some(true.into()));
    let current = probe.acquire("menu", 0.0, 0)?;
    assert_ne!(stale, current);
    probe.release(&stale, false)?;
    assert!(probe.native.get_paused());
    probe.release(&current, true)?;

    probe.native.set_base(3.0);
    probe.live.set("base", 3.0.into())?;
    let cap = probe.acquire("cinematic", 2.0, 1)?;
    assert!(!cap.is_empty());
    assert_eq!(probe.native.get_scale(), 2.0);
    probe.advance(1, true)?;
    assert_eq!(probe.native.get_scale(), 3.0);
    Ok(())
}
