use super::*;
use crate::{
    GameApp,
    activity::ActivityPlugin,
    terrain::{Surface, Terrain, TileBrush},
};
use std::time::Duration;
fn scene() -> WorldMap {
    let mut map = WorldMap::new([36, 24], [10; 2]).unwrap();
    let mut t = Terrain::sample([36, 24], 100, |_| 0, |_| Surface::Grass).unwrap();
    t.paint_platform(&[[0, 16], [35, 16]], PlatformTile::Solid, TileBrush::Stroke)
        .unwrap();
    map.scene.terrain = Some(t);
    map
}
fn actor(app: &mut GameApp, x: f64, z: f64) -> Entity {
    app.world.spawn((
        LocalTransform::at(x, 0., z),
        InputActions::default(),
        PlatformController2D::default(),
        Placement {
            id: 1,
            kind: "spawn".into(),
            at: [0; 2],
        },
    ))
}
fn install(app: &mut GameApp, map: &WorldMap) {
    app.add_plugin(ActivityPlugin).unwrap();
    let mut stage = PlatformStage::new(map).unwrap();
    stage.initialize(&mut app.world).unwrap();
    app.add_plugin(stage).unwrap();
}
fn state(app: &GameApp, id: Entity) -> &PlatformState {
    app.world
        .get::<PlatformController2D>(id)
        .unwrap()
        .state
        .as_ref()
        .unwrap()
}
fn input(app: &mut GameApp, id: Entity, key: &str, down: bool) {
    assert!(
        app.world
            .get_mut::<InputActions>(id)
            .unwrap()
            .key(key, down)
    );
}
#[test]
fn a_one_way_ledge_can_be_jumped_through_and_dropped_from() {
    let mut map = scene();
    let t = map.scene.terrain.as_mut().unwrap();
    t.paint_platform(
        &[[5, 15], [12, 15]],
        PlatformTile::OneWay,
        TileBrush::Rectangle,
    )
    .unwrap();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -9.5, 3.4);
    install(&mut app, &map);
    assert!(state(&app, id).grounded);
    input(&mut app, id, " ", true);
    let mut landings = 0;
    for _ in 0..52 {
        app.step().unwrap();
        landings += app
            .world
            .current_events::<PlatformEvent>()
            .iter()
            .filter(|e| matches!(e, PlatformEvent::Landed { .. }))
            .count();
    }
    assert_eq!(landings, 1);
    assert_eq!(state(&app, id).floor, 15 * 36 + 8);
    input(&mut app, id, " ", false);
    app.step().unwrap();
    input(&mut app, id, "s", true);
    input(&mut app, id, " ", true);
    app.step().unwrap();
    assert!(
        app.world
            .current_events::<PlatformEvent>()
            .contains(&PlatformEvent::Dropped(id))
    );
    for _ in 0..24 {
        app.step().unwrap();
    }
    assert_eq!(state(&app, id).floor, 16 * 36 + 8);
    assert_eq!(state(&app, id).motion.jump_count, 1);
}

#[test]
fn contiguous_ladder_cells_form_one_region_and_jumps_detach() {
    let mut map = scene();
    map.scene
        .terrain
        .as_mut()
        .unwrap()
        .paint_platform(&[[8, 12], [8, 15]], PlatformTile::Ladder, TileBrush::Stroke)
        .unwrap();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -9.5, 3.4);
    install(&mut app, &map);
    input(&mut app, id, "w", true);
    for _ in 0..28 {
        app.step().unwrap();
    }
    assert!(!state(&app, id).motion.climbing_ladder.is_empty());
    assert!(state(&app, id).motion.position.y.0 < 1400.);
    input(&mut app, id, " ", true);
    app.step().unwrap();
    assert!(state(&app, id).motion.climbing_ladder.is_empty());
    assert_eq!(state(&app, id).motion.jump_count, 1);
}

