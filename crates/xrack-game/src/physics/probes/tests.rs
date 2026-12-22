use super::*;
use crate::{
    GameApp,
    physics::{Body, BodyMode, CharacterMotor, Shape},
};
use std::time::Duration;
fn app() -> GameApp<PhysicsBridge> {
    let dt = Duration::from_millis(20);
    GameApp::with_host(dt, PhysicsBridge::new(Vector3D::default(), dt).unwrap()).unwrap()
}
fn place(id: u32) -> Placement {
    Placement {
        id,
        kind: "actor".into(),
        at: [0; 2],
    }
}
#[test]
fn moving_bodies_and_parented_sensors_use_relative_sweeps_and_real_height() {
    let mut app = app();
    let parent = app.world.spawn((LocalTransform::at(0., 1., 0.),));
    let detector = app.world.spawn((
        LocalTransform::default(),
        place(1),
        Area3D::new(VolumeShape::Box, [20, 200, 200]),
    ));
    app.world.set_parent(detector, Some(parent)).unwrap();
    let body = Body::new(BodyMode::Kinematic, Shape::Sphere(0.2));
    let first = app
        .world
        .spawn((LocalTransform::at(-8., 1., 0.), body, place(2)));
    let high = app
        .world
        .spawn((LocalTransform::at(-8., 4., 0.), body, place(3)));
    app.step().unwrap();
    for (actor, y) in [(first, 1.), (high, 4.)] {
        app.world
            .get_mut::<LocalTransform>(actor)
            .unwrap()
            .set_position(8., y, 0.);
    }
    app.step().unwrap();
    let events = app.world.current_events::<AreaEvent3D>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].phase, AreaPhase::Crossed);
    assert_eq!(events[0].target.entity, first);
    app.world
        .get_mut::<LocalTransform>(parent)
        .unwrap()
        .set_position(8., 1., 0.);
    app.step().unwrap();
    let zone = app.world.get::<Area3D>(detector).unwrap();
    assert_eq!(zone.members().len(), 1);
    assert!(zone.contains(first, false));
    assert_eq!(
        app.world.current_events::<AreaEvent3D>()[0].phase,
        AreaPhase::Entered
    );
    app.world.despawn(first);
    app.step().unwrap();
    let exit = app.world.current_events::<AreaEvent3D>()[0];
    assert_eq!(exit.phase, AreaPhase::Exited);
    assert_eq!(exit.target.id, 2);
}

#[test]
fn areas_are_nonblocking_and_queries_filter_self_and_observe_mask_and_visibility_edits() {
    let mut app = app();
    let mut area = Area3D::new(VolumeShape::Sphere, [300; 3]);
    area.bodies = false;
    let probe = RayCast3D {
        offset: [0.; 3],
        target: [10., 0., 0.],
        areas: true,
        ..Default::default()
    };
    let source = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        place(1),
        area,
        probe,
        CharacterMotor::default(),
    ));
    let trigger = app.world.spawn((
        LocalTransform::at(1., 0., 0.),
        place(8),
        Area3D::new(VolumeShape::Capsule, [60, 150, 60]),
        CollisionLayers { layer: 4, mask: 0 },
    ));
    let prop = app.world.spawn((
        LocalTransform::at(3., 0., 0.),
        place(4),
        Body::new(BodyMode::Fixed, Shape::Sphere(0.5)),
    ));
    app.step().unwrap();
    let target = |a: &GameApp<PhysicsBridge>| {
        a.world
            .get::<RayCast3D>(source)
            .unwrap()
            .result
            .unwrap()
            .target
    };
    assert_eq!(target(&app).entity, trigger);
    assert!(target(&app).area);
    assert!(
        app.world
            .get::<Area3D>(source)
            .unwrap()
            .contains(trigger, true)
    );
    assert!(
        app.world
            .get::<Area3D>(trigger)
            .unwrap()
            .members()
            .is_empty()
    );
    assert_eq!(app.world.current_events::<RayChanged3D>().len(), 1);
    app.step().unwrap();
    assert!(app.world.current_events::<RayChanged3D>().is_empty());
    app.world.get_mut::<Area3D>(trigger).unwrap().monitorable = false;
    app.step().unwrap();
    assert_eq!(target(&app).entity, prop);
    assert!(
        app.world
            .get::<Area3D>(source)
            .unwrap()
            .members()
            .is_empty()
    );
    app.world
        .insert(source, CollisionLayers { layer: 1, mask: 4 })
        .unwrap();
    app.step().unwrap();
    assert!(app.world.get::<RayCast3D>(source).unwrap().result.is_none());
    app.world
        .get_mut::<CharacterMotor>(source)
        .unwrap()
        .velocity = [5., 0., 0.];
    for _ in 0..16 {
        app.step().unwrap();
    }
    assert!(
        app.world
            .get::<LocalTransform>(source)
            .unwrap()
            .0
            .origin()
            .x
            > 1.55
    );
}

