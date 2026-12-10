use pulse_relay_ui::{PulseRelay, TriggerZoneProbe};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("pulse-relay.xr"),
        "examples/beacon-relay/pulse-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Relay {
    native: PulseRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        let mut native = PulseRelay::new();
        let live = interpret("PulseRelay")?;
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("entered-2d", self.native.get_entered_2d()),
            ("entered-3d", self.native.get_entered_3d()),
            ("exited-2d", self.native.get_exited_2d()),
            ("exited-3d", self.native.get_exited_3d()),
            ("dwell-2d", self.native.get_dwell_2d()),
            ("dwell-3d", self.native.get_dwell_3d()),
            ("pulses-2d", self.native.get_pulses_2d()),
            ("pulses-3d", self.native.get_pulses_3d()),
            ("health-2d", self.native.get_health_2d()),
            ("health-3d", self.native.get_health_3d()),
            ("shield-2d", self.native.get_shield_2d()),
            ("shield-3d", self.native.get_shield_3d()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.native.get_pulses_2d(), self.native.get_pulses_3d());
        assert_eq!(self.native.get_dwell_2d(), self.native.get_dwell_3d());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn place(&mut self, inside: bool) -> TestResult {
        self.native.invoke_place(inside);
        self.live.invoke("place", &[inside.into()])?;
        self.compare()
    }

    fn advance(&mut self, steps: i64) -> TestResult {
        self.native.invoke_advance(steps);
        self.live.invoke("advance", &[steps.into()])?;
        self.compare()
    }
}

#[test]
fn the_same_tick_schedule_applies_damage_in_2d_and_3d() -> TestResult {
    let mut relay = Relay::new()?;
    relay.place(true)?;
    relay.advance(1)?;
    assert_eq!(relay.native.get_entered_2d(), 1);
    assert_eq!(relay.native.get_dwell_2d(), 0);
    assert_eq!(relay.native.get_pulses_2d(), 0);
    assert!(!relay.native.invoke_sample());
    assert_eq!(relay.live.invoke("sample", &[])?, Some(false.into()));

    relay.advance(5)?;
    assert_eq!(relay.native.get_pulses_2d(), 0);
    relay.advance(1)?;
    assert_eq!(relay.native.get_pulses_2d(), 1);
    assert_eq!(relay.native.get_shield_2d(), 9);
    relay.advance(24)?;
    assert_eq!(relay.native.get_pulses_2d(), 3);
    assert_eq!(relay.native.get_shield_2d(), 0);
    assert_eq!(relay.native.get_health_2d(), 51);

    relay.place(false)?;
    relay.advance(12)?;
    assert_eq!(relay.native.get_exited_2d(), 1);
    assert_eq!(relay.native.get_pulses_2d(), 3);
    assert!(!relay.native.get_in_zone_2d());
    Ok(())
}

#[test]
fn skipped_steps_restart_dwell_and_zero_repeat_is_one_shot() -> TestResult {
    let mut relay = Relay::new()?;
    relay.place(true)?;
    relay.advance(4)?;
    relay.native.invoke_skip(40);
    relay.live.invoke("skip", &[40_i64.into()])?;
    relay.advance(1)?;
    assert_eq!(relay.native.get_entered_2d(), 2);
    assert_eq!(relay.native.get_exited_2d(), 1);
    assert_eq!(relay.native.get_dwell_2d(), 0);
    assert_eq!(relay.native.get_pulses_2d(), 0);

    relay.native.set_delay_ticks(0);
    relay.live.set("delay-ticks", 0_i64.into())?;
    relay.native.set_repeat_ticks(0);
    relay.live.set("repeat-ticks", 0_i64.into())?;
    relay.advance(1)?;
    assert_eq!(relay.native.get_pulses_2d(), 0);
    relay.native.set_zone_enabled(false);
    relay.live.set("zone-enabled", false.into())?;
    relay.advance(1)?;
    assert_eq!(relay.native.get_exited_2d(), 2);
    relay.native.set_zone_enabled(true);
    relay.live.set("zone-enabled", true.into())?;
    relay.advance(40)?;
    assert_eq!(relay.native.get_entered_2d(), 3);
    assert_eq!(relay.native.get_pulses_2d(), 1);
    Ok(())
}

#[test]
fn invalid_rosters_are_atomic_and_sensor_switches_publish_exits_first() -> TestResult {
    let mut native = TriggerZoneProbe::new();
    let live = interpret("TriggerZoneProbe")?;
    native.invoke_initialize();
    live.invoke("initialize", &[])?;
    for (index, (accepted, expected)) in [
        (true, "enter:first;enter:second;pulse:first;pulse:second;"),
        (false, ""),
        (
            true,
            "exit:first;exit:second;enter:first;enter:second;pulse:first;pulse:second;",
        ),
        (
            true,
            "exit:first;exit:second;enter:first;enter:second;pulse:first;pulse:second;",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        match index {
            1 | 2 => {
                let duplicate = index == 1;
                native.invoke_replace(duplicate);
                live.invoke("replace", &[duplicate.into()])?;
            }
            3 => {
                native.invoke_switch_sensor();
                live.invoke("switch-sensor", &[])?;
            }
            _ => {}
        }
        assert_eq!(native.invoke_step(), accepted);
        assert_eq!(live.invoke("step", &[])?, Some(accepted.into()));
        assert_eq!(native.get_batch(), expected);
        assert_eq!(live.get("batch")?, native.get_batch().into());
        assert_eq!(native.get_occupants(), 2);
        assert_eq!(live.get("occupants")?, 2_i64.into());
        assert_eq!(native.get_nested_resets(), 0);
        assert_eq!(live.get("nested-resets")?, 0_i64.into());
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