#[test]
fn a_lift_carries_the_actor_and_transfers_velocity_on_departure() {
    let map = scene();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -4., 1.4);
    let lift = app.world.spawn((
        Placement {
            id: 17,
            kind: "lift".into(),
            at: [0; 2],
        },
        LocalTransform::at(-4., 0., 2.),
        MovingPlatform2D::default(),
    ));
    install(&mut app, &map);
    app.step().unwrap();
    assert_eq!(state(&app, id).motion.supporting_platform, "17");
    for step in 1..=10 {
        app.world
            .get_mut::<LocalTransform>(lift)
            .unwrap()
            .set_position(-4. + f64::from(step) * 0.1, 0., 2.);
        app.step().unwrap();
    }
    assert!((state(&app, id).motion.position.x.0 - 1500.).abs() < 1e-6);
    input(&mut app, id, " ", true);
    app.step().unwrap();
    assert!(state(&app, id).motion.departure_velocity.x.0 > 400.);
}

#[test]
fn a_proven_point_order_arrives_and_direction_input_cancels_the_next_order() {
    let mut map = scene();
    map.scene
        .terrain
        .as_mut()
        .unwrap()
        .paint_platform(&[[18, 0], [18, 15]], PlatformTile::Solid, TileBrush::Stroke)
        .unwrap();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -10., 3.4);
    install(&mut app, &map);
    assert!(PlatformStage::order(&mut app.world, id, [2., 4.]).is_err());
    PlatformStage::order(&mut app.world, id, [-6., 4.]).unwrap();
    for _ in 0..50 {
        app.step().unwrap();
    }
    assert!((state(&app, id).motion.position.x.0 - 1200.).abs() < 1e-6);
    assert!(state(&app, id).order.is_none());
    PlatformStage::order(&mut app.world, id, [-3., 4.]).unwrap();
    input(&mut app, id, "a", true);
    app.step().unwrap();
    assert!(state(&app, id).order.is_none());
    assert!(state(&app, id).motion.velocity.x.0 < 0.);
}

#[test]
fn a_platform_route_chains_two_landing_windows_without_restoring_a_used_jump() {
    let mut map = scene();
    let t = map.scene.terrain.as_mut().unwrap();
    t.paint_platform(
        &[[9, 15], [13, 15]],
        PlatformTile::OneWay,
        TileBrush::Rectangle,
    )
    .unwrap();
    t.paint_platform(
        &[[12, 14], [16, 14]],
        PlatformTile::OneWay,
        TileBrush::Rectangle,
    )
    .unwrap();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -9.5, 3.4);
    install(&mut app, &map);
    PlatformStage::order(&mut app.world, id, [-3.5, 2.2]).unwrap();
    let path = state(&app, id).order.as_ref().unwrap();
    assert!(path.remaining_legs() >= 2);
    let mut arrivals = 0;
    for _ in 0..path.remaining_ticks() + 3 {
        app.step().unwrap();
        arrivals += app
            .world
            .current_events::<PlatformEvent>()
            .iter()
            .filter(|e| matches!(e, PlatformEvent::Arrived(_)))
            .count();
    }
    assert_eq!(arrivals, 1);
    assert_eq!(state(&app, id).motion.jump_count, 2);
    assert!((state(&app, id).motion.position.y.0 - 1340.).abs() < 0.001);
}

#[test]
fn a_ladder_can_be_climbed_to_its_mouth_and_left_without_a_jump() {
    let mut map = scene();
    let t = map.scene.terrain.as_mut().unwrap();
    t.paint_platform(&[[8, 12], [8, 15]], PlatformTile::Ladder, TileBrush::Stroke)
        .unwrap();
    t.paint_platform(
        &[[9, 12], [11, 12]],
        PlatformTile::OneWay,
        TileBrush::Stroke,
    )
    .unwrap();
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let id = actor(&mut app, -9.5, 3.4);
    install(&mut app, &map);
    PlatformStage::order(&mut app.world, id, [-7.5, 0.2]).unwrap();
    for _ in 0..120 {
        app.step().unwrap();
    }
    assert_eq!(state(&app, id).motion.jump_count, 0);
    assert_eq!(state(&app, id).floor, 12 * 36 + 10);
}
