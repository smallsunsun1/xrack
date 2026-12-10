use platform_courier_ui::PlatformCourier;
use platform_planning_probe_ui::{
    PlatformAirPlanningProbe, PlatformPlanningProbe, PlatformPortalPlanningProbe,
};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Courier {
    aot: PlatformCourier,
    live: Instance,
}

impl Courier {
    fn load() -> TestResult<Self> {
        const FILE: &str = "examples/beacon-relay/platform-courier.xr";
        let source = include_str!("platform-courier.xr");
        let preview = xrack_compiler::prepare_preview(source, FILE, Default::default())?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
        let live = program.create("PlatformCourier")?;
        let mut aot = PlatformCourier::new();
        aot.set_automatic(false);
        live.set("automatic", false.into())?;
        Ok(Self { aot, live })
    }

    fn check(&self) -> TestResult {
        for (name, expected) in [
            ("position", self.aot.get_position().into()),
            ("moving", self.aot.get_moving().into()),
            ("planning", self.aot.get_planning().into()),
            ("unreachable", self.aot.get_unreachable().into()),
            ("arrived", self.aot.get_arrived().into()),
            ("bridged", self.aot.get_bridged().into()),
            ("hatch-closed", self.aot.get_hatch_closed().into()),
            ("lift-enabled", self.aot.get_lift_enabled().into()),
            ("waiting-for-lift", self.aot.get_waiting_for_lift().into()),
            ("wait-ticks", self.aot.get_wait_ticks().into()),
            ("lift-position", self.aot.get_lift_position().into()),
            ("aboard", self.aot.get_aboard().into()),
            ("jumps", self.aot.get_jumps().into()),
            ("air-jumps-used", self.aot.get_air_jumps_used().into()),
            ("portal-enabled", self.aot.get_portal_enabled().into()),
            ("portal-blocked", self.aot.get_portal_blocked().into()),
            ("crossing-portal", self.aot.get_crossing_portal().into()),
            ("portal-rejected", self.aot.get_portal_rejected().into()),
            ("portal-transfers", self.aot.get_portal_transfers().into()),
            ("settling", self.aot.get_settling().into()),
            ("reroutes", self.aot.get_reroutes().into()),
            ("last-excluded", self.aot.get_last_excluded().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn dispatch(&mut self, upper: bool, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_dispatch(upper), expected);
        assert_eq!(
            self.live.invoke("dispatch", &[upper.into()])?,
            Some(expected.into())
        );
        self.check()
    }

    fn walk_to_destination(&mut self, x: f64, y: f64) -> TestResult {
        for _ in 0..380 {
            if !self.aot.get_moving() {
                break;
            }
            self.advance()?;
        }
        let position = self.aot.get_position();
        assert!(self.aot.get_arrived(), "stopped at {position:?}");
        assert!((position.x.0 - x).abs() < 1e-6);
        assert!((position.y.0 - y).abs() < 1e-6);
        Ok(())
    }

    fn advance(&mut self) -> TestResult {
        self.aot.invoke_advance();
        self.live.invoke("advance", &[])?;
        self.check()
    }

    fn finish_recovery(&mut self) -> TestResult {
        for _ in 0..480 {
            self.advance()?;
            if self.aot.get_planning() {
                self.aot.invoke_plan_step();
                self.live.invoke("plan-step", &[])?;
                self.check()?;
            }
            if self.aot.get_arrived() || self.aot.get_unreachable() {
                return Ok(());
            }
        }
        Err("courier recovery did not finish".into())
    }

    fn enable_lift_with_ladder_closed(&mut self) -> TestResult {
        self.aot.invoke_hatch();
        self.live.invoke("hatch", &[])?;
        self.aot.invoke_toggle_lift();
        self.live.invoke("toggle-lift", &[])?;
        self.check()
    }

    fn shaft_obstruction(&mut self, blocked: bool) -> TestResult {
        let mut tiles = self.aot.get_tiles();
        tiles[7 * 16 + 15] = if blocked { 1 } else { -1 };
        self.aot.set_tiles(tiles.clone());
        self.live.set("tiles", Value::IntList(tiles))?;
        self.check()
    }
}

#[test]
fn platform_courier_uses_the_gate_in_both_directions() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.invoke_toggle_portal();
    courier.live.invoke("toggle-portal", &[])?;
    courier.dispatch(true, true)?;
    courier.walk_to_destination(324.0, 107.0)?;
    assert_eq!(courier.aot.get_portal_transfers(), 1);
    courier.dispatch(false, true)?;
    courier.walk_to_destination(60.0, 227.0)?;
    assert_eq!(courier.aot.get_portal_transfers(), 2);
    Ok(())
}

#[test]
fn blocking_or_disabling_the_gate_stops_an_existing_route() -> TestResult {
    for blocked in [true, false] {
        let mut courier = Courier::load()?;
        courier.aot.invoke_toggle_portal();
        courier.live.invoke("toggle-portal", &[])?;
        courier.dispatch(true, true)?;
        for _ in 0..64 {
            courier.advance()?;
            if courier.aot.get_crossing_portal() {
                break;
            }
        }
        assert!(courier.aot.get_crossing_portal());
        if blocked {
            courier.aot.invoke_toggle_portal_block();
            courier.live.invoke("toggle-portal-block", &[])?;
        } else {
            courier.aot.invoke_toggle_portal();
            courier.live.invoke("toggle-portal", &[])?;
        }
        for _ in 0..64 {
            courier.advance()?;
            if !courier.aot.get_moving() {
                break;
            }
        }
        assert!(courier.aot.get_portal_rejected());
        assert!(courier.aot.get_unreachable());
        assert_eq!(courier.aot.get_portal_transfers(), 0);
        assert!(!courier.aot.get_arrived());
    }
    Ok(())
}

#[test]
fn a_blocked_portal_queues_a_detour_and_a_new_request_can_use_it_again() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.set_recover_route(true);
    courier.live.set("recover-route", true.into())?;
    courier.aot.invoke_toggle_portal();
    courier.live.invoke("toggle-portal", &[])?;
    courier.dispatch(true, true)?;
    for _ in 0..64 {
        courier.advance()?;
        if courier.aot.get_crossing_portal() {
            break;
        }
    }
    assert!(courier.aot.get_crossing_portal());
    courier.aot.invoke_toggle_portal_block();
    courier.live.invoke("toggle-portal-block", &[])?;
    courier.finish_recovery()?;
    assert!(courier.aot.get_arrived());
    assert_eq!(courier.aot.get_last_excluded(), "phase");
    assert_eq!(courier.aot.get_reroutes(), 1);
    assert_eq!(courier.aot.get_portal_transfers(), 0);

