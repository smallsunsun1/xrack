use std::io::Cursor;

use camera_2d_ui::{Camera2DProbe, RepeatedCamera2DProbe};
use follow_camera_ui::FollowCameraProbe;
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Length, Point2D, Value, Vector2D};

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

fn expect_pixel(
    image: &[u8],
    x: usize,
    y: usize,
    expected: [u8; 4],
) -> Result<(), png::DecodingError> {
    let mut decoder = png::Decoder::new(Cursor::new(image)).read_info()?;
    let mut pixels = vec![0; 160 * 120 * 4];
    let frame = decoder.next_frame(&mut pixels)?;
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (160, 120, png::ColorType::Rgba)
    );
    let index = (y * 160 + x) * 4;
    assert_eq!(&pixels[index..index + 4], expected, "pixel {x}, {y}");
    Ok(())
}

#[test]
fn camera_projection_matches_pixels_clipping_and_clicks_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("camera-2d.xr"),
        "camera-2d.xr",
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("Camera2DProbe")?;
    let native = Camera2DProbe::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interp = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("camera fixture detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;

    let initial = aot.render(&mut gpu)?;
    assert_eq!(initial, interp.render(&mut other)?);
    for (name, native_value, expected) in [
        ("projected", native.get_projected(), point(26.0, 24.0)),
        ("source-point", native.get_source_point(), point(69.0, 54.0)),
        ("view-center", native.get_view_center(), point(80.0, 60.0)),
    ] {
        assert_eq!(native_value, expected);
        assert_eq!(dynamic.get(name)?, Value::Point2D(expected));
    }
    expect_pixel(initial, 42, 36, [255, 0, 0, 255])?;
    expect_pixel(initial, 109, 35, [0, 255, 0, 255])?;
    expect_pixel(initial, 116, 35, [0, 0, 0, 255])?;
    expect_pixel(initial, 138, 96, [0, 0, 255, 255])?;
    for scene in [&mut aot, &mut interp] {
        scene.click(Point { x: 42.0, y: 36.0 });
        scene.click(Point { x: 116.0, y: 35.0 });
    }
    assert_eq!(native.get_clicked(), 1);
    assert_eq!(dynamic.get("clicked")?, Value::Int(1));
    assert_eq!(native.get_outside_clicks(), 0);
    assert_eq!(dynamic.get("outside-clicks")?, Value::Int(0));

    native.set_angle(90.0);
    dynamic.set("angle", Value::Float(90.0))?;
    let rotated = aot.render(&mut gpu)?;
    assert_eq!(rotated, interp.render(&mut other)?);
    assert_eq!(native.get_projected(), point(36.0, 58.0));
    assert_eq!(dynamic.get("projected")?, Value::Point2D(point(36.0, 58.0)));
    expect_pixel(rotated, 52, 70, [255, 0, 0, 255])?;
    expect_pixel(rotated, 138, 96, [0, 0, 255, 255])?;
    for scene in [&mut aot, &mut interp] {
        scene.click(Point { x: 52.0, y: 70.0 });
    }
    assert_eq!(native.get_clicked(), 2);
    assert_eq!(dynamic.get("clicked")?, Value::Int(2));

    native.set_target(point(900.0, 60.0));
    dynamic.set("target", point(900.0, 60.0).into())?;
    assert_eq!(aot.render(&mut gpu)?, interp.render(&mut other)?);
    assert_eq!(native.get_view_center(), point(126.0, 60.0));
    assert_eq!(
        dynamic.get("view-center")?,
        Value::Point2D(point(126.0, 60.0))
    );
    native.set_show_camera(false);
    dynamic.set("show-camera", Value::Bool(false))?;
    assert_eq!(aot.render(&mut gpu)?, interp.render(&mut other)?);
    assert_eq!(native.get_projected(), point(-1.0, -1.0));
    assert_eq!(
        dynamic.get("source-point")?,
        Value::Point2D(point(-2.0, -2.0))
    );
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}

