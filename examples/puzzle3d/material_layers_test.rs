//! Exercise the same layer edits through live preview and a native window.
use material_layers_ui::SurfaceLab;
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn load() -> TestResult<Instance> {
    const FILE: &str = "examples/puzzle3d/material_layers.xr";
    let source = xrack_compiler::prepare_preview(
        include_str!("material_layers.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, FILE, None)?;
    Ok(program.create("SurfaceLab")?)
}

#[test]
fn switches_control_only_the_requested_layer_and_reset_keeps_the_backend() -> TestResult {
    let size = Size::new(1024., 680.);
    let mut native = UiDriver::headless(SurfaceLab::new(), size);
    let mut live = UiDriver::headless(load()?, size);
    let mut expected = [true, true, false, false, false];
    for (id, i) in [
        ("film-switch", 0),
        ("fiber-switch", 1),
        ("brush-switch", 2),
        ("coat-switch", 3),
        ("ray-switch", 4),
        ("turn-switch", 5),
        ("turn-switch", 5),
        ("detail-switch", 7),
        ("reset-button", 6),
    ] {
        native.try_click(id)?;
        live.try_click(id)?;
        if i == 5 {
            let start = native.component().get_azimuth();
            for _ in 0..3 {
                native.advance_frame(std::time::Duration::from_millis(50));
                live.advance_frame(std::time::Duration::from_millis(50));
            }
            let angle = native.component().get_azimuth();
            assert_eq!(angle, native.component().get_lamp_angle());
            assert_eq!(live.component().get("azimuth")?, Value::Float(angle));
            assert_eq!(angle != start, native.component().get_orbit());
        }
        let app = native.component();
        if i < 5 {
            expected[i] = !expected[i];
        }
        if i == 6 {
            expected = [true, true, false, false, true];
        }
        let state = [
            app.get_film(),
            app.get_fibers(),
            app.get_brushed(),
            app.get_coated(),
            app.get_traced(),
        ];
        assert_eq!(state, expected, "after {id}");
        for (name, value) in ["film", "fibers", "brushed", "coated", "traced"]
            .into_iter()
            .zip(state)
        {
            assert_eq!(
                live.component().get(name)?,
                Value::Bool(value),
                "{id} {name}"
            );
        }
        assert_eq!(live.component().get("orbit")?, Value::Bool(app.get_orbit()));
        assert_eq!(
            live.component().get("detailed")?,
            Value::Bool(app.get_detailed())
        );
        assert_eq!(app.get_detailed(), i != 7);
        assert_eq!(live.component().take_error(), None);
    }
    assert!(!native.component().get_orbit());
    assert_eq!(native.component().get_azimuth(), 58.);
    Ok(())
}

fn delta(a: &[u8], b: &[u8], offset: usize) -> usize {
    (110..414)
        .map(|y| {
            (100..420)
                .filter(|&x| {
                    let i = 4 * (y * 1024 + offset + x);
                    (0..3).any(|c| a[i + c].abs_diff(b[i + c]) > 5)
                })
                .count()
        })
        .sum()
}

#[test]
fn fabric_film_and_brushing_change_the_layered_sample() -> TestResult {
    let traced = std::env::var("XRACK_RT_MODE").as_deref() == Ok("path");
    let app = SurfaceLab::new();
    let weak = app.as_weak();
    let live = load()?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut frame = |name: &str, mask: u8, nm: f64, angle: f64| -> TestResult<Vec<u8>> {
        let mut ui = weak.upgrade().ok_or("detached surface demo")?;
        ui.set_traced(traced);
        ui.set_film(mask & 1 != 0);
        ui.set_fibers(mask & 2 != 0);
        ui.set_brushed(mask & 4 != 0);
        ui.set_coated(mask & 8 != 0);
        ui.set_thickness(nm);
        ui.set_lamp_angle(angle);
        for (field, value) in [
            ("traced", Value::Bool(traced)),
            ("film", ui.get_film().into()),
            ("fibers", ui.get_fibers().into()),
            ("brushed", ui.get_brushed().into()),
            ("coated", ui.get_coated().into()),
            ("thickness", Value::Float(nm)),
            ("lamp-angle", Value::Float(angle)),
        ] {
            live.set(field, value)?;
        }
        let before = a.scene_draw_stats().path_frames;
        let png = native.render(&mut a)?;
        assert!(
            png == interpreted.render(&mut b)?,
            "{name}: preview differs"
        );
        assert_eq!(live.take_error(), None);
        assert_eq!(a.scene_draw_stats().path_frames, before + u64::from(traced));
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("study-{name}.png")),
                png,
            )?;
        }
        let image = xrack_assets::decode_png(png)?;
        assert_eq!(image.size, [1024, 680]);
        Ok(image.rgba.to_vec())
    };
    let base = frame("bare", 0, 360., 58.)?;
    let film = frame("film", 1, 360., 58.)?;
    let fine = frame("thin", 1, 175., 58.)?;
    let cloth = frame("sheen", 2, 360., 58.)?;
    let brush = frame("brushed", 4, 360., 58.)?;
    let coat = frame("coated", 8, 360., 58.)?;
    let hero = frame("fabric", 3, 360., 58.)?;
    let layered = frame("stack", 15, 360., 58.)?;
    let turn = frame("side", 15, 360., -48.)?;
    for (name, image) in [
        ("film", &film),
        ("cloth", &cloth),
        ("brush", &brush),
        ("coat", &coat),
        ("combination", &hero),
        ("stack", &layered),
    ] {
        let left = delta(&base, image, 0);
        let right = delta(&base, image, 488);
        eprintln!("{name} reference {left} sample {right}");
        assert!(right > 50 && right > left, "{name}: {left}/{right}");
    }
    assert!(delta(&film, &fine, 488) > 100);
    assert!(delta(&turn, &layered, 0) > 500);
    Ok(())
}

