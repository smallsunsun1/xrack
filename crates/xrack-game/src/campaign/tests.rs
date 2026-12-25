use super::*;
use crate::{
    activity::{Facts, InputActions},
    inventory::{Inventory, Item},
    map::WorldMap,
};
use std::{sync::Arc, time::Duration};
use xrack_runtime::GamepadEvent;

fn project() -> io::Result<(SceneCatalog, Arc<GameSettings>)> {
    let mut catalog = SceneCatalog::default();
    catalog.add("shop")?;
    catalog.add("docks")?;
    let settings=GameSettings::decode(br#"{
        "version":1,"players":[{"id":"p1","actors":{"scene":1,"docks":2},"carry":["Inventory","QuestLog"],"gamepad":true,"keyboard":true},
        {"id":"p2","actors":{"scene":2},"gamepad":true}],
        "globals":{"gold":15,"mission":0},
        "views":"auto","shop":[{"item":4,"slot":1,"power":3,"currency":"gold","price":10}]
    }"#,&catalog)?;
    Ok((catalog, Arc::new(settings)))
}

#[test]
fn portable_player_uses_fresh_placements_and_cannot_carry_scene_handles()
-> Result<(), Box<dyn std::error::Error>> {
    let (catalog, cfg) = project()?;
    let mut reg = Registry::default();
    reg.register::<Inventory>("Inventory")?;
    reg.register::<crate::objectives::QuestLog>("QuestLog")?;
    reg.register::<InputActions>("InputActions")?;
    let mut map = WorldMap::new([20; 2], [16; 2])?;
    for x in [1, 5] {
        let id = map.place("spawn", [x, 10])?;
        map.set_components(
            id,
            [
                ("Inventory".into(), Default::default()),
                ("QuestLog".into(), Default::default()),
                ("InputActions".into(), Default::default()),
            ]
            .into(),
        )?;
    }
    let (mut world, layer) = map.instantiate_world(&reg)?;
    let mut run = Campaign::new(cfg.clone(), "scene");
    run.apply(&mut world, &layer, &reg)?;
    let mut bag = Inventory::default();
    let facts = world.resource_mut::<Facts>().unwrap();
    cfg.shop[0].purchase(facts, &mut bag)?;
    assert_eq!(facts.value("gold"), 5);
    assert!(cfg.shop[0].purchase(facts, &mut bag).is_err());
    bag.equip(4, true).unwrap();
    *world
        .get_mut::<Inventory>(layer.entity(1).unwrap())
        .unwrap() = bag;
    run.bind_key(&mut world, &layer, "p1", "interact", "e")?;
    let quest = world
        .get_mut::<crate::objectives::QuestLog>(layer.entity(1).unwrap())
        .unwrap();
    quest.stages.push(crate::objectives::QuestStage {
        target: 3,
        ..Default::default()
    });
    quest.progress = 2;
    run.progress.set_setting("music", 80)?;
    let mut progress = run.capture(&world, &layer, &reg)?;
    progress.route = progress
        .route
        .plan(&catalog, Destination::Push("shop".into()))?
        .1;
    let mut menu = Campaign::resume(
        cfg.clone(),
        &catalog,
        serde_json::from_slice(&serde_json::to_vec(&progress)?)?,
    )?;
    let (mut blank, empty) = WorldMap::new([20; 2], [16; 2])?.instantiate_world(&reg)?;
    menu.apply(&mut blank, &empty, &reg)?;
    blank.resource_mut::<Facts>().unwrap().set("mission", 2);
    menu.progress = menu.capture(&blank, &empty, &reg)?;
    menu.progress.route = menu
        .progress
        .route
        .plan(&catalog, Destination::Replace("docks".into()))?
        .1;
    let (mut fresh, new) = map.instantiate_world(&reg)?;
    menu.apply(&mut fresh, &new, &reg)?;
    assert_eq!(menu.progress.setting("music"), Some(80));
    let quest = fresh
        .get::<crate::objectives::QuestLog>(new.entity(2).unwrap())
        .unwrap();
    assert_eq!((quest.stages.len(), quest.progress), (1, 2));
    assert_eq!(fresh.resource::<Facts>().unwrap().value("mission"), 2);
    assert_eq!(
        fresh
            .get::<Inventory>(new.entity(1).unwrap())
            .unwrap()
            .count(4),
        0
    );
    assert_eq!(
        fresh
            .get::<Inventory>(new.entity(2).unwrap())
            .unwrap()
            .bonuses(),
        (3, 0)
    );
    assert!(
        fresh
            .get_mut::<InputActions>(new.entity(2).unwrap())
            .unwrap()
            .key("e", true)
    );
    assert_eq!(menu.progress.route.plan(&catalog, Destination::Back)?.0, 0);
    Ok(())
}
#[test]
fn replacing_a_menu_with_its_caller_does_not_trap_back_navigation() -> io::Result<()> {
    let (catalog, _) = project()?;
    let (_, level) = SceneStack::new("scene").plan(&catalog, Destination::Push("docks".into()))?;
    let (_, menu) = level.plan(&catalog, Destination::Push("shop".into()))?;
    let (_, returned) = menu.plan(&catalog, Destination::Replace("docks".into()))?;
    assert_eq!(returned, level);
    assert_eq!(menu.depth(), 2);
    let (index, home) = returned.plan(&catalog, Destination::Back)?;
    assert_eq!(index, catalog.entry());
    assert!(home.previous().is_none());
    let duplicate: SceneStack =
        serde_json::from_str(r#"{"current":"docks","history":["scene","shop","shop"]}"#)?;
    assert!(!duplicate.valid(&catalog));
    Ok(())
}

#[test]
fn paid_items_and_scene_handoffs_are_transactional() -> io::Result<()> {
    let (catalog, cfg) = project()?;
    let mut funds = Facts::default();
    funds.set("gold", 123);
    let mut inv = Inventory {
        capacity: 1,
        ..Default::default()
    };
    inv.grant(Item::default(), 1).unwrap();
    assert!(cfg.shop[0].purchase(&mut funds, &mut inv).is_err());
    assert_eq!(funds.value("gold"), 123);
    let mut t = Transition::default();
    let base = SceneStack::new("scene");
    let interval = Duration::from_millis(100);
    assert!(
        t.request(&base, &catalog, Destination::Back, interval)
            .is_err()
    );
    t.request(&base, &catalog, Destination::Push("shop".into()), interval)?;
    assert!(t.advance(interval / 2, true).is_none());
    assert_eq!(t.opacity(), 0.5);
    assert!(t.advance(interval, false).is_none());
    assert_eq!(t.phase(), Phase::Loading);
    t.cancel();
    assert_eq!(base.depth(), 0);
    t.request(&base, &catalog, Destination::Push("shop".into()), interval)?;
    assert_eq!(
        t.advance(interval, true).unwrap().1.previous(),
        Some("scene")
    );
    t.commit()?;
    t.advance(interval, true);
    assert_eq!(t.phase(), Phase::Running);
    Ok(())
}
#[test]
fn gamepads_join_leave_and_route_on_an_odd_sized_split() -> io::Result<()> {
    let (_, cfg) = project()?;
    let mut p = LocalPlayers::default();
    let pad = |id| GamepadEvent {
        device: id,
        connected: true,
        ..Default::default()
    };
    assert_eq!(p.route(&cfg, "scene", &pad(9)), Some(1));
    assert_eq!(p.route(&cfg, "scene", &pad(8)), Some(2));
    assert_eq!(p.route(&cfg, "scene", &pad(7)), None);
    assert_eq!(p.route(&cfg, "docks", &pad(9)), Some(2));
    assert_eq!(
        p.route(&cfg, "scene", &GamepadEvent::disconnected(8)),
        Some(2)
    );
    assert_eq!(p.route(&cfg, "scene", &pad(7)), Some(2));
    let rects = LocalPlayers::viewports(&cfg, "scene", [701, 320]);
    assert!(rects[0].local([350., 10.]).is_none());
    assert_eq!(rects[1].bounds, [350, 0, 351, 320]);
    assert!(rects[1].local([350., 10.]).is_some());
    Ok(())
}

#[test]
fn item_keys_resolve_to_a_single_inventory_definition() -> io::Result<()> {
    let (catalog, cfg) = project()?;
    let mut config = (*cfg).clone();
    config.shop[0].key = Some("blade".into());
    let decoded = GameSettings::decode(&serde_json::to_vec(&config)?, &catalog)?;
    assert_eq!(decoded.offer("blade")?.definition().power, 3);
    assert!(decoded.offer("missing").is_err());
    let mut second = decoded.shop[0].clone();
    second.item += 1;
    config.shop.push(second);
    assert!(config.validate(&catalog).is_err());
    Ok(())
}
