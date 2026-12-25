//! A native module exercises exactly the same declaration in a Game, Studio
//! and the headless player. No inspector-specific registration is needed.
use super::*;
use xrack_game::{
    Game, GameSession,
    components::{Activation, Declaration, authored, state},
};

#[derive(Component, Reflect, Clone, Default)]
struct Battery {
    capacity: u32,
}
#[derive(Component, Reflect, Clone, Default)]
struct Charge {
    left: u32,
}
thread_local! {
    static EVENTS:std::cell::RefCell<Vec<Activation>>=const{std::cell::RefCell::new(Vec::new())};
    static RETIRED:std::cell::Cell<u32>=const{std::cell::Cell::new(0)};
}
#[derive(Default)]
struct Power;
impl Plugin for Power {
    fn build(self, _: &mut World, _: &mut Schedule) {}
}
impl GameModule for Power {
    const ID: &'static str = "test.power";
    fn components() -> Vec<Declaration> {
        vec![
            authored::<Battery>("Battery")
                .version(2)
                .migrate(|old, fields| {
                    if old != 1 {
                        return Err(EditError::InvalidVersion);
                    }
                    let mut fields = fields.clone();
                    if let Some(amount) = fields.remove("units") {
                        fields.insert("capacity".into(), amount);
                    }
                    Ok(fields)
                })
                .check(|b| {
                    if b.capacity > 0 {
                        Ok(())
                    } else {
                        Err(invalid("Empty battery"))
                    }
                })
                .build(),
            state::<Charge>("power.charge", &["Battery"])
                .initialize_from::<Battery>(|b| Charge { left: b.capacity })
                .on_activate(|v, phase| {
                    if phase == Activation::Spawn && v.left == 13 {
                        return Err(invalid("Blocked checkout"));
                    }
                    EVENTS.with_borrow_mut(|events| events.push(phase));
                    Ok(())
                })
                .observe(|value, add| add(value.left.into()))
                .on_retire(|v| RETIRED.set(RETIRED.get() + v.left))
                .build(),
        ]
    }
}
fn level(capacity: u32) -> io::Result<WorldMap> {
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let id = map.place("spawn", [500, 500])?;
    // Old level fixture uses the v1 name. Registration migrates it before activation.
    map.set_components(
        id,
        [(
            "Battery".into(),
            [("units".into(), capacity.to_string())].into(),
        )]
        .into(),
    )?;
    Ok(map)
}

#[test]
fn all_builtin_records_have_one_explicit_lifetime() -> io::Result<()> {
    let profile = GameProfile::new()?;
    let state = profile.native.checkpoint_registry()?;
    let definitions: Vec<_> = profile.components().definitions().collect();
    assert_eq!(state.names().count(), definitions.len());
    assert_eq!(
        profile.names().count(),
        definitions.iter().filter(|d| !d.checkpoint_only).count()
    );
    for d in definitions {
        assert_eq!(state.version(d.name), Some(d.version));
        assert_eq!(profile.version(d.name).is_none(), d.checkpoint_only);
        for dep in d.requires {
            assert!(profile.version(dep).is_some());
        }
    }
    Ok(())
}
#[test]
fn same_declarations_own_restore_spawn_upgrade_and_retirement()
-> Result<(), Box<dyn std::error::Error>> {
    EVENTS.with_borrow_mut(Vec::clear);
    RETIRED.set(0);
    let profile = GameProfile::new()?.with::<Power>()?;
    let base = level(10)?;
    assert!(profile.start(&level(0)?, Default::default()).is_err());
    assert_eq!(profile.version("Battery"), Some(2));
    assert!(profile.version("power.charge").is_none());
    let mut game = profile.start(&base, Default::default())?;
    let hero = game.entity(1).unwrap();
    game.runtime.app.world.get_mut::<Charge>(hero).unwrap().left = 3;
    let save = game.checkpoint(&base)?;
    let read = |g: &Session, key| {
        g.runtime
            .app
            .world
            .get::<Charge>(g.entity(key).unwrap())
            .unwrap()
            .left
    };
    let restored = profile.restore(&base, &save, Default::default())?;
    assert_eq!(read(&restored, 1), 3);
    let id = game.spawn(1)?;
    assert_eq!(read(&game, id), 10);
    assert!(
        profile
            .upgrade_save(&base, &level(20)?, &game.checkpoint(&base)?)
            .is_err()
    );
    assert!(game.retire(1).is_err());
    assert_eq!(RETIRED.get(), 0);
    game.retire(id)?;
    assert_eq!(RETIRED.get(), 10);
    let mut renamed = base.clone();
    let fields = profile
        .inspect_fields(
            "Battery",
            base.scene
                .components(1)
                .and_then(|data| data.get("Battery")),
            None,
        )?
        .stored;
    renamed.set_components(1, [("Battery".into(), fields)].into())?;
    let unchanged = profile.upgrade_save(&base, &renamed, &save)?;
    assert_eq!(
        read(
            &profile.restore(&renamed, &unchanged, Default::default())?,
            1
        ),
        3
    );
    let next = level(20)?;
    let upgraded = profile.upgrade_save(&base, &next, &save)?;
    assert_eq!(
        read(&profile.restore(&next, &upgraded, Default::default())?, 1),
        20
    );
    EVENTS.with_borrow(|events| {
        assert_eq!(
            &events[..3],
            &[Activation::Start, Activation::Restore, Activation::Spawn]
        );
        assert!(events.contains(&Activation::Upgrade));
    });
    let mut rejected = profile.start(&level(13)?, Default::default())?;
    let before = rejected.scene.clone();
    let count = rejected.runtime.app.world.entities().count();
    assert!(rejected.spawn(1).is_err());
    assert_eq!(rejected.scene.objects, before.objects);
    assert_eq!(rejected.runtime.app.world.entities().count(), count);
    assert!(
        rejected
            .runtime
            .app
            .world
            .current_events::<xrack_game::spawn::SpawnEvent>()
            .is_empty()
    );
    assert_eq!(RETIRED.get(), 10);
    let app = Game::new("trial")?.module::<Power>()?;
    let mut live = app.start(base.clone())?;
    live.run_steps(2, |_, _| {})?;
    let actor = live.layer.entity(1).unwrap();
    live.app.world.get_mut::<Charge>(actor).unwrap().left = 7;
    let resumed = app.restore(&base, &app.checkpoint(&live)?)?;
    assert_eq!(resumed.clock(), live.clock());
    assert_eq!(
        resumed
            .app
            .world
            .get::<Charge>(resumed.layer.entity(1).unwrap())
            .unwrap()
            .left,
        7
    );
    Ok(())
}

#[test]
fn registration_rejects_missing_dependencies_and_cycles_without_partial_installation() {
    let mut bank = xrack_game::GameModules::<()>::new(Registry::default());
    for rows in [
        vec![
            authored::<Battery>("Battery")
                .requires(&["missing"])
                .build(),
        ],
        vec![state::<Charge>("state", &["missing"]).build()],
        vec![
            authored::<Battery>("Battery").requires(&["Other"]).build(),
            authored::<Charge>("Other").requires(&["Battery"]).build(),
        ],
        vec![
            authored::<Battery>("Battery").build(),
            state::<Charge>("Battery", &[]).build(),
        ],
    ] {
        assert!(bank.declare(rows).is_err());
        assert_eq!(bank.registry().names().count(), 0);
        assert_eq!(bank.components().definitions().count(), 0);
    }
}
