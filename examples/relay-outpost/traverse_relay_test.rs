use traverse_relay_ui::TraverseRelay;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Relay {
    native: TraverseRelay,
    live: Instance,
}

impl Relay {
    fn load() -> TestResult<Self> {
        let prepared = xrack_compiler::prepare_preview(
            include_str!("traverse-relay.xr"),
            "examples/relay-outpost/traverse-relay.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&prepared.module)?.create("TraverseRelay")?;
        let mut native = TraverseRelay::new();
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        native.invoke_reset();
        live.invoke("reset", &[])?;
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        for (name, expected) in [
            ("active", self.native.get_active().into()),
            ("arrived", self.native.get_arrived().into()),
            ("climbing", self.native.get_climbing().into()),
            (
                "attached-to-ladder",
                self.native.get_attached_to_ladder().into(),
            ),
            ("jumping", self.native.get_jumping().into()),
            ("crossing-portal", self.native.get_crossing_portal().into()),
            ("feet", self.native.get_feet().into()),
            ("support", self.native.get_support().into()),
            ("phase", self.native.get_phase().into()),
            (
                "ladder-transfers",
                self.native.get_ladder_transfers().into(),
            ),
            ("jump-transfers", self.native.get_jump_transfers().into()),
            (
                "portal-transfers",
                self.native.get_portal_transfers().into(),
            ),
            ("failures", self.native.get_failures().into()),
            ("reroutes", self.native.get_reroutes().into()),
            ("last-excluded", self.native.get_last_excluded().into()),
            ("recovery-failed", self.native.get_recovery_failed().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn start(&mut self, reverse: bool) -> TestResult {
        assert!(self.native.invoke_send(reverse));
        assert_eq!(
            self.live.invoke("send", &[reverse.into()])?,
            Some(true.into())
        );
        self.compare()
    }

    fn advance(&mut self) -> TestResult {
        self.native.invoke_advance();
        self.live.invoke("advance", &[])?;
        self.compare()
    }

    fn wait_for(&mut self, condition: impl Fn(&TraverseRelay) -> bool) -> TestResult {
        for _ in 0..420 {
            self.advance()?;
            if condition(&self.native) {
                return Ok(());
            }
        }
        Err(format!(
            "route failed to reach the requested phase: {}",
            self.native.get_phase()
        )
        .into())
    }
}

#[test]
fn a_blocked_gate_reroutes_and_a_new_request_can_use_it_again() -> TestResult {
    let mut relay = Relay::load()?;
    relay.native.set_recover_route(true);
    relay.live.set("recover-route", true.into())?;
    relay.native.invoke_toggle_portal();
    relay.live.invoke("toggle-portal", &[])?;
    relay.native.invoke_toggle_portal_shutter();
    relay.live.invoke("toggle-portal-shutter", &[])?;
    relay.start(false)?;
    relay.wait_for(TraverseRelay::get_arrived)?;
    assert_eq!(relay.native.get_failures(), 1);
    assert_eq!(relay.native.get_reroutes(), 1);
    assert_eq!(relay.native.get_last_excluded(), "phase");
    assert_eq!(relay.native.get_portal_transfers(), 0);
    assert_eq!(relay.native.get_ladder_transfers(), 1);
    assert_eq!(relay.native.get_jump_transfers(), 1);

    relay.native.invoke_toggle_portal_shutter();
    relay.live.invoke("toggle-portal-shutter", &[])?;
    relay.start(true)?;
    relay.wait_for(TraverseRelay::get_arrived)?;
    assert_eq!(relay.native.get_portal_transfers(), 1);
    assert_eq!(relay.native.get_reroutes(), 1);
    assert!(relay.native.get_last_excluded().is_empty());
    Ok(())
}

#[test]
fn excluding_both_failed_links_ends_recovery() -> TestResult {
    let mut relay = Relay::load()?;
    relay.native.set_recover_route(true);
    relay.live.set("recover-route", true.into())?;
    relay.native.invoke_toggle_portal();
    relay.live.invoke("toggle-portal", &[])?;
    relay.native.invoke_toggle_portal_shutter();
    relay.live.invoke("toggle-portal-shutter", &[])?;
    relay.native.invoke_toggle_shutter();
    relay.live.invoke("toggle-shutter", &[])?;
    relay.start(false)?;
    relay.wait_for(TraverseRelay::get_recovery_failed)?;
    assert_eq!(relay.native.get_failures(), 2);
    assert_eq!(relay.native.get_reroutes(), 1);
    assert_eq!(relay.native.get_last_excluded(), "ladder");
    for _ in 0..24 {
        relay.advance()?;
    }
    assert!(!relay.native.get_active());
    assert_eq!(relay.native.get_failures(), 2);
    assert!(!relay.native.get_arrived());
    Ok(())
}

#[test]
fn planned_gate_shortcut_completes_both_directions() -> TestResult {
    let mut relay = Relay::load()?;
    relay.native.invoke_toggle_portal();
    relay.live.invoke("toggle-portal", &[])?;
    for (reverse, position, crossings) in [(false, 6.55, 1), (true, -2.04, 2)] {
        relay.start(reverse)?;
        relay.wait_for(TraverseRelay::get_crossing_portal)?;
        relay.wait_for(TraverseRelay::get_arrived)?;
        assert!((relay.native.get_feet().x - position).abs() < 0.1);
        assert_eq!(relay.native.get_portal_transfers(), crossings);
        assert_eq!(relay.native.get_ladder_transfers(), 0);
        assert_eq!(relay.native.get_jump_transfers(), 0);
        assert_eq!(relay.native.get_failures(), 0);
    }
    relay.native.set_slow_gate(true);
    relay.live.set("slow-gate", true.into())?;
    relay.start(false)?;
    relay.wait_for(TraverseRelay::get_climbing)?;
    relay.wait_for(TraverseRelay::get_jumping)?;
    relay.wait_for(TraverseRelay::get_arrived)?;
    assert_eq!(relay.native.get_portal_transfers(), 2);
    assert_eq!(relay.native.get_ladder_transfers(), 1);
    assert_eq!(relay.native.get_jump_transfers(), 1);
    Ok(())
}

#[test]
fn a_blocked_or_disabled_gate_fails_once_without_completing_the_link() -> TestResult {
    for blocked in [true, false] {
        let mut relay = Relay::load()?;
        relay.native.invoke_toggle_portal();
        relay.live.invoke("toggle-portal", &[])?;
        if blocked {
            relay.native.invoke_toggle_portal_shutter();
            relay.live.invoke("toggle-portal-shutter", &[])?;
        }
        relay.start(false)?;
        relay.wait_for(TraverseRelay::get_crossing_portal)?;
        if !blocked {
            relay.native.set_portal_enabled(false);
            relay.live.set("portal-enabled", false.into())?;
        }
        relay.wait_for(|app| !app.get_active())?;
        assert_eq!(
            relay.native.get_phase(),
            if blocked {
                "Phase gate blocked by collision"
            } else {
                "Traversal action changed"
            },
        );
        assert!(relay.native.get_feet().x < 0.0);
        assert!(!relay.native.get_arrived());
        for _ in 0..12 {
            relay.advance()?;
        }
        assert_eq!(relay.native.get_portal_transfers(), 0);
        assert_eq!(relay.native.get_failures(), 1);
    }
    Ok(())
}

#[test]
fn one_route_dispatches_both_action_types_in_each_direction() -> TestResult {
    let mut relay = Relay::load()?;
    relay.start(false)?;
    relay.wait_for(TraverseRelay::get_climbing)?;
    assert!(relay.native.get_attached_to_ladder());
    assert_eq!(relay.native.get_jump_transfers(), 0);
    relay.wait_for(TraverseRelay::get_jumping)?;
    assert_eq!(relay.native.get_ladder_transfers(), 1);
    assert!(!relay.native.get_attached_to_ladder());
    relay.wait_for(TraverseRelay::get_arrived)?;
    assert_eq!(relay.native.get_jump_transfers(), 1);
    assert!((relay.native.get_feet().x - 6.55).abs() < 0.1);

    relay.start(true)?;
    relay.wait_for(TraverseRelay::get_jumping)?;
    assert_eq!(relay.native.get_ladder_transfers(), 1);
    relay.wait_for(TraverseRelay::get_climbing)?;
    assert_eq!(relay.native.get_jump_transfers(), 2);
    relay.wait_for(TraverseRelay::get_arrived)?;
    assert_eq!(relay.native.get_ladder_transfers(), 2);
    assert_eq!(relay.native.get_failures(), 0);
    assert!((relay.native.get_feet().x + 2.04).abs() < 0.1);
    Ok(())
}

#[test]
fn a_changed_jump_action_terminates_the_active_transfer_once() -> TestResult {
    let mut relay = Relay::load()?;
    relay.start(false)?;
    relay.wait_for(TraverseRelay::get_jumping)?;
    relay.native.set_gap_enabled(false);
    relay.live.set("gap-enabled", false.into())?;
    relay.advance()?;
    assert_eq!(relay.native.get_phase(), "Traversal action changed");
    assert!(!relay.native.get_active());
    assert_eq!(
        (
            relay.native.get_ladder_transfers(),
            relay.native.get_jump_transfers()
        ),
        (1, 0)
    );
    for _ in 0..32 {
        relay.advance()?;
    }
    assert_eq!(relay.native.get_failures(), 1);
    Ok(())
}

#[test]
fn obstructing_or_cancelling_a_climb_releases_the_capsule() -> TestResult {
    for blocked in [true, false] {
        let mut relay = Relay::load()?;
        relay.start(false)?;
        relay.wait_for(|app| app.get_climbing() && app.get_feet().y > 0.4)?;
        if blocked {
            relay.native.invoke_toggle_shutter();
            relay.live.invoke("toggle-shutter", &[])?;
            relay.wait_for(|app| !app.get_active())?;
            assert_eq!(relay.native.get_phase(), "Ladder blocked by collision");
        } else {
            relay.native.invoke_stop();
            relay.live.invoke("stop", &[])?;
            assert_eq!(relay.native.get_phase(), "Route cancelled");
        }
        let released_at = relay.native.get_feet();
        for _ in 0..40 {
            relay.advance()?;
        }
        assert!(!relay.native.get_attached_to_ladder());
        assert!(!relay.native.get_active());
        assert!(!relay.native.get_arrived());
        assert!(relay.native.get_feet().y < released_at.y - 0.2);
        assert_eq!(relay.native.get_failures(), i64::from(blocked));
        assert_eq!(relay.native.get_ladder_transfers(), 0);
    }
    Ok(())
}
