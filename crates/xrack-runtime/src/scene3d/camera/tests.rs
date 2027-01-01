use super::*;

#[test]
fn measured_polylines_cross_the_clip_even_with_both_anchors_outside() -> Result<(), &'static str> {
    let camera = SceneCamera::new(0.0, 0.0, 8.0, [400.0, 220.0]).ok_or("camera")?;
    let view = SceneInputView {
        camera,
        models: None,
        renderables: CaptureRenderables::All,
        scissor: None,
        capture: None,
    };
    let pixel = |x, y| Point2D::new(Length(x), Length(y));
    let clip = [pixel(40.0, 40.0), pixel(320.0, 180.0)];
    let path = view
        .project_polyline(
            &[Point3D::new(-20.0, 0.0, 0.0), Point3D::new(20.0, 0.0, 0.0)],
            clip,
        )
        .ok_or("clipped line")?;
    assert!(path.markers.is_empty());
    assert_eq!(path.segments.len(), 1);
    let [left, right] = path.segments[0];
    assert!((left.x.0 - 40.0).abs() < 0.001 && (right.x.0 - 320.0).abs() < 0.001);
    assert_eq!([left.y.0, right.y.0], [110.0; 2]);

    let path = view
        .project_polyline(
            &[Point3D::new(0.0, 0.0, 10.0), Point3D::new(0.0, 1.0, 0.0)],
            clip,
        )
        .ok_or("near plane crossing")?;
    assert_eq!(path.markers.len(), 1);
    assert_eq!(path.segments.len(), 1);
    assert!((path.segments[0][0].y.0 - 40.0).abs() < 0.001);
    Ok(())
}

#[test]
fn view_ray_plane_hits_retain_lens_depth_and_world_units() -> Result<(), &'static str> {
    let settings = SceneCameraSettings::perspective(1.0, None, 0.4, None).ok_or("lens")?;
    let node = CameraNode {
        eye: Vector3::new(3.5, 1.2, 6.0),
        rotation: UnitQuaternion::from_euler_angles(0.23, 0.18, -0.08),
        settings,
        lod_bias: 1.0,
        layers: 1,
    };
    let camera = SceneCamera::from_node(&node, [460.0, 240.0]).ok_or("camera")?;
    let pixel = Point2D::new(Length(145.0), Length(63.0));
    let ray = camera.view_ray(pixel).ok_or("screen ray")?;
    assert!(ray.valid && ray.near_distance > 0.0 && ray.far_distance.is_infinite());
    let normal = Vector3D::new(
        camera.forward.x.into(),
        camera.forward.y.into(),
        camera.forward.z.into(),
    );
    let expected = camera.unproject(pixel, 4.0).ok_or("unprojection")?;
    let next = camera
        .unproject(Point2D::new(Length(pixel.x.0 + 1.0), pixel.y), 4.0)
        .ok_or("adjacent pixel")?;
    let one_pixel = Vector3::new(
        next.x - expected.x,
        next.y - expected.y,
        next.z - expected.z,
    )
    .norm();
    assert!((camera.world_units_per_pixel(expected) - one_pixel).abs() < 1e-6);
    let hit = ray.plane_hit(expected, normal);
    assert!(hit.valid && hit.distance >= 4.0);
    assert!((hit.position.x - expected.x).abs() < 0.0001);
    assert!((hit.position.y - expected.y).abs() < 0.0001);
    assert!((hit.position.z - expected.z).abs() < 0.0001);
    let before_near = camera
        .unproject(pixel, 0.2)
        .ok_or("unprojection before near clip")?;
    assert_eq!(camera.world_units_per_pixel(before_near), 0.0);
    assert!(!ray.plane_hit(before_near, normal).valid);
    assert!(!ray.plane_hit(expected, Vector3D::default()).valid);
    let tangent = Vector3D::new(ray.direction.y, -ray.direction.x, 0.0);
    assert!(!ray.plane_hit(expected, tangent).valid);
    assert!(
        camera
            .view_ray(Point2D::new(Length(-1.0), Length(62.0)))
            .is_none()
    );
    Ok(())
}