#[test]
fn exposure_meter_matches_native_and_interpreted_edits_without_leaking_gain() -> TestResult {
    let app = SurfaceLab::new();
    let weak = app.as_weak();
    let live = load()?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut frame = |meter: bool, low: f64, high: f64, key: f64| -> TestResult<Vec<u8>> {
        let mut ui = weak.upgrade().ok_or("detached surface demo")?;
        ui.set_metered(meter);
        ui.set_exposure_min(low);
        ui.set_exposure_max(high);
        ui.set_exposure_target(key);
        ui.set_exposure_rate(0.);
        for (name, v) in [
            ("metered", Value::Bool(meter)),
            ("exposure-min", Value::Float(low)),
            ("exposure-max", Value::Float(high)),
            ("exposure-target", Value::Float(key)),
            ("exposure-rate", Value::Float(0.)),
        ] {
            live.set(name, v)?;
        }
        let png = native.render(&mut a)?;
        assert!(png == interpreted.render(&mut b)?, "mismatched exposure");
        assert_eq!(live.take_error(), None);
        Ok(xrack_assets::decode_png(png)?.rgba.to_vec())
    };
    let manual = frame(false, 0.5, 2., 0.18)?;
    let dark = frame(true, 0.5, 2., 0.0001)?;
    let bright = frame(true, 0.5, 2., 16.)?;
    // Use the measured clamps as independent references. A missing shader,
    // stale display binding or a gain applied twice must fail here.
    assert!(dark == frame(true, 0.5, 0.5, 1.)?);
    assert!(bright == frame(true, 2., 2., 0.18)?);
    assert!(delta(&dark, &manual, 0) > 500 && delta(&manual, &bright, 0) > 500);
    let energy = |v: &[u8]| v.iter().map(|x| u64::from(*x)).sum::<u64>();
    assert!(energy(&dark) < energy(&manual) && energy(&manual) < energy(&bright));
    assert!(manual == frame(false, 2., 2., 16.)?);
    Ok(())
}

