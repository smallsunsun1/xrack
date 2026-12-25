use super::*;
use crate::transform::LocalTransform;
use shape::{add, dot, mul, sub};

fn project(shape: Shape2D, width: u16, depth: u16, yaw: i16, at: [f64; 2]) -> Projection {
    Footprint {
        shape,
        width,
        depth,
        yaw,
        x: 0,
        z: 0,
    }
    .at(LocalTransform::at(at[0], 0., at[1]).0)
    .unwrap()
}

#[test]
fn casts_respect_capsule_end_caps_box_corners_and_the_contact_normal() {
    let ball = Projection::circle([-5., 0.], 0.25).unwrap();
    let rect = project(Shape2D::Rectangle, 100, 200, 0, [0.; 2]);
    let hit = ball.cast([10., 0.], rect).unwrap();
    assert!((hit.fraction - 0.425).abs() < 1e-10);
    assert_eq!(hit.normal, [-1., 0.]);
    let hit = ball.translated([0., 1.15]).cast([10., 0.], rect).unwrap();
    assert!((hit.fraction - 0.43).abs() < 1e-10);
    assert!((hit.normal[0] + 0.8).abs() < 1e-10 && (hit.normal[1] - 0.6).abs() < 1e-10);
    let capsule = project(Shape2D::Capsule, 100, 200, 0, [0.; 2]);
    assert_eq!(ball.cast([10., 0.], capsule).unwrap().normal, [-1., 0.]);
    assert!(
        ball.translated([0., 1.251])
            .cast([10., 0.], capsule)
            .is_none()
    );
    assert!(
        ball.translated([0., 1.249])
            .cast([10., 0.], capsule)
            .is_some()
    );
    let overlap = ball.translated([5., 0.]).cast([0.; 2], rect).unwrap();
    assert!((overlap.penetration - 0.75).abs() < 1e-12);
    assert!(ball.cast([f64::NAN, 0.], rect).is_none());
}

#[test]
fn capsule_end_caps_bound_collinear_sweeps_and_parallel_overlaps() {
    for yaw in [-178, -135, -90, -12, 0, 41, 90, 155, 180] {
        let area = project(Shape2D::Capsule, 460, 320, yaw, [0.; 2]);
        let axis = area.axis();
        for sign in [-1., 1.] {
            let start = mul(axis, sign * 3.75);
            let delta = mul(axis, -sign * 6.8);
            let actor = Projection::circle(start, 0.24).unwrap();
            assert!(
                !area.overlaps(actor) && !actor.overlaps(area),
                "{yaw} {sign}"
            );
            assert!(!actor.translated(delta).overlaps(area));
            let hit = actor.cast(delta, area).unwrap();
            assert!(
                (hit.fraction - (3.75 - 2.54) / 6.8).abs() < 1e-10,
                "{hit:?}"
            );
            assert!((dot(hit.normal, axis) - sign).abs() < 1e-10);
            let cap = project(Shape2D::Capsule, 120, 60, yaw, start);
            assert!(!area.overlaps(cap) && !cap.overlaps(area));
            let hit = cap.cast(delta, area).unwrap();
            assert!((hit.fraction - (3.75 - 2.9) / 6.8).abs() < 1e-10);
            let at = cap.translated(mul(axis, -sign));
            let contact = area.cast([0.; 2], at).unwrap();
            assert!((contact.penetration - 0.15).abs() < 1e-10);
            assert!((dot(contact.normal, axis) + sign).abs() < 1e-10);
        }
    }
    let segment = Projection::capsule([-1., 0.], [1., 0.], 0.).unwrap();
    let point = Projection::circle([-2., 0.], 0.).unwrap();
    assert!(!point.overlaps(segment));
    let hit = point.cast([2., 0.], segment).unwrap();
    assert_eq!((hit.fraction, hit.normal), (0.5, [-1., 0.]));
    assert!(point.translated([2., 0.]).overlaps(segment));
}

#[test]
fn every_pair_is_symmetric_and_contact_brackets_the_first_overlap() {
    let variants = [Shape2D::Circle, Shape2D::Capsule, Shape2D::Rectangle];
    for a in variants {
        for b in variants {
            for angle in (-179..180).step_by(13) {
                let left = project(a, 51, 241, angle, [-9., 1.75]);
                let right = project(b, 136, 31, 25, [0.; 2]);
                let delta = [18., -3.5];
                let first = left.cast(delta, right).unwrap();
                let reverse = right.cast(mul(delta, -1.), left).unwrap();
                assert!(
                    (reverse.fraction - first.fraction).abs() < 1e-8,
                    "{a:?} {b:?} {angle}"
                );
                assert!(dot(first.normal, delta) < 0.);
                assert!(
                    !left
                        .translated(mul(delta, first.fraction - 1e-7))
                        .overlaps(right)
                );
                assert!(
                    left.translated(mul(delta, first.fraction + 1e-7))
                        .overlaps(right)
                );
            }
        }
    }
}