#[test]
fn preview_camera_orbit_pan_and_dolly_share_the_selected_pivot() -> Result<(), &'static str> {
    let camera = SceneCamera::new(20.0, 14.0, 8.0, [420.0, 220.0]).ok_or("camera")?;
    let center = Point3D::new(2.8, 1.1, -0.9);
    let bounds = crate::Bounds3D::new(Point3D::new(1.8, 0.1, -1.9), Point3D::new(3.8, 2.1, 0.1));
    let base = camera.fit_named_lens(bounds, 1.18).ok_or("frame")?;
    let mut navigation = PreviewCameraNavigation::default();
    assert!(navigation.nudge([80.0, -35.0], [0.0, 0.0], 0.0));
    let orbited = base.navigate_preview(center, navigation).ok_or("orbit")?;
    assert_ne!(orbited.forward, base.forward);
    assert!((orbited.project(center).point.x.0 - 210.0).abs() < 0.001);
    let edge = Point3D::new(3.5, 1.1, -0.9);
    let span = |camera: SceneCamera| {
        (camera.project(edge).point.x.0 - camera.project(center).point.x.0).abs()
    };
    assert!(navigation.nudge([0.0, 0.0], [0.0, 0.0], -100.0));
    let zoomed = base.navigate_preview(center, navigation).ok_or("dolly")?;
    assert!(span(zoomed) > span(orbited) * 1.3);
    assert!(navigation.nudge([0.0, 0.0], [29.0, -16.0], 0.0));
    let panned = base.navigate_preview(center, navigation).ok_or("pan")?;
    let projected = panned.project(center).point;
    assert!((projected.x.0 - 239.0).abs() < 0.001, "{projected:?}");
    assert!((projected.y.0 - 94.0).abs() < 0.001, "{projected:?}");
    let before = navigation;
    assert!(!navigation.nudge([f64::NAN, 0.0], [0.0, 0.0], 0.0));
    assert_eq!(navigation, before);
    Ok(())
}