#[test]
fn a_thickness_edit_starts_a_fresh_path_history() -> TestResult {
    if std::env::var_os("XRACK_SURFACE_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "a_thickness_edit_starts_a_fresh_path_history",
                "--nocapture",
            ])
            .env("XRACK_SURFACE_CHILD", "1")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_PT_BOUNCES", "2")
            .env("XRACK_PT_DENOISE", "1")
            .env("XRACK_RT_TEMPORAL", "1")
            .env("XRACK_UPSCALER", "off")
            .env("XRACK_RT_DEBUG", "off")
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut reference = Renderer::with_device(device.clone())?;
    let mut alternate = Renderer::with_device(device)?;
    let mut app = SurfaceLab::new();
    app.set_traced(true);
    let weak = app.as_weak();
    let mut preview = PreviewScene::new(Box::new(app));
    let mut ui = weak.upgrade().ok_or("missing material sample")?;
    let mut pristine = SurfaceLab::new();
    pristine.set_traced(true);
    pristine.set_thickness(175.);
    let mut clean = PreviewScene::new(Box::new(pristine));
    // Keep the same sample index and frame count. Only the history of
    // the film on B differs before both switch to 175 nm.
    let mut old = SurfaceLab::new();
    old.set_traced(true);
    old.set_thickness(535.);
    let other = old.as_weak();
    let mut control = PreviewScene::new(Box::new(old));
    let save = |name: &str, png: &[u8]| -> TestResult {
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("study-{name}.png")),
                png,
            )?;
        }
        Ok(())
    };
    let frames = std::env::var("XRACK_SURFACE_FRAMES")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(12)
        .clamp(2, 256);
    ui.set_samples(frames as i64);
    let start = preview.render(&mut gpu)?.to_vec();
    save("start", &start)?;
    assert!(
        gpu.needs_redraw(),
        "a static path view stopped at its first noisy frame"
    );
    for step in 1..frames {
        let image = preview.render(&mut gpu)?;
        assert_eq!(
            gpu.needs_redraw(),
            step + 1 < frames,
            "idle refinement at {step}"
        );
        if step + 1 == frames {
            save("converged", image)?;
            assert!(image != start, "static scene never accumulated");
        }
    }
    assert_eq!(gpu.scene_draw_stats().path_frames, frames);
    for _ in 0..frames {
        control.render(&mut alternate)?;
    }
    assert_eq!(alternate.scene_draw_stats().path_frames, frames);
    other
        .upgrade()
        .ok_or("missing control sample")?
        .set_thickness(175.);
    let same_tick = control.render(&mut alternate)?.to_vec();
    save("same-frame", &same_tick)?;
    ui.set_thickness(175.);
    let updated = preview.render(&mut gpu)?.to_vec();
    assert!(gpu.needs_redraw(), "a material cut must restart refinement");
    save("updated", &updated)?;
    let fresh = clean.render(&mut reference)?.to_vec();
    save("reference", &fresh)?;
    let a = xrack_assets::decode_png(&updated)?;
    let b = xrack_assets::decode_png(&fresh)?;
    let other = xrack_assets::decode_png(&same_tick)?;
    let memory = delta(&a.rgba, &other.rgba, 488);
    let errors = delta(&a.rgba, &b.rgba, 488);
    eprintln!("Matched histories: {memory} pixels above five levels");
    assert_eq!(
        memory, 0,
        "different prior materials changed the same sample"
    );
    eprintln!("Edited film vs fresh reference: {errors} pixels above five levels");
    assert_eq!(errors, 0, "previous color leaked across a material edit");
    ui.set_traced(false);
    preview.render(&mut gpu)?;
    assert!(
        !gpu.needs_redraw(),
        "raster mode must release the path request"
    );
    // draw_embedded uses the same damage and automatic viewport caching
    // as a window. A PNG snapshot alone cannot detect early cache hits.
    ui.set_traced(true);
    ui.set_samples(8);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("idle window"),
        size: wgpu::Extent3d {
            width: 1024,
            height: 680,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    for thickness in [260., 455.] {
        ui.set_thickness(thickness);
        let first = gpu.scene_draw_stats().path_frames;
        for i in 1..=8 {
            preview.advance(&mut gpu);
            preview.draw_embedded(&mut gpu, &target, 1.)?;
            assert_eq!(
                gpu.scene_draw_stats().path_frames,
                first + i,
                "cached at {i}"
            );
            assert_eq!(
                gpu.needs_redraw(),
                i < 8,
                "window request after {i} samples"
            );
        }
    }
    Ok(())
}