#[test]
fn local_footprint_offsets_follow_world_yaw_and_capsules_keep_their_end_radius() {
    let mut f = Footprint {
        shape: Shape2D::Capsule,
        width: 200,
        depth: 40,
        yaw: 90,
        x: 100,
        z: -50,
    };
    let t = LocalTransform::at(2., -17., 4.).0;
    let s = f.at(t).unwrap();
    assert_eq!(s.center(), [3., 3.5]);
    assert_eq!(s.radius(), 0.2);
    assert_eq!(s.half_extents(), [0.8, 0.]);
    assert!(s.overlaps(Projection::circle([3., 4.49], 0.).unwrap()));
    assert!(!s.overlaps(Projection::circle([3.3, 4.], 0.).unwrap()));
    assert!(Projection::circle([f64::NAN, 0.], 1.).is_none());
    f.width = 0;
    assert!(f.at(t).is_none());
    let p = s.center();
    assert_eq!(add(p, sub([0.; 2], p)), [0.; 2]);
}

use crate::{GameApp, map::Placement, physics::CollisionLayers};
use std::time::Duration;

fn scene_id(id: u32) -> Placement {
    Placement {
        id,
        at: [0; 2],
        kind: "actor".into(),
    }
}
#[test]
fn events_are_filtered_directionally_sorted_and_survive_removal_and_reused_slots() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let mask = CollisionLayers { layer: 64, mask: 2 };
    let target = CollisionLayers { layer: 2, mask: 0 };
    let watcher = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        scene_id(9),
        Area2D::default(),
        mask,
    ));
    let one = app.world.spawn((
        LocalTransform::at(1., 0., 0.),
        scene_id(5),
        Collider2D::default(),
        target,
    ));
    let two = app.world.spawn((
        LocalTransform::at(-1., 0., 0.),
        scene_id(3),
        Collider2D::default(),
        target,
    ));
    let other = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        scene_id(4),
        Area2D::default(),
        target,
    ));
    app.add_plugin(AreaPlugin).unwrap();
    let trace = |app: &GameApp| {
        app.world
            .current_events::<AreaEvent2D>()
            .iter()
            .map(|e| (e.observer, e.phase, e.target.id, e.target.area))
            .collect::<Vec<_>>()
    };
    app.step().unwrap();
    use AreaPhase::{Entered, Exited};
    assert_eq!(
        trace(&app),
        [
            (watcher, Entered, 3, false),
            (watcher, Entered, 4, true),
            (watcher, Entered, 5, false)
        ]
    );
    assert!(
        app.world
            .get::<Area2D>(watcher)
            .unwrap()
            .contains(one, false)
    );
    app.step().unwrap();
    assert!(trace(&app).is_empty());
    app.world.get_mut::<Area2D>(other).unwrap().monitorable = false;
    app.world.despawn(one);
    let replacement = app.world.spawn((
        LocalTransform::at(1., 0., 0.),
        scene_id(5),
        Collider2D::default(),
        target,
    ));
    app.step().unwrap();
    assert_eq!(
        trace(&app),
        [
            (watcher, Exited, 4, true),
            (watcher, Exited, 5, false),
            (watcher, Entered, 5, false)
        ]
    );
    assert_eq!(
        app.world.current_events::<AreaEvent2D>()[1].target.entity,
        one
    );
    assert!(
        app.world
            .get::<Area2D>(watcher)
            .unwrap()
            .contains(replacement, false)
    );
    app.world.get_mut::<CollisionLayers>(two).unwrap().layer = 4;
    app.step().unwrap();
    assert_eq!(trace(&app), [(watcher, Exited, 3, false)]);
    app.world.get_mut::<Area2D>(watcher).unwrap().monitoring = false;
    app.step().unwrap();
    assert_eq!(trace(&app), [(watcher, Exited, 5, false)]);
    assert!(
        app.world
            .get::<Area2D>(watcher)
            .unwrap()
            .members()
            .is_empty()
    );
}

