use breach_relay_ui::BreachRelay;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Relay {
    native: BreachRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("breach-relay.xr"),
            "examples/relay-outpost/breach-relay.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("BreachRelay")?;
        let mut native = BreachRelay::new();
        native.invoke_reset();
        live.invoke("reset", &[])?;
        Ok(Self { native, live })
    }

    fn compare(&self) -> TestResult {
        for (name, value) in [
            ("planar-integrity", self.native.get_planar_integrity()),
            ("spatial-integrity", self.native.get_spatial_integrity()),
            ("planar-ray", self.native.get_planar_ray()),
            ("spatial-ray", self.native.get_spatial_ray()),
            ("hits", self.native.get_hits()),
            ("breaks", self.native.get_breaks()),
            ("open-during-hit", self.native.get_open_during_hit()),
            ("nested-clears", self.native.get_nested_clears()),
            ("blocked-restores", self.native.get_blocked_restores()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        for (name, value) in [
            ("planar-passed", self.native.get_planar_passed()),
            ("spatial-passed", self.native.get_spatial_passed()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(
            self.live.get("planar-build")?,
            self.native.get_planar_build().into()
        );
        assert_eq!(
            self.live.get("spatial-build")?,
            self.native.get_spatial_build().into()
        );
        assert_eq!(
            self.native.get_planar_integrity(),
            self.native.get_spatial_integrity()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn fire(&mut self, amount: i64) -> TestResult {
        self.native.invoke_fire(amount);
        self.live.invoke("fire", &[amount.into()])?;
        self.compare()
    }

    fn roll(&mut self) -> TestResult {
        self.native.invoke_roll(64);
        self.live.invoke("roll", &[64_i64.into()])?;
        self.compare()
    }

    fn park(&mut self, inside: bool) -> TestResult {
        assert!(self.native.invoke_park(inside));
        assert_eq!(
            self.live.invoke("park", &[inside.into()])?,
            Some(true.into())
        );
        self.compare()
    }

    fn rebuild(&mut self, expected: &str) -> TestResult {
        self.native.invoke_rebuild();
        self.live.invoke("rebuild", &[])?;
        self.compare()?;
        assert_eq!(self.native.get_planar_build(), expected);
        assert_eq!(self.native.get_spatial_build(), expected);
        Ok(())
    }
}

#[test]
fn a_broken_barrier_releases_rays_and_moving_bodies_in_both_dimensions() -> TestResult {
    let mut relay = Relay::new()?;
    relay.compare()?;
    let planar_body = relay.native.get_planar_ray();
    let spatial_body = relay.native.get_spatial_ray();
    assert!(planar_body > 0 && spatial_body > 0);
    relay.roll()?;
    assert!(!relay.native.get_planar_passed());
    assert!(!relay.native.get_spatial_passed());

    relay.fire(0)?;
    assert_eq!(relay.native.get_hits(), 0);
    relay.fire(15)?;
    assert_eq!(relay.native.get_planar_integrity(), 15);
    assert_eq!(relay.native.get_planar_ray(), planar_body);
    assert_eq!(relay.native.get_spatial_ray(), spatial_body);
    assert_eq!(relay.native.get_hits(), 2);
    relay.fire(i64::MAX)?;
    assert_eq!(relay.native.get_planar_integrity(), 0);
    assert_eq!(relay.native.get_planar_ray(), 0);
    assert_eq!(relay.native.get_spatial_ray(), 0);
    assert_eq!(relay.native.get_breaks(), 2);
    assert_eq!(relay.native.get_open_during_hit(), 2);
    assert_eq!(relay.native.get_nested_clears(), 0);
    assert_eq!(relay.native.get_blocked_restores(), 2);
    relay.fire(100)?;
    assert_eq!(relay.native.get_hits(), 4);
    relay.roll()?;
    assert!(relay.native.get_planar_passed());
    assert!(relay.native.get_spatial_passed());
    Ok(())
}

#[test]
fn rebuilding_checks_clearance_and_retires_previous_hit_targets() -> TestResult {
    let mut relay = Relay::new()?;
    let before = relay.native.get_planar_ray();
    relay.rebuild("Already intact")?;
    assert_eq!(relay.native.get_planar_ray(), before);
    relay.fire(30)?;
    relay.park(true)?;
    relay.rebuild("Opening occupied")?;
    assert_eq!(relay.native.get_planar_ray(), 0);
    assert_eq!(relay.native.get_spatial_ray(), 0);
    relay.park(false)?;

    relay.native.set_durability(0);
    relay.live.set("durability", 0_i64.into())?;
    relay.rebuild("Invalid barrier")?;
    relay.native.set_durability(45);
    relay.live.set("durability", 45_i64.into())?;
    relay.rebuild("Built")?;
    assert!(relay.native.get_planar_ray() > before);
    assert_eq!(relay.native.get_planar_integrity(), 45);
    for cross_world in [false, true] {
        assert!(relay.native.invoke_reject_old(cross_world));
        assert_eq!(
            relay.live.invoke("reject-old", &[cross_world.into()])?,
            Some(true.into())
        );
    }
    assert_eq!(relay.native.get_hits(), 2);
    relay.compare()
}

#[test]
fn clearing_a_world_invalidates_hits_and_allows_rebuild() -> TestResult {
    let mut relay = Relay::new()?;
    let installed = relay.native.get_planar_ray();
    assert!(relay.native.invoke_lose_bodies());
    assert_eq!(relay.live.invoke("lose-bodies", &[])?, Some(true.into()));
    assert_eq!(relay.native.get_hits(), 0);
    assert_eq!(relay.native.get_planar_ray(), 0);
    relay.rebuild("Built")?;
    assert!(relay.native.get_planar_ray() > installed);
    assert_eq!(relay.native.get_planar_integrity(), 30);
    Ok(())
}