#[test]
fn named_lenses_frame_a_box_in_both_aspect_ratios() -> Result<(), &'static str> {
    let shifted = SceneCameraSettings::from_record(
        "frustum",
        40.0,
        2.0,
        0.5,
        120.0,
        [Some(-0.22), Some(0.44), Some(-0.24), Some(0.29)],
        None,
    )
    .ok_or("off-axis lens")?;
    let ortho = SceneCameraSettings::from_record(
        "orthographic",
        45.0,
        2.5,
        0.5,
        120.0,
        [Some(-1.0), None, None, Some(1.8)],
        None,
    )
    .ok_or("orthographic lens")?
    .with_clip_normal(Some(Vector3D::new(0.04, 0.03, -1.0)))
    .ok_or("oblique depth")?;
    let custom = SceneCameraSettings::custom(
        [
            [1.2, 0.14, 0.2, 0.0],
            [0.05, 1.6, 0.1, 0.0],
            [0.08, 0.02, -1.0, -0.2],
            [0.08, 0.02, -1.0, 0.0],
        ],
        "webgpu",
    )
    .ok_or("custom lens")?
    .with_reverse_depth(true);
    let min = Point3D::new(-3125.0, -11.0, 52.0);
    let max = Point3D::new(-3115.0, -5.0, 56.0);
    let bounds = crate::Bounds3D::new(min, max);
    for settings in [shifted, ortho, custom] {
        for viewport in [[168.0, 310.0], [640.0, 240.0]] {
            let node = CameraNode {
                eye: Vector3::new(0.0, 0.0, 6.0),
                rotation: UnitQuaternion::from_euler_angles(0.17, -0.38, 0.25),
                settings,
                lod_bias: 1.25,
                layers: 3,
            };
            let authored = SceneCamera::from_node(&node, viewport).ok_or("camera")?;
            let fitted = authored.fit_named_lens(bounds, 1.2).ok_or("camera fit")?;
            assert_eq!(fitted.forward, authored.forward);
            assert_eq!(fitted.up, authored.up);
            assert_eq!(fitted.reverse_depth(), authored.reverse_depth());
            assert_eq!(fitted.content_rect(), authored.content_rect());
            assert_eq!(fitted.layers, authored.layers);
            let center = fitted.project(bounds.center());
            assert!(center.inside);
            assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 0.03);
            assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 0.03);
            for x in [min.x, max.x] {
                for y in [min.y, max.y] {
                    for z in [min.z, max.z] {
                        let corner = fitted.project(Point3D::new(x, y, z));
                        assert!(corner.inside, "{corner:?}");
                        let [xp, yp] = [corner.point.x.0, corner.point.y.0];
                        assert!((xp - viewport[0] * 0.5).abs() < viewport[0] * 0.46);
                        assert!((yp - viewport[1] * 0.5).abs() < viewport[1] * 0.46);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn panel_pixels_remain_linear_through_a_skewed_projective_lens() -> Result<(), &'static str> {
    let projection = SceneCameraSettings::custom(
        [
            [1.2, 0.14, 0.2, 0.0],
            [0.05, 1.6, 0.1, 0.0],
            [0.08, 0.02, -1.0, -0.2],
            [0.08, 0.02, -1.0, 0.0],
        ],
        "webgpu",
    )
    .ok_or("custom lens")?;
    let node = CameraNode {
        eye: Vector3::new(0.0, 0.0, 6.0),
        rotation: UnitQuaternion::identity(),
        settings: projection,
        lod_bias: 1.0,
        layers: 1,
    };
    let camera = SceneCamera::from_node(&node, [560.0, 320.0])
        .ok_or("view")?
        .with_clip_viewport([0.1, 0.15, 0.8, 0.9]);
    let anchor = Vector3::new(0.3, 0.1, 0.0);
    let [right, down] = camera.panel_pixel_axes(anchor).ok_or("panel axes")?;
    let project = |p: Vector3<f32>| {
        camera
            .project(Point3D::new(p.x.into(), p.y.into(), p.z.into()))
            .point
    };
    let center = project(anchor);
    for [x, y] in [[-43.0, -21.0], [43.0, -21.0], [-43.0, 21.0], [43.0, 21.0]] {
        let corner = project(anchor + right * x + down * y);
        assert!((corner.x.0 - center.x.0 - f64::from(x)).abs() < 0.001);
        assert!((corner.y.0 - center.y.0 - f64::from(y)).abs() < 0.001);
    }
    Ok(())
}

#[test]
fn fitted_camera_contains_translated_bounds_in_portrait_and_landscape() {
    let min = Point3D::new(3000.0, -100.0, -140.0);
    let max = Point3D::new(3400.0, 100.0, 190.0);
    let bounds = crate::Bounds3D::new(min, max);
    for viewport in [[180.0, 620.0], [600.0, 200.0]] {
        let camera = SceneCamera::fitted(bounds, 31.0, -23.0, 1.15, viewport).expect("finite fit");
        for x in [min.x, max.x] {
            for y in [min.y, max.y] {
                for z in [min.z, max.z] {
                    let p = camera.project(Point3D::new(x, y, z));
                    assert!(p.inside && p.depth > 0.0, "{p:?}");
                }
            }
        }
        let center = camera.project(bounds.center());
        assert!(center.inside);
        assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 0.01);
        assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 0.01);
    }
    assert!(
        SceneCamera::fitted(crate::Bounds3D::default(), 0.0, 0.0, 1.0, [100.0, 100.0]).is_none()
    );
}