#[test]
fn a_player_can_walk_through_a_capsule_and_return_on_its_center_line() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let sensor = app.world.spawn((
        LocalTransform::at(3.75, 0., 0.),
        Area2D::new(Footprint {
            shape: Shape2D::Capsule,
            width: 460,
            depth: 320,
            ..Default::default()
        }),
    ));
    let actor = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        Collider2D {
            footprint: Footprint {
                width: 48,
                ..Default::default()
            },
            ..Default::default()
        },
    ));
    app.add_plugin(AreaPlugin).unwrap();
    use AreaPhase::*;
    for (position, phase) in [
        (0., None),
        (1.2, None),
        (1.3, Some(Entered)),
        (3.75, None),
        (6.3, Some(Exited)),
        (6.8, None),
        (6.2, Some(Entered)),
        (1.2, Some(Exited)),
        (6.8, Some(Crossed)),
    ] {
        app.world
            .get_mut::<LocalTransform>(actor)
            .unwrap()
            .set_position(position, 0., 0.);
        app.step().unwrap();
        let events = app.world.current_events::<AreaEvent2D>();
        assert_eq!(
            events.len(),
            usize::from(phase.is_some()),
            "at x={position}"
        );
        assert_eq!(events.first().map(|e| e.phase), phase, "at x={position}");
        let a = app.world.get::<Area2D>(sensor).unwrap();
        assert_eq!(a.contains(actor, false), (position - 3.75).abs() <= 2.54);
    }
}

#[test]
fn relative_sweep_handles_fast_moving_areas_and_bodies_without_reporting_a_stay() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let sensor = app
        .world
        .spawn((LocalTransform::at(15., 0., 0.), Area2D::default()));
    let actor = app
        .world
        .spawn((LocalTransform::at(-15., 1., 0.), Collider2D::default()));
    app.add_plugin(AreaPlugin).unwrap();
    app.world
        .get_mut::<LocalTransform>(actor)
        .unwrap()
        .set_position(10., 0., 0.);
    app.world
        .get_mut::<LocalTransform>(sensor)
        .unwrap()
        .set_position(-10., 0., 0.);
    app.step().unwrap();
    let events = app.world.current_events::<AreaEvent2D>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].phase, AreaPhase::Crossed);
    assert_eq!(events[0].target.entity, actor);
    assert!(
        app.world
            .get::<Area2D>(sensor)
            .unwrap()
            .members()
            .is_empty()
    );
    app.world
        .get_mut::<LocalTransform>(actor)
        .unwrap()
        .set_position(-40., 0., 0.);
    app.world
        .get_mut::<LocalTransform>(sensor)
        .unwrap()
        .set_position(-60., 0., 0.);
    app.step().unwrap();
    assert!(app.world.current_events::<AreaEvent2D>().is_empty());
}

#[test]
fn casts_include_sensors_only_on_request_and_break_ties_by_scene_id() {
    let mut w = xrack_ecs::World::new();
    let at = LocalTransform::at(1., 0., 0.);
    let _late = w.spawn((at, scene_id(100), Collider2D::default()));
    let early = w.spawn((at, scene_id(3), Collider2D::default()));
    let area = w.spawn((
        LocalTransform::at(-2., 2., 0.),
        scene_id(4),
        Area2D::default(),
    ));
    let space = Space2D::capture(&w);
    let start = [-6., 0.];
    let to = [3., 0.];
    let first = space.ray(start, to, Query2D::default()).unwrap();
    assert_eq!(first.target.entity, early);
    assert!((first.contact.fraction - 6.5 / 9.).abs() < 1e-10);
    let all = space.cast_all(
        Projection::circle(start, 0.2).unwrap(),
        sub(to, start),
        Query2D {
            areas: true,
            ..Default::default()
        },
    );
    assert_eq!(all[0].target.entity, area);
    assert_eq!(
        all.iter().map(|h| h.target.id).collect::<Vec<_>>(),
        [4, 3, 100]
    );
    assert!(
        space
            .ray(
                start,
                to,
                Query2D {
                    mask: 0,
                    ..Default::default()
                }
            )
            .is_none()
    );
}

