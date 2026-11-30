use driving_sim_ui::DrivingSimulator;
use xrack_layout::{LayoutNode, Point};
use xrack_renderer_femtovg::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{Node, Point3D, PointerButton, PointerEvent, Value};

fn item<'a>(
    node: &'a Node,
    layout: &'a LayoutNode,
    id: &str,
) -> Option<(&'a Node, &'a LayoutNode)> {
    if node.element_id() == Some(id) {
        return Some((node, layout));
    }
    layout
        .children_in_paint_order(node)
        .find_map(|(_, node, layout)| item(node, layout, id))
}

fn click(scenes: &mut [PreviewScene; 2], id: &str) -> Result<(), String> {
    for scene in scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (_, layout) = item(root, layout, id).ok_or_else(|| format!("missing control {id}"))?;
        let rect = layout.bounds;
        scene.click(Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        });
    }
    Ok(())
}

fn right_vehicle_point(scene: &PreviewScene) -> Result<Point, String> {
    let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
    let (viewport, layout) = item(root, layout, "viewport").ok_or("missing viewport")?;
    let Some(Value::SceneObjects(model)) = viewport.properties.get("model") else {
        return Err("missing prepared driving scene".into());
    };
    let rect = layout.bounds;
    let camera = model
        .camera("top", [f64::from(rect.width), f64::from(rect.height)])
        .ok_or("missing top camera")?;
    let anchor = camera.project(Point3D {
        x: 3.56,
        y: 1.4,
        z: -7.0,
    });
    assert!(anchor.inside);
    Ok(Point {
        x: rect.x + anchor.point.x.0 as f32,
        y: rect.y + anchor.point.y.0 as f32,
    })
}

#[test]
fn driving_simulator_matches_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/driving_sim/driving_sim.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("driving_sim.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let instance = program.create("DrivingSimulator")?;
    let compiled = DrivingSimulator::new();
    let weak = compiled.as_weak();
    let mut scenes = [
        PreviewScene::new(Box::new(compiled)),
        PreviewScene::new(Box::new(instance.clone())),
    ];
    let mut app = weak
        .upgrade()
        .ok_or("driving simulator instance was dropped")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderers = [
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    ];

    let draw = |[aot, dynamic]: &mut [PreviewScene; 2],
                [aot_gpu, dynamic_gpu]: &mut [Renderer; 2]|
     -> Result<Vec<u8>, String> {
        let image = aot.render(aot_gpu)?.to_vec();
        assert_eq!(image, dynamic.render(dynamic_gpu)?);
        Ok(image)
    };
    let chase = draw(&mut scenes, &mut renderers)?;
    let uploads = renderers[0].scene_mesh_uploads();
    let stats = renderers[0].scene_draw_stats();
    assert!(stats.color_draws > 0);
    assert!(uploads > 0);
    assert_eq!(draw(&mut scenes, &mut renderers)?, chase);
    assert_eq!(
        renderers[0].scene_draw_stats().viewport_renders,
        stats.viewport_renders
    );

    click(&mut scenes, "top-tab")?;
    let top = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_camera_name(), "top");
    assert_eq!(instance.get("camera-name"), Ok(Value::String("top".into())));
    assert_ne!(top, chase);

    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let target = right_vehicle_point(&scenes[0])?;
    for scene in &mut scenes {
        scene.press_contact(contact, target, false);
        scene.finish_contact(contact, target, true, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_selected(), "right");
    assert_eq!(instance.get("selected"), Ok(Value::String("right".into())));

    click(&mut scenes, "free-tab")?;
    let free = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_camera_name(), "free");
    assert_ne!(free, top);
    let start = Point { x: 427.0, y: 411.0 };
    let end = Point { x: 550.0, y: 429.0 };
    for scene in &mut scenes {
        scene.press_contact(contact, start, false);
        scene.move_contact(contact, end);
        scene.finish_contact(contact, end, false, false);
    }
    assert_ne!(free, draw(&mut scenes, &mut renderers)?);
    assert_ne!(app.get_orbit_azimuth(), -0.36);
    assert_eq!(app.get_selected(), "right");
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);
    for scene in &mut scenes {
        scene.wheel(start, Point { x: 0.0, y: 120.0 }, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_ne!(app.get_orbit_distance(), 28.0);
    click(&mut scenes, "camera-reset")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_orbit_azimuth(), -0.36);
    assert_eq!(app.get_orbit_distance(), 28.0);

    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "lane-button")?;
    let lane_change = draw(&mut scenes, &mut renderers)?;
    assert!(app.get_running());
    assert!(app.get_changing_lane());
    assert_eq!(app.get_target_lane(), -1);
    assert_ne!(lane_change, chase);

    for _ in 0..80 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    let moved = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ego_x(), -3.56);
    assert!(!app.get_changing_lane());
    assert_eq!(app.get_remaining(), 1160);
    assert_ne!(moved, lane_change);
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);

    click(&mut scenes, "play-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert!(!app.get_running());
    app.invoke_advance();
    instance.invoke("advance", &[])?;
    assert_eq!(app.get_ticks(), 80);

    click(&mut scenes, "manual-mode")?;
    assert_ne!(moved, draw(&mut scenes, &mut renderers)?);
    assert_eq!(app.get_mode(), 0);
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_target_lane(), -1);
    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 0);
    assert_eq!(app.get_camera_name(), "chase");
    assert_eq!(app.get_selected(), "lead");
    Ok(())
}
