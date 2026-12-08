use platform_courier_ui::PlatformCourier;
use platform_planning_probe_ui::PlatformPlanningProbe;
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
