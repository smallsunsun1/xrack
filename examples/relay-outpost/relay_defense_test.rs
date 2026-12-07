use health_pool_probe_ui::HealthPoolProbe;
use projectile_flight_probe_ui::ProjectileFlightProbe;
use relay_defense_ui::RelayDefense;
use turret_probe_ui::TurretProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point2D, Point3D, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, filename: &str, component: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{filename}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn compare<const N: usize>(instance: &Instance, values: [(&str, Value); N]) -> TestResult {
    for (key, expected) in values {
        assert_eq!(instance.get(key)?, expected, "{key}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

#[test]
fn health_pool_commits_damage_per_entity_and_cleans_up_removed_entries() -> TestResult {
    let mut aot = HealthPoolProbe::new();
    let live = interpreted(
        include_str!("health-pool-probe.xr"),
        "health-pool-probe.xr",
        "HealthPoolProbe",
    )?;
    for (id, health, shield, accepted) in [
        ("a", 5_i64, 2_i64, true),
        ("b", 3, 0, true),
        ("a", 8, 3, false),
        ("", 1, 0, false),
    ] {
        assert_eq!(aot.invoke_add(id.into(), health, shield), accepted);
        assert_eq!(
            live.invoke(
                "add",
                &[Value::String(id.into()), health.into(), shield.into()]
            )?,
            Some(accepted.into()),
        );
    }

    let attack = |native: &mut HealthPoolProbe,
                  id: &str,
                  damage: i64,
                  bypass: bool,
                  outcome: &str|
     -> TestResult {
        assert_eq!(native.invoke_attack(id.into(), damage, bypass), outcome);
        assert_eq!(
            live.invoke(
                "attack",
                &[Value::String(id.into()), damage.into(), bypass.into()]
            )?,
            Some(Value::String(outcome.into())),
        );
        Ok(())
    };
    let check = |native: &HealthPoolProbe| -> TestResult {
        assert!(native.get_committed());
        compare(
            &live,
            [
                ("rows", native.get_rows().into()),
                ("events", native.get_events().into()),
                ("committed", native.get_committed().into()),
            ],
        )?;
        for (name, state) in [("alpha", native.get_alpha()), ("beta", native.get_beta())] {
            let Value::Record(record) = live.get(name)? else {
                return Err(format!("missing health record {name}").into());
            };
            for (field, expected) in [
                ("health", state.health.into()),
                ("shield", state.shield.into()),
                ("protection", state.protection.into()),
            ] {
                assert_eq!(record.field(field), Some(&expected), "{name}.{field}");
            }
        }
        Ok(())
    };
    attack(&mut aot, "a", 2, false, "hit")?;
    attack(&mut aot, "a", 1, true, "protected")?;
    attack(&mut aot, "b", 1, true, "hit")?;
    assert_eq!((aot.get_alpha().health, aot.get_alpha().shield), (5, 0));
    assert_eq!(aot.get_beta().health, 2);
    check(&aot)?;

    aot.invoke_advance(0.125);
    live.invoke("advance", &[0.125.into()])?;
    assert!(aot.invoke_remove("a".into()));
    assert_eq!(
        live.invoke("remove", &[Value::String("a".into())])?,
        Some(true.into())
    );
    attack(&mut aot, "a", 1, false, "invalid")?;
    assert_eq!(aot.get_beta().protection, 0.125);
    assert!(aot.invoke_restore("b".into(), i64::MAX, 0));
    assert_eq!(
        live.invoke(
            "restore",
            &[Value::String("b".into()), i64::MAX.into(), 0_i64.into()]
        )?,
        Some(true.into()),
    );
    assert_eq!(aot.get_beta().health, 3);
    check(&aot)?;
    aot.invoke_advance(0.125);
    live.invoke("advance", &[0.125.into()])?;
    attack(&mut aot, "b", i64::MAX, false, "defeated")?;
    attack(&mut aot, "b", 1, true, "dead")?;
    assert_eq!(aot.get_events(), 3);
    check(&aot)?;
    aot.invoke_clear();
    live.invoke("clear", &[])?;
    assert_eq!(aot.get_rows(), 0);
    check(&aot)
}

struct Game {
    aot: UiDriver<RelayDefense>,
    live: UiDriver<Instance>,
}

impl Game {
    fn new() -> TestResult<Self> {
        let mut native = RelayDefense::new();
        native.set_automatic(false);
        let live = interpreted(
            include_str!("relay-defense.xr"),
            "relay-defense.xr",
            "RelayDefense",
        )?;
        live.set("automatic", false.into())?;
        let viewport = Size::new(768.0, 465.0);
        Ok(Self {
            aot: UiDriver::headless(native, viewport),
            live: UiDriver::headless(live, viewport),
        })
    }

    fn app(&self) -> &RelayDefense {
        self.aot.component()
    }

    fn check(&self) -> TestResult {
        let a = self.app();
        compare(
            self.live.component(),
            [
                ("running", a.get_running().into()),
                ("won", a.get_won().into()),
                ("lost", a.get_lost().into()),
                ("hull", a.get_hull().into()),
                ("active", a.get_active().into()),
                ("pending", a.get_pending().into()),
                ("intercepts", a.get_intercepts().into()),
                ("breaches", a.get_breaches().into()),
                ("credits", a.get_credits().into()),
                ("tower-count", a.get_tower_count().into()),
                ("tower-shots", a.get_tower_shots().into()),
                ("flight-count", a.get_flight_count().into()),
                ("rendered-flights", a.get_rendered_flights().into()),
                ("arrived-shots", a.get_arrived_shots().into()),
                ("expired-shots", a.get_expired_shots().into()),
                ("selected-level", a.get_selected_level().into()),
                ("first-id", Value::String(a.get_first_id().into())),
                ("first-hull", a.get_first_hull().into()),
                ("first-shield", a.get_first_shield().into()),
                ("first-radar", a.get_first_radar().into()),
                ("first-progress", a.get_first_progress().into()),
                ("pulse-ready", a.get_pulse_ready().into()),
            ],
        )
    }

    fn launch(&mut self) -> TestResult {
        self.aot.click("launch-button");
        self.live.click("launch-button");
        assert!(self.app().get_running());
        assert!(self.app().get_route_length() > 8.0);
        self.check()
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.aot.update(|app| app.invoke_advance(seconds));
        self.live.update(|app| {
            assert_eq!(app.invoke("advance", &[seconds.into()]), Ok(None));
        });
        self.check()
    }

    fn fire(&mut self, from_radar: bool, point: Point2D, accepted: bool) -> TestResult {
        self.aot.update(|app| {
            let success = if from_radar {
                app.invoke_fire_radar(point)
            } else {
                app.invoke_fire_view(point)
            };
            assert_eq!(success, accepted, "pulse at {point:?}");
        });
        let method = if from_radar {
            "fire-radar"
        } else {
            "fire-view"
        };
        self.live.update(|app| {
            assert_eq!(
                app.invoke(method, &[point.into()]),
                Ok(Some(accepted.into()))
            );
        });
        self.check()
    }

    fn pad(&mut self, id: &str, radar: bool) -> Point2D {
        let mut point = Point2D::default();
        self.aot.update(|app| {
            point = if radar {
                app.invoke_pad_radar(id.into())
            } else {
                app.invoke_pad_view(id.into())
            };
        });
        point
    }
}

#[test]
fn moving_targets_can_be_intercepted_from_either_view_and_shields_require_extra_pulses()
-> TestResult {
    let mut game = Game::new()?;
    game.launch()?;
    assert_eq!(game.app().get_active(), 1);
    let spawn = game.app().get_first_radar();
    game.advance(0.25)?;
    assert!(game.app().get_first_progress() > 0.0);
    let moved = game.app().get_first_radar();
    assert!(moved.x.0 > spawn.x.0);
    game.fire(true, moved, true)?;
    assert_eq!(game.app().get_intercepts(), 1);
    assert!(!game.app().get_pulse_ready());
    game.advance(0.75)?;
    let spatial = game.app().get_first_view();
    game.fire(false, spatial, true)?;
    assert_eq!(game.app().get_intercepts(), 2);
    game.advance(1.0)?;
    game.fire(true, game.app().get_first_radar(), true)?;
    assert_eq!(game.app().get_intercepts(), 3);
    assert_eq!(game.app().get_active(), 0);
    game.advance(1.0)?;
    assert_eq!(
        (game.app().get_first_hull(), game.app().get_first_shield()),
        (2, 1)
    );

    let heavy = game.app().get_first_radar();
    game.fire(true, heavy, true)?;
    assert_eq!(
        (game.app().get_first_hull(), game.app().get_first_shield()),
        (2, 0)
    );
    game.fire(true, heavy, false)?;
    game.advance(0.5)?;
    game.fire(false, game.app().get_first_view(), true)?;
    assert_eq!(game.app().get_first_hull(), 1);
    game.advance(0.5)?;
    game.fire(true, game.app().get_first_radar(), true)?;
    assert_eq!(game.app().get_intercepts(), 4);
    game.advance(0.5)?;
    game.fire(true, game.app().get_first_radar(), true)?;
    assert!(game.app().get_won());
    assert_eq!(
        (
            game.app().get_hull(),
            game.app().get_intercepts(),
            game.app().get_breaches()
        ),
        (3, 5, 0)
    );
    Ok(())
}

#[test]
fn breaches_can_end_the_round_and_replay_uses_a_new_actor_identity() -> TestResult {
    let mut game = Game::new()?;
    game.launch()?;
    let original = game.app().get_first_id();
    game.advance(10.0)?;
    assert_eq!((game.app().get_hull(), game.app().get_breaches()), (2, 1));
    game.advance(10.0)?;
    assert!(game.app().get_lost());
    assert_eq!(
        (
            game.app().get_hull(),
            game.app().get_active(),
            game.app().get_breaches()
        ),
        (0, 0, 3)
    );
    game.launch()?;
    assert_ne!(game.app().get_first_id(), original);
    assert_eq!(
        (
            game.app().get_hull(),
            game.app().get_intercepts(),
            game.app().get_breaches()
        ),
        (3, 0, 0)
    );
    game.aot
        .update(|app| assert!(!app.invoke_fire(original.clone())));
    game.live.update(|app| {
        assert_eq!(
            app.invoke("fire", &[Value::String(original.into())])
                .unwrap(),
            Some(false.into())
        )
    });
    assert!(game.app().get_pulse_ready());
    game.check()
}

struct Turrets {
    aot: TurretProbe,
    live: Instance,
}

impl Turrets {
    fn new() -> TestResult<Self> {
        Ok(Self {
            aot: TurretProbe::new(),
            live: interpreted(
                include_str!("turret-probe.xr"),
                "turret-probe.xr",
                "TurretProbe",
            )?,
        })
    }

    fn deploy(
        &mut self,
        id: &str,
        range: f64,
        interval: f64,
        front: bool,
        accepted: bool,
    ) -> TestResult {
        assert_eq!(
            self.aot.invoke_deploy(id.into(), range, interval, front),
            accepted
        );
        assert_eq!(
            self.live.invoke(
                "deploy",
                &[
                    Value::String(id.into()),
                    range.into(),
                    interval.into(),
                    front.into()
                ]
            )?,
            Some(accepted.into()),
        );
        Ok(())
    }

    fn advance(&mut self, seconds: f64, shots: &str) -> TestResult {
        self.aot.invoke_advance(seconds);
        self.live.invoke("advance", &[seconds.into()])?;
        assert_eq!(self.aot.get_shots(), shots);
        assert!(self.aot.get_committed());
        compare(
            &self.live,
            [
                ("shots", Value::String(shots.into())),
                ("events", self.aot.get_events().into()),
                ("count", self.aot.get_count().into()),
                ("committed", self.aot.get_committed().into()),
            ],
        )
    }
}

#[test]
fn priority_range_and_cooldowns_are_independent_and_do_not_burst_on_a_long_step() -> TestResult {
    let mut turrets = Turrets::new()?;
    turrets.deploy("bad", f64::NAN, 1.0, false, false)?;
    turrets.deploy("bad", 3.0, 0.0, false, false)?;
    turrets.deploy("first", 3.0, 1.0, false, true)?;
    turrets.deploy("second", 3.0, 0.5, true, true)?;
    turrets.deploy("first", 99.0, 1.0, true, false)?;
    turrets.advance(0.0, "first:near;second:lead;")?;
    assert!(
        turrets
            .aot
            .invoke_configure("first".into(), 3.0, 0.125, true)
    );
    assert_eq!(
        turrets.live.invoke(
            "configure",
            &[
                Value::String("first".into()),
                3.0.into(),
                0.125.into(),
                true.into()
            ]
        )?,
        Some(true.into()),
    );
    turrets.advance(f64::INFINITY, "first:near;second:lead;")?;
    turrets.advance(0.5, "first:near;second:lead;second:lead;")?;
    turrets.advance(
        3.0,
        "first:near;second:lead;second:lead;first:lead;second:lead;",
    )?;
    turrets.advance(
        0.125,
        "first:near;second:lead;second:lead;first:lead;second:lead;first:lead;",
    )?;
    assert_eq!(turrets.aot.get_events(), 6);
    Ok(())
}

#[test]
fn a_replaced_tower_waits_until_the_next_step_and_skips_the_consumed_target() -> TestResult {
    let mut turrets = Turrets::new()?;
    turrets.aot.set_consume(true);
    turrets.aot.set_replace_on_first(true);
    turrets.live.set("consume", true.into())?;
    turrets.live.set("replace-on-first", true.into())?;
    turrets.deploy("first", 3.0, 1.0, false, true)?;
    turrets.deploy("second", 3.0, 1.0, false, true)?;
    turrets.advance(0.0, "first:near;")?;
    assert_eq!(turrets.aot.get_count(), 2);
    turrets.advance(0.0, "first:near;second:tie;")?;
    Ok(())
}

#[test]
fn towers_can_be_built_from_both_views_and_clear_the_waves_without_manual_fire() -> TestResult {
    let mut game = Game::new()?;
    let north = game.pad("north", true);
    game.fire(true, north, true)?;
    let bend = game.pad("bend", false);
    game.fire(false, bend, true)?;
    game.fire(true, north, true)?;
    assert_eq!(
        (
            game.app().get_tower_count(),
            game.app().get_selected_level()
        ),
        (2, 2)
    );
    assert_eq!(game.app().get_credits(), 0);
    let gate = game.pad("gate-pad", true);
    game.fire(true, gate, false)?;
    assert_eq!(game.app().get_tower_count(), 2);

    game.launch()?;
    assert_eq!(game.app().get_tower_count(), 2);
    for _ in 0..84 {
        if !game.app().get_running() {
            break;
        }
        game.advance(0.25)?;
    }
    assert!(game.app().get_won());
    assert_eq!(
        (
            game.app().get_intercepts(),
            game.app().get_hull(),
            game.app().get_breaches()
        ),
        (5, 3, 0)
    );
    assert_eq!(game.app().get_credits(), 5);
    assert!(game.app().get_tower_shots() >= 6);
    game.launch()?;
    assert_eq!(
        (
            game.app().get_tower_count(),
            game.app().get_tower_shots(),
            game.app().get_credits()
        ),
        (0, 0, 8)
    );
    Ok(())
}

struct Flight {
    aot: ProjectileFlightProbe,
    live: Instance,
}

impl Flight {
    fn new() -> TestResult<Self> {
        Ok(Self {
            aot: ProjectileFlightProbe::new(),
            live: interpreted(
                include_str!("projectile-flight-probe.xr"),
                "projectile-flight-probe.xr",
                "ProjectileFlightProbe",
            )?,
        })
    }

    fn target_at(&mut self, x: f64) -> TestResult {
        let point = Point3D::new(x, 0.0, 0.0);
        self.aot.set_target(point);
        self.live.set("target", point.into())?;
        Ok(())
    }

    fn launch(&mut self, speed: f64, lifetime: f64, accepted: bool) -> TestResult {
        let id = self.aot.invoke_launch(speed, 0.125, lifetime);
        assert_eq!(!id.is_empty(), accepted);
        assert_eq!(
            self.live
                .invoke("launch", &[speed.into(), 0.125.into(), lifetime.into()])?,
            Some(Value::String(id.into())),
        );
        Ok(())
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.aot.invoke_advance(seconds);
        self.live.invoke("advance", &[seconds.into()])?;
        assert!(self.aot.get_committed());
        compare(
            &self.live,
            [
                ("active", self.aot.get_active().into()),
                ("hits", self.aot.get_hits().into()),
                ("expired", self.aot.get_expired().into()),
                ("reason", Value::String(self.aot.get_reason().into())),
                ("position", self.aot.get_position().into()),
                ("end", self.aot.get_end().into()),
                ("remaining", self.aot.get_remaining().into()),
                ("committed", self.aot.get_committed().into()),
            ],
        )
    }
}

#[test]
fn projectile_motion_preserves_speed_and_hits_a_target_crossing_between_samples() -> TestResult {
    let mut flight = Flight::new()?;
    flight.launch(f64::INFINITY, 1.0, false)?;
    flight.launch(8.0, 1.0, true)?;
    flight.advance(0.125)?;
    assert_eq!(flight.aot.get_position(), Point3D::new(1.0, 0.0, 0.0));
    assert_eq!(flight.aot.get_hits(), 0);
    flight.advance(0.875)?;
    assert_eq!(flight.aot.get_hits(), 1);
    assert!((flight.aot.get_end().x - 1.875).abs() < 1e-9);
    assert!((flight.aot.get_remaining() - 0.765625).abs() < 1e-9);

    flight.target_at(-1.0)?;
    flight.launch(1.0, 2.0, true)?;
    flight.target_at(2.0)?;
    flight.advance(1.0)?;
    assert_eq!(flight.aot.get_hits(), 2);
    assert!((flight.aot.get_end().x - 0.4375).abs() < 1e-9);
    assert!((flight.aot.get_remaining() - 1.5625).abs() < 1e-9);
    assert_eq!(flight.aot.get_active(), 0);
    Ok(())
}

#[test]
fn projectile_expiry_accounts_for_obstruction_lifetime_and_targets_removed_mid_step() -> TestResult
{
    let mut flight = Flight::new()?;
    flight.aot.set_wall(0.5);
    flight.live.set("wall", 0.5.into())?;
    flight.launch(4.0, 1.0, true)?;
    flight.advance(1.0)?;
    assert_eq!(flight.aot.get_reason(), "wall");
    assert!((flight.aot.get_end().x - 0.9375).abs() < 1e-9);

    flight.aot.set_wall(-1.0);
    flight.live.set("wall", (-1.0).into())?;
    flight.launch(1.0, 0.5, true)?;
    flight.target_at(-2.0)?;
    flight.advance(2.0)?;
    assert_eq!(flight.aot.get_reason(), "timeout");
    assert_eq!(flight.aot.get_end(), Point3D::new(0.5, 0.0, 0.0));
    assert_eq!(flight.aot.get_hits(), 0);

    flight.aot.set_consume(true);
    flight.live.set("consume", true.into())?;
    flight.target_at(2.0)?;
    flight.launch(4.0, 1.0, true)?;
    flight.launch(4.0, 1.0, true)?;
    flight.advance(1.0)?;
    assert_eq!(
        (
            flight.aot.get_hits(),
            flight.aot.get_expired(),
            flight.aot.get_active()
        ),
        (1, 3, 0)
    );
    assert_eq!(flight.aot.get_reason(), "lost");
    flight.launch(4.0, 1.0, false)?;
    Ok(())
}

#[test]
fn a_basic_tower_fires_a_visible_projectile_and_a_manual_intercept_can_remove_its_target()
-> TestResult {
    let mut game = Game::new()?;
    let pad = game.pad("north", true);
    game.fire(true, pad, true)?;
    game.launch()?;
    game.advance(0.25)?;
    assert_eq!(
        (game.app().get_tower_shots(), game.app().get_flight_count()),
        (1, 1)
    );
    assert_eq!(game.app().get_rendered_flights(), 1);
    assert_eq!(game.app().get_intercepts(), 0);

    game.fire(true, game.app().get_first_radar(), true)?;
    assert_eq!(game.app().get_intercepts(), 1);
    game.advance(0.25)?;
    assert_eq!(game.app().get_flight_count(), 0);
    assert_eq!(game.app().get_rendered_flights(), 0);
    assert_eq!(game.app().get_expired_shots(), 1);
    assert_eq!(game.app().get_arrived_shots(), 0);
    assert_eq!(game.app().get_intercepts(), 1);
    Ok(())
}