#[test]
fn split_viewports_refine_and_reset_independently() -> TestResult {
    use xrack_runtime::{Length, Node};
    if std::env::var_os("XRACK_SURFACE_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "split_viewports_refine_and_reset_independently",
                "--nocapture",
            ])
            .env("XRACK_SURFACE_CHILD", "1")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_PT_DENOISE", "1")
            .env("XRACK_RT_TEMPORAL", "1")
            .env("XRACK_RT_STRIDE", "1")
            .env("XRACK_PT_BOUNCES", "2")
            .env("XRACK_UPSCALER", "off")
            .env("XRACK_RT_DEBUG", "off")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut app = SurfaceLab::new();
    app.set_traced(true);
    app.set_detailed(false);
    let mut viewport = |x: f64, thickness: f64, samples: i64| -> TestResult<Node> {
        app.set_thickness(thickness);
        app.set_samples(samples);
        let mut scene = app
            .render()
            .find("scene")
            .ok_or("missing viewport")?
            .clone();
        for (key, value) in [("x", x), ("y", 0.), ("width", 256.), ("height", 96.)] {
            scene.set_property(key, Length(value).into());
        }
        Ok(scene)
    };
    let mut root = Node::new("Window", None);
    root.children.push(viewport(0., 140., 3)?);
    root.children.push(viewport(256., 460., 6)?);
    // An independent renderer per side detects accidental resource
    // sharing, even if the two halves remain visually distinct.
    let mut isolated = [
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device.clone())?,
    ];
    let mut compare = |root: &Node, pixels: &[u8]| -> TestResult {
        for (side, reference) in isolated.iter_mut().enumerate() {
            let mut scene = Node::new("Window", None);
            let mut view = root.children[side].clone();
            view.set_property("x", Length(0.).into());
            scene.children.push(view);
            let single = reference.snapshot(&scene, 256, 96, 1., &Default::default())?;
            let (rows, tail) = pixels.as_chunks::<{ 512 * 4 }>();
            let (expected, remainder) = single.rgba.as_chunks::<{ 256 * 4 }>();
            assert!(tail.is_empty() && remainder.is_empty());
            assert_eq!((rows.len(), expected.len()), (96, 96));
            for (row, (pair, one)) in rows.iter().zip(expected).enumerate() {
                assert!(
                    &pair[side * 256 * 4..(side + 1) * 256 * 4] == one,
                    "cross-view color at camera {side}, row {row}"
                );
            }
        }
        Ok(())
    };
    // The two views have the same element id. Only the owner paths differ.
    for step in 0..6 {
        let before = renderer.scene_draw_stats();
        let frame = renderer.snapshot(&root, 512, 96, 1., &Default::default())?;
        compare(&root, &frame.rgba)?;
        let after = renderer.scene_draw_stats();
        let traces = after.path_frames - before.path_frames;
        let history = after.ray_history_frames - before.ray_history_frames;
        if step == 0 {
            assert_eq!(traces, 2);
            assert_eq!(history, 0);
            assert!(after.ray_mesh_builds > before.ray_mesh_builds);
        } else {
            assert!((1..=2).contains(&traces));
            assert_eq!(history, traces, "lost a view at step {step}");
            assert_eq!(after.ray_mesh_builds, before.ray_mesh_builds);
        }
        assert_eq!(renderer.needs_redraw(), step < 5, "split view step {step}");
        if step == 5 {
            let different = frame
                .rgba
                .as_chunks::<{ 512 * 4 }>()
                .0
                .iter()
                .flat_map(|row| row[..256 * 4].iter().zip(&row[256 * 4..]))
                .filter(|(a, b)| a.abs_diff(**b) > 8)
                .count();
            assert!(different > 100);
            if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
                frame.save_png(std::path::PathBuf::from(dir).join("split-converged.png"))?;
            }
        }
    }
    // Changing only the right material must begin a new finite sequence.
    root.children[1] = viewport(256., 210., 4)?;
    for step in 0..4 {
        let before = renderer.scene_draw_stats();
        let frame = renderer.snapshot(&root, 512, 96, 1., &Default::default())?;
        compare(&root, &frame.rgba)?;
        let after = renderer.scene_draw_stats();
        assert!(after.path_frames > before.path_frames);
        if step == 0 {
            assert_eq!(
                after.ray_history_frames - before.ray_history_frames + 1,
                after.path_frames - before.path_frames
            );
        }
        assert_eq!(
            renderer.needs_redraw(),
            step < 3,
            "after the right material changed at {step}"
        );
    }
    // A fifth camera still draws on every forced snapshot. The first
    // four keep their histories. Scratch storage must not keep the
    // window awake or displace any of the retained cameras.
    let mut gallery = Node::new("Window", None);
    for side in 0..5 {
        let mut view = viewport(f64::from(side) * 160., 100. + 75. * f64::from(side), 2)?;
        view.set_property("width", Length(160.).into());
        view.set_property("height", Length(60.).into());
        gallery.children.push(view);
    }
    for step in 0..3 {
        let before = renderer.scene_draw_stats();
        renderer.snapshot(&gallery, 800, 60, 1., &Default::default())?;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.path_frames - before.path_frames, 5);
        assert_eq!(
            after.ray_history_frames - before.ray_history_frames,
            if step == 0 { 0 } else { 4 }
        );
        assert_eq!(renderer.needs_redraw(), step == 0);
    }
    // A retained window should submit exactly 3+6 traces. The first
    // camera stays cached while the second completes, then both go idle.
    struct Window(Node);
    impl xrack_runtime::Component for Window {
        fn render(&self) -> Node {
            self.0.clone()
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    let mut scene = Node::new("Window", None);
    scene.set_property("width", Length(512.).into());
    scene.set_property("height", Length(96.).into());
    for mut camera in [viewport(0., 140., 3)?, viewport(256., 460., 6)?] {
        camera.set_property("cache-rendering", true.into());
        scene.children.push(camera);
    }
    let mut window = PreviewScene::new(Box::new(Window(scene)));
    let mut native = Renderer::with_device(device)?;
    let target = native.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("two retained path views"),
        size: wgpu::Extent3d {
            width: 512,
            height: 96,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (step, count) in [2, 2, 2, 1, 1, 1, 0].into_iter().enumerate() {
        let before = native.scene_draw_stats();
        window.advance(&mut native);
        window.draw_embedded(&mut native, &target, 1.)?;
        let after = native.scene_draw_stats();
        assert_eq!(
            after.path_frames - before.path_frames,
            count,
            "retained step {step}"
        );
        if step != 0 {
            assert_eq!(
                after.ray_history_frames - before.ray_history_frames,
                count,
                "history step {step}"
            );
        }
        assert_eq!(native.needs_redraw(), step < 5, "redraw step {step}");
    }
    Ok(())
}

// Requires a locally authorized NGX bundle. Keep the ordinary suite
// runnable on adapters and hosts without vendor libraries.
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
fn full_surface(app: &SurfaceLab) -> TestResult<xrack_runtime::Node> {
    use xrack_runtime::{Length, Node};
    let mut world = app
        .render()
        .find("scene")
        .ok_or("missing viewport")?
        .clone();
    for (property, value) in [("x", 0.), ("y", 0.), ("width", 3840.), ("height", 2160.)] {
        world.set_property(property, Length(value).into());
    }
    world.set_property("camera-orthographic-height", Value::Float(4.4));
    let mut root = Node::new("Window", None);
    root.children.push(world);
    Ok(root)
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
#[test]
#[ignore = "run beside the optional DLSS bundle with Vulkan path tracing and XRACK_DLSS_RR=1"]
fn rr_quality_material_switch_uses_the_new_history_at_4k() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SurfaceLab::new();
    app.set_traced(true);
    let mut frames = 0;
    for (name, thickness) in [("warm", 360.), ("edit", 175.), ("restore", 360.)] {
        app.set_thickness(thickness);
        let root = full_surface(&app)?;
        for i in 0..12 {
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&root, 3840, 2160, 1., &Default::default())?;
            let after = renderer.scene_draw_stats();
            assert_eq!(after.path_frames, before.path_frames + 1);
            assert_eq!(
                after.dlss_rr_frames,
                before.dlss_rr_frames + 1,
                "RR fallback at {name} {i}"
            );
            if i == 0 {
                assert_eq!(
                    after.ray_history_frames, before.ray_history_frames,
                    "stale radiance at {name}"
                );
            }
            assert_surface_pixels(&image.rgba, name, i);
            if (i == 0 || i == 11)
                && let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR")
            {
                let out = std::path::PathBuf::from(dir).join(format!("rr-{name}-{i}.png"));
                xrack_assets::write_rgba_png(
                    std::fs::File::create(out)?,
                    [3840, 2160],
                    &image.rgba,
                )?;
            }
            frames += 1;
        }
    }
    let stats = renderer.scene_draw_stats();
    eprintln!(
        "4K path frames {frames}, RR {}, history {}",
        stats.dlss_rr_frames, stats.ray_history_frames
    );
    assert_eq!(stats.dlss_rr_frames, frames);
    assert_eq!(stats.ray_history_frames, frames - 3);
    assert_eq!(stats.history_frames, frames - 3);
    assert_eq!(stats.ray_wave_frames, 0);
    assert_eq!(stats.dlss_rr_highlight_frames, 0);
    Ok(())
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
#[test]
#[ignore = "requires the local RR bundle and the full-grid Vulkan path integrator"]
fn rr_quality_distinguishes_continuous_light_and_camera_motion_from_cuts() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SurfaceLab::new();
    app.set_traced(true);
    // Angle, film thickness, reuse of indirect samples and reuse of
    // reconstruction history. Hold the camera fixed to isolate the light.
    for (angle, film, indirect, reconstruction) in [
        (0., 360., 0, 0),
        (0.25, 360., 1, 1),
        (1.75, 360., 0, 1),
        (45., 360., 0, 0),
        (45.25, 360., 1, 1),
        (45.25, 175., 0, 0),
    ] {
        app.set_lamp_angle(angle);
        app.set_thickness(film);
        let before = renderer.scene_draw_stats();
        renderer.snapshot(&full_surface(&app)?, 3840, 2160, 1., &Default::default())?;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.dlss_rr_frames, before.dlss_rr_frames + 1);
        assert_eq!(after.ray_wave_frames, 0);
        assert_eq!(
            after.ray_history_frames - before.ray_history_frames,
            indirect,
            "indirect at {angle} degrees and {film} nm"
        );
        assert_eq!(
            after.history_frames - before.history_frames,
            reconstruction,
            "reconstruction at {angle} degrees and {film} nm"
        );
    }
    // A gentle turn keeps the full per-pixel camera motion. A large
    // rotation and a change of orthographic scale each force a reset.
    for (yaw, height, expected) in [
        (0.28, 4.4, 1),
        (20., 4.4, 0),
        (20.28, 4.4, 1),
        (20.56, 4.42, 0),
        (20.84, 4.42, 1),
    ] {
        let mut frame = full_surface(&app)?;
        frame.children[0].set_property("camera-yaw", Value::Float(yaw));
        frame.children[0].set_property("camera-orthographic-height", Value::Float(height));
        let before = renderer.scene_draw_stats();
        renderer.snapshot(&frame, 3840, 2160, 1., &Default::default())?;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.dlss_rr_frames, before.dlss_rr_frames + 1);
        assert_eq!(
            after.history_frames - before.history_frames,
            expected,
            "reconstruction at {yaw} degrees and height {height}"
        );
    }
    let report = renderer.gpu_report();
    assert_eq!(report["rays"]["wave"], false);
    assert_eq!(report["scene"]["reconstruction_history_frames"], 6);
    let enabled = std::env::var("XRACK_DLSS_RR_HIGHLIGHTS").as_deref() != Ok("0");
    // Only three frames turn a directional light without a cut. Static
    // lights and camera motion alone do not run the correction pass.
    assert_eq!(
        report["rays"]["dlss_rr_highlight_frames"],
        if enabled { 3 } else { 0 }
    );
    Ok(())
}