#[test]
fn probes_only_notify_target_transitions_and_include_circle_reach() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let sensor = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        RayCast2D::default(),
        Collider2D::default(),
    ));
    let prop = app
        .world
        .spawn((LocalTransform::at(2., 0., 0.), Collider2D::default()));
    app.add_plugin(AreaPlugin).unwrap();
    app.step().unwrap();
    let hit = app.world.get::<RayCast2D>(sensor).unwrap().result.unwrap();
    assert_eq!(hit.hit.target.entity, prop);
    assert_eq!(hit.distance, 1.5);
    assert_eq!(hit.point, [1.5, 0.]);
    assert_eq!(app.world.current_events::<RayChanged2D>().len(), 1);
    app.world
        .get_mut::<LocalTransform>(prop)
        .unwrap()
        .set_position(1.5, 0., 0.6);
    app.world.get_mut::<RayCast2D>(sensor).unwrap().radius = 20;
    app.step().unwrap();
    let hit = app.world.get::<RayCast2D>(sensor).unwrap().result.unwrap();
    assert_eq!(hit.hit.target.entity, prop);
    assert!(hit.distance < 1.5);
    assert!(app.world.current_events::<RayChanged2D>().is_empty());
    app.world.get_mut::<RayCast2D>(sensor).unwrap().radius = 0;
    app.step().unwrap();
    assert!(app.world.get::<RayCast2D>(sensor).unwrap().result.is_none());
    assert_eq!(
        app.world.current_events::<RayChanged2D>()[0]
            .previous
            .unwrap()
            .entity,
        prop
    );
}

#[test]
fn retained_queries_match_a_clean_capture_after_parent_filter_and_membership_edits() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let parent = app.world.spawn((LocalTransform::at(-3., 0., 0.),));
    let subject = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        scene_id(7),
        Collider2D::default(),
    ));
    app.world.set_parent(subject, Some(parent)).unwrap();
    let origin = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        scene_id(9),
        Area2D::default(),
        RayCast2D::default(),
    ));
    app.add_plugin(AreaPlugin).unwrap();
    let mut prop = None;
    for i in 0..64 {
        match i % 8 {
            0 => app
                .world
                .get_mut::<LocalTransform>(parent)
                .unwrap()
                .set_position(f64::from(i % 3) - 1., 0., 0.),
            1 => {
                app.world
                    .insert(subject, CollisionLayers { layer: 0, mask: 0 })
                    .unwrap();
            }
            2 => {
                app.world.remove::<CollisionLayers>(subject);
            }
            3 => {
                prop = Some(app.world.spawn((
                    LocalTransform::at(1., 0., 0.),
                    scene_id(42),
                    Collider2D::default(),
                )));
            }
            4 => {
                app.world.get_mut::<Collider2D>(subject).unwrap().enabled = false;
            }
            5 => {
                app.world.despawn(prop.take().unwrap());
            }
            6 => {
                app.world.get_mut::<Collider2D>(subject).unwrap().enabled = true;
            }
            _ => {
                app.world.get_mut::<Placement>(subject).unwrap().id += 1;
            }
        }
        app.step().unwrap();
        let latest = app.world.resource::<Space2D>().unwrap();
        let fresh = Space2D::capture(&app.world);
        assert_eq!(latest.entries, fresh.entries, "step {i}");
        let area = app.world.get::<Area2D>(origin).unwrap();
        let filter = Query2D {
            exclude: Some(origin),
            ..Default::default()
        };
        let probe = app.world.get::<RayCast2D>(origin).unwrap();
        let hits = fresh.cast_all(
            area.footprint.at(LocalTransform::default().0).unwrap(),
            [0.; 2],
            filter,
        );
        assert_eq!(
            hits.into_iter().map(|h| h.target).collect::<Vec<_>>(),
            area.members()
        );
        assert_eq!(probe.result, probe.cast(&app.world, origin, &fresh));
        app.step().unwrap();
        assert!(app.world.current_events::<AreaEvent2D>().is_empty());
        assert!(app.world.current_events::<RayChanged2D>().is_empty());
    }
}

#[test]
fn an_intermediate_motion_query_keeps_first_pose_and_filter_changes_do_not_fake_crossings() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let zone = app
        .world
        .spawn((LocalTransform::default(), Area2D::default()));
    let actor = app
        .world
        .spawn((LocalTransform::at(-6., 0., 0.), Collider2D::default()));
    app.add_plugin(AreaPlugin).unwrap();
    app.step().unwrap();
    for x in [-2.5, 0., 6.] {
        app.world
            .get_mut::<LocalTransform>(actor)
            .unwrap()
            .set_position(x, 0., 0.);
        Space2D::with_current(&mut app.world, |_, s| {
            assert_eq!(
                s.shapes()
                    .find(|(k, _)| k.entity == actor)
                    .unwrap()
                    .1
                    .center()[0],
                x
            );
        });
    }
    app.step().unwrap();
    let events = app.world.current_events::<AreaEvent2D>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].phase, AreaPhase::Crossed);
    app.world.get_mut::<Area2D>(zone).unwrap().monitoring = false;
    app.step().unwrap();
    app.world.get_mut::<Area2D>(zone).unwrap().monitoring = true;
    app.world
        .get_mut::<LocalTransform>(actor)
        .unwrap()
        .set_position(-6., 0., 0.);
    app.step().unwrap();
    assert!(app.world.current_events::<AreaEvent2D>().is_empty());
}

