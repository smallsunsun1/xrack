use turn_relay_ui::{
    GridAimProbe, GridBoardProbe, GridContactProbe, GridRouteProbe, GridTerrainProbe,
    GridTurnPlannerProbe, ReachProbe, TurnProbe, TurnRelay,
};
use xrack_interpreter::{HostValue, Instance, Program};
use xrack_runtime::{Length, Point2D, Point3D};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let source = "examples/beacon-relay/turn-relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("turn-relay.xr"), source, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, source, None)?;
    Ok(program.create(name)?)
}

fn reach_costs(live: &Instance) -> TestResult<Vec<i64>> {
    int_model(live, "reachable")
}

fn int_model(live: &Instance, name: &str) -> TestResult<Vec<i64>> {
    match live.get(name)? {
        HostValue::IntList(values) => Ok(values),
        HostValue::IntModel(model) => Ok(model.snapshot()),
        _ => Err(format!("{name} must be an integer model").into()),
    }
}

fn string_result(live: &Instance, name: &str) -> TestResult<Vec<String>> {
    match live.invoke(name, &[])? {
        Some(HostValue::StringList(values)) => Ok(values),
        Some(HostValue::StringModel(model)) => Ok(model.snapshot()),
        _ => Err(format!("{name} must return a list of strings").into()),
    }
}

struct Probe {
    native: TurnProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        let mut probe = Self {
            native: TurnProbe::new(),
            live: interpret("TurnProbe")?,
        };
        let started = probe.native.invoke_start(false);
        probe.check("start", &[false.into()], started, true)?;
        Ok(probe)
    }

    fn check(&self, name: &str, args: &[HostValue], native: bool, expected: bool) -> TestResult {
        assert_eq!(native, expected, "{name}");
        assert_eq!(self.live.invoke(name, args)?, Some(expected.into()));
        for (key, value) in [
            ("round", self.native.get_round()),
            ("ticket", self.native.get_ticket()),
            ("remaining", self.native.get_remaining()),
            ("budget", self.native.get_budget()),
            ("observed-budget", self.native.get_observed_budget()),
        ] {
            assert_eq!(self.live.get(key)?, value.into(), "{key}");
        }
        assert_eq!(self.live.get("id")?, self.native.get_id().into());
        assert_eq!(self.live.get("log")?, self.native.get_log().into());
        assert!(!self.native.get_event_queued());
        assert_eq!(self.live.get("event-queued")?, false.into());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn end(&mut self, ticket: i64, expected: bool) -> TestResult {
        let ended = self.native.invoke_end(ticket);
        self.check("end", &[ticket.into()], ended, expected)
    }

    fn end_active(&mut self) -> TestResult {
        self.end(self.native.get_ticket(), true)
    }

    fn spend(&mut self, ticket: i64, cost: i64, expected: bool) -> TestResult {
        let spent = self.native.invoke_spend(ticket, cost);
        self.check("spend", &[ticket.into(), cost.into()], spent, expected)
    }

    fn queue(
        &mut self,
        ticket: i64,
        participant: &str,
        effect: (&str, i64, i64),
        cost: i64,
        expected: bool,
    ) -> TestResult {
        let (id, adjustment, count) = effect;
        let queued = self.native.invoke_queue(
            ticket,
            participant.into(),
            id.into(),
            adjustment,
            count,
            cost,
        );
        self.check(
            "queue",
            &[
                ticket.into(),
                participant.to_owned().into(),
                id.to_owned().into(),
                adjustment.into(),
                count.into(),
                cost.into(),
            ],
            queued,
            expected,
        )
    }

    fn pending(&mut self, participant: &str, id: &str, count: i64) -> TestResult {
        assert_eq!(
            self.native.invoke_pending(participant.into(), id.into()),
            count
        );
        assert_eq!(
            self.live.invoke(
                "pending",
                &[participant.to_owned().into(), id.to_owned().into()]
            )?,
            Some(count.into())
        );
        Ok(())
    }

    fn join(&mut self, id: &str, initiative: i64, expected: bool) -> TestResult {
        let joined = self.native.invoke_join(id.into(), initiative);
        self.check(
            "join",
            &[id.to_owned().into(), initiative.into()],
            joined,
            expected,
        )
    }

    fn remove(&mut self, id: &str) -> TestResult {
        let removed = self.native.invoke_remove(id.into());
        self.check("remove", &[id.to_owned().into()], removed, true)
    }
}

#[test]
fn initiative_ties_keep_roster_order_and_tickets_expire_after_each_turn() -> TestResult {
    let mut probe = Probe::new()?;
    assert_eq!(probe.native.get_id(), "b");
    let first = probe.native.get_ticket();
    probe.spend(first, 2, true)?;
    probe.spend(first, 2, false)?;
    probe.spend(first, -1, false)?;
    assert_eq!(probe.native.get_remaining(), 1);

    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "c");
    let zero_budget = probe.native.get_ticket();
    probe.spend(zero_budget, 0, true)?;
    probe.spend(zero_budget, 1, false)?;
    probe.end(first, false)?;

    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "a");
    assert_eq!(probe.native.get_remaining(), 2);
    probe.end_active()?;
    assert_eq!(probe.native.get_round(), 2);
    assert_eq!(probe.native.get_id(), "b");
    assert_eq!(probe.native.get_remaining(), 3);
    probe.spend(first, 1, false)?;
    assert_eq!(probe.native.get_log(), "1:b;1:c;1:a;2:b;");
    Ok(())
}

#[test]
fn arrivals_wait_for_the_next_round_and_removals_keep_turn_order_consistent() -> TestResult {
    let mut probe = Probe::new()?;
    let retired = probe.native.get_ticket();
    probe.join("late", 100, true)?;
    probe.join("a", 100, false)?;
    probe.remove("b")?;
    assert_eq!(probe.native.get_id(), "c");
    probe.end(retired, false)?;

    let rejected = probe.native.invoke_start(true);
    probe.check("start", &[true.into()], rejected, false)?;
    assert_eq!(probe.native.get_id(), "c");
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "a");
    probe.end_active()?;
    assert_eq!(probe.native.get_round(), 2);
    assert_eq!(probe.native.get_id(), "late");

    probe.remove("a")?;
    probe.remove("c")?;
    probe.remove("late")?;
    assert_eq!(probe.native.get_ticket(), 0);
    probe.join("b", 0, true)?;
    assert_eq!(probe.native.get_round(), 3);
    assert_eq!(probe.native.get_id(), "b");
    probe.spend(retired, 1, false)?;
    Ok(())
}

#[test]
fn scheduled_budget_effects_refresh_and_expire_on_their_own_participants_turns() -> TestResult {
    let mut probe = Probe::new()?;
    let ticket = probe.native.get_ticket();
    probe.queue(ticket, "a", ("slow", -1, 1), 1, true)?;
    probe.queue(ticket, "a", ("slow", -4, 2), 1, true)?;
    probe.queue(ticket, "a", ("boost", 4, 1), 1, true)?;
    assert_eq!(
        (probe.native.get_budget(), probe.native.get_remaining()),
        (3, 0)
    );
    probe.pending("a", "slow", 2)?;
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "c");
    probe.queue(ticket, "a", ("boost", 200, 1), 0, false)?;
    let other_ticket = probe.native.get_ticket();
    probe.queue(other_ticket, "c", ("slow", 2, 1), 0, true)?;
    assert_eq!(probe.native.get_remaining(), 0);

    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "a");
    assert_eq!(probe.native.get_remaining(), 4);
    assert_eq!(probe.native.get_observed_budget(), 4);
    probe.pending("a", "slow", 1)?;
    probe.pending("a", "boost", 0)?;
    probe.pending("c", "slow", 1)?;
    probe.end_active()?;
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "c");
    assert_eq!(probe.native.get_budget(), 2);
    probe.pending("c", "slow", 0)?;
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "a");
    assert_eq!(probe.native.get_remaining(), 0);
    probe.pending("a", "slow", 0)?;
    for _ in 0..3 {
        probe.end_active()?;
    }
    assert_eq!(probe.native.get_id(), "a");
    assert_eq!(probe.native.get_remaining(), 2);
    Ok(())
}