#[test]
fn optical_profiles_change_only_requested_dielectrics_on_both_backends() -> TestResult {
    if std::env::var_os("XRACK_PROFILE_CHILD").is_none() {
        for mode in ["off", "compute"] {
            let result = std::process::Command::new(std::env::current_exe()?)
                .args([
                    "optical_profiles_change_only_requested_dielectrics_on_both_backends",
                    "--nocapture",
                ])
                .env("XRACK_PROFILE_CHILD", mode)
                .env("XRACK_RAY_TRACING", mode)
                .env("XRACK_RT_MODE", "path")
                .env("XRACK_RT_TEMPORAL", "0")
                .env("XRACK_RT_SCENE_ONLY", "1")
                .env("XRACK_PT_DENOISE", "0")
                .env("XRACK_PT_BOUNCES", "1")
                .env("XRACK_UPSCALER", "native")
                .status()?;
            assert!(result.success(), "{mode} material probe");
        }
        return Ok(());
    }
    let traced = std::env::var("XRACK_PROFILE_CHILD").as_deref() == Ok("compute");
    const FILE: &str = "examples/puzzle3d/surface_profiles.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("surface_profiles.xr"),
        FILE,
        Default::default(),
    )?;
    let (module, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = module.create("SurfaceProfiles")?;
    let app = surface_profiles_ui::SurfaceProfiles::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut render = |tissue: f64,
                      radius: f64,
                      strand: f64,
                      angle: f64,
                      metal: f64,
                      procedural: bool|
     -> TestResult<Vec<u8>> {
        let mut ui = weak.upgrade().ok_or("detached profile")?;
        ui.set_procedural(procedural);
        live.set("procedural", Value::Bool(procedural))?;
        ui.set_tissue(tissue);
        ui.set_strand(strand);
        ui.set_angle(angle);
        ui.set_radius(radius);
        ui.set_metal(metal);
        ui.set_traced(traced);
        live.set("traced", Value::Bool(traced))?;
        for (k, v) in [
            ("tissue", tissue),
            ("radius", radius),
            ("strand", strand),
            ("angle", angle),
            ("metal", metal),
        ] {
            live.set(k, Value::Float(v))?;
        }
        for (name, value, expected) in [
            ("tissue-weight", ui.get_tissue_weight(), tissue),
            ("diffusion", ui.get_diffusion(), radius),
            ("hair-weight", ui.get_hair_weight(), strand),
        ] {
            assert!((value - expected).abs() < 1e-5, "{name}: {value}");
            assert_eq!(live.get(name)?, Value::Float(value));
        }
        assert_eq!(live.get("tangent")?, Value::Vector3D(ui.get_tangent()));
        assert!((ui.get_tangent().x - angle.sin()).abs() < 1e-5);
        let before = a.scene_draw_stats().path_frames;
        let png = native.render(&mut a)?;
        assert!(png == interpreted.render(&mut b)?, "profile mismatch");
        assert_eq!(a.scene_draw_stats().path_frames, before + u64::from(traced));
        assert_eq!(live.take_error(), None);
        Ok(xrack_assets::decode_png(png)?.rgba.to_vec())
    };
    let plain = render(0., 1., 0., 0., 0., false)?;
    let skin = render(0.95, 1., 0., 0., 0., false)?;
    let wide = render(0.95, 8., 0., 0., 0., false)?;
    let vertical = render(0., 1., 0.93, 0., 0., false)?;
    let turned = render(0., 1., 0.93, std::f64::consts::FRAC_PI_2, 0., false)?;
    let metal = render(0., 1., 0., 0., 1., false)?;
    let masked = render(0.8, 6., 0., 0., 1., false)?;
    let procedural_skin = render(0.95, 1., 0., 0., 0., true)?;
    let procedural_hair = render(0., 1., 0.93, 0., 0., true)?;
    let diff = |x: &[u8], y: &[u8]| {
        x.as_chunks::<4>()
            .0
            .iter()
            .zip(y.as_chunks::<4>().0)
            .filter(|(x, y)| (0..3).any(|k| x[k].abs_diff(y[k]) > 3))
            .count()
    };
    let diffuse = diff(&plain, &skin);
    let spatial = diff(&skin, &wide);
    let glints = diff(&vertical, &turned);
    eprintln!("path={traced} tissue={diffuse} diffusion={spatial} rotated strands={glints}");
    assert!(diffuse > 50 && glints > 50);
    if traced {
        assert!(spatial > 10);
    }
    assert_eq!(diff(&metal, &masked), 0);
    assert!(diff(&plain, &procedural_skin) > 50);
    assert!(diff(&plain, &procedural_hair) > 50);
    Ok(())
}

