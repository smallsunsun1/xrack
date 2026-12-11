use obstacle_relay_ui::{NavigationGroundProbe, NavigationObstacleProbe, ObstacleRelay};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn instance(name: &str) -> TestResult<Instance> {
    let source = include_str!("obstacle-relay.xr");
    let preview = xrack_compiler::prepare_preview(
        source,
        "examples/relay-outpost/obstacle-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

#[test]
fn ground_steps_follow_adjacent_faces_and_respect_gaps_masks_and_floors() -> TestResult {
    let live = instance("NavigationGroundProbe")?;
    let mut native = NavigationGroundProbe::new();
    assert!(native.invoke_bake());
    assert_eq!(live.invoke("bake", &[])?, Some(true.into()));
    assert!(native.invoke_route_over_gap());
    assert_eq!(live.invoke("route-over-gap", &[])?, Some(true.into()));

    let anchor = |native: &mut NavigationGroundProbe,
                  point: Point3D,
                  tolerance: f64,
                  valid: bool|
     -> TestResult {
        assert_eq!(native.invoke_anchor(point, tolerance), valid, "{point:?}");
        assert_eq!(
            live.invoke("anchor", &[point.into(), tolerance.into()])?,
            Some(valid.into())
        );
        assert_eq!(live.get("start")?, native.get_start().into());
        assert_eq!(live.get("face")?, native.get_face().into());
        Ok(())
    };
    let step =
        |native: &mut NavigationGroundProbe, motion: Vector3D, allowed: bool| -> TestResult {
            assert_eq!(native.invoke_permits(motion), allowed, "{motion:?}");
            assert_eq!(
                live.invoke("permits", &[motion.into()])?,
                Some(allowed.into())
            );
            assert_eq!(live.take_error(), None);
            Ok(())
        };
    let upper = Point3D::new(0.5, 3.02, 0.5);
    let to_ramp = Vector3D::new(3.1, 0.0, 0.4);
    let across_gap = Vector3D::new(5.5, 0.0, 0.0);
    anchor(&mut native, upper, 0.1, true)?;
    assert_eq!(native.get_start(), Point3D::new(0.5, 3.0, 0.5));
    step(&mut native, Vector3D::default(), true)?;
    step(&mut native, to_ramp, true)?;
    step(&mut native, across_gap, false)?;
    step(&mut native, Vector3D::new(0.1, 0.01, 0.0), false)?;
    step(&mut native, Vector3D::new(0.0, 0.0, -0.6), false)?;

    anchor(&mut native, Point3D::new(3.6, 3.8, 0.9), 0.01, true)?;
    step(&mut native, Vector3D::new(-3.1, 0.0, -0.4), true)?;
    anchor(&mut native, Point3D::new(4.5, 4.0, 0.5), 0.25, false)?;
    step(&mut native, Vector3D::default(), false)?;
    anchor(&mut native, Point3D::new(0.5, 0.0, 0.5), 0.0, true)?;
    step(&mut native, across_gap, true)?;

    anchor(&mut native, upper, 0.1, true)?;
    native.set_close_ramp(true);
    live.set("close-ramp", true.into())?;
    assert!(native.invoke_refresh());
    assert_eq!(live.invoke("refresh", &[])?, Some(true.into()));
    step(&mut native, Vector3D::default(), false)?;
    anchor(&mut native, upper, 0.1, true)?;
    step(&mut native, to_ramp, false)?;
    anchor(&mut native, Point3D::new(0.5, 0.0, 0.5), 0.0, true)?;
    step(&mut native, across_gap, true)?;

    native.set_close_ramp(false);
    live.set("close-ramp", false.into())?;
    native.set_portal_width(2.1);
    live.set("portal-width", 2.1.into())?;
    assert!(native.invoke_bake());
    assert_eq!(live.invoke("bake", &[])?, Some(true.into()));
    anchor(&mut native, upper, 0.1, true)?;
    step(&mut native, to_ramp, false)?;
    Ok(())
}

#[test]
fn moving_an_obstacle_filters_triangles_without_touching_another_floor() -> TestResult {
    let mut native = NavigationObstacleProbe::new();
    let live = instance("NavigationObstacleProbe")?;
    assert!(native.invoke_bake());
    assert_eq!(live.invoke("bake", &[])?, Some(true.into()));

    // A box in the rectangular bounds but outside the right triangle leaves its face usable.
    // A box intersecting the triangle blocks only the lower floor.
    for (mode, valid, blocked, revision, lower) in [
        (0, true, 0, 1, true),
        (1, true, 0, 1, true),
        (2, true, 1, 2, false),
        (2, true, 1, 2, false),
        (3, false, 1, 2, false),
        (0, true, 0, 3, true),
    ] {
        native.set_obstacle(mode);
        live.set("obstacle", mode.into())?;
        assert_eq!(native.invoke_refresh(), valid);
        assert_eq!(live.invoke("refresh", &[])?, Some(valid.into()));
        native.invoke_paths();
        live.invoke("paths", &[])?;
        assert_eq!(native.get_blocked(), blocked);
        assert_eq!(live.get("blocked")?, blocked.into());
        assert_eq!(native.get_revision(), revision);
        assert_eq!(live.get("revision")?, revision.into());
        assert_eq!(native.get_lower(), lower);
        assert_eq!(live.get("lower")?, lower.into());
        assert!(native.get_upper());
        assert_eq!(live.get("upper")?, true.into());
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn partial_routes_project_to_reachable_faces_and_respect_one_way_links() -> TestResult {
    let mut native = NavigationObstacleProbe::new();
    let live = instance("NavigationObstacleProbe")?;
    let bake = |native: &mut NavigationObstacleProbe| -> TestResult {
        assert!(native.invoke_bake());
        assert_eq!(live.invoke("bake", &[])?, Some(true.into()));
        Ok(())
    };
    let plan = |native: &mut NavigationObstacleProbe,
                reverse: bool,
                avoid: bool,
                complete: bool,
                height: f64,
                transfers: i64|
     -> TestResult {
        native.invoke_partial(reverse, avoid);
        live.invoke("partial", &[reverse.into(), avoid.into()])?;
        let end = native.get_plan_end();
        assert!(
            (end.x - 1.1).abs() < 1e-8 && (end.z - 0.5).abs() < 1e-8,
            "{end:?}, reverse={reverse}, avoid={avoid}"
        );
        assert_eq!(end.y, height);
        assert!(native.get_plan_found());
        assert_eq!(native.get_plan_complete(), complete);
        assert_eq!(native.get_plan_transfers(), transfers);
        assert_eq!(live.get("plan-end")?, end.into());
        assert_eq!(live.get("plan-found")?, true.into());
        assert_eq!(live.get("plan-complete")?, complete.into());
        assert_eq!(live.get("plan-transfers")?, transfers.into());
        assert_eq!(live.take_error(), None);
        Ok(())
    };

    bake(&mut native)?;
    plan(&mut native, false, false, false, 0.0, 0)?;
    native.set_connect_decks(true);
    live.set("connect-decks", true.into())?;
    bake(&mut native)?;
    plan(&mut native, false, false, true, 3.0, 1)?;
    plan(&mut native, false, true, false, 0.0, 0)?;
    plan(&mut native, true, false, false, 3.0, 0)?;
    Ok(())
}

struct Relay {
    native: ObstacleRelay,
    live: Instance,
}

impl Relay {
    fn load() -> TestResult<Self> {
        let live = instance("ObstacleRelay")?;
        let mut native = ObstacleRelay::new();
        native.set_realtime(false);
        live.set("realtime", false.into())?;
        assert!(native.invoke_reset());
        assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
        Ok(Self { native, live })
    }

    fn check(&self) -> TestResult {
        for (name, expected) in [
            ("gate-mode", self.native.get_gate_mode().into()),
            ("feet", self.native.get_feet().into()),
            ("arrived", self.native.get_arrived().into()),
            ("waiting", self.native.get_waiting().into()),
            ("blocked-faces", self.native.get_blocked_faces().into()),
            ("revision", self.native.get_revision().into()),
            ("attempts", self.native.get_attempts().into()),
            ("bakes", self.native.get_bakes().into()),
            ("partial-route", self.native.get_partial_route().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn advance(&mut self) -> TestResult {
        self.native.invoke_advance();
        self.live.invoke("advance", &[])?;
        self.check()
    }

    fn gate(&mut self, mode: i64) -> TestResult {
        assert!(self.native.invoke_set_gate(mode));
        assert_eq!(
            self.live.invoke("set-gate", &[mode.into()])?,
            Some(true.into())
        );
        self.check()
    }

    fn go(&mut self, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_go(), expected);
        assert_eq!(self.live.invoke("go", &[])?, Some(expected.into()));
        self.check()
    }
}

#[test]
fn closing_a_lane_reroutes_a_walking_character_on_the_same_mesh() -> TestResult {
    let mut relay = Relay::load()?;
    relay.go(true)?;
    for _ in 0..24 {
        relay.advance()?;
    }
    relay.gate(1)?;
    assert!(relay.native.get_blocked_faces() > 0);
    assert_eq!(relay.native.get_revision(), 2);

    let mut detoured = false;
    for _ in 0..350 {
        relay.advance()?;
        detoured |= relay.native.get_feet().z.abs() >= 0.79;
        if relay.native.get_arrived() {
            break;
        }
    }
    assert!(relay.native.get_arrived());
    assert!(detoured);
    assert_eq!(relay.native.get_attempts(), 2);
    assert_eq!(relay.native.get_bakes(), 1);
    Ok(())
}

#[test]
fn reopening_a_sealed_passage_retries_the_original_request() -> TestResult {
    let mut relay = Relay::load()?;
    relay.gate(2)?;
    relay.go(false)?;
    for _ in 0..30 {
        relay.advance()?;
    }
    assert!(relay.native.get_waiting());
    assert_eq!(relay.native.get_attempts(), 1);
    relay.gate(0)?;
    assert_eq!(relay.native.get_blocked_faces(), 0);
    for _ in 0..300 {
        relay.advance()?;
        if relay.native.get_arrived() {
            break;
        }
    }
    assert!(relay.native.get_arrived());
    assert_eq!(relay.native.get_attempts(), 2);
    assert_eq!(relay.native.get_bakes(), 1);
    Ok(())
}

#[test]
fn a_partial_route_approaches_the_sealed_gate_and_finishes_when_it_opens() -> TestResult {
    let mut relay = Relay::load()?;
    relay.native.set_approach_when_blocked(true);
    relay.live.set("approach-when-blocked", true.into())?;
    relay.gate(2)?;
    relay.go(true)?;
    for _ in 0..240 {
        relay.advance()?;
        if relay.native.get_waiting() {
            break;
        }
    }
    assert!(relay.native.get_waiting());
    assert!(!relay.native.get_arrived());
    assert!(relay.native.get_partial_route());
    let feet = relay.native.get_feet();
    assert!((-1.10..=-0.99).contains(&feet.x), "{feet:?}");
    assert!(feet.z.abs() < 0.05);
    assert_eq!(relay.native.get_attempts(), 1);
    for _ in 0..40 {
        relay.advance()?;
    }
    assert_eq!(relay.native.get_attempts(), 1);
    relay.gate(0)?;
    for _ in 0..240 {
        relay.advance()?;
        if relay.native.get_arrived() {
            break;
        }
    }
    assert!(relay.native.get_arrived());
    assert!(!relay.native.get_partial_route());
    assert_eq!(relay.native.get_attempts(), 2);
    assert_eq!(relay.native.get_bakes(), 1);
    Ok(())
}