#[test]
fn ray_and_sphere_cast_choose_the_nearest_occluder_and_notify_only_on_target_changes() {
    let mut app = app();
    let probe = app.world.spawn((
        LocalTransform::at(0., 1., 0.),
        RayCast3D {
            target: [0., 0., -10.],
            ..Default::default()
        },
    ));
    let fixed = Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(1., 1., 1.)));
    let far = app
        .world
        .spawn((LocalTransform::at(0., 1., -4.), fixed, place(4)));
    let near = app
        .world
        .spawn((LocalTransform::at(0.7, 1., -2.), fixed, place(2)));
    let report =
        |a: &GameApp<PhysicsBridge>| a.world.get::<RayCast3D>(probe).unwrap().result.unwrap();
    app.step().unwrap();
    assert_eq!(report(&app).target.entity, far);
    assert!((report(&app).distance - 3.5).abs() < 1e-5);
    app.world.get_mut::<RayCast3D>(probe).unwrap().radius = 0.3;
    app.step().unwrap();
    assert_eq!(report(&app).target.entity, near);
    assert!(report(&app).normal[2] > 0.);
    app.world.remove::<Body>(near);
    app.step().unwrap();
    assert_eq!(report(&app).target.entity, far);
    assert!(report(&app).distance < 3.25);
    app.world.despawn(far);
    app.step().unwrap();
    assert!(
        app.world.current_events::<RayChanged3D>()[0]
            .current
            .is_none()
    );
    assert!(app.world.get::<RayCast3D>(probe).unwrap().result.is_none());
}

#[test]
fn an_offset_child_probe_excludes_the_parent_and_scans_past_ignored_shapes() {
    let mut app = app();
    let fixed = Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(1., 1., 1.)));
    let parent = app
        .world
        .spawn((LocalTransform::at(5., 1., 0.), fixed, place(1)));
    let probe = app.world.spawn((
        LocalTransform::at(0., 0., 2.),
        place(2),
        RayCast3D {
            target: [0., 0., -10.],
            areas: true,
            ..Default::default()
        },
    ));
    let block = app.world.spawn((
        LocalTransform::at(5., 1., -2.),
        place(3),
        fixed,
        Area3D::new(VolumeShape::Sphere, [175; 3]),
    ));
    let behind = app
        .world
        .spawn((LocalTransform::at(5., 1., -5.), place(4), fixed));
    app.world.set_parent(probe, Some(parent)).unwrap();
    app.propagate();
    let hit = |app: &GameApp<PhysicsBridge>| {
        app.world
            .get::<RayCast3D>(probe)
            .unwrap()
            .result
            .map(|h| h.target)
    };
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, block);
    assert!(hit(&app).unwrap().area);
    let ray = app.world.get_mut::<RayCast3D>(probe).unwrap();
    ray.radius = 0.12;
    ray.filter.set_exception(3, true).unwrap();
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, behind);
    let changes = app.world.current_events::<RayChanged3D>();
    assert_eq!(changes[0].previous.unwrap().id, 3);
    assert_eq!(changes[0].current.unwrap().id, 4);
    app.world
        .get_mut::<RayCast3D>(probe)
        .unwrap()
        .filter
        .exclude_parent = false;
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, parent);
    let filter = &mut app.world.get_mut::<RayCast3D>(probe).unwrap().filter;
    filter.exclude_parent = true;
    filter.set_exception(4, true).unwrap();
    app.step().unwrap();
    assert!(hit(&app).is_none());
    app.world
        .get_mut::<RayCast3D>(probe)
        .unwrap()
        .filter
        .exceptions
        .clear();
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, block);
}