#[test]
fn budget_effects_saturate_and_disappear_when_a_participant_leaves_or_the_match_restarts()
-> TestResult {
    let mut probe = Probe::new()?;
    let ticket = probe.native.get_ticket();
    probe.queue(ticket, "missing", ("bonus", 9, 1), 1, false)?;
    probe.queue(ticket, "c", ("", 5, 1), 1, false)?;
    probe.queue(ticket, "c", ("zero", 5, 0), 1, false)?;
    probe.queue(ticket, "c", ("cost", 5, 1), 4, false)?;
    probe.queue(ticket, "c", ("refund", 5, 1), -1, false)?;
    assert_eq!(probe.native.get_remaining(), 3);
    probe.pending("c", "cost", 0)?;
    probe.queue(ticket, "c", ("bonus", i64::MAX, 2), 0, true)?;
    probe.queue(ticket, "c", ("extra", 1, 1), 0, true)?;
    probe.queue(ticket, "a", ("minus", i64::MIN, 1), 0, true)?;
    probe.end_active()?;
    assert_eq!(probe.native.get_budget(), i64::MAX);
    let charged = probe.native.get_ticket();
    probe.spend(charged, i64::MAX, true)?;
    assert_eq!(probe.native.get_remaining(), 0);
    probe.end_active()?;
    assert_eq!(probe.native.get_budget(), 0);
    probe.remove("c")?;
    probe.join("c", 4, true)?;
    probe.pending("c", "bonus", 0)?;

    let before_restart = probe.native.get_ticket();
    probe.queue(before_restart, "b", ("charge", 5, 1), 0, true)?;
    let restarted = probe.native.invoke_start(false);
    probe.check("start", &[false.into()], restarted, true)?;
    assert_eq!(probe.native.get_budget(), 3);
    probe.pending("b", "charge", 0)?;
    probe.queue(before_restart, "b", ("charge", 5, 1), 0, false)?;
    Ok(())
}

struct Relay {
    native: TurnRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        let mut native = TurnRelay::new();
        let live = interpret("TurnRelay")?;
        native.set_autoplay(false);
        live.set("autoplay", false.into())?;
        assert!(native.invoke_initialize());
        assert_eq!(live.invoke("initialize", &[])?, Some(true.into()));
        Ok(Self { native, live })
    }

    fn check(
        &self,
        name: &str,
        arguments: &[HostValue],
        native: bool,
        expected: bool,
    ) -> TestResult {
        assert_eq!(native, expected, "{name}");
        assert_eq!(self.live.invoke(name, arguments)?, Some(expected.into()));
        for (key, value) in [
            ("round", self.native.get_round()),
            ("points", self.native.get_points()),
            ("pilot", self.native.get_pilot()),
            ("scout", self.native.get_scout()),
            ("history-count", self.native.get_history_count()),
            ("stage-columns", self.native.get_stage_columns()),
            ("stage-rows", self.native.get_stage_rows()),
        ] {
            assert_eq!(self.live.get(key)?, value.into(), "{key}");
        }
        assert_eq!(
            self.live.get("active-id")?,
            self.native.get_active_id().into()
        );
        assert_eq!(self.live.get("winner")?, self.native.get_winner().into());
        assert_eq!(
            self.live.get("scenario-id")?,
            self.native.get_scenario_id().into()
        );
        assert_eq!(self.live.get("moving")?, self.native.get_moving().into());
        assert_eq!(
            self.live.get("can-undo")?,
            self.native.get_can_undo().into()
        );
        assert_eq!(
            self.live.get("can-redo")?,
            self.native.get_can_redo().into()
        );
        assert_eq!(
            self.live.get("scout-jammed")?,
            self.native.get_scout_jammed().into()
        );
        assert_eq!(
            self.live.get("jam-enabled")?,
            self.native.get_jam_enabled().into()
        );
        assert_eq!(
            self.live.get("pilot-charged")?,
            self.native.get_pilot_charged().into()
        );
        assert_eq!(
            self.live.get("charge-enabled")?,
            self.native.get_charge_enabled().into()
        );
        assert_eq!(
            self.live.get("gate-open")?,
            self.native.get_gate_open().into()
        );
        assert_eq!(
            self.live.get("gate-enabled")?,
            self.native.get_gate_enabled().into()
        );
        assert_eq!(
            self.live.get("pilot-map-position")?,
            HostValue::Point2D(self.native.get_pilot_map_position()),
        );
        assert_eq!(
            self.live.get("pilot-world-position")?,
            HostValue::Point3D(self.native.get_pilot_world_position()),
        );
        assert_eq!(reach_costs(&self.live)?, self.native.get_reachable());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn move_pilot(&mut self, x: i64, y: i64, expected: bool) -> TestResult {
        let moved = self.native.invoke_move_pilot(x, y);
        self.check("move-pilot", &[x.into(), y.into()], moved, expected)?;
        self.drain_movement()
    }

    fn move_to(&mut self, cell: i64, expected: bool) -> TestResult {
        self.plan(cell, expected)?;
        self.drain_movement()
    }

    fn plan(&mut self, cell: i64, expected: bool) -> TestResult {
        let moved = self.native.invoke_move_to(cell);
        self.check("move-to", &[cell.into()], moved, expected)
    }

    fn step(&mut self) -> TestResult {
        let advanced = self.native.invoke_step_movement();
        self.check("step-movement", &[], advanced, true)
    }

    fn drain_movement(&mut self) -> TestResult {
        for _ in 0..80 {
            if !self.native.get_moving() {
                return Ok(());
            }
            self.step()?;
        }
        Err("grid movement did not settle".into())
    }

    fn pass(&mut self) -> TestResult {
        let ended = self.native.invoke_end_pilot();
        self.check("end-pilot", &[], ended, true)
    }

    fn scout(&mut self) -> TestResult {
        let moved = self.native.invoke_scout_step();
        self.check("scout-step", &[], moved, true)?;
        self.drain_movement()
    }

    fn undo(&mut self, expected: bool) -> TestResult {
        let accepted = self.native.invoke_undo_game();
        self.check("undo-game", &[], accepted, expected)
    }

    fn redo(&mut self, expected: bool) -> TestResult {
        let accepted = self.native.invoke_redo_game();
        self.check("redo-game", &[], accepted, expected)
    }
}

#[test]
fn only_legal_moves_cost_points_and_the_pilot_can_claim_the_signal() -> TestResult {
    let mut relay = Relay::new()?;
    relay.move_pilot(-1, 0, false)?;
    assert_eq!(relay.native.get_points(), 3);
    for _ in 0..3 {
        relay.move_pilot(1, 0, true)?;
    }
    assert_eq!(relay.native.get_pilot(), 20);
    assert_eq!(relay.native.get_points(), 0);
    relay.move_pilot(1, 0, false)?;

    relay.pass()?;
    assert_eq!(relay.native.get_active_id(), "Scout");
    relay.move_pilot(1, 0, false)?;
    relay.scout()?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(relay.native.get_round(), 2);
    assert_eq!(relay.native.get_points(), 3);
    relay.move_pilot(1, 0, true)?;
    let won = relay.native.invoke_claim("Pilot".into());
    relay.check("claim", &["Pilot".to_owned().into()], won, true)?;
    assert_eq!(relay.native.get_winner(), "Pilot");
    relay.move_pilot(-1, 0, false)?;
    Ok(())
}

