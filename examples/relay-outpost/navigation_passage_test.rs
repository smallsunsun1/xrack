use passage_relay_ui::{NavigationPassageProbe, PassageRelay};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn instance(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("passage-relay.xr"),
        "examples/relay-outpost/passage-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

#[test]
fn passage_grants_in_order_and_requires_the_matching_ticket() -> TestResult {
    let mut native = NavigationPassageProbe::new();
    let live = instance("NavigationPassageProbe")?;
    for (request, actor, ticket, accepted, holder, waiting) in [
        (true, "", 1, false, "", 0),
        (true, "A", 0, false, "", 0),
        (true, "A", 1, true, "A", 0),
        (true, "B", 1, false, "A", 1),
        (true, "B", 1, false, "A", 1),
        (true, "C", 1, false, "A", 2),
        (true, "D", 1, false, "A", 3),
        (false, "A", 2, false, "A", 3),
        (false, "C", 1, true, "A", 2),
        (false, "A", 1, true, "B", 1),
        (true, "B", 2, false, "B", 1),
        (true, "B", 1, true, "B", 1),
        (false, "B", 1, true, "D", 0),
        (true, "B", 2, false, "D", 1),
        (false, "B", 1, false, "D", 1),
        (false, "D", 1, true, "B", 0),
        (true, "B", 2, true, "B", 0),
        (false, "B", 2, true, "", 0),
    ] {
        let callback = if request { "request" } else { "release" };
        let native_result = if request {
            native.invoke_request(actor.into(), ticket)
        } else {
            native.invoke_release(actor.into(), ticket)
        };
        assert_eq!(native_result, accepted, "{callback} {actor} {ticket}");
        assert_eq!(
            live.invoke(callback, &[actor.to_owned().into(), ticket.into()])?,
            Some(accepted.into())
        );
        assert_eq!(native.get_holder().as_str(), holder);
        assert_eq!(live.get("holder")?, holder.to_owned().into());
        assert_eq!(native.get_queued(), waiting);
        assert_eq!(live.get("queued")?, waiting.into());
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

struct Relay {
    native: PassageRelay,
    live: Instance,
}

impl Relay {
    fn start() -> TestResult<Self> {
        let live = instance("PassageRelay")?;
        let mut native = PassageRelay::new();
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        assert!(native.invoke_dispatch());
        assert_eq!(live.invoke("dispatch", &[])?, Some(true.into()));
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        for (name, expected) in [
            ("holder", self.native.get_holder().into()),
            ("queued", self.native.get_queued().into()),
            ("released", self.native.get_released().into()),
            ("west-crossing", self.native.get_west_crossing().into()),
            ("east-crossing", self.native.get_east_crossing().into()),
            ("west-arrived", self.native.get_west_arrived().into()),
            ("east-arrived", self.native.get_east_arrived().into()),
            ("west-failed", self.native.get_west_failed().into()),
            ("east-failed", self.native.get_east_failed().into()),
            ("east-waiting", self.native.get_east_waiting().into()),
            ("east-feet", self.native.get_east_feet().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        assert!(!(self.native.get_west_crossing() && self.native.get_east_crossing()));
        Ok(())
    }

    fn advance(&mut self) -> TestResult {
        self.native.invoke_advance();
        self.live.invoke("advance", &[])?;
        self.compare()
    }

    fn until(&mut self, ready: impl Fn(&PassageRelay) -> bool) -> TestResult {
        for _ in 0..300 {
            if ready(&self.native) {
                return Ok(());
            }
            self.advance()?;
        }
        panic!(
            "simulation timed out: holder={}, queued={}, west-failed={}, east-failed={}, east-feet={:?}",
            self.native.get_holder(),
            self.native.get_queued(),
            self.native.get_west_failed(),
            self.native.get_east_failed(),
            self.native.get_east_feet(),
        );
    }

    fn queued(&mut self) -> TestResult {
        self.until(PassageRelay::get_east_waiting)?;
        assert!(self.native.get_west_crossing());
        assert_eq!(self.native.get_holder().as_str(), "West");
        assert_eq!(self.native.get_queued(), 1);
        Ok(())
    }
}

#[test]
fn opposite_routes_wait_then_cross_one_at_a_time() -> TestResult {
    let mut relay = Relay::start()?;
    relay.queued()?;
    let waiting_at = relay.native.get_east_feet();
    for _ in 0..15 {
        relay.advance()?;
        assert!(relay.native.get_east_waiting());
        let feet = relay.native.get_east_feet();
        // Contact resolution can nudge the stopped capsule. Walking would move 0.0375 per step.
        assert!(
            (feet.x - waiting_at.x).hypot(feet.z - waiting_at.z) < 0.002,
            "waiting capsule drifted from {waiting_at:?} to {feet:?}"
        );
        assert_eq!(relay.native.get_queued(), 1);
    }
    relay.until(PassageRelay::get_east_crossing)?;
    assert_eq!(relay.native.get_holder().as_str(), "East");
    assert_eq!(relay.native.get_released(), 1);
    relay.until(|state| state.get_west_arrived() && state.get_east_arrived())?;
    assert_eq!(relay.native.get_holder().as_str(), "");
    assert_eq!(relay.native.get_queued(), 0);
    assert_eq!(relay.native.get_released(), 2);
    Ok(())
}

#[test]
fn cancellation_and_retargeting_remove_waiters() -> TestResult {
    for retarget in [false, true] {
        let mut relay = Relay::start()?;
        relay.queued()?;
        if retarget {
            assert!(relay.native.invoke_retarget_east());
            assert_eq!(relay.live.invoke("retarget-east", &[])?, Some(true.into()));
        } else {
            relay.native.invoke_withdraw_east();
            relay.live.invoke("withdraw-east", &[])?;
        }
        relay.compare()?;
        assert!(!relay.native.get_east_waiting());
        assert_eq!(relay.native.get_queued(), 0);
        assert_eq!(relay.native.get_holder().as_str(), "West");
        assert_eq!(relay.native.get_released(), 1);
        relay.until(PassageRelay::get_west_arrived)?;
        assert!(relay.native.get_holder().is_empty());
        assert!(!relay.native.get_east_crossing());
        assert_eq!(relay.native.get_released(), 2);
    }
    Ok(())
}

#[test]
fn failed_owner_releases_the_passage() -> TestResult {
    let mut relay = Relay::start()?;
    relay.queued()?;
    relay.native.invoke_interrupt_west();
    relay.live.invoke("interrupt-west", &[])?;
    relay.until(PassageRelay::get_east_crossing)?;
    assert!(relay.native.get_west_failed());
    assert_eq!(relay.native.get_holder().as_str(), "East");
    relay.until(PassageRelay::get_east_arrived)?;
    assert_eq!(relay.native.get_released(), 2);
    Ok(())
}