#[test]
fn camera_projects_repeated_world_items_after_relocating_their_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("camera-2d.xr"),
        "camera-2d.xr",
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("RepeatedCamera2DProbe")?;
    let native = RepeatedCamera2DProbe::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("repeated camera fixture detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_gpu = Renderer::with_device(device.clone())?;
    let mut interp_gpu = Renderer::with_device(device)?;

    let before = aot.render(&mut aot_gpu)?;
    assert_eq!(before, interpreted.render(&mut interp_gpu)?);
    expect_pixel(before, 68, 48, [255, 0, 0, 255])?;
    expect_pixel(before, 68, 60, [255, 0, 0, 255])?;
    expect_pixel(before, 110, 48, [0, 255, 0, 255])?;
    expect_pixel(before, 114, 48, [0, 0, 0, 255])?;
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 68.0, y: 70.0 });
        scene.click(Point { x: 114.0, y: 70.0 });
    }
    assert_eq!(native.get_clicks(), 1);
    assert_eq!(dynamic.get("clicks")?, Value::Int(1));

    let x = Length(-32768.0);
    let y = Length(14400.0);
    native.invoke_jump(x, y);
    dynamic.invoke("jump", &[x.into(), y.into()])?;
    let after = aot.render(&mut aot_gpu)?;
    assert_eq!(after, interpreted.render(&mut interp_gpu)?);
    expect_pixel(after, 68, 48, [0, 0, 255, 255])?;
    expect_pixel(after, 68, 60, [0, 0, 255, 255])?;
    expect_pixel(after, 110, 48, [0, 255, 0, 255])?;
    expect_pixel(after, 114, 48, [0, 0, 0, 255])?;
    for scene in [&mut aot, &mut interpreted] {
        scene.click(Point { x: 68.0, y: 70.0 });
        scene.click(Point { x: 114.0, y: 70.0 });
    }
    assert_eq!(native.get_clicks(), 2);
    assert_eq!(dynamic.get("clicks")?, Value::Int(2));
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}

#[test]
fn the_follow_center_moves_pixels_and_preserves_the_viewport_limits()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/follow-camera.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("follow-camera.xr"),
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("FollowCameraProbe")?;
    let native = FollowCameraProbe::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("follow camera detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;

    native.invoke_snap();
    dynamic.invoke("snap", &[])?;
    let first = aot.render(&mut gpu)?;
    assert!(first == interpreted.render(&mut other)?);
    expect_pixel(first, 140, 64, [255, 158, 87, 255])?;

    native.set_target(point(200.0, 94.0));
    native.set_velocity(Vector2D::new(Length(40.0), Length(200.0)));
    dynamic.set("target", point(200.0, 94.0).into())?;
    dynamic.set(
        "velocity",
        Vector2D::new(Length(40.0), Length(200.0)).into(),
    )?;
    native.invoke_advance(1.0);
    dynamic.invoke("advance", &[1.0.into()])?;
    let moved = aot.render(&mut gpu)?;
    assert!(moved == interpreted.render(&mut other)?);
    assert_eq!(native.get_marker_point(), point(96.0, 55.0));
    assert_eq!(
        dynamic.get("marker-point")?,
        Value::Point2D(point(96.0, 55.0))
    );
    expect_pixel(moved, 96, 55, [255, 158, 87, 255])?;
    expect_pixel(moved, 140, 64, [33, 54, 73, 255])?;

    native.set_target(point(950.0, 94.0));
    dynamic.set("target", point(950.0, 94.0).into())?;
    native.invoke_snap();
    dynamic.invoke("snap", &[])?;
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut other)?);
    assert_eq!(native.get_center(), point(950.0, 94.0));
    assert_eq!(native.get_screen_center(), point(320.0, 94.0));
    assert_eq!(
        dynamic.get("screen-center")?,
        Value::Point2D(point(320.0, 94.0))
    );
    Ok(())
}