#[test]
fn the_scout_can_use_the_same_rules_to_win() -> TestResult {
    let mut relay = Relay::new()?;
    relay.pass()?;
    for _ in 0..20 {
        if !relay.native.get_winner().is_empty() {
            break;
        }
        if relay.native.get_active_id() == "Scout" {
            relay.scout()?;
        } else {
            relay.pass()?;
        }
    }
    assert_eq!(relay.native.get_scout(), 21);
    assert_eq!(relay.native.get_winner(), "Scout");
    Ok(())
}

#[test]
fn movement_range_and_selected_destination_share_the_same_terrain_costs() -> TestResult {
    let mut relay = Relay::new()?;
    let costs = reach_costs(&relay.live)?;
    assert_eq!(costs[17], 0);
    assert_eq!(costs[20], 3);
    assert_eq!(costs[25], 2);
    assert_eq!(costs[33], -1, "the scout occupies this cell");
    relay.move_to(33, false)?;
    relay.move_to(21, false)?;
    relay.move_to(25, true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (25, 1)
    );
    relay.move_to(18, false)?;
    relay.move_to(26, true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (26, 0)
    );
    relay.pass()?;
    assert!(reach_costs(&relay.live)?.is_empty());
    relay.move_to(18, false)?;
    Ok(())
}

#[test]
fn movement_range_reads_in_place_edits_and_returns_detached_snapshots() -> TestResult {
    let mut native = ReachProbe::new();
    let live = interpret("ReachProbe")?;
    assert_eq!(native.get_reachable(), [0, 1, 2]);
    assert_eq!(reach_costs(&live)?, [0, 1, 2]);
    native.invoke_block_middle();
    live.invoke("block-middle", &[])?;
    for (name, value, expected) in [
        ("before-wall", native.get_before_wall(), 2),
        ("after-wall", native.get_after_wall(), -1),
    ] {
        assert_eq!(value, expected);
        assert_eq!(live.get(name)?, expected.into());
    }
    assert_eq!(native.get_reachable(), [0, -1, -1]);
    assert_eq!(reach_costs(&live)?, native.get_reachable());
    Ok(())
}

#[test]
fn turns_charge_each_entered_cell_and_use_the_same_intermediate_pose_in_2d_and_3d() -> TestResult {
    let mut relay = Relay::new()?;
    let origin = relay.native.get_pilot_map_position();
    let world_origin = relay.native.get_pilot_world_position();
    relay.plan(20, true)?;
    assert!(relay.native.get_moving());
    assert_eq!(relay.native.get_pilot(), 17);
    assert_eq!(relay.native.get_points(), 3);
    let ended = relay.native.invoke_end_pilot();
    relay.check("end-pilot", &[], ended, false)?;
    relay.plan(25, false)?;
    for _ in 0..5 {
        relay.step()?;
    }
    assert_eq!(relay.native.get_pilot(), 17);
    assert_eq!(relay.native.get_points(), 3);
    assert_eq!(relay.native.get_pilot_map_position().x.0 - origin.x.0, 16.0);
    assert_eq!(
        relay.native.get_pilot_world_position().x - world_origin.x,
        0.5
    );
    for _ in 0..5 {
        relay.step()?;
    }
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (18, 2)
    );
    assert!(relay.native.get_moving());
    relay.drain_movement()?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (20, 0)
    );
    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    relay.plan(20, true)?;
    relay.step()?;
    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    let advanced = relay.native.invoke_step_movement();
    relay.check("step-movement", &[], advanced, false)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (17, 3)
    );
    Ok(())
}

