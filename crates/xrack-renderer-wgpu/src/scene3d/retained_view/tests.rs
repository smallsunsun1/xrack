use super::*;
use std::time::Duration;

#[test]
fn automatic_cache_backs_off_only_after_submitted_misses_and_recovers() {
    let mut policy = Admission::default();
    policy.pending = Some(false);
    policy.finish(true);
    assert_eq!(policy.skip, 0);
    policy.pending = Some(false);
    policy.finish(false);
    assert_eq!(policy.skip, 0);
    for expected in [2, 4, 8, 16, 16] {
        policy.pending = Some(false);
        policy.finish(true);
        assert_eq!(policy.skip, expected);
        for _ in 0..expected {
            policy.finish(true);
        }
        assert_eq!(policy.skip, 0);
    }
    policy.pending = Some(true);
    policy.finish(true);
    assert_eq!(policy.misses, 0);
    policy.pending = Some(false);
    policy.finish(true);
    assert_eq!(policy.skip, 0);
}

#[test]
fn independently_due_views_publish_the_last_change_and_do_not_hold_resizes()
-> Result<(), Box<dyn std::error::Error>> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut pool = ViewportTextures::default();
    let start = web_time::Instant::now();
    let mut camera = Node::new("SceneView3D", Some("map"));
    let _feature = crate::register_render_feature(
        "test/cached-ao",
        crate::RenderFeature::ambient_occlusion(true),
    )?;
    let registry = crate::scene3d::extensions::RegistrySnapshot::current();
    assert!(registry.cacheable(&["test/cached-ao".into()]));
    assert!(!registry.cacheable(&["test/unknown".into()]));
    camera.set_property(
        "render-extensions",
        Value::StringList(vec!["test/cached-ao".into()]),
    );
    let get = |pool: &mut ViewportTextures, node: &Node, i: usize, width: u32, hz: u32| {
        let size = ViewSize {
            pixels: [width, 96],
            logical: [width as f32, 96.],
            scissor: None,
            format: COLOR_FORMAT,
        };
        let input = ViewInputs {
            inline: None,
            fps: hz,
            reflections: vec![],
            items: Default::default(),
            extensions: registry.selected(["test/cached-ao"].into_iter()),
            automatic_camera: None,
        };
        pool.get(
            &gpu.device,
            node,
            (&[i], 1, [None, None]),
            size,
            input,
            (Sampling::default(), false),
        )
        .unwrap()
    };
    for (ms, yaw, work, due) in [
        (0, 0., [true, true], None),
        (15, 9., [false, false], Some(50)),
        (50, 13., [false, true], Some(100)),
        (100, 13., [true, false], None),
        (125, 13., [false, false], None),
    ] {
        pool.begin_frame();
        pool.frame_time = Some(start + Duration::from_millis(ms));
        camera.set_property("camera-yaw", Value::Float(yaw));
        for (i, hz) in [10, 20].into_iter().enumerate() {
            let result = get(&mut pool, &camera, i, 128, hz);
            assert_eq!(
                matches!(result, ViewTexture::Render { .. }),
                work[i],
                "view {i} at {ms}"
            );
        }
        pool.finish_frame(true);
        assert_eq!(pool.deadline, due.map(|t| start + Duration::from_millis(t)));
    }
    pool.begin_frame();
    pool.frame_time = Some(start + Duration::from_millis(126));
    camera.set_property("camera-yaw", Value::Float(14.));
    assert!(matches!(
        get(&mut pool, &camera, 0, 192, 10),
        ViewTexture::Render { .. }
    ));
    camera.set_property("shadows", true.into());
    assert!(matches!(
        get(&mut pool, &camera, 1, 128, 20),
        ViewTexture::Render { .. }
    ));
    pool.finish_frame(false);
    assert_eq!(pool.deadline, None);
    assert_eq!(next_sample(start, 0, start), None);
    Ok(())
}