    courier.aot.invoke_toggle_portal_block();
    courier.live.invoke("toggle-portal-block", &[])?;
    courier.dispatch(false, true)?;
    courier.walk_to_destination(60.0, 227.0)?;
    assert_eq!(courier.aot.get_portal_transfers(), 1);
    assert!(courier.aot.get_last_excluded().is_empty());
    Ok(())
}

#[test]
fn a_failed_lift_settles_on_the_floor_before_replanning() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.set_recover_route(true);
    courier.live.set("recover-route", true.into())?;
    courier.aot.invoke_toggle_lift();
    courier.live.invoke("toggle-lift", &[])?;
    courier.dispatch(true, true)?;
    for _ in 0..260 {
        courier.advance()?;
        if courier.aot.get_aboard() {
            break;
        }
    }
    assert!(courier.aot.get_aboard());
    courier.shaft_obstruction(true)?;
    for _ in 0..80 {
        courier.advance()?;
        if courier.aot.get_settling() {
            break;
        }
    }
    assert!(courier.aot.get_settling());
    assert!(!courier.aot.get_planning());
    let altitude = courier.aot.get_position().y.0;
    let mut descended = false;
    for _ in 0..60 {
        courier.advance()?;
        if courier.aot.get_planning() {
            break;
        }
        assert!(courier.aot.get_settling());
        descended |= courier.aot.get_position().y.0 > altitude;
    }
    assert!(descended);
    assert!(courier.aot.get_planning());
    assert!((courier.aot.get_position().y.0 - 227.0).abs() < 1e-6);
    courier.finish_recovery()?;
    assert!(courier.aot.get_arrived());
    assert_eq!(courier.aot.get_last_excluded(), "cargo");
    assert_eq!(courier.aot.get_reroutes(), 1);
    assert!(!courier.aot.get_aboard());
    Ok(())
}