#[test]
fn grid_route_keeps_a_snapshot_and_stops_at_the_last_entered_cell() -> TestResult {
    let mut native = GridRouteProbe::new();
    let live = interpret("GridRouteProbe")?;
    let both = |name: &str, arguments: &[HostValue], result: bool, expected: bool| -> TestResult {
        assert_eq!(result, expected, "{name}");
        assert_eq!(live.invoke(name, arguments)?, Some(expected.into()));
        Ok(())
    };
    both("begin", &[true.into()], native.invoke_begin(true), false)?;
    both("begin", &[false.into()], native.invoke_begin(false), true)?;
    native.set_initial(99);
    live.set("initial", 99.into())?;
    native.invoke_rewrite_destination();
    live.invoke("rewrite-destination", &[])?;
    both("step", &[], native.invoke_step(), true)?;
    assert_eq!(native.get_cell(), 5);
    assert_eq!(native.get_progress(), 0.25);
    assert_eq!(live.get("progress")?, 0.25.into());
    for _ in 0..3 {
        both("step", &[], native.invoke_step(), true)?;
    }
    assert_eq!(native.get_target(), 7);
    assert_eq!(live.get("target")?, 7_i64.into());
    assert!(!native.get_reentrant());
    assert_eq!(live.get("reentrant")?, false.into());
    both("step", &[], native.invoke_step(), true)?;
    native.set_blocked(7);
    live.set("blocked", 7_i64.into())?;
    both("step", &[], native.invoke_step(), true)?;
    assert_eq!(native.get_cell(), 4);
    assert_eq!(live.get("cell")?, 4_i64.into());
    assert!(!native.get_moving());
    assert_eq!(live.get("moving")?, false.into());
    assert_eq!(native.get_events(), "5>4:4;blocked:4>7;");
    assert_eq!(live.get("events")?, native.get_events().into());
    both("step", &[], native.invoke_step(), false)?;
    both("place", &[5_i64.into()], native.invoke_place(5), true)?;
    both("begin", &[false.into()], native.invoke_begin(false), true)?;
    both("step", &[], native.invoke_step(), true)?;
    both("cancel", &[], native.invoke_cancel(), true)?;
    both("cancel", &[], native.invoke_cancel(), false)?;
    assert_eq!(native.get_cell(), 5);
    assert_eq!(live.get("cell")?, 5_i64.into());
    assert_eq!(native.get_events(), "5>4:4;blocked:4>7;cancelled:5;");
    assert_eq!(live.get("events")?, native.get_events().into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn grid_aim_reacts_to_wall_edits_and_distinguishes_range_and_invalid_cells() -> TestResult {
    let mut native = GridAimProbe::new();
    let live = interpret("GridAimProbe")?;
    let check = |native: &GridAimProbe, state: &str, distance: i64| -> TestResult {
        assert_eq!(native.get_state(), state);
        assert_eq!(native.get_distance(), distance);
        assert_eq!(live.get("state")?, state.to_owned().into());
        assert_eq!(live.get("distance")?, distance.into());
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    check(&native, "occluded", 2)?;
    native.invoke_set_wall(1, false);
    live.invoke("set-wall", &[1_i64.into(), false.into()])?;
    check(&native, "clear", 2)?;

    native.set_limit(1);
    live.set("limit", 1_i64.into())?;
    check(&native, "out of range", 2)?;
    native.set_target(0);
    live.set("target", 0_i64.into())?;
    check(&native, "too close", 0)?;
    native.set_target(8);
    live.set("target", 8_i64.into())?;
    check(&native, "invalid", -1)?;

    native.set_limit(3);
    live.set("limit", 3_i64.into())?;
    native.set_target(4);
    live.set("target", 4_i64.into())?;
    check(&native, "clear", 2)?;
    for cell in [1_i64, 3] {
        native.invoke_set_wall(cell, true);
        live.invoke("set-wall", &[cell.into(), true.into()])?;
    }
    check(&native, "occluded", 2)?;
    native.set_source(4);
    live.set("source", 4_i64.into())?;
    native.set_target(0);
    live.set("target", 0_i64.into())?;
    check(&native, "occluded", 2)
}

#[test]
fn a_clear_signal_spends_pilot_points_once_and_reduces_only_the_next_scout_turn() -> TestResult {
    let mut relay = Relay::new()?;
    assert!(relay.native.get_jam_enabled());
    let jammed = relay.native.invoke_jam();
    relay.check("jam", &[], jammed, true)?;
    assert!(relay.native.get_scout_jammed());
    assert_eq!(relay.native.get_points(), 1);
    let duplicate = relay.native.invoke_jam();
    relay.check("jam", &[], duplicate, false)?;
    assert_eq!(relay.native.get_points(), 1);
    relay.pass()?;
    let wrong_turn = relay.native.invoke_jam();
    relay.check("jam", &[], wrong_turn, false)?;
    assert_eq!(relay.native.get_points(), 1);
    let start = relay.native.get_scout();
    relay.scout()?;
    let destination = relay.native.get_scout();
    assert_eq!(
        (destination % 8 - start % 8).abs() + (destination / 8 - start / 8).abs(),
        1
    );
    assert!(!relay.native.get_scout_jammed());
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(relay.native.get_round(), 2);
    relay.pass()?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Scout");
    assert_eq!(relay.native.get_points(), 1);
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    Ok(())
}

#[test]
fn a_wall_blocks_jam_even_when_the_scout_is_in_range_and_the_pilot_has_points() -> TestResult {
    let mut relay = Relay::new()?;
    relay.move_to(20, true)?;
    relay.pass()?;
    relay.scout()?;
    relay.scout()?;
    relay.move_to(29, true)?;
    relay.pass()?;
    relay.scout()?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_scout()),
        (29, 27)
    );
    assert_eq!(relay.native.get_round(), 3);
    assert_eq!(relay.native.get_points(), 3);
    assert!(!relay.native.get_jam_enabled());
    let blocked = relay.native.invoke_jam();
    relay.check("jam", &[], blocked, false)?;
    assert_eq!(relay.native.get_points(), 3);
    assert!(!relay.native.get_scout_jammed());
    Ok(())
}

#[test]
fn charging_unlocks_a_longer_route_on_the_pilots_next_turn() -> TestResult {
    let mut relay = Relay::new()?;
    assert!(relay.native.get_charge_enabled());
    let charged = relay.native.invoke_charge();
    relay.check("charge", &[], charged, true)?;
    assert!(relay.native.get_pilot_charged());
    assert_eq!(relay.native.get_points(), 1);
    let repeated = relay.native.invoke_charge();
    relay.check("charge", &[], repeated, false)?;
    relay.pass()?;
    assert_eq!(relay.native.get_points(), 2);
    relay.scout()?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(relay.native.get_round(), 2);
    assert_eq!(relay.native.get_points(), 4);
    assert!(!relay.native.get_pilot_charged());
    assert_eq!(reach_costs(&relay.live)?[21], 4);
    relay.move_to(21, true)?;
    assert_eq!(relay.native.get_points(), 0);
    Ok(())
}

#[test]
fn contact_memory_keeps_only_observed_locations_and_clears_a_rechecked_cell() -> TestResult {
    let mut native = GridContactProbe::new();
    let live = interpret("GridContactProbe")?;
    let report =
        |native: &mut GridContactProbe, cell: i64, duplicate: bool, ok: bool| -> TestResult {
            assert_eq!(native.invoke_report(cell, duplicate), ok);
            assert_eq!(
                live.invoke("report", &[cell.into(), duplicate.into()])?,
                Some(ok.into())
            );
            Ok(())
        };
    let sight = |native: &mut GridContactProbe, cell: i64, state: i64| -> TestResult {
        native.invoke_sight(cell, state);
        live.invoke("sight", &[cell.into(), state.into()])?;
        Ok(())
    };
    let check = |native: &GridContactProbe, last: i64, seen: bool| -> TestResult {
        let count = if last < 0 { 0_i64 } else { 1 };
        assert_eq!(native.get_count(), count);
        assert_eq!(native.get_last_cell(), last);
        assert_eq!(native.get_seen_now(), seen);
        assert_eq!(live.get("count")?, count.into());
        assert_eq!(live.get("last-cell")?, last.into());
        assert_eq!(live.get("seen-now")?, seen.into());
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    report(&mut native, 1, false, true)?;
    check(&native, -1, false)?;
    sight(&mut native, 1, 2)?;
    report(&mut native, 1, false, true)?;
    check(&native, 1, true)?;

    sight(&mut native, 1, 1)?;
    report(&mut native, 2, false, true)?;
    check(&native, 1, false)?;
    report(&mut native, -1, false, true)?;
    check(&native, 1, false)?;
    report(&mut native, 0, true, false)?;
    report(&mut native, 4, false, false)?;
    check(&native, 1, false)?;

    sight(&mut native, 1, 2)?;
    report(&mut native, 2, false, true)?;
    check(&native, -1, false)?;
    sight(&mut native, 2, 2)?;
    report(&mut native, 2, false, true)?;
    check(&native, 2, true)?;

    native.set_board("beta".into());
    live.set("board", "beta".to_owned().into())?;
    check(&native, -1, false)?;
    sight(&mut native, 2, 1)?;
    report(&mut native, 2, false, true)?;
    check(&native, -1, false)
}

#[test]
fn fog_keeps_the_scouts_last_sighting_and_hides_its_current_targeting_data() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    assert!(relay.native.get_fog_enabled());
    assert!(relay.native.get_scout_visible());
    assert_eq!(int_model(&relay.live, "sight-states")?[21], 0);
    assert!(relay.native.get_jam_enabled());
    relay.move_to(20, true)?;
    assert_eq!(int_model(&relay.live, "sight-states")?[21], 2);
    assert_eq!(int_model(&relay.live, "sight-states")?[33], 1);
    assert_eq!(relay.live.get("scout-visible")?, false.into());
    assert!(!relay.native.get_scout_visible());
    assert!(!relay.native.get_jam_enabled());
    assert_eq!(relay.native.get_jam_aim().distance, -1);

    let contact = relay.native.get_scout_contact();
    assert_eq!((contact.cell, contact.seen_now), (33, false));
    let HostValue::Record(live_contact) = relay.live.get("scout-contact")? else {
        return Err("expected the remembered scout contact".into());
    };
    assert_eq!(live_contact.field("cell"), Some(&33_i64.into()));
    assert_eq!(live_contact.field("seen-now"), Some(&false.into()));

    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    assert!(relay.native.get_scout_visible());
    assert!(relay.native.get_scout_contact().seen_now);
    assert_eq!(int_model(&relay.live, "sight-states")?[21], 0);
    Ok(())
}

#[test]
fn fog_restricts_routes_to_explored_cells_even_with_enough_action_points() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    let charged = relay.native.invoke_charge();
    relay.check("charge", &[], charged, true)?;
    relay.pass()?;
    relay.scout()?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(relay.native.get_points(), 4);
    assert_eq!(int_model(&relay.live, "sight-states")?[21], 0);
    assert_eq!(reach_costs(&relay.live)?[21], -1);
    relay.move_to(21, false)?;

    relay.native.invoke_set_fog(false);
    relay.live.invoke("set-fog", &[false.into()])?;
    assert_eq!(reach_costs(&relay.live)?[21], 4);
    relay.move_to(21, true)?;
    assert_eq!(relay.native.get_pilot(), 21);
    Ok(())
}