#[test]
fn reversed_inverse_keeps_distant_receivers_still_across_subpixel_samples() {
    let perspective = |far| SceneCameraSettings::perspective(0.62, None, 0.01, far).unwrap();
    for lens in [
        perspective(Some(1000.)),
        perspective(None),
        SceneCameraSettings::orthographic(7., 4., 0.01, 1000.).unwrap(),
    ] {
        for reversed in [false, true] {
            let node = CameraNode {
                eye: Vector3::new(0.17, 1.57, 3.90),
                rotation: UnitQuaternion::from_euler_angles(-0.043, 0.031, 0.),
                settings: lens.with_reverse_depth(reversed),
                lod_bias: 1.,
                layers: 1,
            };
            let camera = SceneCamera::from_node(&node, [2560., 1440.]).unwrap();
            let wall = camera.eye + camera.forward * 32. + camera.right * 3. + camera.up;
            let sample = |dx: f32| {
                let c = camera.with_clip_offset([dx / 2560., dx / 1440.]);
                let forward = Matrix4::from_row_slice(c.clip_rows().as_flattened()).cast::<f64>();
                let p = forward * Vector4::new(wall.x, wall.y, wall.z, 1.).cast::<f64>();
                let ndc = (p.xyz() / p.w).cast::<f32>();
                let inverse =
                    Matrix4::from_row_slice(c.inverse_reversed_clip_rows().unwrap().as_flattened());
                let at = |z| inverse * Vector4::new(ndc.x, ndc.y, z, 1.);
                let pos = at(if reversed { ndc.z } else { 1. - ndc.z });
                let near = at(1.);
                let far = at(0.);
                let direction = (far.xyz() - near.xyz() * (far.w / near.w)).normalize();
                (pos.xyz() / pos.w, direction)
            };
            let (a, d) = sample(-0.5);
            let (b, e) = sample(0.5);
            // Forward Z is quantized in the depth buffer, so the two
            // world points may share a small but constant offset.
            assert!((a - wall).norm() < 0.005, "{a:?} vs {wall:?}");
            assert!((a - b).norm() < 0.00005, "{a:?} vs {b:?}");
            assert!((d - e).norm() < 1e-6 && d.dot(&camera.forward) > 0.99);
        }
    }
}

#[test]
fn reverse_depth_keeps_distant_values_separate_and_preserves_infinite_matrix_rows() {
    let settings = SceneCameraSettings::from_record(
        "perspective",
        45.0,
        10.0,
        0.001,
        100_000.0,
        [None; 4],
        None,
    )
    .expect("valid perspective");
    let mut node = CameraNode {
        eye: Vector3::new(0.0, 0.0, 100.0),
        rotation: UnitQuaternion::identity(),
        settings,
        lod_bias: 1.0,
        layers: 1,
    };
    let viewport = [432.0, 252.0];
    let values = |camera: SceneCamera| {
        [0.0, 0.02].map(|z| {
            let clip = camera.clip_position([0.0, 0.0, z]);
            clip[2] / clip[3]
        })
    };
    let [far, near] = values(SceneCamera::from_node(&node, viewport).expect("valid viewport"));
    assert_eq!(far, near);
    node.settings = settings.with_reverse_depth(true);
    let reversed = SceneCamera::from_node(&node, viewport).expect("valid reversed viewport");
    let [far, near] = values(reversed);
    assert!(near > far);
    assert_eq!(reversed.depth_clear(), 0.0);

    node.settings = SceneCameraSettings::custom(
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.001],
            [0.0, 0.0, -1.0, 0.0],
        ],
        "webgpu",
    )
    .expect("infinite reversed matrix")
    .with_reverse_depth(true);
    let custom = SceneCamera::from_node(&node, viewport).expect("valid custom viewport");
    assert!(custom.depth_limits()[1].is_infinite());
    let [far, near] = values(custom);
    assert!(near > far);
}

