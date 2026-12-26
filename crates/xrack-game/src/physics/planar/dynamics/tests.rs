use super::*;
use crate::{GameApp, physics::PhysicsBridge};

fn app() -> Result<GameApp<PhysicsBridge>, GameError> {
    let dt = Duration::from_millis(10);
    GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), dt)?)
}
fn actor(id: u32) -> Placement {
    Placement {
        id,
        kind: "object".into(),
        at: [0; 2],
    }
}
fn shape(shape: Shape2D, w: u16, h: u16) -> Collider2D {
    Collider2D {
        enabled: true,
        footprint: Footprint {
            shape,
            width: w,
            depth: h,
            ..Default::default()
        },
    }
}
#[test]
fn planar_contacts_and_masks_preserve_visual_height_and_allow_live_detach() -> Result<(), GameError>
{
    let mut app = app()?;
    let base = app.world.spawn((
        actor(1),
        LocalTransform::at(0., 0., 3.),
        shape(Shape2D::Rectangle, 1600, 100),
        RigidBody2D {
            kind: BodyKind2D::Fixed,
            ..Default::default()
        },
    ));
    let ball = app.world.spawn((
        actor(2),
        LocalTransform::at(0., 7., 0.),
        shape(Shape2D::Circle, 100, 100),
        RigidBody2D {
            gravity: 9.81,
            ccd: true,
            ..Default::default()
        },
    ));
    let get = |app: &GameApp<PhysicsBridge>| {
        app.world
            .get::<GlobalTransform>(ball)
            .unwrap()
            .current
            .origin()
    };
    for _ in 0..170 {
        app.step()?;
    }
    let p = get(&app);
    assert_eq!(p.y, 7.);
    assert!((p.z - 2.).abs() < 0.05, "{p:?}");
    assert_eq!(app.host.planar_counts(), (2, 0));
    app.world
        .insert(base, CollisionLayers { layer: 1, mask: 0 })
        .unwrap();
    for _ in 0..50 {
        app.step()?;
    }
    assert!(get(&app).z > 3.);
    app.world.get_mut::<Collider2D>(ball).unwrap().enabled = false;
    app.step()?;
    assert_eq!(app.host.planar_counts(), (1, 0));
    app.world.despawn(base);
    app.step()?;
    assert_eq!(app.host.planar_counts(), (0, 0));
    Ok(())
}
#[test]
fn all_planar_constraints_use_live_rebuilt_handles_and_expire_on_despawn() -> Result<(), GameError>
{
    for kind in [
        JointKind2D::Fixed,
        JointKind2D::Distance,
        JointKind2D::Slider,
        JointKind2D::Hinge,
    ] {
        let mut app = app()?;
        let fixed = app.world.spawn((
            actor(1),
            LocalTransform::at(0., 0., 0.),
            shape(Shape2D::Circle, 20, 20),
            RigidBody2D {
                kind: BodyKind2D::Fixed,
                ..Default::default()
            },
        ));
        let moving = app.world.spawn((
            actor(2),
            LocalTransform::at(1., 1., 0.),
            shape(Shape2D::Capsule, 65, 40),
            RigidBody2D::default(),
            Joint2D {
                target: EntityRef::new(1),
                kind,
                max: if kind == JointKind2D::Hinge { 90. } else { 1.5 },
                ..Default::default()
            },
        ));
        validate_planar_bodies(&app.world)?;
        app.step()?;
        let sample = app.host.joint_2d(moving).unwrap();
        assert!(sample.position.is_finite());
        if kind == JointKind2D::Distance {
            assert!((sample.position - 1.).abs() < 0.01);
        }
        if matches!(kind, JointKind2D::Hinge | JointKind2D::Slider) {
            let j = app.world.get_mut::<Joint2D>(moving).unwrap();
            j.motor_force = 120.;
            j.motor_speed = if kind == JointKind2D::Hinge { 45. } else { 1. };
            for _ in 0..25 {
                app.step()?;
            }
            assert!(app.host.joint_2d(moving).unwrap().position.abs() > 0.01);
        }
        app.world
            .get_mut::<Collider2D>(moving)
            .unwrap()
            .footprint
            .width = 48;
        app.step()?;
        assert_eq!(app.host.planar_counts(), (2, 1));
        app.world.despawn(fixed);
        app.step()?;
        assert_eq!(app.host.planar_counts(), (1, 0));
        assert!(app.host.joint_2d(moving).is_none());
    }
    Ok(())
}

#[test]
fn independent_planar_space_resolves_only_its_own_contacts() -> Result<(), GameError> {
    use crate::physics::PhysicsSpace;
    let mut app = app()?;
    let base = app.world.spawn((
        actor(1),
        LocalTransform::at(0., 0., 3.),
        shape(Shape2D::Rectangle, 1600, 100),
        RigidBody2D {
            kind: BodyKind2D::Fixed,
            ..Default::default()
        },
        PhysicsSpace::default(),
    ));
    let body = RigidBody2D {
        gravity: 9.81,
        ccd: true,
        ..Default::default()
    };
    let ball = app.world.spawn((
        actor(2),
        LocalTransform::at(0., 0., 0.),
        shape(Shape2D::Circle, 100, 100),
        body,
        PhysicsSpace {
            owner: xrack_ecs::EntityRef::new(1),
            ..Default::default()
        },
    ));
    let other = app.world.spawn((
        actor(3),
        LocalTransform::at(0., 0., 0.),
        shape(Shape2D::Circle, 100, 100),
        body,
    ));
    for _ in 0..110 {
        app.step()?;
    }
    let position = |e| app.world.get::<LocalTransform>(e).unwrap().0.origin().z;
    assert!((position(ball) - 2.).abs() < 0.06);
    assert!(position(other) > 4.);
    assert_eq!(
        app.host
            .space_for(&app.world, base)
            .unwrap()
            .planar_counts(),
        (2, 0)
    );
    Ok(())
}
