use relay_ladder_ui::RelayLadder;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Climb {
    native: RelayLadder,
    live: Instance,
}

impl Climb {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("relay-ladder.xr"),
            "examples/relay-outpost/relay-ladder.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("RelayLadder")?;
        let mut native = RelayLadder::new();
        native.set_automatic(false);
        live.set("automatic", false.into())?;
        Ok(Self { native, live })
    }

    fn check(&self) -> TestResult {
        let native = &self.native;
        for (name, expected) in [
            ("character", native.get_character().into()),
            ("position", native.get_position().into()),
            ("climbing", native.get_climbing().into()),
            ("on-deck", native.get_on_deck().into()),
            ("obstructed", native.get_obstructed().into()),
            ("gate-open", native.get_gate_open().into()),
            ("gravity-y", native.get_gravity_y().into()),
            ("won", native.get_won().into()),
            ("route-active", native.get_route_active().into()),
            ("route-arrived", native.get_route_arrived().into()),
            ("route-waiting", native.get_route_waiting().into()),
            ("route-ticket", native.get_route_ticket().into()),
            ("route-requests", native.get_route_requests().into()),
            ("route-completions", native.get_route_completions().into()),
        ] {
            assert_eq!(self.live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn step(&mut self, horizontal: f64, vertical: f64) -> TestResult {
        self.native.invoke_advance(horizontal, vertical);
        self.live
            .invoke("advance", &[horizontal.into(), vertical.into()])?;
        self.check()
    }

    fn approach(&mut self) -> TestResult {
        for _ in 0..36 {
            self.step(1.0, 0.0)?;
        }
        let x = self.native.get_position().x;
        assert!(
            (-0.75..-0.40).contains(&x),
            "outside the ladder approach: {x}"
        );
        assert!(!self.native.get_climbing());
        Ok(())
    }

    fn open_gate(&mut self) -> TestResult {
        self.native.invoke_open_gate();
        self.live.invoke("open-gate", &[])?;
        self.check()
    }

    fn reach_deck(&mut self) -> TestResult {
        for _ in 0..160 {
            self.step(0.0, 1.0)?;
            if self.native.get_on_deck() && !self.native.get_climbing() {
                return Ok(());
            }
        }
        Err(format!(
            "character failed to reach deck at {:?}",
            self.native.get_position()
        )
        .into())
    }
}

#[test]
fn the_route_waits_for_physical_landings_in_both_directions() -> TestResult {
    let mut run = Climb::open()?;
    assert!(!run.native.invoke_route_to(true));
    assert_eq!(
        run.live.invoke("route-to", &[true.into()])?,
        Some(false.into())
    );
    let body = run.native.get_character();
    run.open_gate()?;
    assert!(run.native.invoke_route_to(true));
    assert_eq!(
        run.live.invoke("route-to", &[true.into()])?,
        Some(true.into())
    );
    for _ in 0..110 {
        run.step(0.0, 0.0)?;
        if run.native.get_route_waiting() && run.native.get_climbing() {
            break;
        }
    }
    let ticket = run.native.get_route_ticket();
    assert!(run.native.get_route_waiting() && run.native.get_climbing());
    assert!(ticket > 0);
    assert!(run.native.invoke_close_gate());
    assert_eq!(run.live.invoke("close-gate", &[])?, Some(true.into()));
    for _ in 0..95 {
        run.step(0.0, 0.0)?;
        if run.native.get_obstructed() {
            break;
        }
    }
    assert!(run.native.get_obstructed() && run.native.get_climbing());
    assert!((1.40..1.50).contains(&run.native.get_position().y));
    for _ in 0..15 {
        run.step(0.0, 0.0)?;
    }
    assert_eq!(run.native.get_route_ticket(), ticket);
    assert_eq!(run.native.get_route_requests(), 1);
    assert_eq!(run.native.get_route_completions(), 0);
    assert!(!run.native.get_route_arrived());

    run.open_gate()?;
    for _ in 0..180 {
        run.step(0.0, 0.0)?;
        if run.native.get_route_arrived() {
            break;
        }
    }
    assert!(run.native.get_route_arrived() && run.native.get_won());
    assert!(run.native.get_on_deck() && !run.native.get_climbing());
    assert_eq!(run.native.get_route_requests(), 1);
    assert_eq!(run.native.get_route_completions(), 1);
    assert_eq!(run.native.get_character(), body);

    assert!(run.native.invoke_route_to(false));
    assert_eq!(
        run.live.invoke("route-to", &[false.into()])?,
        Some(true.into())
    );
    let mut return_ticket = 0;
    for _ in 0..260 {
        run.step(0.0, 0.0)?;
        return_ticket = return_ticket.max(run.native.get_route_ticket());
        if run.native.get_route_arrived() {
            break;
        }
    }
    let landed = run.native.get_position();
    assert!(run.native.get_route_arrived(), "{landed:?}");
    assert!(return_ticket > ticket);
    assert!(!run.native.get_on_deck() && !run.native.get_climbing());
    assert!((landed.x + 2.04).abs() <= 0.06 && (landed.y - 0.70).abs() <= 0.03);
    assert_eq!(run.native.get_character(), body);
    assert_eq!(run.native.get_route_requests(), 1);
    assert_eq!(run.native.get_route_completions(), 1);
    Ok(())
}

#[test]
fn the_native_character_stops_at_the_gate_then_climbs_and_descends() -> TestResult {
    let mut run = Climb::open()?;
    run.approach()?;
    let body = run.native.get_character();
    for _ in 0..80 {
        run.step(0.0, 1.0)?;
        if run.native.get_obstructed() {
            break;
        }
    }
    assert!(run.native.get_climbing() && run.native.get_obstructed());
    assert!((1.40..1.50).contains(&run.native.get_position().y));
    let held = run.native.get_position();
    for _ in 0..10 {
        run.step(0.0, 0.0)?;
    }
    assert_eq!(run.native.get_position(), held);

    run.open_gate()?;
    run.reach_deck()?;
    assert!(run.native.get_position().x > 0.91);
    assert_eq!(run.native.get_character(), body);
    run.step(0.0, 0.0)?;
    for _ in 0..155 {
        run.step(0.0, -1.0)?;
        if !run.native.get_climbing() && run.native.get_position().y < 0.74 {
            break;
        }
    }
    assert!(!run.native.get_climbing());
    assert!(!run.native.get_on_deck());
    assert!(run.native.get_position().y < 0.74);
    run.step(0.0, 0.0)?;
    run.reach_deck()?;
    for _ in 0..61 {
        if run.native.get_won() {
            break;
        }
        run.step(1.0, 0.0)?;
    }
    assert!(run.native.get_won());
    assert_eq!(run.native.get_character(), body);
    Ok(())
}

#[test]
fn releasing_mid_climb_restores_gravity_until_the_next_grab() -> TestResult {
    let mut run = Climb::open()?;
    run.approach()?;
    run.open_gate()?;
    for _ in 0..41 {
        run.step(0.0, 1.0)?;
    }
    let held = run.native.get_position();
    assert!(held.y > 1.0 && run.native.get_climbing());
    run.native.invoke_drop();
    run.live.invoke("drop", &[])?;
    run.check()?;
    assert!(!run.native.get_climbing());
    assert!((run.native.get_gravity_y() + 9.81).abs() < 1e-5);
    for _ in 0..13 {
        run.step(0.0, 1.0)?;
    }
    assert!(!run.native.get_climbing());
    assert!(run.native.get_position().y < held.y - 0.10);
    run.step(0.0, 0.0)?;
    run.step(0.0, 1.0)?;
    assert!(run.native.get_climbing());
    Ok(())
}
