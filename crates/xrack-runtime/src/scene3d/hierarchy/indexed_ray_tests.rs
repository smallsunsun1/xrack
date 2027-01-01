use super::*;
use crate::scene3d::{Ray3D, RayRows, SceneRay, raycast};
use std::{hint::black_box, time::Instant};

#[test]
fn distance_masks_keep_instance_order_at_the_interval_boundary() {
    let box_at_origin = SceneObject::cuboid("box", [0.0; 3], [1.0; 3], [0.0; 3], Color(0xffffffff))
        .expect("test box");
    let mut objects = vec![box_at_origin.clone(); 65];
    objects[0] = box_at_origin.clone().with_instancing_lod_range([0.0, 10.0]);
    objects[64] = box_at_origin.with_instancing_lod_range([10.0, -1.0]);
    let geometry = SceneGeometry::new(objects, 0);
    let near = geometry
        .distance_visibility([0.0, 0.0, 9.0])
        .expect("near mask");
    let far = geometry
        .distance_visibility([0.0, 0.0, 10.0])
        .expect("far mask");
    let farther = geometry
        .distance_visibility([0.0, 0.0, 11.0])
        .expect("reused mask");
    assert_eq!(near.runs(0..65).collect::<Vec<_>>(), [0..64]);
    assert_eq!(far.runs(0..65).collect::<Vec<_>>(), [1..65]);
    assert!(Arc::ptr_eq(&far, &farther));
    let shared = SceneVisibility::intersect(&near, &far);
    assert_eq!(shared.visible_count(), 63);
    assert_eq!(shared.runs(0..65).collect::<Vec<_>>(), [1..64]);
}

#[test]
fn repeated_scene_rays_prune_large_scenes_and_keep_coplanar_order() {
    const SIDE: usize = 64;
    let cube = |id: String, center: [f32; 3]| {
        SceneObject::cuboid(id, center, [0.8; 3], [0.0; 3], Color(0xffffffff))
            .expect("test box has a valid transform")
    };
    let mut objects = vec![
        cube("first".into(), [0.0; 3]).with_source_row(0),
        cube("second".into(), [0.0; 3]).with_source_row(1),
        cube("behind".into(), [0.0, 0.0, -2.0]).with_source_row(2),
    ];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let center = [(x as f32 - 31.0) * 3.0, (y as f32 - 31.0) * 3.0, 0.0];
            if center != [0.0; 3] {
                objects.push(cube(format!("{x},{y}"), center));
            }
        }
    }
    let geometry = SceneGeometry::new(objects, 0);
    let ray = Ray3D::new([0.0, 0.0, 5.0], [0.0, 0.0, -1.0]).expect("test ray");
    let query = SceneRay::new(ray, 0.0, 12.0, u64::MAX);
    let first = query.first(&geometry, &RayRows::All);
    let linear = raycast(&geometry, ray, 12.0).expect("ray reaches the center");
    assert_eq!(first.object_id, "first");
    assert_eq!(first, linear.into());
    let hits = query.all(&geometry, &RayRows::All).snapshot();
    assert_eq!(
        hits.iter()
            .map(|hit| hit.object_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "behind"]
    );
    let span = BoundsSegment {
        origin: Vector3::new(0.0, 0.0, 5.0),
        direction: -Vector3::z(),
        min: 0.0,
        max: 12.0,
        expansion: Vector3::zeros(),
    };
    let mut candidates = 0;
    geometry.visit_ray(span, |_, limit| {
        candidates += 1;
        limit
    });
    assert!(candidates <= 24, "{candidates} candidates");

    let start = Instant::now();
    for _ in 0..512 {
        black_box(query.first(black_box(&geometry), &RayRows::All));
    }
    let indexed = start.elapsed();
    let start = Instant::now();
    for _ in 0..512 {
        black_box(raycast(black_box(&geometry), ray, 12.0));
    }
    let scan = start.elapsed();
    eprintln!(
        "{}/{} object candidates; 512 warm rays: indexed {indexed:?}, linear {scan:?}",
        candidates,
        geometry.len()
    );
}