#[test]
fn a_rotated_scaled_board_maps_world_hits_to_row_major_cells() -> TestResult {
    let mut native = GridBoardProbe::new();
    let live = interpret("GridBoardProbe")?;
    assert!(native.get_valid());
    let center = native.invoke_center(4, 0.5);
    assert_eq!(center, Point3D::new(-8.0, 4.5, 7.0));
    assert_eq!(
        live.invoke("center", &[4_i64.into(), 0.5.into()])?,
        Some(center.into())
    );
    for (point, expected) in [
        (center, 4),
        (Point3D::new(-8.0, 6.0, 7.0), 4),
        (Point3D::new(-2.0, 3.0, 4.0), 0),
        (Point3D::new(-10.0, 3.0, 4.0), -1),
        (Point3D::new(-2.0, 3.0, 10.0), -1),
        (Point3D::new(f64::INFINITY, 0.0, 4.0), -1),
    ] {
        assert_eq!(native.invoke_locate(point), expected);
        assert_eq!(
            live.invoke("locate", &[point.into()])?,
            Some(expected.into())
        );
    }
    native.set_singular(true);
    live.set("singular", true.into())?;
    assert!(!native.get_valid());
    assert_eq!(live.get("valid")?, false.into());
    assert_eq!(native.invoke_locate(center), -1);
    assert_eq!(
        live.invoke("locate", &[center.into()])?,
        Some((-1_i64).into())
    );
    native.set_singular(false);
    native.set_columns(i64::MAX);
    live.set("singular", false.into())?;
    live.set("columns", i64::MAX.into())?;
    assert!(!native.get_valid());
    assert_eq!(live.get("valid")?, false.into());
    let fallback = Point3D::new(-99.0, -99.0, -99.0);
    assert_eq!(native.invoke_center(0, 0.0), fallback);
    assert_eq!(
        live.invoke("center", &[0_i64.into(), 0.0.into()])?,
        Some(fallback.into())
    );
    Ok(())
}

#[test]
fn deck_picking_uses_the_active_camera_and_the_shared_movement_budget() -> TestResult {
    for alternate in [false, true] {
        let mut aot = TurnRelay::new();
        aot.set_autoplay(false);
        let live = interpret("TurnRelay")?;
        live.set("autoplay", false.into())?;
        assert!(aot.invoke_initialize());
        assert_eq!(live.invoke("initialize", &[])?, Some(true.into()));
        let viewport = Size::new(794.0, 449.0);
        let mut native = UiDriver::headless(aot, viewport);
        let mut interpreted = UiDriver::headless(live, viewport);
        if alternate {
            native.click("rotate-button");
            interpreted.click("rotate-button");
        }
        assert_eq!(native.component().get_alternate_view(), alternate);
        assert_eq!(
            interpreted.component().get("alternate-view")?,
            alternate.into()
        );
        let mut native_projection = None;
        native.update(|game| native_projection = Some(game.invoke_project_cell(20)));
        let native_projection = native_projection.ok_or("missing projected cell")?;
        assert!(native_projection.valid && native_projection.inside);
        let Some(HostValue::ProjectedPoint3D(live_projection)) = interpreted
            .component()
            .invoke("project-cell", &[20_i64.into()])?
        else {
            return Err("interpreter projection missing".into());
        };
        assert_eq!(native_projection, live_projection);

        let miss = Point2D::new(Length(-2.0), Length(-2.0));
        for (point, cell, accepted) in [(miss, -1_i64, false), (native_projection.point, 20, true)]
        {
            native.update(|game| {
                assert_eq!(game.invoke_deck_cell_at(point), cell);
                assert_eq!(game.invoke_move_on_deck(point), accepted);
            });
            let live = interpreted.component();
            assert_eq!(
                live.invoke("deck-cell-at", &[point.into()])?,
                Some(cell.into())
            );
            assert_eq!(
                live.invoke("move-on-deck", &[point.into()])?,
                Some(accepted.into())
            );
            assert_eq!(live.get("moving")?, accepted.into());
        }
        for _ in 0..30 {
            native.update(|game| assert!(game.invoke_step_movement()));
            assert_eq!(
                interpreted.component().invoke("step-movement", &[])?,
                Some(true.into())
            );
        }
        assert_eq!(native.component().get_pilot(), 20);
        assert_eq!(native.component().get_points(), 0);
        assert_eq!(interpreted.component().get("pilot")?, 20_i64.into());
        assert_eq!(interpreted.component().get("points")?, 0_i64.into());
        assert_eq!(interpreted.component().take_error(), None);
    }
    Ok(())
}

#[test]
fn turn_archive_preserves_order_effects_and_budget_while_reissuing_tickets() -> TestResult {
    let mut probe = Probe::new()?;
    let original = probe.native.get_ticket();
    probe.queue(original, "a", ("jam", -1, 2), 1, true)?;
    probe.queue(original, "c", ("boost", 2, 1), 0, true)?;
    let saved = probe.native.invoke_save_turn();
    assert_eq!(string_result(&probe.live, "save-turn")?, saved);
    probe.end_active()?;
    let displaced = probe.native.get_ticket();
    assert_eq!(probe.native.get_budget(), 2);
    probe.pending("c", "boost", 0)?;

    let mut duplicate = saved.clone();
    let repeated_seat = duplicate
        .iter()
        .position(|token| token == "c")
        .ok_or("missing saved seat")?;
    duplicate[repeated_seat] = "b".into();
    let mut bad_budget = saved.clone();
    bad_budget[4] = "4".into();
    let mut trailing = saved.clone();
    trailing.push("extra".into());
    for broken in [
        duplicate,
        bad_budget,
        trailing,
        saved[..saved.len() - 1].to_vec(),
    ] {
        let restored = probe.native.invoke_restore_turn(broken.clone().into());
        probe.check(
            "restore-turn",
            &[HostValue::StringList(broken)],
            restored,
            false,
        )?;
        assert_eq!(probe.native.get_id(), "c");
        assert_eq!(probe.native.get_ticket(), displaced);
    }

    let log = probe.native.get_log();
    let restored = probe.native.invoke_restore_turn(saved.clone().into());
    probe.check(
        "restore-turn",
        &[HostValue::StringList(saved)],
        restored,
        true,
    )?;
    assert_eq!(
        (probe.native.get_round(), probe.native.get_remaining()),
        (1, 2)
    );
    assert_eq!(probe.native.get_id(), "b");
    assert_eq!(probe.native.get_log(), log);
    assert!(probe.native.get_ticket() > displaced);
    probe.spend(original, 1, false)?;
    probe.end(displaced, false)?;
    probe.pending("a", "jam", 2)?;
    probe.pending("c", "boost", 1)?;
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "c");
    assert_eq!(probe.native.get_remaining(), 2);
    probe.end_active()?;
    assert_eq!(probe.native.get_id(), "a");
    assert_eq!(probe.native.get_remaining(), 1);
    probe.pending("a", "jam", 1)?;
    Ok(())
}

