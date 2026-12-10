use echo_relay_ui::{EchoRelay, RadialPulseProbe};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("echo-relay.xr"),
        "examples/relay-outpost/echo-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Relay {
    native: EchoRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: EchoRelay::new(),
            live: interpret("EchoRelay")?,
        })
    }

    fn emit(&mut self, breach: bool) -> TestResult {
        self.native.invoke_emit(breach);
        self.live.invoke("emit", &[breach.into()])?;
        for (name, value) in [
            ("flat-near", self.native.get_flat_near()),
            ("flat-far", self.native.get_flat_far()),
            ("depth-near", self.native.get_depth_near()),
            ("depth-far", self.native.get_depth_far()),
            ("pushes-ready", self.native.get_pushes_ready()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        for (name, value) in [
            ("flat-order", self.native.get_flat_order()),
            ("depth-order", self.native.get_depth_order()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(
            self.live.get("shielded")?,
            self.native.get_shielded().into()
        );
        assert_eq!(
            self.live.get("flat-far-x")?,
            self.native.get_flat_far_x().into()
        );
        assert_eq!(
            self.live.get("depth-far-x")?,
            self.native.get_depth_far_x().into()
        );
        assert_eq!(self.native.get_flat_near(), self.native.get_depth_near());
        assert_eq!(self.native.get_flat_far(), self.native.get_depth_far());
        assert_eq!(self.native.get_flat_order(), self.native.get_depth_order());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn cover(&mut self, enabled: bool) -> TestResult {
        self.native.invoke_cover(enabled);
        self.live.invoke("cover", &[enabled.into()])?;
        Ok(())
    }

    fn next_falloff(&mut self) -> TestResult {
        self.native.invoke_next_falloff();
        self.live.invoke("next-falloff", &[])?;
        Ok(())
    }
}

#[test]
fn distance_falloff_and_cover_move_the_same_targets_in_2d_and_3d() -> TestResult {
    let mut relay = Relay::new()?;
    relay.emit(false)?;
    let blocked_flat = relay.native.get_flat_far_x();
    let blocked_depth = relay.native.get_depth_far_x();
    assert_eq!(relay.native.get_flat_near(), 83);
    assert_eq!(relay.native.get_flat_far(), 0);
    assert_eq!(relay.native.get_flat_order(), "near;");

    relay.cover(false)?;
    relay.emit(false)?;
    assert_eq!(relay.native.get_flat_far(), 29);
    assert!(relay.native.get_flat_far_x() > blocked_flat + 0.1);
    assert!(relay.native.get_depth_far_x() > blocked_depth + 0.1);
    relay.next_falloff()?;
    relay.emit(false)?;
    assert_eq!(relay.native.get_flat_near(), 93);
    assert_eq!(relay.native.get_flat_far(), 20);
    relay.next_falloff()?;
    relay.emit(false)?;
    assert_eq!(relay.native.get_flat_near(), 100);
    assert_eq!(relay.native.get_flat_far(), 100);
    Ok(())
}

#[test]
fn destroying_cover_changes_the_next_pulse_and_preserves_the_inflight_batch() -> TestResult {
    let mut relay = Relay::new()?;
    relay.emit(true)?;
    assert_eq!(relay.native.get_flat_order(), "cover;near;");
    assert_eq!(relay.native.get_flat_far(), 0);
    assert_eq!(relay.native.get_pushes_ready(), 2);
    assert!(!relay.native.get_shielded());

    relay.emit(false)?;
    assert_eq!(relay.native.get_flat_order(), "near;far;");
    assert_eq!(relay.native.get_flat_far(), 29);
    relay.cover(true)?;
    relay.emit(false)?;
    assert!(relay.native.get_shielded());
    assert_eq!(relay.native.get_flat_order(), "near;");
    Ok(())
}

#[test]
fn source_sensors_groups_and_boundary_are_filtered_and_invalid_pulses_keep_hits() -> TestResult {
    let mut native = RadialPulseProbe::new();
    let live = interpret("RadialPulseProbe")?;
    native.invoke_prepare();
    live.invoke("prepare", &[])?;
    for (ignore_source, mask, accepted, batch, count, pushed, strength, impulse_x) in [
        (false, 1_i64, true, "center;mobile;fixed;", 3, 1, 1.0, 0.0),
        (true, 1, true, "mobile;fixed;", 2, 1, 0.5, 2.0),
        (false, -1, false, "", 2, 0, 0.5, 2.0),
        (false, 0, true, "", 0, 0, 0.0, 0.0),
    ] {
        assert_eq!(native.invoke_sample(ignore_source, mask), accepted);
        assert_eq!(
            live.invoke("sample", &[ignore_source.into(), mask.into()])?,
            Some(accepted.into())
        );
        assert_eq!(native.get_batch(), batch);
        assert_eq!(native.get_count(), count);
        assert_eq!(native.get_pushed(), pushed);
        assert_eq!(native.get_first_strength(), strength);
        assert_eq!(native.get_first_impulse_x(), impulse_x);
        assert_eq!(live.get("batch")?, native.get_batch().into());
        assert_eq!(live.get("count")?, count.into());
        assert_eq!(live.get("pushed")?, pushed.into());
        assert_eq!(live.get("first-strength")?, strength.into());
        assert_eq!(live.get("first-impulse-x")?, impulse_x.into());
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
