use jump_relay_ui::JumpRelay;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Relay {
    native: JumpRelay,
    live: Instance,
}

impl Relay {
    fn load() -> TestResult<Self> {
        let prepared = xrack_compiler::prepare_preview(
            include_str!("jump-relay.xr"),
            "examples/relay-outpost/jump-relay.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&prepared.module)?.create("JumpRelay")?;
        let mut native = JumpRelay::new();
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        native.invoke_reset();
        live.invoke("reset", &[])?;
        let app = Self { native, live };
        assert_eq!(app.native.get_timestep(), 1.0 / 60.0);
        app.check()?;
        Ok(app)
    }

    fn check(&self) -> TestResult {
        for (name, value) in [
            ("timestep", self.native.get_timestep().into()),
            ("active", self.native.get_active().into()),
            ("flying", self.native.get_flying().into()),
            ("arrived", self.native.get_arrived().into()),
            ("east-open", self.native.get_east_open().into()),
            ("blocked", self.native.get_blocked().into()),
            ("feet", self.native.get_feet().into()),
            ("center", self.native.get_center().into()),
            ("requests", self.native.get_requests().into()),
            ("completions", self.native.get_completions().into()),
            ("failures", self.native.get_failures().into()),
            ("jump-count", self.native.get_jump_count().into()),
            ("peak-y", self.native.get_peak_y().into()),
            ("status", self.native.get_status().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn send(&mut self, west: bool) -> TestResult {
        assert!(self.native.invoke_send(west));
        assert_eq!(self.live.invoke("send", &[west.into()])?, Some(true.into()));
        self.check()
    }

    fn advance(&mut self) -> TestResult {
        self.native.invoke_advance();
        self.live.invoke("advance", &[])?;
        self.check()
    }

    fn wait_for_launch(&mut self) -> TestResult {
        for _ in 0..100 {
            self.advance()?;
            if self.native.get_flying() {
                return Ok(());
            }
        }
        Err("the route did not launch a jump".into())
    }

    fn finish(&mut self) -> TestResult {
        for _ in 0..220 {
            self.advance()?;
            if !self.native.get_active() {
                return Ok(());
            }
        }
        Err("the route did not terminate".into())
    }
}

#[test]
fn the_capsule_lands_on_both_ends_of_a_ticketed_jump_link() -> TestResult {
    let mut relay = Relay::load()?;
    for (west, completed) in [(false, 1), (true, 2)] {
        relay.send(west)?;
        relay.wait_for_launch()?;
        let mut crossed = false;
        for _ in 0..220 {
            relay.advance()?;
            let feet = relay.native.get_feet();
            crossed |= relay.native.get_flying() && feet.x.abs() < 0.8 && feet.y > 0.4;
            if relay.native.get_arrived() {
                break;
            }
        }
        assert!(crossed && relay.native.get_arrived());
        assert_eq!(relay.native.get_requests(), completed);
        assert_eq!(relay.native.get_completions(), completed);
        assert_eq!(relay.native.get_jump_count(), completed);
        assert_eq!(relay.native.get_failures(), 0);
        assert!(relay.native.get_peak_y() > 0.73);
        let expected_x = if west { -2.65 } else { 2.63 };
        assert!((relay.native.get_feet().x - expected_x).abs() < 0.1);
    }
    Ok(())
}

#[test]
fn a_beam_and_a_missing_landing_cancel_the_follower_without_teleporting() -> TestResult {
    for beam in [true, false] {
        let mut relay = Relay::load()?;
        relay.send(false)?;
        relay.wait_for_launch()?;
        if beam {
            relay.native.invoke_toggle_beam();
            relay.live.invoke("toggle-beam", &[])?;
        } else {
            relay.native.invoke_remove_east_deck();
            relay.live.invoke("remove-east-deck", &[])?;
        }
        relay.finish()?;
        assert!(!relay.native.get_arrived());
        assert_eq!(relay.native.get_requests(), 1);
        assert_eq!(relay.native.get_completions(), 0);
        assert_eq!(relay.native.get_failures(), 1);
        let expected = if beam {
            "Jump blocked by collision"
        } else {
            "Missed the landing deck"
        };
        assert_eq!(relay.native.get_status(), expected);
        for _ in 0..40 {
            relay.advance()?;
        }
        assert_eq!(relay.native.get_failures(), 1);
        assert!(relay.native.get_feet().y < 0.1);
    }
    Ok(())
}

#[test]
fn an_unreachable_air_speed_is_rejected_before_takeoff() -> TestResult {
    let mut relay = Relay::load()?;
    relay.native.set_max_air_speed(1.0);
    relay.live.set("max-air-speed", 1.0.into())?;
    relay.send(false)?;
    relay.finish()?;
    assert_eq!(relay.native.get_jump_count(), 0);
    assert_eq!(relay.native.get_status(), "No reachable jump");
    assert_eq!(relay.native.get_requests(), 1);
    assert_eq!(relay.native.get_failures(), 1);
    assert_eq!(relay.native.get_completions(), 0);
    Ok(())
}