#[test]
fn camera_matrix_cache_reuses_depth_aliases_and_bounds_live_matrix_edits() {
    let cache = CameraMatrixCache::new();
    let matrix = [
        [1.4, 0.2, 0.0, 0.0],
        [0.0, 1.6, 0.0, 0.0],
        [0.0, 0.0, -1.25, -1.25],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let original = cache.get(matrix, "").expect("valid camera");
    assert_eq!(cache.get(matrix, "webgpu"), Some(original));
    assert_eq!(cache.0.borrow().len(), 1);
    assert_ne!(cache.get(matrix, "opengl"), Some(original));
    assert_eq!(cache.0.borrow().len(), 2);
    let mut invalid = matrix;
    invalid[0][0] = f64::NAN;
    assert!(cache.get(invalid, "webgpu").is_none());
    assert!(cache.get(invalid, "webgpu").is_none());
    assert_eq!(cache.0.borrow().len(), 3);
    for step in 1..=MATRIX_CACHE_CAPACITY + 1 {
        let mut edited = matrix;
        edited[0][1] += step as f64 * 0.0025;
        assert!(cache.get(edited, "webgpu").is_some());
    }
    assert_eq!(cache.0.borrow().len(), MATRIX_CACHE_CAPACITY);
    assert_eq!(cache.get(matrix, "webgpu"), Some(original));
}

#[test]
fn a_custom_camera_round_trips_homogeneous_projection_through_pose_and_capture_rect() {
    let source = [
        [1.44, 0.35, 0.06, 0.12],
        [0.12, 1.6, -0.02, 0.08],
        [0.01, -0.02, -1.25, -1.25],
        [0.045, -0.035, -1.0, 0.0],
    ];
    let reference = Matrix4::from_row_slice(source.as_flattened());
    let point = Vector3::new(0.9_f32, 0.5, 3.0);
    let expected = reference
        * Vector4::new(
            f64::from(point.x),
            f64::from(point.y),
            -f64::from(point.z),
            1.0,
        );
    let viewport = [432.0, 272.0];
    let rect = [0.1, 0.2, 0.8, 0.9];
    for (reverse, gl, scale) in [
        (false, false, 1.0),
        (true, false, 1.0),
        (false, true, 1e-140),
        (true, true, 1e140),
    ] {
        let mut rows = source.map(|row| row.map(|value| value * scale));
        if reverse {
            rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
        }
        if gl {
            rows[2] = std::array::from_fn(|i| 2.0 * rows[2][i] - rows[3][i]);
        }
        let settings = SceneCameraSettings::custom(rows, if gl { "opengl" } else { "webgpu" })
            .expect("valid matrix");
        let node = CameraNode {
            eye: Vector3::new(3.0, -2.0, 8.0),
            rotation: UnitQuaternion::from_euler_angles(0.15, -0.23, 0.12),
            settings,
            lod_bias: 1.0,
            layers: 1,
        };
        let camera = SceneCamera::from_node(&node, viewport).expect("valid viewport");
        let world = camera.eye + camera.world_vector(point);
        let [x, y, z] = <[f32; 3]>::from(world).map(f64::from);
        let world_point = Point3D::new(x, y, z);
        let base = camera.project(world_point);
        assert!(base.valid && base.inside);
        assert!(
            (base.point.x.0 - viewport[0] * (0.5 + 0.5 * expected.x / expected.w)).abs() < 1e-3
        );
        assert!(
            (base.point.y.0 - viewport[1] * (0.5 - 0.5 * expected.y / expected.w)).abs() < 1e-3
        );
        let clipped = camera.with_clip_viewport(rect);
        let projected = clipped.project(world_point);
        let [left, top, right, bottom] = rect.map(f64::from);
        assert!(
            (projected.point.x.0 - (left * viewport[0] + (right - left) * base.point.x.0)).abs()
                < 1e-3
        );
        assert!(
            (projected.point.y.0 - (top * viewport[1] + (bottom - top) * base.point.y.0)).abs()
                < 1e-3
        );
        let restored = clipped
            .unproject(projected.point, projected.depth)
            .expect("invertible ray");
        assert!(
            (restored.x - x)
                .abs()
                .max((restored.y - y).abs())
                .max((restored.z - z).abs())
                < 1e-4
        );
        let (ray, start, end) = clipped.pointer_ray(projected.point).expect("viewport ray");
        let delta = world - ray.origin();
        assert!(delta.cross(&ray.direction).norm() < 1e-4);
        assert!((start..=end).contains(&delta.dot(&ray.direction)));
        let actual = clipped.clip_position(world.into());
        assert!((f64::from(actual[2] / actual[3]) - expected.z / expected.w).abs() < 1e-5);
    }
    assert!(SceneCameraSettings::custom([[0.0; 4]; 4], "webgpu").is_none());
    let mut behind = source;
    behind[3] = [0.0, 0.0, 1.0, 0.0];
    assert!(SceneCameraSettings::custom(behind, "webgpu").is_none());
}

#[test]
fn planar_reflection_keeps_mirror_coordinates_and_reverses_camera_winding() {
    let viewer = SceneCamera::new(11.0, 12.0, 6.0, [496.0, 268.0]).expect("viewer");
    let mirror = viewer
        .reflected((Vector3::zeros(), Vector3::z(), 0.001))
        .expect("reflected camera");
    assert!(!viewer.reverses_winding());
    assert!(mirror.reverses_winding());
    assert!(viewer.eye_position()[2] > 0.0 && mirror.eye_position()[2] < 0.0);
    assert_eq!(mirror.sections().cap_color(0), Some(crate::Color(0)));
    let on_plane = Point3D::new(0.8, -0.55, 0.0);
    let original = viewer.project(on_plane).point;
    let captured = mirror.project(on_plane).point;
    assert!((original.x.0 - captured.x.0).abs() < 1e-5);
    assert!((original.y.0 - captured.y.0).abs() < 1e-5);
    assert!(mirror.project(Point3D::new(0.0, 0.0, 0.5)).inside);
    assert!(!mirror.project(Point3D::new(0.0, 0.0, -0.5)).inside);
}

#[test]
fn oblique_depth_planes_clip_the_same_world_points_as_projection_and_rays() {
    let tilt = Vector3D::new(0.5, 0.0, -1.0);
    for kind in ["orthographic", "perspective"] {
        let settings =
            SceneCameraSettings::from_record(kind, 45.0, 5.0, 7.5, 12.0, [None; 4], Some(8.0))
                .and_then(|settings| settings.with_clip_normal(Some(tilt)))
                .expect("valid oblique camera");
        let node = CameraNode {
            eye: Vector3::new(0.0, 0.0, 8.0),
            rotation: UnitQuaternion::identity(),
            settings,
            lod_bias: 1.0,
            layers: 1,
        };
        let camera = SceneCamera::from_node(&node, [432.0, 252.0]).expect("valid viewport");
        let [start, end] = camera.depth_limits();
        assert!(start < 7.5 && end > 12.0);
        let inverse = Matrix4::from_row_slice(
            camera
                .inverse_clip_rows()
                .expect("invertible projection")
                .as_flattened(),
        );
        for ([x, z], inside) in [
            ([-2.0, 0.0], false),
            ([2.0, 0.0], true),
            ([-2.0, -3.8], true),
            ([2.0, -3.8], false),
        ] {
            let point = Point3D::new(x, 0.0, z);
            let projected = camera.project(point);
            assert!(projected.valid);
            assert_eq!(projected.inside, inside);
            let (ray, near, far) = camera.pointer_ray(projected.point).expect("valid ray");
            let world = Vector3::new(x as f32, 0.0, z as f32);
            let distance = (world - ray.origin()).dot(&ray.direction);
            assert_eq!((near..=far).contains(&distance), inside);
            let clip = camera.clip_position(world.into());
            let restored = inverse * nalgebra::Vector4::from(clip);
            assert!((restored.xyz() / restored.w - world).norm() < 1e-4);
        }
    }
}

#[test]
fn partial_orthographic_edges_use_the_resolved_vertical_span_on_resize() {
    let settings = SceneCameraSettings::from_record(
        "orthographic",
        45.0,
        10.0,
        0.1,
        100.0,
        [Some(-2.0), None, Some(-1.0), Some(3.0)],
        None,
    )
    .expect("valid authored bounds");
    let node = CameraNode {
        eye: Vector3::new(0.0, 0.0, 8.0),
        rotation: UnitQuaternion::identity(),
        settings,
        lod_bias: 1.0,
        layers: 1,
    };
    for (viewport, [center_x, right]) in
        [([400.0, 200.0], [1.0, 4.0]), ([200.0, 200.0], [0.0, 2.0])]
    {
        let camera = SceneCamera::from_node(&node, viewport).expect("valid viewport");
        let center = camera.project(Point3D::new(center_x, 1.0, 0.0));
        assert!(center.inside);
        assert!((center.point.x.0 - viewport[0] * 0.5).abs() < 1e-4);
        assert!((center.point.y.0 - viewport[1] * 0.5).abs() < 1e-4);
        let edge = camera.project(Point3D::new(right, 1.0, 0.0));
        assert!((edge.point.x.0 - viewport[0]).abs() < 1e-4);
        let ray = camera
            .pointer_ray(center.point)
            .expect("center defines a parallel ray");
        assert!((f64::from(ray.0.origin().x) - center_x).abs() < 1e-5);
        assert_eq!(ray.0.direction, -Vector3::z());
    }
}