#[test]
fn a_file_checkpoint_restores_the_match_in_a_new_instance() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    relay.native.invoke_rotate_view();
    relay.live.invoke("rotate-view", &[])?;
    let jammed = relay.native.invoke_jam();
    relay.check("jam", &[], jammed, true)?;
    relay.move_pilot(1, 0, true)?;
    let explored = int_model(&relay.live, "sight-states")?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("turn-relay.json");
    let destination = path.clone();
    relay
        .native
        .on_store_save(move |tokens| checkpoint_storage::write(&destination, &tokens).is_ok());
    let saved = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved, true)?;
    let tokens = checkpoint_storage::read(&path)?;
    assert_eq!(tokens, string_result(&relay.live, "read-save")?);

    let mut resumed = Relay::new()?;
    resumed
        .native
        .on_read_save(move || checkpoint_storage::read(&path).expect("saved file is readable"));
    let restored = resumed.native.invoke_continue_game();
    assert!(restored);
    assert_eq!(
        resumed
            .live
            .invoke("store-save", &[HostValue::StringList(tokens.clone())])?,
        Some(true.into())
    );
    assert_eq!(
        resumed.live.invoke("continue-game", &[])?,
        Some(true.into())
    );
    assert_eq!(
        (
            resumed.native.get_pilot(),
            resumed.native.get_scout(),
            resumed.native.get_points()
        ),
        (18, 33, 0)
    );
    assert!(resumed.native.get_fog_enabled() && resumed.native.get_alternate_view());
    assert!(resumed.native.get_scout_jammed());
    assert_eq!(int_model(&resumed.live, "sight-states")?, explored);

    let mut legacy = tokens.clone();
    let board_version = legacy
        .iter()
        .position(|token| token == "turn-relay-2")
        .ok_or("missing board section")?;
    legacy[board_version - 1] = "7".into();
    legacy[board_version] = "turn-relay-1".into();
    legacy.remove(board_version + 7);
    let layout = legacy
        .iter()
        .position(|token| token == "scenario")
        .ok_or("missing scenario section")?;
    legacy.drain(layout..layout + 4);
    legacy[1] = "3".into();
    let accepted = resumed.native.invoke_apply_save(legacy.clone().into());
    resumed.check(
        "apply-save",
        &[HostValue::StringList(legacy)],
        accepted,
        true,
    )?;
    assert!(!resumed.native.get_gate_open());

    let mut broken = tokens;
    let map_version = broken
        .iter()
        .position(|token| token == "tile-exploration-1")
        .ok_or("missing exploration section")?;
    broken[map_version] = "other-version".into();
    resumed.pass()?;
    resumed.scout()?;
    let current = resumed.native.get_scout();
    let accepted = resumed.native.invoke_apply_save(broken.clone().into());
    resumed.check(
        "apply-save",
        &[HostValue::StringList(broken)],
        accepted,
        false,
    )?;
    assert_eq!(resumed.native.get_scout(), current);
    assert_eq!(resumed.native.get_round(), 2);
    Ok(())
}

#[test]
fn reloading_restores_fog_contacts_and_waits_for_a_settled_board() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    relay.move_to(20, true)?;
    assert!(!relay.native.get_scout_visible());
    let explored = int_model(&relay.live, "sight-states")?;
    let saved = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved, true)?;
    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    relay.plan(18, true)?;
    let saved_while_moving = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved_while_moving, false)?;
    let loaded_while_moving = relay.native.invoke_continue_game();
    relay.check("continue-game", &[], loaded_while_moving, false)?;
    relay.drain_movement()?;
    let loaded = relay.native.invoke_continue_game();
    relay.check("continue-game", &[], loaded, true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (20, 0)
    );
    assert!(!relay.native.get_scout_visible());
    assert_eq!(relay.native.get_scout_contact().cell, 33);
    assert!(!relay.native.get_scout_contact().seen_now);
    assert_eq!(int_model(&relay.live, "sight-states")?, explored);
    Ok(())
}

#[test]
fn action_history_restores_fog_and_replaces_the_redo_branch_on_a_new_action() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    let initial_sight = int_model(&relay.live, "sight-states")?;
    relay.undo(false)?;
    relay.plan(20, true)?;
    assert_eq!(relay.native.get_history_count(), 1);
    relay.undo(false)?;
    relay.drain_movement()?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (20, 0)
    );
    assert!(!relay.native.get_scout_visible());
    let settled_sight = int_model(&relay.live, "sight-states")?;
    assert_ne!(settled_sight, initial_sight);
    assert_eq!(relay.native.get_history_count(), 2);

    relay.undo(true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (17, 3)
    );
    assert!(relay.native.get_scout_visible());
    assert_eq!(int_model(&relay.live, "sight-states")?, initial_sight);
    relay.redo(true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (20, 0)
    );
    assert_eq!(relay.native.get_scout_contact().cell, 33);
    assert!(!relay.native.get_scout_contact().seen_now);
    assert_eq!(int_model(&relay.live, "sight-states")?, settled_sight);

    relay.undo(true)?;
    let jammed = relay.native.invoke_jam();
    relay.check("jam", &[], jammed, true)?;
    assert_eq!(relay.native.get_history_count(), 2);
    assert!(relay.native.get_scout_jammed());
    relay.redo(false)?;
    relay.undo(true)?;
    assert!(!relay.native.get_scout_jammed());
    assert_eq!(relay.native.get_points(), 3);
    relay.redo(true)?;
    assert!(relay.native.get_scout_jammed());
    assert_eq!(relay.native.get_points(), 1);
    Ok(())
}

#[test]
fn an_automatic_scout_turn_is_one_history_step() -> TestResult {
    let mut relay = Relay::new()?;
    relay.pass()?;
    assert_eq!(relay.native.get_history_count(), 1);
    relay.undo(false)?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Scout");
    assert_eq!(relay.native.get_history_count(), 1);
    relay.undo(false)?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    let scout = relay.native.get_scout();
    assert_ne!(scout, 33);
    assert_eq!(relay.native.get_round(), 2);
    assert_eq!(relay.native.get_history_count(), 2);
    relay.undo(true)?;
    assert_eq!(
        (relay.native.get_scout(), relay.native.get_round()),
        (33, 1)
    );
    assert_eq!(relay.native.get_active_id(), "Pilot");
    relay.redo(true)?;
    assert_eq!(
        (relay.native.get_scout(), relay.native.get_round()),
        (scout, 2)
    );
    assert_eq!(relay.native.get_active_id(), "Pilot");
    Ok(())
}

#[test]
fn a_loaded_scout_turn_waits_for_a_pilot_turn_before_starting_history() -> TestResult {
    let mut relay = Relay::new()?;
    let jammed = relay.native.invoke_jam();
    relay.check("jam", &[], jammed, true)?;
    relay.pass()?;
    let saved = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved, true)?;
    relay.scout()?;
    assert_eq!(relay.native.get_history_count(), 3);
    let loaded = relay.native.invoke_continue_game();
    relay.check("continue-game", &[], loaded, true)?;
    assert_eq!(relay.native.get_active_id(), "Scout");
    assert_eq!(relay.native.get_history_count(), 0);
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(relay.native.get_history_count(), 1);
    relay.undo(false)
}

#[test]
fn terrain_validates_the_whole_batch_and_keeps_a_snapshot_until_reset() -> TestResult {
    let mut native = GridTerrainProbe::new();
    let live = interpret("GridTerrainProbe")?;
    for (changes, status, tiles, revision) in [
        ([2, 0, 1, 1], "denied", [0, 0, 1, 0], 0),
        ([2, 0, 2, 1], "duplicate", [0, 0, 1, 0], 0),
        ([2, 0, 9, 1], "invalid", [0, 0, 1, 0], 0),
        ([2, 0, 3, 1], "applied", [0, 0, 0, 1], 1),
        ([2, 0, 3, 1], "unchanged", [0, 0, 0, 1], 1),
    ] {
        let [first, first_tile, second, second_tile] = changes;
        assert_eq!(
            native.invoke_edit(first, first_tile, second, second_tile),
            status
        );
        assert_eq!(
            live.invoke("edit", &changes.map(Into::into))?,
            Some(status.to_owned().into())
        );
        assert_eq!(native.get_tiles(), tiles);
        assert_eq!(int_model(&live, "tiles")?, tiles);
        assert_eq!(native.get_revision(), revision);
        assert_eq!(live.get("revision")?, revision.into());
    }
    native.invoke_change_source();
    live.invoke("change-source", &[])?;
    assert_eq!(native.get_tiles(), [0, 0, 0, 1]);
    assert_eq!(int_model(&live, "tiles")?, [0, 0, 0, 1]);
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert_eq!(native.get_tiles(), [7, 0, 1, 0]);
    assert_eq!(int_model(&live, "tiles")?, [7, 0, 1, 0]);
    assert_eq!(native.get_revision(), 2);
    assert_eq!(live.get("revision")?, 2_i64.into());
    assert!(!native.get_modified());
    assert_eq!(live.get("modified")?, false.into());
    Ok(())
}