#[test]
fn recovery_stops_when_the_remaining_platform_paths_are_closed() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.set_recover_route(true);
    courier.live.set("recover-route", true.into())?;
    courier.aot.invoke_hatch();
    courier.live.invoke("hatch", &[])?;
    courier.aot.invoke_toggle_portal();
    courier.live.invoke("toggle-portal", &[])?;
    courier.dispatch(true, true)?;
    for _ in 0..64 {
        courier.advance()?;
        if courier.aot.get_crossing_portal() {
            break;
        }
    }
    assert!(courier.aot.get_crossing_portal());
    courier.aot.invoke_toggle_portal_block();
    courier.live.invoke("toggle-portal-block", &[])?;
    courier.finish_recovery()?;
    assert!(courier.aot.get_unreachable());
    assert!(!courier.aot.get_arrived());
    assert_eq!(courier.aot.get_last_excluded(), "phase");
    assert_eq!(courier.aot.get_reroutes(), 0);
    assert!(!courier.aot.get_planning());
    assert!(!courier.aot.get_settling());
    Ok(())
}

#[test]
fn exclusions_are_scoped_to_one_budgeted_request_and_to_the_link_kind() -> TestResult {
    const FILE: &str = "examples/beacon-relay/platform-planning-probe.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("platform-planning-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("PlatformPortalPlanningProbe")?;
    let mut aot = PlatformPortalPlanningProbe::new();
    let ticket = aot.invoke_begin_avoiding();
    assert_eq!(live.invoke("begin-avoiding", &[])?, Some(ticket.into()));
    aot.invoke_exclude_portal("out".into());
    live.invoke("exclude-portal", &["out".to_owned().into()])?;
    for _ in 0..64 {
        if !aot.get_planning() {
            break;
        }
        assert_eq!(
            live.invoke("work", &[ticket.into(), 64_i64.into()])?,
            Some(aot.invoke_work(ticket, 64).into())
        );
    }
    aot.invoke_read_route(ticket);
    live.invoke("read-route", &[ticket.into()])?;
    assert_eq!(aot.get_portals(), 2);
    assert_eq!(live.get("portals")?, 2_i64.into());
    aot.invoke_solve_avoiding();
    live.invoke("solve-avoiding", &[])?;
    assert!(aot.get_found());
    assert_eq!(aot.get_portals(), 0);
    assert_eq!(aot.get_travel_ticks(), 27);
    assert_eq!(live.get("portals")?, 0_i64.into());
    assert_eq!(live.get("travel-ticks")?, 27_i64.into());
    aot.invoke_solve();
    live.invoke("solve", &[])?;
    assert_eq!(aot.get_portals(), 2);
    assert_eq!(live.get("portals")?, 2_i64.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn the_planner_picks_the_fastest_gate_chain_and_invalidates_a_changed_link() -> TestResult {
    const FILE: &str = "examples/beacon-relay/platform-planning-probe.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("platform-planning-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("PlatformPortalPlanningProbe")?;
    let mut aot = PlatformPortalPlanningProbe::new();
    for (enabled, portals, ticks) in [(false, 0, 27), (true, 2, 10)] {
        aot.set_enabled(enabled);
        live.set("enabled", enabled.into())?;
        aot.invoke_solve();
        live.invoke("solve", &[])?;
        assert!(aot.get_found());
        assert_eq!(aot.get_portals(), portals);
        assert_eq!(aot.get_travel_ticks(), ticks);
        assert_eq!(live.get("found")?, true.into());
        assert_eq!(live.get("portals")?, portals.into());
        assert_eq!(live.get("travel-ticks")?, ticks.into());
    }

    let ticket = aot.invoke_begin();
    assert_eq!(live.invoke("begin", &[])?, Some(ticket.into()));
    aot.set_enabled(false);
    live.set("enabled", false.into())?;
    for _ in 0..64 {
        assert_eq!(
            live.invoke("work", &[ticket.into(), 64_i64.into()])?,
            Some(aot.invoke_work(ticket, 64).into())
        );
        assert_eq!(live.get("planning")?, aot.get_planning().into());
        if !aot.get_planning() {
            break;
        }
    }
    aot.invoke_read_route(ticket);
    live.invoke("read-route", &[ticket.into()])?;
    assert!(aot.get_invalidated());
    assert!(!aot.get_found());
    assert_eq!(live.get("invalidated")?, true.into());
    assert_eq!(live.get("found")?, false.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn a_courier_jumps_the_gap_then_replays_a_double_jump_around_the_blocked_shaft() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.invoke_hatch();
    courier.live.invoke("hatch", &[])?;
    courier.dispatch(true, false)?;
    courier.aot.invoke_toggle_double_jump();
    courier.live.invoke("toggle-double-jump", &[])?;
    let accepted = courier.aot.invoke_queue(true);
    assert!(accepted);
    assert_eq!(
        courier.live.invoke("queue", &[true.into()])?,
        Some(true.into())
    );
    for _ in 0..350 {
        if !courier.aot.get_planning() {
            break;
        }
        courier.aot.invoke_plan_step();
        courier.live.invoke("plan-step", &[])?;
        courier.check()?;
    }
    assert!(!courier.aot.get_planning());
    assert!(courier.aot.get_moving());
    courier.walk_to_destination(324.0, 107.0)?;
    assert_eq!(
        (courier.aot.get_jumps(), courier.aot.get_air_jumps_used()),
        (3, 1)
    );
    Ok(())
}

#[test]
fn courier_executed_a_jump_and_a_climb_then_returns_to_the_depot() -> TestResult {
    let mut courier = Courier::load()?;
    courier.dispatch(true, true)?;
    assert!(courier.aot.get_legs().iter().all(|leg| leg.ticks > 0));
    courier.walk_to_destination(324.0, 107.0)?;
    assert_eq!(courier.aot.get_jumps(), 1);
    courier.dispatch(false, true)?;
    courier.walk_to_destination(60.0, 227.0)?;
    assert_eq!(courier.aot.get_jumps(), 2);
    Ok(())
}

#[test]
fn the_same_map_routes_differently_with_a_bridge_or_blocked_ladder() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.set_jump_speed(Length(120.0));
    courier.live.set("jump-speed", Length(120.0).into())?;
    courier.dispatch(true, false)?;
    assert!(courier.aot.get_legs().is_empty());

    courier.aot.invoke_bridge();
    courier.live.invoke("bridge", &[])?;
    courier.aot.invoke_hatch();
    courier.live.invoke("hatch", &[])?;
    courier.dispatch(true, false)?;
    courier.aot.invoke_hatch();
    courier.live.invoke("hatch", &[])?;
    courier.dispatch(true, true)?;
    courier.walk_to_destination(324.0, 107.0)?;
    assert_eq!(courier.aot.get_jumps(), 0);
    courier.dispatch(true, true)?;
    assert!(courier.aot.get_arrived());
    assert!(courier.aot.get_legs().is_empty());
    Ok(())
}

#[test]
fn the_courier_calls_the_empty_lift_and_physically_changes_decks() -> TestResult {
    let mut courier = Courier::load()?;
    courier.enable_lift_with_ladder_closed()?;
    courier.dispatch(true, true)?;
    let mut waited = false;
    let mut rode = false;
    for _ in 0..420 {
        if !courier.aot.get_moving() {
            break;
        }
        courier.advance()?;
        if courier.aot.get_waiting_for_lift() {
            waited = true;
            assert_eq!(
                courier.aot.get_position(),
                Point2D::new(Length(348.0), Length(227.0))
            );
            assert!(!courier.aot.get_aboard());
        }
        if courier.aot.get_aboard() && courier.aot.get_lift_position().y.0 < 239.0 {
            rode = true;
            let lift_y = courier.aot.get_lift_position().y.0;
            assert!((courier.aot.get_position().y.0 + 13.0 - lift_y).abs() < 1e-6);
        }
    }
    assert!(waited && rode);
    assert_eq!(courier.aot.get_wait_ticks(), 24);
    courier.walk_to_destination(324.0, 107.0)?;
    assert!(!courier.aot.get_aboard());

    let lower = Point2D::new(Length(348.0), Length(227.0));
    assert!(courier.aot.invoke_send_to(lower));
    assert_eq!(
        courier.live.invoke("send-to", &[lower.into()])?,
        Some(true.into())
    );
    courier.walk_to_destination(348.0, 227.0)?;
    assert_eq!(courier.aot.get_wait_ticks(), 0);
    assert_eq!(courier.aot.get_lift_position().y.0, 240.0);
    courier.aot.invoke_toggle_lift();
    courier.live.invoke("toggle-lift", &[])?;
    courier.dispatch(true, false)
}

#[test]
fn an_obstruction_invalidates_the_lift_link_and_stops_a_trip_if_added_after_planning() -> TestResult
{
    let mut courier = Courier::load()?;
    courier.enable_lift_with_ladder_closed()?;
    courier.shaft_obstruction(true)?;
    courier.dispatch(true, false)?;
    courier.shaft_obstruction(false)?;
    courier.dispatch(true, true)?;
    for _ in 0..260 {
        courier.advance()?;
        if courier.aot.get_aboard() {
            break;
        }
    }
    assert!(courier.aot.get_aboard());
    courier.shaft_obstruction(true)?;
    for _ in 0..70 {
        courier.advance()?;
        if !courier.aot.get_moving() {
            break;
        }
    }
    assert!(courier.aot.get_unreachable());
    assert!(!courier.aot.get_arrived());
    assert!(courier.aot.get_position().y.0 >= 205.0 - 1e-6);
    Ok(())
}

struct Planning {
    aot: PlatformPlanningProbe,
    live: Instance,
}

impl Planning {
    fn load() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("platform-planning-probe.xr"),
            "examples/beacon-relay/platform-planning-probe.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("PlatformPlanningProbe")?;
        Ok(Self {
            aot: PlatformPlanningProbe::new(),
            live,
        })
    }

    fn check(&self) -> TestResult {
        for (name, expected) in [
            ("planning", self.aot.get_planning().into()),
            ("ready", self.aot.get_ready().into()),
            ("invalidated", self.aot.get_invalidated().into()),
            ("found", self.aot.get_found().into()),
            ("leg-count", self.aot.get_leg_count().into()),
            ("last-x", self.aot.get_last_x().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn start(&mut self, x: f64) -> TestResult<i64> {
        let x = Length(x);
        let ticket = self.aot.invoke_begin(x);
        assert!(ticket > 0);
        assert_eq!(self.live.invoke("begin", &[x.into()])?, Some(ticket.into()));
        self.check()?;
        Ok(ticket)
    }

    fn work(&mut self, ticket: i64, budget: i64, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_work(ticket, budget), accepted);
        assert_eq!(
            self.live.invoke("work", &[ticket.into(), budget.into()])?,
            Some(accepted.into())
        );
        self.check()
    }

    fn finish(&mut self, ticket: i64) -> TestResult {
        for _ in 0..200 {
            if !self.aot.get_planning() {
                return self.read(ticket);
            }
            self.work(ticket, 3, true)?;
        }
        Err("planning did not yield a terminal state".into())
    }

    fn read(&mut self, ticket: i64) -> TestResult {
        self.aot.invoke_read_route(ticket);
        self.live.invoke("read-route", &[ticket.into()])?;
        self.check()
    }

    fn edit(&mut self, tile: i64, value: i64) -> TestResult {
        self.aot.invoke_edit(tile, value);
        self.live.invoke("edit", &[tile.into(), value.into()])?;
        self.check()
    }
}

#[test]
fn the_latest_request_wins_and_limited_steps_match_synchronous_planning() -> TestResult {
    let mut planner = Planning::load()?;
    planner.aot.invoke_solve(Length(84.0));
    planner.live.invoke("solve", &[Length(84.0).into()])?;
    planner.check()?;
    assert!(planner.aot.get_found());
    let expected_legs = planner.aot.get_leg_count();

    let old = planner.start(180.0)?;
    planner.work(old, 1, true)?;
    assert!(planner.aot.get_planning());
    let current = planner.start(84.0)?;
    assert!(current > old);
    planner.work(old, 32, false)?;
    assert!(!planner.aot.invoke_cancel(old));
    assert_eq!(
        planner.live.invoke("cancel", &[old.into()])?,
        Some(false.into())
    );
    planner.read(old)?;
    assert!(!planner.aot.get_found());
    assert!(planner.aot.get_planning());
    planner.finish(current)?;
    assert!(planner.aot.get_found());
    assert_eq!(planner.aot.get_leg_count(), expected_legs);
    assert_eq!(planner.aot.get_last_x(), Length(84.0));

    let cancelled = planner.start(180.0)?;
    assert!(planner.aot.invoke_cancel(cancelled));
    assert_eq!(
        planner.live.invoke("cancel", &[cancelled.into()])?,
        Some(true.into())
    );
    planner.work(cancelled, 1, false)?;
    planner.read(cancelled)?;
    assert!(!planner.aot.get_found());
    Ok(())
}

#[test]
fn budgeted_air_search_can_chain_two_double_jumps_and_invalidates_edited_settings() -> TestResult {
    let source = include_str!("platform-planning-probe.xr");
    let prepared = xrack_compiler::prepare_preview(
        source,
        "examples/beacon-relay/platform-planning-probe.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&prepared.module)?.create("PlatformAirPlanningProbe")?;
    let mut native = PlatformAirPlanningProbe::new();
    let compare = |native: &PlatformAirPlanningProbe| -> TestResult {
        for (name, expected) in [
            ("planning", native.get_planning().into()),
            ("invalidated", native.get_invalidated().into()),
            ("found", native.get_found().into()),
            ("jumps", native.get_jumps().into()),
            ("first-tick", native.get_first_tick().into()),
            ("next-tick", native.get_next_tick().into()),
            ("travel-ticks", native.get_travel_ticks().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    native.invoke_solve();
    live.invoke("solve", &[])?;
    compare(&native)?;
    assert!(native.get_found());
    assert_eq!(native.get_jumps(), 2);
    let expected = (
        native.get_first_tick(),
        native.get_next_tick(),
        native.get_travel_ticks(),
    );
    assert!(expected.0 > 0 && expected.1 > 0 && expected.2 > expected.0 + expected.1);

    let ticket = native.invoke_begin();
    assert_eq!(live.invoke("begin", &[])?, Some(ticket.into()));
    let mut work = 0;
    for _ in 0..1024 {
        if !native.get_planning() {
            break;
        }
        assert!(native.invoke_work(ticket, 1));
        assert_eq!(
            live.invoke("work", &[ticket.into(), 1_i64.into()])?,
            Some(true.into())
        );
        compare(&native)?;
        work += 1;
    }
    assert!(!native.get_planning());
    assert!(
        work > 25,
        "the double-jump timings should account for separate work units"
    );
    native.invoke_read_route(ticket);
    live.invoke("read-route", &[ticket.into()])?;
    compare(&native)?;
    assert!(native.get_found());
    assert_eq!(
        expected,
        (
            native.get_first_tick(),
            native.get_next_tick(),
            native.get_travel_ticks()
        )
    );

    let changed = native.invoke_begin();
    assert_eq!(live.invoke("begin", &[])?, Some(changed.into()));
    native.invoke_work(changed, 1);
    live.invoke("work", &[changed.into(), 1_i64.into()])?;
    native.set_air_jump_speed(Length(120.0));
    live.set("air-jump-speed", Length(120.0).into())?;
    native.invoke_work(changed, 1);
    live.invoke("work", &[changed.into(), 1_i64.into()])?;
    native.invoke_read_route(changed);
    live.invoke("read-route", &[changed.into()])?;
    compare(&native)?;
    assert!(native.get_invalidated() && !native.get_found());

    native.set_air_jump_speed(Length(390.0));
    live.set("air-jump-speed", Length(390.0).into())?;
    native.invoke_block();
    live.invoke("block", &[])?;
    native.invoke_solve();
    live.invoke("solve", &[])?;
    compare(&native)?;
    assert!(!native.get_found());
    Ok(())
}

#[test]
fn in_place_tile_changes_invalidate_pending_and_completed_paths() -> TestResult {
    let mut planner = Planning::load()?;
    let pending = planner.start(180.0)?;
    planner.work(pending, 1, true)?;
    planner.edit(31, -1)?;
    planner.finish(pending)?;
    assert!(planner.aot.get_invalidated());
    assert!(!planner.aot.get_found());
    planner.edit(31, 1)?;
    let completed = planner.start(180.0)?;
    planner.finish(completed)?;
    assert!(planner.aot.get_ready() && planner.aot.get_found());
    planner.edit(31, -1)?;
    planner.read(completed)?;
    assert!(planner.aot.get_invalidated());
    assert!(!planner.aot.get_found());

    planner.edit(31, 1)?;
    let revised = planner.start(180.0)?;
    planner.aot.set_revision(1);
    planner.live.set("revision", 1_i64.into())?;
    planner.work(revised, 1, true)?;
    assert!(planner.aot.get_invalidated());
    assert!(!planner.aot.get_planning());
    Ok(())
}

#[test]
fn editing_the_level_during_planning_replays_only_the_new_route() -> TestResult {
    let mut courier = Courier::load()?;
    courier.aot.set_jump_speed(Length(120.0));
    courier.live.set("jump-speed", Length(120.0).into())?;
    assert!(courier.aot.invoke_queue(true));
    assert_eq!(
        courier.live.invoke("queue", &[true.into()])?,
        Some(true.into())
    );
    let parked = courier.aot.get_position();
    courier.aot.invoke_plan_step();
    courier.live.invoke("plan-step", &[])?;
    courier.check()?;
    assert!(courier.aot.get_planning());
    assert_eq!(courier.aot.get_position(), parked);
    courier.aot.invoke_bridge();
    courier.live.invoke("bridge", &[])?;
    for _ in 0..120 {
        if !courier.aot.get_planning() {
            break;
        }
        courier.aot.invoke_plan_step();
        courier.live.invoke("plan-step", &[])?;
        courier.check()?;
        assert_eq!(courier.aot.get_position(), parked);
    }
    assert!(courier.aot.get_moving());
    courier.walk_to_destination(324.0, 107.0)?;
    assert_eq!(courier.aot.get_jumps(), 0);
    Ok(())
}
