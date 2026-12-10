use ferry_relay_ui::{FerryRelay, TransitProbe};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("ferry-relay.xr"),
        "examples/beacon-relay/ferry-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Probe {
    native: TransitProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        let mut native = TransitProbe::new();
        let live = interpret("TransitProbe")?;
        assert!(native.invoke_configure("West".into()));
        assert_eq!(
            live.invoke("configure", &["West".to_owned().into()])?,
            Some(true.into())
        );
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        assert_eq!(
            self.live.get("progress")?,
            self.native.get_progress().into()
        );
        assert_eq!(self.live.get("dwell")?, self.native.get_dwell().into());
        assert_eq!(self.live.get("station")?, self.native.get_station().into());
        assert_eq!(
            self.live.get("destination")?,
            self.native.get_destination().into()
        );
        assert_eq!(self.live.get("pending")?, self.native.get_pending().into());
        assert_eq!(self.live.get("events")?, self.native.get_events().into());
        assert_eq!(
            self.live.get("arrival-committed")?,
            self.native.get_arrival_committed().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn request(&mut self, id: &str, expected: &str) -> TestResult {
        assert_eq!(self.native.invoke_request(id.into()), expected);
        assert_eq!(
            self.live.invoke("request", &[id.to_owned().into()])?,
            Some(expected.to_owned().into())
        );
        self.compare()
    }

    fn cancel(&mut self, id: &str, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_cancel(id.into()), expected);
        assert_eq!(
            self.live.invoke("cancel", &[id.to_owned().into()])?,
            Some(expected.into())
        );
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
fn transit_deduplicates_requests_and_consumes_dwell_before_the_next_leg() -> TestResult {
    let mut probe = Probe::new()?;
    probe.request("Nowhere", "unknown")?;
    probe.request("West", "at station")?;
    probe.request("Center", "queued")?;
    probe.request("Center", "pending")?;
    probe.request("East", "queued")?;
    probe.cancel("East", true)?;
    probe.request("East", "queued")?;
    probe.step(0.5, true)?;
    assert_eq!(probe.native.get_destination(), "Center");
    assert_eq!(probe.native.get_station(), "West");
    assert_eq!(probe.native.get_progress(), 0.25);
    probe.cancel("Center", false)?;
    probe.request("West", "queued")?;
    probe.step(0.5, true)?;
    assert_eq!(probe.native.get_station(), "Center");
    assert_eq!(probe.native.get_dwell(), 0.5);
    assert!(probe.native.get_arrival_committed());

    probe.step(0.25, true)?;
    assert_eq!(probe.native.get_dwell(), 0.25);
    probe.step(2.0, true)?;
    assert_eq!(probe.native.get_station(), "Center");
    assert_eq!(probe.native.get_pending(), 2);
    probe.step(2.0, true)?;
    assert_eq!(probe.native.get_station(), "East");
    assert_eq!(probe.native.get_pending(), 1);
    probe.step(0.25, true)?;
    probe.step(2.0, true)?;
    assert_eq!(probe.native.get_station(), "West");
    assert_eq!(
        probe.native.get_events(),
        "West>Center;at Center;Center>East;at East;East>West;at West;"
    );
    Ok(())
}

#[test]
fn invalid_stop_configurations_leave_the_active_leg_and_queue_intact() -> TestResult {
    let mut probe = Probe::new()?;
    probe.request("East", "queued")?;
    probe.request("Center", "queued")?;
    probe.step(0.125, true)?;
    assert!(!probe.native.invoke_reject_duplicate());
    assert_eq!(
        probe.live.invoke("reject-duplicate", &[])?,
        Some(false.into())
    );
    assert!(!probe.native.invoke_configure("Missing".into()));
    assert_eq!(
        probe
            .live
            .invoke("configure", &["Missing".to_owned().into()])?,
        Some(false.into())
    );
    probe.step(f64::NAN, false)?;
    assert_eq!(probe.native.get_progress(), 0.0625);
    assert_eq!(probe.native.get_destination(), "East");
    assert_eq!(probe.native.get_pending(), 1);
    probe.step(2.0, true)?;
    assert_eq!(probe.native.get_station(), "East");
    assert_eq!(probe.native.get_pending(), 1);
    Ok(())
}

struct Relay {
    native: FerryRelay,
    live: Instance,
}

impl Relay {
    fn advance(&mut self, count: i64) -> TestResult {
        self.native.invoke_advance(count);
        self.live.invoke("advance", &[count.into()])?;
        for (name, value) in [
            ("progress", self.native.get_progress()),
            ("flat-rider-x", self.native.get_flat_rider_x()),
            ("depth-rider-x", self.native.get_depth_rider_x()),
            ("cabin-x", self.native.get_cabin_x()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.get("station")?, self.native.get_station().into());
        assert_eq!(
            self.live.get("destination")?,
            self.native.get_destination().into()
        );
        assert_eq!(self.live.get("pending")?, self.native.get_pending().into());
        assert_eq!(self.live.get("visits")?, self.native.get_visits().into());
        assert!(self.native.get_flat_aboard());
        assert!(self.native.get_depth_aboard());
        assert_eq!(self.live.get("flat-aboard")?, true.into());
        assert_eq!(self.live.get("depth-aboard")?, true.into());
        let deck_x = self.native.get_cabin_x();
        assert!((self.native.get_depth_rider_x() - deck_x).abs() < 0.06);
        let map_x = 72.0 + self.native.get_progress() * 220.0;
        assert!((self.native.get_flat_rider_x() - map_x).abs() < 1e-5);
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
}

#[test]
fn actual_platforms_carry_their_riders_through_multiple_queued_docks() -> TestResult {
    let mut relay = Relay {
        native: FerryRelay::new(),
        live: interpret("FerryRelay")?,
    };
    relay.native.set_realtime(false);
    relay.live.set("realtime", false.into())?;
    relay.advance(12)?;
    relay.native.invoke_queue_eastbound();
    relay.live.invoke("queue-eastbound", &[])?;
    relay.advance(15)?;
    assert!(relay.native.get_progress() > 0.2);
    assert_eq!(relay.native.get_destination(), "Center");
    relay.native.invoke_request("West".into());
    relay.live.invoke("request", &["West".to_owned().into()])?;
    relay.advance(21)?;
    assert_eq!(relay.native.get_station(), "Center");
    assert_eq!(relay.native.get_progress(), 0.5);
    assert_eq!(relay.native.get_pending(), 2);
    relay.advance(56)?;
    assert_eq!(relay.native.get_station(), "East");
    relay.advance(106)?;
    assert_eq!(relay.native.get_station(), "West");
    assert_eq!(relay.native.get_progress(), 0.0);
    assert_eq!(relay.native.get_visits(), "Center;East;West;");
    assert_eq!(relay.native.get_pending(), 0);
    Ok(())
}