#[test]
fn the_gate_changes_visibility_and_routes_and_survives_undo_and_loading() -> TestResult {
    let mut relay = Relay::new()?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    let invalid = relay.native.invoke_toggle_gate();
    relay.check("toggle-gate", &[], invalid, false)?;
    relay.move_to(26, true)?;
    assert_eq!(relay.native.get_points(), 1);
    assert!(relay.native.get_gate_enabled());
    assert_eq!(int_model(&relay.live, "sight-states")?[29], 0);
    let opened = relay.native.invoke_toggle_gate();
    relay.check("toggle-gate", &[], opened, true)?;
    assert!(relay.native.get_gate_open());
    assert_eq!(relay.native.get_points(), 0);
    assert_eq!(int_model(&relay.live, "sight-states")?[29], 2);

    relay.undo(true)?;
    assert!(!relay.native.get_gate_open());
    assert_eq!(relay.native.get_points(), 1);
    assert_eq!(int_model(&relay.live, "sight-states")?[29], 0);
    relay.redo(true)?;
    assert!(relay.native.get_gate_open());
    assert_eq!(int_model(&relay.live, "sight-states")?[29], 2);

    let saved = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved, true)?;
    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    assert!(!relay.native.get_gate_open());
    let restored = relay.native.invoke_continue_game();
    relay.check("continue-game", &[], restored, true)?;
    assert!(relay.native.get_gate_open());
    assert_eq!(relay.native.get_pilot(), 26);
    relay.pass()?;
    relay.scout()?;
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    assert_eq!(reach_costs(&relay.live)?[28], 3);
    relay.move_to(28, true)?;
    assert_eq!(relay.native.get_pilot(), 28);
    Ok(())
}

#[test]
fn the_turn_planner_ranks_goals_and_preserves_the_affordable_weighted_prefix() -> TestResult {
    let mut native = GridTurnPlannerProbe::new();
    let live = interpret("GridTurnPlannerProbe")?;
    let choose =
        |native: &mut GridTurnPlannerProbe, start: i64, points: i64, tie: bool| -> TestResult {
            native.invoke_choose(start, points, tie);
            live.invoke("choose", &[start.into(), points.into(), tie.into()])?;
            assert_eq!(live.get("goal")?, native.get_goal().into());
            assert_eq!(live.get("kind")?, native.get_kind().into());
            assert_eq!(live.get("destination")?, native.get_destination().into());
            assert_eq!(live.get("cost")?, native.get_cost().into());
            assert_eq!(live.get("ready")?, native.get_ready().into());
            assert_eq!(int_model(&live, "path")?, native.get_path());
            Ok(())
        };
    choose(&mut native, 0, 1, false)?;
    assert_eq!(native.get_goal(), "nearer");
    assert_eq!(native.get_path(), [0, 3]);
    assert_eq!((native.get_cost(), native.get_destination()), (1, 3));
    assert!(!native.get_ready());

    choose(&mut native, 0, 3, false)?;
    assert_eq!(native.get_path(), [0, 3, 6]);
    assert!(native.get_ready());
    choose(&mut native, 0, 1, true)?;
    assert_eq!(native.get_goal(), "south");
    assert_eq!(native.get_path(), [0, 3]);

    native.invoke_open_signal();
    live.invoke("open-signal", &[])?;
    choose(&mut native, 0, 2, false)?;
    assert_eq!(native.get_goal(), "signal");
    assert_eq!(native.get_path(), [0, 1, 2]);
    assert!(!native.get_ready());
    choose(&mut native, 2, 1, false)?;
    assert_eq!(native.get_kind(), "at goal");
    assert_eq!(native.get_path(), [2]);
    assert!(!native.get_ready());
    choose(&mut native, 2, 2, false)?;
    assert!(native.get_ready());

    native.invoke_price_east(4);
    live.invoke("price-east", &[4_i64.into()])?;
    choose(&mut native, 0, 1, false)?;
    assert_eq!(
        native.get_goal(),
        "nearer",
        "the higher priority path cannot advance on this budget"
    );
    native.invoke_price_east(0);
    live.invoke("price-east", &[0_i64.into()])?;
    choose(&mut native, 0, 1, false)?;
    assert_eq!(native.get_kind(), "wait");
    assert!(native.get_path().is_empty());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn the_scout_stages_near_an_occupied_signal_then_reevaluates_when_it_is_free() -> TestResult {
    let mut relay = Relay::new()?;
    let charged = relay.native.invoke_charge();
    relay.check("charge", &[], charged, true)?;
    relay.pass()?;
    relay.scout()?;
    relay.scout()?;
    relay.move_to(21, true)?;
    relay.pass()?;
    let before = relay.native.get_scout();
    relay.scout()?;
    assert_ne!(relay.native.get_scout(), before);
    assert_eq!(relay.native.get_scout_plan().goal.id, "west approach");
    let HostValue::Record(plan) = relay.live.get("scout-plan")? else {
        return Err("missing interpreter scout plan".into());
    };
    let Some(HostValue::Record(goal)) = plan.field("goal") else {
        return Err("missing interpreter scout goal".into());
    };
    assert_eq!(goal.field("id"), Some(&"west approach".to_owned().into()));

    for _ in 0..6 {
        if relay.native.get_active_id() == "Pilot" && relay.native.get_scout() == 20 {
            break;
        }
        if relay.native.get_active_id() == "Scout" {
            relay.scout()?;
        } else {
            relay.pass()?;
        }
    }
    assert_eq!(relay.native.get_scout(), 20);
    assert_eq!(relay.native.get_active_id(), "Pilot");
    relay.pass()?;
    relay.scout()?;
    assert_eq!(relay.native.get_scout(), 20);
    assert_eq!(relay.native.get_active_id(), "Pilot");
    relay.move_pilot(1, 0, true)?;
    relay.pass()?;
    relay.scout()?;
    assert_eq!(relay.native.get_scout_plan().goal.id, "signal");
    assert_eq!(relay.native.get_scout(), 21);
    relay.scout()?;
    assert_eq!(relay.native.get_active_id(), "Pilot");
    relay.pass()?;
    relay.scout()?;
    assert_eq!(relay.native.get_winner(), "Scout");
    Ok(())
}

#[test]
fn both_scenario_sizes_play_and_a_checkpoint_restores_the_authored_layout() -> TestResult {
    let mut relay = Relay::new()?;
    assert_eq!(relay.native.get_scenario_id(), "signal-yard");
    assert_eq!(
        (
            relay.native.get_stage_columns(),
            relay.native.get_stage_rows()
        ),
        (8, 6)
    );
    let crossing = relay.native.invoke_select_scenario(1);
    relay.check("select-scenario", &[1_i64.into()], crossing, true)?;
    assert_eq!(relay.native.get_scenario_id(), "crossing");
    assert_eq!(
        (
            relay.native.get_stage_columns(),
            relay.native.get_stage_rows()
        ),
        (7, 5)
    );
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_scout()),
        (8, 26)
    );
    assert!(!relay.native.get_gate_open());

    relay.move_pilot(1, 0, true)?;
    assert_eq!(relay.native.get_pilot(), 9);
    let opened = relay.native.invoke_toggle_gate();
    relay.check("toggle-gate", &[], opened, true)?;
    assert!(relay.native.get_gate_open());
    let saved = relay.native.invoke_save_game();
    relay.check("save-game", &[], saved, true)?;
    let explored = int_model(&relay.live, "sight-states")?;
    assert_eq!(explored.len(), 35);

    let yard = relay.native.invoke_select_scenario(0);
    relay.check("select-scenario", &[0_i64.into()], yard, true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_scout()),
        (17, 33)
    );
    let loaded = relay.native.invoke_continue_game();
    relay.check("continue-game", &[], loaded, true)?;
    assert_eq!(relay.native.get_scenario_id(), "crossing");
    assert_eq!(
        (
            relay.native.get_pilot(),
            relay.native.get_scout(),
            relay.native.get_points()
        ),
        (9, 26, 1)
    );
    assert!(relay.native.get_gate_open());
    assert_eq!(int_model(&relay.live, "sight-states")?, explored);
    Ok(())
}