#[test]
fn child_rays_track_reparenting_at_equal_poses_and_skip_excluded_solids_and_areas() {
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let a = app.world.spawn((
        scene_id(1),
        LocalTransform::at(0., 0., 0.),
        Collider2D::default(),
    ));
    let b = app.world.spawn((
        scene_id(2),
        LocalTransform::at(0., 0., 0.),
        Collider2D::default(),
    ));
    let blocker = app.world.spawn((
        scene_id(3),
        LocalTransform::at(3., 0., 0.),
        Collider2D::default(),
        Area2D::default(),
    ));
    let far = app.world.spawn((
        scene_id(4),
        LocalTransform::at(6., 0., 0.),
        Collider2D::default(),
    ));
    let probe = app.world.spawn((
        scene_id(5),
        LocalTransform::at(-2., 0., 0.),
        RayCast2D {
            x: 1000,
            areas: true,
            ..Default::default()
        },
    ));
    app.world.set_parent(probe, Some(a)).unwrap();
    app.propagate();
    app.add_plugin(AreaPlugin).unwrap();
    let hit = |app: &GameApp| {
        app.world
            .get::<RayCast2D>(probe)
            .unwrap()
            .result
            .map(|h| h.hit.target)
    };
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, b);
    app.world.set_parent(probe, Some(b)).unwrap();
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, a);
    let changes = app.world.current_events::<RayChanged2D>();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].previous.unwrap().entity, b);
    assert_eq!(changes[0].current.unwrap().entity, a);
    let filter = &mut app.world.get_mut::<RayCast2D>(probe).unwrap().filter;
    filter.set_exception(1, true).unwrap();
    filter.set_exception(1, true).unwrap();
    assert_eq!(filter.exceptions.len(), 1);
    app.step().unwrap();
    let middle = hit(&app).unwrap();
    assert!(middle.area && middle.entity == blocker);
    let ray = app.world.get_mut::<RayCast2D>(probe).unwrap();
    ray.filter.set_exception(3, true).unwrap();
    ray.radius = 10;
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, far);
    app.world
        .get_mut::<RayCast2D>(probe)
        .unwrap()
        .filter
        .exclude_parent = false;
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, b);
    app.world
        .get_mut::<RayCast2D>(probe)
        .unwrap()
        .filter
        .set_exception(1, false)
        .unwrap();
    app.step().unwrap();
    assert_eq!(hit(&app).unwrap().entity, a);
    app.step().unwrap();
    assert!(app.world.current_events::<RayChanged2D>().is_empty());
}

#[test]
fn exception_list_rejects_placeholder_duplicate_and_out_of_range_edits() {
    let mut filter = crate::physics::RayFilter::default();
    assert!(filter.set_exception(0, true).is_err());
    assert!(!filter.contains(0));
    for id in 1..=xrack_ecs::MAX_LIST_ITEMS as u32 {
        filter.set_exception(id, true).unwrap();
    }
    assert!(filter.valid());
    assert!(filter.set_exception(u32::MAX, true).is_err());
    filter.set_exception(1, false).unwrap();
    filter.set_exception(1, false).unwrap();
    filter.set_exception(u32::MAX, true).unwrap();
    assert!(filter.contains(u32::MAX));
    filter.exceptions[0] = filter.exceptions[1];
    assert!(!filter.valid());
    filter.exceptions[0] = Default::default();
    assert!(!filter.valid());
}

#[test]
fn simultaneous_sweeps_detect_fast_crossings_and_preserve_relative_motion() {
    let a = Projection::circle([0., 0.], 1.).unwrap();
    let b = Projection::circle([10., 0.], 1.).unwrap();
    let motion = [6., 0.];
    assert!(a.cast(motion, b).is_none());
    let hit = a.cast_moving(motion, b, [-6., 0.]).unwrap();
    assert!((hit.fraction - 2. / 3.).abs() < 1e-8);
    assert!(a.cast_moving(motion, b, motion).is_none());
    assert!(a.cast_moving(motion, b, [f64::INFINITY, 0.]).is_none());
    let target = Projection::capsule([10., -1.], [10., 1.], 0.5).unwrap();
    let plate = Projection::rectangle([0., 0.], [1., 2.]).unwrap();
    let touch = plate.cast_moving([5., 0.], target, [-5., 0.]).unwrap();
    assert!((touch.fraction - 0.85).abs() < 1e-7);
}
