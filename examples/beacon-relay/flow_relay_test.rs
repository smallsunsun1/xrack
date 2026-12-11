use flow_relay_ui::{FlowFieldProbe, FlowRelay, GridTrafficProbe};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("flow-relay.xr"),
        "examples/beacon-relay/flow-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Relay {
    native: FlowRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        let mut native = FlowRelay::new();
        let live = interpret("FlowRelay")?;
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("gate-next", self.native.get_gate_next()),
            ("lead-cell", self.native.get_lead_cell()),
            ("second-cell", self.native.get_second_cell()),
            ("traffic-waits", self.native.get_traffic_waits()),
            ("delivered", self.native.get_delivered()),
            ("north-delivered", self.native.get_north_delivered()),
            ("south-delivered", self.native.get_south_delivered()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(
            self.live.get("gate-closed")?,
            self.native.get_gate_closed().into()
        );
        assert_eq!(
            self.live.get("rough-gate")?,
            self.native.get_rough_gate().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn gate(&mut self, accepted: bool) -> TestResult {
        assert_eq!(self.native.invoke_toggle_gate(), accepted);
        assert_eq!(self.live.invoke("toggle-gate", &[])?, Some(accepted.into()));
        self.compare()
    }

    fn rough(&mut self) -> TestResult {
        self.native.invoke_toggle_rough();
        self.live.invoke("toggle-rough", &[])?;
        self.compare()
    }

    fn advance(&mut self, steps: i64) -> TestResult {
        self.native.invoke_advance(steps);
        self.live.invoke("advance", &[steps.into()])?;
        self.compare()
    }
}

#[test]
fn editing_gate_cells_and_costs_updates_the_shared_field_in_both_backends() -> TestResult {
    let mut relay = Relay::new()?;
    assert_eq!(relay.native.get_gate_next(), 13);
    relay.gate(true)?;
    assert_eq!(relay.native.get_gate_next(), 21);
    relay.advance(42)?;
    assert_eq!(relay.native.get_north_delivered(), 4);

    relay.gate(true)?;
    assert_eq!(relay.native.get_gate_next(), 13);
    relay.rough()?;
    assert_eq!(relay.native.get_gate_next(), 21);
    assert!(!relay.native.get_gate_closed());
    relay.rough()?;
    assert_eq!(relay.native.get_gate_next(), 13);
    Ok(())
}

#[test]
fn multiple_exits_split_one_shared_rover_dispatch() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_toggle_exits();
    relay.live.invoke("toggle-exits", &[])?;
    relay.advance(4)?;
    assert_eq!(relay.native.get_lead_cell(), 13);
    relay.gate(false)?;
    relay.advance(25)?;
    assert_eq!(relay.native.get_north_delivered(), 2);
    assert_eq!(relay.native.get_south_delivered(), 2);
    Ok(())
}

#[test]
fn flow_results_are_independently_editable_snapshots() -> TestResult {
    let mut native = FlowFieldProbe::new();
    let live = interpret("FlowFieldProbe")?;
    native.invoke_exercise();
    live.invoke("exercise", &[])?;
    assert_eq!(native.get_edited(), 77);
    assert_eq!(native.get_independent(), 1);
    assert_eq!(live.get("edited")?, 77_i64.into());
    assert_eq!(live.get("independent")?, 1_i64.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn flow_rovers_yield_then_follow_into_the_cell_freed_in_the_same_step() -> TestResult {
    let mut relay = Relay::new()?;
    relay.advance(1)?;
    assert_eq!(relay.native.get_lead_cell(), 10);
    assert_eq!(relay.native.get_second_cell(), 19);
    assert!(relay.native.get_traffic_waits() > 0);
    relay.advance(1)?;
    // The third rover wins cell 11 on this tick, so the first two stay behind it.
    assert_eq!(relay.native.get_lead_cell(), 10);
    assert_eq!(relay.native.get_second_cell(), 19);
    relay.advance(1)?;
    assert_eq!(relay.native.get_lead_cell(), 11);
    assert_eq!(relay.native.get_second_cell(), 10);
    Ok(())
}

struct TrafficProbe {
    native: GridTrafficProbe,
    live: Instance,
}

impl TrafficProbe {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: GridTrafficProbe::new(),
            live: interpret("GridTrafficProbe")?,
        })
    }

    fn run(&mut self, scenario: i64, accepted: bool, trace: &str) -> TestResult {
        assert_eq!(self.native.invoke_run(scenario), accepted);
        assert_eq!(
            self.live.invoke("run", &[scenario.into()])?,
            Some(accepted.into())
        );
        assert_eq!(self.native.get_trace(), trace);
        assert_eq!(self.live.get("trace")?, trace.to_owned().into());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }
}

#[test]
fn a_convoy_moves_into_free_space_and_stops_when_the_last_cell_is_occupied() -> TestResult {
    let mut probe = TrafficProbe::new()?;
    probe.run(0, true, "A:5:move;B:6:move;C:7:move;")?;
    probe.run(2, true, "A:4:occupied;B:5:occupied;C:6:stay;")?;
    probe.run(8, true, "A:3:invalid;B:7:invalid;")?;
    Ok(())
}

#[test]
fn reservations_rotate_equal_priority_and_invalid_rosters_leave_the_snapshot_intact() -> TestResult
{
    let mut probe = TrafficProbe::new()?;
    probe.run(1, true, "A:5:move;B:6:claimed;")?;
    probe.run(7, false, "A:5:move;B:6:claimed;")?;
    probe.run(10, false, "A:5:move;B:6:claimed;")?;
    probe.run(1, true, "A:4:claimed;B:5:move;")?;
    probe.run(9, true, "A:4:claimed;B:5:move;")?;
    Ok(())
}

#[test]
fn swaps_are_rejected_and_longer_rotations_are_opt_in() -> TestResult {
    let mut probe = TrafficProbe::new()?;
    probe.run(3, true, "A:4:cycle;B:5:cycle;")?;
    probe.run(4, true, "A:0:cycle;B:1:cycle;C:5:cycle;D:4:cycle;")?;
    probe.native.set_rotations(true);
    probe.live.set("rotations", true.into())?;
    probe.run(4, true, "A:1:move;B:5:move;C:4:move;D:0:move;")?;
    probe.run(3, true, "A:4:cycle;B:5:cycle;")?;
    Ok(())
}

#[test]
fn diagonal_steps_respect_both_corners_and_prevent_crossing_paths() -> TestResult {
    let mut probe = TrafficProbe::new()?;
    probe.run(5, true, "A:0:invalid;B:1:invalid;")?;
    probe.native.set_diagonals(true);
    probe.live.set("diagonals", true.into())?;
    probe.run(5, true, "A:0:crossing;B:4:move;")?;
    probe.native.set_closed_cell(1);
    probe.live.set("closed-cell", 1_i64.into())?;
    probe.run(6, true, "A:0:wall;")?;
    Ok(())
}