#[test]
fn scenario_import_rejects_invalid_markers_costs_and_an_unreachable_switch() -> TestResult {
    let mut relay = Relay::new()?;
    let crossing = include_str!("turn-relay-crossing.xrstage");
    let blocked = "# # # # # # #\n# S . . G . #\n# # # . # # #\n# . . . . . #\n# # # # # # #\n[markers]\nspawn scout 5 3\ntrigger gate 3 2\ntrigger switch 3 3";
    for broken in [
        crossing.replace("spawn scout", "waypoint scout"),
        crossing.replace("trigger switch", "waypoint switch"),
        crossing.replace("cost=2", "cost=0"),
        format!("{crossing}\nwaypoint duplicate 5 2 cost=3"),
        blocked.to_owned(),
    ] {
        let accepted = relay
            .native
            .invoke_import_scenario("custom".into(), broken.clone());
        relay.check(
            "import-scenario",
            &["custom".to_owned().into(), broken.into()],
            accepted,
            false,
        )?;
        assert_eq!(relay.native.get_scenario_id(), "signal-yard");
        assert_eq!(relay.native.get_pilot(), 17);
        assert_eq!(relay.native.get_stage_columns(), 8);
    }
    let accepted = relay
        .native
        .invoke_import_scenario("custom".into(), crossing.into());
    relay.check(
        "import-scenario",
        &["custom".to_owned().into(), crossing.to_owned().into()],
        accepted,
        true,
    )?;
    assert_eq!(relay.native.get_scenario_id(), "custom");
    assert_eq!(relay.native.get_pilot(), 8);
    Ok(())
}

#[test]
fn live_turn_edits_keep_budget_open_gate_and_history_on_both_backends() -> TestResult {
    let mut relay = Relay::new()?;
    let selected = relay.native.invoke_select_scenario(1);
    relay.check("select-scenario", &[1_i64.into()], selected, true)?;
    relay.move_pilot(1, 0, true)?;
    let opened = relay.native.invoke_toggle_gate();
    relay.check("toggle-gate", &[], opened, true)?;
    relay.native.invoke_set_fog(true);
    relay.live.invoke("set-fog", &[true.into()])?;
    let explored = int_model(&relay.live, "sight-states")?;
    let before_history = relay.native.get_history_count();
    let crossing = include_str!("turn-relay-crossing.xrstage");
    let draft = crossing
        .replace("trigger gate 3 2", "trigger gate 4 3")
        .replace(
            "waypoint rough-east 5 2 cost=2",
            "waypoint rough-east 3 1 cost=2",
        );
    let accepted = relay.native.invoke_reload_stage(draft.clone());
    relay.check("reload-stage", &[draft.clone().into()], accepted, true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_scout()),
        (9, 26)
    );
    assert_eq!(
        (relay.native.get_round(), relay.native.get_points()),
        (1, 1)
    );
    assert!(relay.native.get_gate_open());
    assert!(relay.native.get_fog_enabled());
    assert_eq!(int_model(&relay.live, "sight-states")?, explored);
    assert_eq!(relay.native.get_history_count(), before_history + 1);
    assert_eq!(reach_costs(&relay.live)?[10], -1);
    assert!(string_result(&relay.live, "capture-save")?.contains(&draft));

    let comment = format!("{draft}\n// Adjusted movement cost.");
    let accepted = relay.native.invoke_reload_stage(comment.clone());
    relay.check("reload-stage", &[comment.clone().into()], accepted, true)?;
    assert_eq!(relay.native.get_history_count(), before_history + 1);
    let occupied = draft
        .replace("# S . . G . #", "# S # . G . #")
        .replace("trigger switch 2 1", "trigger switch 3 1");
    let accepted = relay.native.invoke_reload_stage(occupied.clone());
    relay.check("reload-stage", &[occupied.into()], accepted, false)?;
    assert_eq!(relay.native.get_history_count(), before_history + 1);
    assert!(string_result(&relay.live, "capture-save")?.contains(&comment));
    assert!(relay.native.get_gate_open());

    relay.undo(true)?;
    assert_eq!(reach_costs(&relay.live)?[10], 1);
    assert!(string_result(&relay.live, "capture-save")?.contains(&crossing.to_owned()));
    relay.redo(true)?;
    assert_eq!(reach_costs(&relay.live)?[10], -1);
    relay.undo(true)?;
    relay.native.invoke_reset();
    relay.live.invoke("reset", &[])?;
    assert!(string_result(&relay.live, "capture-save")?.contains(&comment));
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (8, 3)
    );
    assert!(!relay.native.get_gate_open());
    Ok(())
}

#[test]
fn live_turn_edits_stop_a_blocked_step_without_spending_its_points() -> TestResult {
    let mut relay = Relay::new()?;
    relay.plan(20, true)?;
    for _ in 0..13 {
        relay.step()?;
    }
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (18, 2)
    );
    let pose = (
        relay.native.get_pilot_map_position(),
        relay.native.get_pilot_world_position(),
    );
    let yard = include_str!("turn-relay-yard.xrstage");
    let draft = yard.replace("# S . . . G . #", "# S . # . G . #");
    let accepted = relay.native.invoke_reload_stage(draft.clone());
    relay.check("reload-stage", &[draft.clone().into()], accepted, true)?;
    assert!(relay.native.get_moving());
    assert_eq!(
        (
            relay.native.get_pilot_map_position(),
            relay.native.get_pilot_world_position()
        ),
        pose
    );
    assert!(!relay.native.get_can_undo());
    relay.step()?;
    assert!(!relay.native.get_moving());
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (18, 2)
    );
    assert!(string_result(&relay.live, "capture-save")?.contains(&draft));
    relay.undo(true)?;
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_points()),
        (17, 3)
    );

    relay.plan(20, true)?;
    let crossing = include_str!("turn-relay-crossing.xrstage");
    let accepted = relay.native.invoke_reload_stage(crossing.into());
    relay.check(
        "reload-stage",
        &[crossing.to_owned().into()],
        accepted,
        true,
    )?;
    assert!(!relay.native.get_moving());
    assert_eq!(
        (relay.native.get_pilot(), relay.native.get_scout()),
        (8, 26)
    );
    assert_eq!(
        (relay.native.get_round(), relay.native.get_points()),
        (1, 3)
    );
    Ok(())
}
