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