#[test]
fn optical_study_switches_and_resets_keep_the_light_rig_in_sync() -> TestResult {
    use surface_profiles_ui::OpticalStudy;
    const FILE: &str = "examples/puzzle3d/surface_profiles.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("surface_profiles.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("OpticalStudy")?;
    let mut app = OpticalStudy::new();
    app.set_light_yaw(-45.);
    app.set_radius(7.5);
    app.set_strand_angle(105.);
    live.set("light-yaw", Value::Float(-45.))?;
    live.set("radius", Value::Float(7.5))?;
    live.set("strand-angle", Value::Float(105.))?;
    let size = Size::new(984., 548.);
    let mut native = UiDriver::headless(app, size);
    let mut interpreted = UiDriver::headless(live.clone(), size);
    for (button, traced, enabled) in [
        ("response-toggle", true, false),
        ("ray-toggle", false, false),
        ("reset-toggle", false, true),
    ] {
        native.try_click(button)?;
        interpreted.try_click(button)?;
        let current = native.component();
        assert_eq!(
            (current.get_traced(), current.get_profiles()),
            (traced, enabled)
        );
        assert_eq!(live.get("traced")?, Value::Bool(traced));
        assert_eq!(live.get("profiles")?, Value::Bool(enabled));
        let actual = [
            current.get_light_yaw(),
            current.get_radius(),
            current.get_strand_angle(),
        ];
        assert_eq!(
            actual,
            if enabled {
                [56., 4.5, 25.]
            } else {
                [-45., 7.5, 105.]
            }
        );
        for (k, v) in ["light-yaw", "radius", "strand-angle"]
            .into_iter()
            .zip(actual)
        {
            assert_eq!(live.get(k)?, Value::Float(v));
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn optical_study_keeps_the_reference_when_turning_the_strands() -> TestResult {
    let mut app = surface_profiles_ui::OpticalStudy::new();
    app.set_traced(false);
    let weak = app.as_weak();
    let mut win = PreviewScene::new(Box::new(app));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device)?;
    let mut render = |name: &str| -> TestResult<Vec<u8>> {
        let png = win.render(&mut renderer)?;
        if let Some(folder) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(folder).join(format!("optics-{name}.png")),
                png,
            )?;
        }
        let result = xrack_assets::decode_png(png)?;
        assert_eq!(result.size, [984, 548]);
        Ok(result.rgba.to_vec())
    };
    let first = render("start")?;
    let mut ui = weak.upgrade().ok_or("missing optical study")?;
    ui.set_strand_angle(115.);
    let rotated = render("rotated")?;
    ui.invoke_switch_profiles();
    let reference = render("reference")?;
    let differences = |x: &[u8], y: &[u8], sample: usize| {
        let mut n = 0;
        for row in 78..370 {
            let base = (row * 984 + 24 + sample * 312) * 4;
            for pixel in 4..308 {
                let index = base + 4 * pixel;
                if (0..3).any(|i| x[index + i].abs_diff(y[index + i]) > 3) {
                    n += 1;
                }
            }
        }
        n
    };
    assert_eq!(differences(&rotated, &first, 0), 0);
    assert_eq!(differences(&rotated, &first, 1), 0);
    assert!(differences(&rotated, &first, 2) > 100);
    assert_eq!(differences(&reference, &first, 0), 0);
    assert!(differences(&reference, &first, 1) > 100);
    assert!(differences(&reference, &first, 2) > 100);
    // Scan the shadow boundary of the center sphere, away from both
    // silhouette and specular highlight. Changing the skin response
    // must not introduce a hard step on an otherwise smooth surface.
    let peak_step = |pixels: &[u8]| {
        let luma = |i: usize| {
            let [r, g, b] = [0, 1, 2].map(|k| u32::from(pixels[i + k]));
            (54 * r + 183 * g + 19 * b + 128) >> 8
        };
        let mut peak = 0;
        for y in 190..260 {
            for x in 401..=480 {
                let i = (y * 984 + x) * 4;
                peak = peak.max(luma(i).saturating_sub(luma(i - 4)));
            }
        }
        peak
    };
    let plain = peak_step(&reference);
    let wrapped = peak_step(&first);
    eprintln!("Shadow boundary peak step reference={plain} tissue={wrapped}");
    assert!(plain > 0 && wrapped > 0 && wrapped <= 2 * plain + 2);
    ui.invoke_reset_study();
    assert!(first == render("reset")?);
    Ok(())
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
fn assert_surface_pixels(rgba: &[u8], stage: &str, i: usize) {
    // The sky and floor cover the entire study. A cleared output can
    // have full alpha and valid NGX counters but zero RGB everywhere.
    let mut samples = 0usize;
    let mut lit = 0usize;
    let (pixels, remainder) = rgba.as_chunks::<4>();
    assert!(remainder.is_empty());
    for p in pixels.iter().step_by(761) {
        samples += 1;
        lit += usize::from(p[..3].iter().any(|c| *c > 12));
    }
    assert!(
        samples > 0 && lit * 2 > samples,
        "{stage} frame {i} is blank ({lit}/{samples})"
    );
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
#[test]
#[ignore = "run with the Vulkan DLSS bundle in both SR and RR modes"]
fn dlss_first_image_survives_cold_start_and_output_recreation() -> TestResult {
    use xrack_runtime::Length;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SurfaceLab::new();
    app.set_traced(true);
    let rr = std::env::var("XRACK_DLSS_RR").as_deref() == Ok("1");
    for (i, (width, height)) in [(1920, 1080), (2560, 1440), (2560, 1440), (1920, 1080)]
        .into_iter()
        .enumerate()
    {
        let mut root = full_surface(&app)?;
        root.children[0].set_property("width", Length(f64::from(width)).into());
        root.children[0].set_property("height", Length(f64::from(height)).into());
        let before = renderer.scene_draw_stats();
        let image = renderer.snapshot(&root, width, height, 1., &Default::default())?;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.dlss_frames, before.dlss_frames + 1);
        assert_eq!(after.dlss_rr_frames, before.dlss_rr_frames + u64::from(rr));
        assert_surface_pixels(&image.rgba, if rr { "RR" } else { "SR" }, i);
    }
    Ok(())
}
