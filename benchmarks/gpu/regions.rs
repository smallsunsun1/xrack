//! Metal/Vulkan offscreen window benchmark. 24 warmup frames, 120 measured,
//! one completed submission per sample. Pixel probes are outside the timer.
use serde_json::json;
use std::{rc::Rc, time::Instant};
use xrack_layout::{FrameCache, FramePreparation, Interaction, Size, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer};
#[cfg(test)]
use xrack_runtime::Value;
use xrack_runtime::{Image, ImageFormat, ItemKind, Length, Node};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const WARM: u32 = 24;
const FRAMES: u32 = 120;

fn sprites(mut root: Node) -> Node {
    root.truncate_children(0);
    let mut sprite = Node::new(ItemKind::Sprite2D, None);
    sprite.write_input("width", Length(14.));
    sprite.write_input("height", Length(14.));
    sprite.write_input(
        "source",
        Image::Embedded {
            format: ImageFormat::Rgba8,
            size: [2, 2],
            bytes: &[
                255, 180, 55, 255, 92, 186, 224, 255, 55, 119, 255, 220, 240, 255, 255, 255,
            ],
        },
    );
    for index in 0..800 {
        let mut child = sprite.clone();
        child.write_input("x", Length((index % 40 * 16) as f64));
        child.write_input("y", Length((index / 40 * 18) as f64));
        root.push_child(child);
    }
    root
}

fn sprite_layers(mut root: Node) -> Node {
    root.truncate_children(0);
    for group in 0..3 {
        let mut layer = sprites(Node::new(ItemKind::Rectangle, None));
        layer.write_input("width", Length(640.));
        layer.write_input("height", Length(360.));
        for sprite in layer.children_mut() {
            sprite.write_input("width", Length(14. - 3. * group as f64));
            sprite.write_input("height", Length(14. - 3. * group as f64));
        }
        root.push_child(layer);
    }
    root
}

fn move_column(layer: &mut Node, tick: u32, column: usize) {
    for (i, sprite) in layer
        .children_mut()
        .iter_mut()
        .enumerate()
        .skip(column)
        .step_by(40)
    {
        sprite.write_input("x", Length(((tick * 5 + i as u32) % 620) as f64));
    }
}

fn target(renderer: &Renderer) -> wgpu::Texture {
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Frame regions"),
        size: wgpu::Extent3d {
            width: 640,
            height: 360,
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
    target
}

fn run(device: RenderDevice, name: &str, check: bool) -> Result {
    let mut renderer = Renderer::with_device(device)?;
    let mut app = frame_regions_ui::Regions::new();
    app.set_direct(name.starts_with("inline"));
    let mut root = app.render();
    if name == "sprites" {
        root = sprites(root);
    } else if name == "sprite-layers" {
        root = sprite_layers(root);
    }
    let target = target(&renderer);
    let mut samples = [const { Vec::new() }; 4];
    let mut cache = FrameCache::default();
    let size = Size::new(640., 360.);
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let mut last = None;
    let mut projections = 0;
    let mut hits = 0;
    let mut reused = 0;
    let mut prepared_quads = 0;
    let mut color_instances = 0;
    let mut vertex_bytes = 0;
    let mut inline = 0;
    let mut draws = 0;
    let mut pixels = Vec::new();
    for tick in 0..WARM + FRAMES {
        let before = renderer.scene_draw_stats();
        let previous_batch = renderer.display_batch_stats();
        let uploads = renderer.stream_uploads();
        let start = Instant::now();
        if name == "sprites" {
            move_column(&mut root, tick, 0);
        } else if name == "sprite-layers" {
            for (layer, group) in root.children_mut().iter_mut().enumerate() {
                move_column(group, tick, layer * 11);
            }
        } else {
            root.children_mut()[1].write_input("x", Length((tick * 3) as f64));
            if name.ends_with("moving") {
                root.children_mut()[0].write_input("camera-yaw", tick as f64);
            }
        }
        let frame = cache.prepare(Rc::new(root.clone()), size, &input, |s| {
            let layout = renderer.layout(&s, size);
            (s, layout)
        });
        let prepared = Instant::now();
        let _damage = renderer.draw_window_prepared(
            frame.scene(),
            frame.layout(),
            &target,
            1.,
            &input,
            &transitions,
        )?;
        let submitted = Instant::now();
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        let done = Instant::now();
        if tick >= WARM {
            for (v, d) in samples.iter_mut().zip([
                prepared - start,
                submitted - prepared,
                done - submitted,
                done - start,
            ]) {
                v.push(d.as_nanos() as u64);
            }
            projections += u32::from(frame.preparation() == FramePreparation::Reprojected);
            let after = renderer.scene_draw_stats();
            hits += after.viewport_cache_hits - before.viewport_cache_hits;
            let batch = renderer.display_batch_stats();
            let updated = renderer.stream_uploads();
            color_instances += updated.compact_color_quads - uploads.compact_color_quads;
            vertex_bytes += updated.mapped_vertex_bytes + updated.copied_vertex_bytes
                - uploads.mapped_vertex_bytes
                - uploads.copied_vertex_bytes;
            reused += batch.reused_sprite_quads - previous_batch.reused_sprite_quads;
            prepared_quads += batch.prepared_sprite_quads - previous_batch.prepared_sprite_quads;
            inline += after.viewport_inline_renders - before.viewport_inline_renders;
            draws += after.color_draws - before.color_draws;
            if (tick - WARM) % 39 == 0 {
                let bytes = gpu_readback::read_texture(&renderer, &target)?;
                pixels.push(
                    bytes
                        .iter()
                        .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(*b as u64)),
                );
            }
        }
        last = Some(frame);
    }
    drop(last);
    if pixels.windows(2).any(|w| w[0] == w[1]) || name.ends_with("moving") && draws < FRAMES as u64
    {
        return Err("Expected distinct frames and live camera draws".into());
    }
    if check {
        let count = u64::from(FRAMES);
        // Gate deterministic work, not timing noise on shared runners.
        let expected = match name {
            "sprites" => {
                reused == 780 * count && prepared_quads == 20 * count && projections == FRAMES
            }
            // The first sprite also renews the image on each layer. It
            // is already one of the moving sprites on the first layer.
            "sprite-layers" => reused == 2338 * count && prepared_quads == 62 * count,
            "hud" | "inline-hud" => hits == count && draws == 0,
            "moving" | "inline-moving" => hits == 0 && draws >= count,
            _ => false,
        };
        if !expected {
            return Err(format!("{name}: unexpected work, prepared {prepared_quads}, reused {reused}, projections {projections}, hits {hits}, draws {draws}").into());
        }
    }
    let adapter = renderer.adapter.get_info();
    let times = samples.map(|mut v| {
        v.sort_unstable();
        [v[v.len() / 2], v[v.len() * 95 / 100]]
    });
    println!(
        "{}",
        json!({
            "name":name,"frames":FRAMES,"warmup":WARM,"size":[640,360],
            "adapter":adapter.name,"backend":format!("{:?}",adapter.backend),
            "device_type":format!("{:?}",adapter.device_type),"driver":adapter.driver,
            "driver_info":adapter.driver_info,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "ns_p50_p95":times,"pixels":pixels,"projections":projections,"hits":hits,"draws":draws,
            "inline":inline,"reused_sprites":reused,"prepared_sprites":prepared_quads,
            "compact_color_quads":color_instances,"vertex_bytes":vertex_bytes
        })
    );
    Ok(())
}
#[test]
fn changing_hud_is_independent_of_the_world_and_cached_frames_match_live_pixels() -> Result {
    compare_world_and_hud(false)
}

#[test]
fn cached_raster_and_uncached_raster_match_with_a_live_hud() -> Result {
    compare_world_and_hud(true)
}

#[cfg(test)]
fn compare_world_and_hud(raster_only: bool) -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut retained = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    let shown = target(&retained);
    let check = target(&reference);
    let mut scene = frame_regions_ui::Regions::new().render();
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let size = Size::new(640., 360.);
    let mut cache = FrameCache::default();
    if raster_only {
        scene.children_mut()[0].write_input("ray-tracing", false);
    }
    let mut last_world = Vec::new();
    let height = scene.children[0]
        .length("height")
        .ok_or("missing world height")?;
    let world_bytes = height as usize * check.width() as usize * 4;
    for i in 0..13 {
        scene.children_mut()[1].write_input("x", Length(15. * i as f64));
        match i {
            5 => {
                scene.children_mut()[0].write_input("camera-yaw", 27.);
            }
            9 => {
                scene.children_mut()[0].write_input("cache-rendering", false);
            }
            _ => {}
        }
        let frame = cache.prepare(Rc::new(scene.clone()), size, &input, |s| {
            let l = retained.layout(&s, size);
            (s, l)
        });
        let before = retained.scene_draw_stats();
        retained.draw_window_prepared(
            frame.scene(),
            frame.layout(),
            &shown,
            1.,
            &input,
            &transitions,
        )?;
        let after = retained.scene_draw_stats();
        let hit = matches!(i, 3 | 4 | 8);
        assert_eq!(
            after.viewport_cache_hits > before.viewport_cache_hits,
            hit,
            "frame {i}"
        );
        assert_eq!(after.color_draws == before.color_draws, hit);
        let mut uncached = scene.clone();
        uncached.children_mut()[0].write_input("cache-rendering", false);
        // Skip the same ray submissions on both devices. A live draw
        // would take a new stochastic sample and age its history differently.
        // The world occupies an opaque top band. Independently repaint the
        // HUD on every frame, including the frames with a cached world.
        let reuse_world = hit && after.ray_frames > 0;
        if reuse_world {
            assert!(uncached.children[1].length("y").unwrap() >= height);
            uncached.remove_child(0);
        }
        let layout = Rc::new(reference.layout(&uncached, size));
        reference.draw_window_prepared(&uncached, &layout, &check, 1., &input, &transitions)?;
        let mut expected = gpu_readback::read_texture(&reference, &check)?;
        if reuse_world {
            expected[..world_bytes].copy_from_slice(&last_world);
        } else {
            last_world.clear();
            last_world.extend_from_slice(&expected[..world_bytes]);
        }
        assert_eq!(
            reference.scene_draw_stats().ray_frames,
            after.ray_frames,
            "ray samples at frame {i}"
        );
        assert!(
            gpu_readback::read_texture(&retained, &shown)? == expected,
            "frame {i}"
        );
    }
    Ok(())
}

#[test]
fn inline_cache_restores_only_the_world_in_both_backends() -> Result {
    use xrack_runtime::Component;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let prepared = xrack_compiler::prepare_preview(
        include_str!("regions.xr"),
        "regions.xr",
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&prepared.module)?.create("Regions")?;
    let mut app = frame_regions_ui::Regions::new();
    app.set_direct(true);
    dynamic.set("direct", true.into())?;
    let mut views = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu.clone())?,
    ];
    let mut oracle = Renderer::with_device(gpu)?;
    let actual = target(&oracle);
    let reference = target(&oracle);
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let size = Size::new(640., 360.);
    for step in 0..16 {
        // Rebuild the bindings and overlap a moving HUD on the result. A
        // window capture after composition would leave a trail on frame 4.
        app.set_step(step);
        dynamic.set("step", Value::Int(step))?;
        if step == 10 {
            app.set_orbit(true);
            dynamic.set("orbit", true.into())?;
        }
        for (i, mut scene) in [app.render_shared(), dynamic.try_render()?]
            .into_iter()
            .enumerate()
        {
            let root = Rc::make_mut(&mut scene);
            root.children_mut()[1].write_input("y", Length(66.));
            let view = &mut root.children_mut()[0];
            view.write_input("width", Length(560.));
            view.write_input("x", Length(if step < 5 { 22. } else { 29. }));
            let renderer = &mut views[i];
            let placed = Rc::new(renderer.layout(root, size));
            let before = renderer.scene_draw_stats();
            renderer.draw_window_prepared(root, &placed, &actual, 1., &input, &transitions)?;
            let after = renderer.scene_draw_stats();
            let hit = matches!(step, 3 | 4 | 6 | 7 | 8 | 9);
            assert_eq!(
                after.viewport_cache_hits > before.viewport_cache_hits,
                hit,
                "backend {i}, frame {step}"
            );
            assert_eq!(
                after.viewport_inline_renders == before.viewport_inline_renders,
                hit
            );
            assert_eq!(after.color_draws == before.color_draws, hit);
            if i == 0 {
                root.children_mut()[0].write_input("cache-rendering", false);
                oracle.draw_window_prepared(root, &placed, &reference, 1., &input, &transitions)?;
            }
            assert!(
                gpu_readback::read_texture(renderer, &actual)?
                    == gpu_readback::read_texture(&oracle, &reference)?,
                "backend {i}, frame {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn exhausted_budgets_keep_the_direct_route_and_allow_recovery() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let output = target(&renderer);
    let mut app = frame_regions_ui::Regions::new();
    app.set_direct(true);
    let mut root = app.render();
    renderer.set_frame_cache_budget(Some(0));
    for step in 0..12 {
        if step == 4 {
            renderer.set_managed_gpu_budget(Some(0));
            renderer.set_frame_cache_budget(None);
        }
        if step == 8 {
            renderer.set_managed_gpu_budget(None);
        }
        root.children_mut()[1].write_input("x", Length(step as f64));
        let layout = Rc::new(renderer.layout(&root, Size::new(640., 360.)));
        let before = renderer.scene_draw_stats();
        renderer.draw_window_prepared(
            &root,
            &layout,
            &output,
            1.,
            &Interaction::default(),
            &StackTransitions::default(),
        )?;
        let after = renderer.scene_draw_stats();
        if step < 8 {
            assert_eq!(
                after.viewport_inline_renders,
                before.viewport_inline_renders + 1
            );
            assert_eq!(renderer.frame_cache_usage().viewport_bytes, 0);
        }
        if step == 11 {
            assert_eq!(after.viewport_cache_hits, before.viewport_cache_hits + 1);
        }
    }
    Ok(())
}

#[test]
fn color_instances_preserve_sprite_edges_order_and_filtering() -> Result {
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut oracle = Renderer::with_device(device)?;
    oracle.set_display_batching_enabled(false);
    let (frame, reference) = (target(&renderer), target(&oracle));
    let input = Interaction::default();
    let staging = matches!(
        renderer.adapter.get_info().backend,
        wgpu::Backend::Vulkan | wgpu::Backend::Dx12
    );
    for (size, smooth) in [
        (63, false),
        (64, false),
        (65, false),
        (128, true),
        (800, false),
    ] {
        let mut root = sprites(frame_regions_ui::Regions::new().render());
        root.truncate_children(size);
        for (i, sprite) in root.children_mut().iter_mut().enumerate() {
            sprite.write_input("flip-x", i % 3 == 1);
            sprite.write_input("flip-y", i % 5 == 2);
            if i % 3 == 1 {
                sprite.write_input("x", Length(((i % 40) as f64 * 16. - 7.).max(0.)));
            }
            if smooth {
                sprite.write_input("image-rendering", xrack_runtime::ImageRendering::Smooth);
            }
        }
        let placed = renderer.layout(&root, Size::new(640., 360.));
        let before = renderer.stream_uploads();
        renderer.draw_with_layout(&root, &placed, &frame, 1., &input)?;
        let after = renderer.stream_uploads();
        let compact = after.compact_color_quads - before.compact_color_quads;
        if smooth || size < 64 {
            assert_eq!(compact, 0);
        } else if staging {
            assert_eq!(compact, size as u64);
            let bytes = after.copied_vertex_bytes - before.copied_vertex_bytes;
            assert!(
                bytes <= 32 * size as u64 + 256,
                "copied {bytes} bytes for {size} sprites"
            );
        }
        oracle.draw_with_layout(&root, &placed, &reference, 1., &input)?;
        assert!(
            gpu_readback::read_texture(&renderer, &frame)?
                == gpu_readback::read_texture(&oracle, &reference)?,
            "quads={size} smooth={smooth}"
        );
    }
    Ok(())
}

#[test]
fn moving_sprites_with_alpha_and_overlap_match_the_uncached_frame() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut window = Renderer::with_device(gpu.clone())?;
    window.set_window_damage_forced(true);
    let mut oracle = Renderer::with_device(gpu)?;
    oracle.set_display_batching_enabled(false);
    let presented = target(&window);
    let expected = target(&oracle);
    let mut scene = sprites(frame_regions_ui::Regions::new().render());
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let size = Size::new(640., 360.);
    let mut cache = FrameCache::default();
    let mut last = None;
    for (i, x) in [0., -8., 12.5, 29., 633., 0.].into_iter().enumerate() {
        scene.children_mut()[0].write_input("x", Length(x));
        let frame = cache.prepare(Rc::new(scene.clone()), size, &input, |s| {
            let layout = window.layout(&s, size);
            (s, layout)
        });
        if i > 0 {
            assert_eq!(frame.preparation(), FramePreparation::Reprojected);
        }
        window.draw_window_prepared(
            frame.scene(),
            frame.layout(),
            &presented,
            1.,
            &input,
            &transitions,
        )?;
        let layout = oracle.layout(&scene, size);
        oracle.draw_with_layout(&scene, &layout, &expected, 1., &input)?;
        assert!(
            gpu_readback::read_texture(&window, &presented)?
                == gpu_readback::read_texture(&oracle, &expected)?,
            "sprite x={x}"
        );
        last = Some(frame);
    }
    drop(last);
    Ok(())
}

#[test]
fn sprite_layers_reuse_separate_runs_without_crossing_painter_order() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut oracle = Renderer::with_device(gpu)?;
    oracle.set_display_batching_enabled(false);
    let (actual, reference) = (target(&renderer), target(&oracle));
    let mut root = frame_regions_ui::Regions::new().render();
    root.truncate_children(0);
    for group in 0..3 {
        let mut layer = sprites(Node::new(ItemKind::Rectangle, None));
        layer.truncate_children(128);
        layer.write_input("width", Length(640.));
        layer.write_input("height", Length(128.));
        layer.write_input("y", Length(44. * group as f64));
        if group == 1 {
            // Force the middle layer to fall back after preparing most sprites.
            layer.children_mut()[116].write_input("opacity", 0.7);
        }
        if group == 2 {
            for sprite in layer.children_mut() {
                sprite.write_input(
                    "source",
                    Image::Embedded {
                        format: ImageFormat::Rgba8,
                        size: [1, 1],
                        bytes: &[238, 112, 87, 160],
                    },
                );
            }
        }
        root.push_child(layer);
    }
    let size = Size::new(640., 360.);
    let input = Interaction::default();
    for step in 0..12 {
        match step {
            1 => {
                root.children_mut()[2].children_mut()[77].write_input("x", Length(38.));
            }
            2 => {
                root.children_mut()[1].children_mut()[116].write_input("opacity", 1.);
            }
            3 => root.children_mut().swap(0, 2),
            4 => {
                root.children_mut()[0].write_input("y", Length(8.));
            }
            5 => {
                root.remove_child(1);
            }
            7 => {
                root.children_mut()[1].write_input("clip", true);
                root.children_mut()[1].write_input("width", Length(323.));
            }
            8 => {
                root.children_mut()[1].write_input("width", Length(478.));
                root.children_mut()[1].write_input("border-radius", Length(14.));
            }
            9 => {
                root.children_mut()[1].write_input("opacity", 0.5);
            }
            10 => {
                root.children_mut()[1].write_input("width", Length(640.));
                root.children_mut()[1].write_input("opacity", 1.);
                root.children_mut()[1].write_input("clip", false);
                root.children_mut()[1].write_input("border-radius", Length(0.));
            }
            11 => {
                root.children_mut()[1].children_mut()[67].write_input("flip-y", true);
            }
            _ => {}
        }
        let placed = renderer.layout(&root, size);
        let before = renderer.display_batch_stats();
        renderer.draw_with_layout(&root, &placed, &actual, 1., &input)?;
        let after = renderer.display_batch_stats();
        if matches!(step, 1 | 2 | 6) {
            assert!(
                after.reused_sprite_quads >= before.reused_sprite_quads + 253,
                "layer reuse at step {step}"
            );
        }
        oracle.draw_with_layout(&root, &placed, &reference, 1., &input)?;
        assert!(
            gpu_readback::read_texture(&renderer, &actual)?
                == gpu_readback::read_texture(&oracle, &reference)?,
            "layer edit {step}"
        );
    }
    Ok(())
}

#[test]
fn sprite_cache_checks_order_source_and_frame_edits() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut oracle = Renderer::with_device(gpu)?;
    oracle.set_display_batching_enabled(false);
    let (actual, reference) = (target(&renderer), target(&oracle));
    let mut root = sprites(frame_regions_ui::Regions::new().render());
    root.truncate_children(128);
    let size = Size::new(640., 360.);
    let input = Interaction::default();
    let original = root.children[80].clone();
    for step in 0..8 {
        match step {
            1 => {
                root.children_mut()[80].write_input("x", Length(3.));
            }
            2 => {
                root.children_mut()[80].write_input("flip-x", true);
            }
            3 => {
                root.children_mut()[80].write_input("frame-columns", 2_i64);
                root.children_mut()[80].write_input("frame-index", 1_i64);
            }
            4 => {
                root.children_mut().swap(0, 80);
            }
            5 => {
                root.children_mut()[110].write_input(
                    "source",
                    Image::Embedded {
                        format: ImageFormat::Rgba8,
                        size: [1, 1],
                        bytes: &[255, 0, 0, 128],
                    },
                );
            }
            6 => {
                root.children_mut()[110] = original.clone();
            }
            7 => {
                root.children_mut()[108].write_input("opacity", 0.5);
            }
            _ => {}
        }
        let placed = renderer.layout(&root, size);
        let before = renderer.display_batch_stats();
        renderer.draw_with_layout(&root, &placed, &actual, 1., &input)?;
        let after = renderer.display_batch_stats();
        oracle.draw_with_layout(&root, &placed, &reference, 1., &input)?;
        if (1..4).contains(&step) {
            assert!(after.reused_sprite_quads >= before.reused_sprite_quads + 126);
        }
        if step == 5 {
            assert!(after.reused_sprite_quads >= before.reused_sprite_quads + 125);
            assert_eq!(after.sprite_texture_runs - before.sprite_texture_runs, 3);
        } else if step == 7 {
            assert_eq!(before.reused_sprite_quads, after.reused_sprite_quads);
            assert_eq!(after.sprite_texture_runs, before.sprite_texture_runs);
        }
        assert!(
            gpu_readback::read_texture(&renderer, &actual)?
                == gpu_readback::read_texture(&oracle, &reference)?,
            "sprite edit {step}"
        );
    }
    Ok(())
}

#[test]
fn retained_tile_cells_invalidate_on_live_model_and_uv_edits() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    let (shown, expected) = (target(&renderer), target(&reference));
    let mut root = sprites(frame_regions_ui::Regions::new().render());
    let source = root.children[0]
        .properties
        .get("source")
        .map(xrack_runtime::PropertyRef::to_input)
        .unwrap();
    let cells = xrack_runtime::VecModel::from(vec![0i64; 200]);
    let transforms = xrack_runtime::VecModel::from(vec![0i64; 200]);
    let mut node = Node::new(ItemKind::TileMap2D, None);
    node.write_input("source", source);
    node.write_input("map-columns", 20_i64);
    node.write_input(
        "tiles",
        xrack_runtime::PropertyValue::IntModel(std::rc::Rc::new(cells.clone())),
    );
    node.write_input(
        "tile-transforms",
        xrack_runtime::PropertyValue::IntModel(std::rc::Rc::new(transforms.clone())),
    );
    root.set_children(vec![node]);
    let mut last = None;
    for step in 0..7 {
        match step {
            2 => {
                assert!(transforms.set_row(18, 5));
            }
            4 => {
                assert!(cells.set_row(27, -1));
            }
            6 => {
                root.children_mut()[0].write_input("x", Length(5.));
            }
            _ => {}
        }
        let size = Size::new(640., 360.);
        let layout = renderer.layout(&root, size);
        let before = renderer.display_batch_stats();
        renderer.draw_with_layout(&root, &layout, &shown, 1., &Interaction::default())?;
        let after = renderer.display_batch_stats();
        let reused = after.reused_tile_quads - before.reused_tile_quads;
        assert_eq!(reused, [0, 200, 199, 200, 199, 199, 0][step], "step {step}");
        assert_eq!(
            after.patched_tile_cells - before.patched_tile_cells,
            u64::from(step == 2 || step == 4)
        );
        let mut cold = root.clone();
        cold.children_mut()[0].write_input(
            "tiles",
            (0..200)
                .map(|i| cells.row(i).unwrap())
                .collect::<Vec<i64>>(),
        );
        reference.draw_with_layout(&cold, &layout, &expected, 1., &Interaction::default())?;
        let pixels = gpu_readback::read_texture(&renderer, &shown)?;
        assert!(pixels == gpu_readback::read_texture(&reference, &expected)?);
        if let Some(previous) = last {
            assert_eq!(pixels == previous, step % 2 == 1);
        }
        last = Some(pixels);
    }
    Ok(())
}

#[test]
fn ecs_field_changes_move_only_the_bound_hud_in_aot_and_interpreter() -> Result {
    use xrack_runtime::Component;
    #[derive(xrack_ecs::Component)]
    struct Score {
        hud: i64,
        unused: i64,
    }
    let ready = xrack_compiler::prepare_preview(
        include_str!("regions.xr"),
        "regions.xr",
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&ready.module)?.create("Regions")?;
    let mut screens = (frame_regions_ui::Regions::new(), dynamic);
    let mut game = xrack_game::Game::new("field-test")?
        .start(xrack_game::map::WorldMap::new([8, 8], [16, 16])?)?;
    let id = game.app.world.spawn((Score { hud: 1, unused: 5 },));
    let mut fields = xrack_game::FieldBindings::<(
        frame_regions_ui::Regions,
        xrack_interpreter::Instance,
    )>::default();
    fields.first(
        |s: &Score| s.hud,
        |(native, preview), value| {
            let value = value.unwrap_or_default();
            native.set_step(value);
            preview.set("step", Value::Int(value)).unwrap();
        },
    );
    for (step, writes, x) in [(0, 1, 3.), (1, 0, 3.), (2, 1, 21.), (3, 1, 0.), (4, 0, 0.)] {
        match step {
            1 => game.app.world.get_mut::<Score>(id).unwrap().unused = 6,
            2 => game.app.world.get_mut::<Score>(id).unwrap().hud = 7,
            3 => {
                game.app.world.despawn(id);
            }
            _ => {}
        }
        assert_eq!(fields.update(&game, &mut screens), writes);
        for scene in [screens.0.render_shared(), screens.1.try_render()?] {
            assert_eq!(scene.children[1].length("x"), Some(x));
            assert_eq!(scene.children[0].float("camera-yaw"), Some(0.));
        }
    }
    #[derive(xrack_ecs::Resource, PartialEq)]
    struct Team {
        score: i64,
        streak: u32,
    }
    let mut team = xrack_game::FieldBindings::<(
        frame_regions_ui::Regions,
        xrack_interpreter::Instance,
    )>::default();
    team.resource(
        |s: &Team| s.score,
        |(native, preview), value| {
            let value = value.unwrap_or_default();
            native.set_step(value);
            preview.set("step", Value::Int(value)).unwrap();
        },
    );
    for (score, streak, writes) in [
        (Some(3), 0, 1),
        (Some(3), 1, 0),
        (Some(3), 1, 0),
        (Some(9), 1, 1),
        (None, 1, 1),
    ] {
        if let Some(score) = score {
            game.app.world.set_resource_if_neq(Team { score, streak });
        } else {
            game.app.world.remove_resource::<Team>();
        }
        assert_eq!(team.update(&game, &mut screens), writes);
        for scene in [screens.0.render_shared(), screens.1.try_render()?] {
            assert_eq!(
                scene.children[1].length("x"),
                Some((score.unwrap_or_default() * 3) as f32)
            );
        }
    }
    Ok(())
}

fn main() -> Result {
    let options = std::env::args().skip(1).collect::<Vec<_>>();
    if options.iter().any(|s| s == "--window") {
        use xrack_platform_winit::{
            FrameProfileOptions, PresentationProfile, run_with_frame_profile,
        };
        let mut window = frame_regions_ui::Regions::new();
        window.set_direct(true);
        window.set_presenting(true);
        window.set_orbit(options.iter().any(|s| s == "--moving"));
        run_with_frame_profile(
            window,
            FrameProfileOptions {
                presentation: PresentationProfile::Presented,
                ..Default::default()
            },
        )?;
        return Ok(());
    }
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let check = options.iter().any(|s| s == "--check-work");
    let scenarios: &[&str] = if options.iter().any(|s| s == "--layers") {
        &["sprite-layers"]
    } else if check {
        &[
            "sprites",
            "sprite-layers",
            "hud",
            "moving",
            "inline-hud",
            "inline-moving",
        ]
    } else if options.iter().any(|s| s == "--direct") {
        &["inline-hud", "inline-moving"]
    } else {
        &["sprites", "hud", "moving"]
    };
    for &name in scenarios {
        run(gpu.clone(), name, check)?;
    }
    Ok(())
}

#[test]
fn large_tile_layers_patch_visible_pages_and_keep_translucent_order() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    let (actual, expected) = (target(&renderer), target(&reference));
    let mut root = sprites(frame_regions_ui::Regions::new().render());
    let source = root.children[0]
        .properties
        .get("source")
        .map(xrack_runtime::PropertyRef::to_input)
        .unwrap();
    // The camera shows 128 x 72 cells in each of two larger maps. Exercise
    // a page boundary, UV changes and a write wholly outside the window.
    let mut values = vec![0i64; 256 * 128];
    let mut flips = values.clone();
    let cells = xrack_runtime::VecModel::from(values.clone());
    let axes = xrack_runtime::VecModel::from(flips.clone());
    let mut layer = Node::new(ItemKind::TileMap2D, None);
    layer.write_input("source", source);
    layer.write_input("width", Length(640.));
    layer.write_input("height", Length(360.));
    layer.write_input("map-columns", 256_i64);
    layer.write_input("tile-width", Length(5.));
    layer.write_input("tile-height", Length(5.));
    layer.write_input(
        "tiles",
        xrack_runtime::PropertyValue::IntModel(std::rc::Rc::new(cells.clone())),
    );
    layer.write_input(
        "tile-transforms",
        xrack_runtime::PropertyValue::IntModel(std::rc::Rc::new(axes.clone())),
    );
    let mut overlay = layer.clone();
    overlay.write_input(
        "source",
        Image::Embedded {
            format: ImageFormat::Rgba8,
            size: [1, 1],
            bytes: &[224, 80, 23, 87],
        },
    );
    root.set_children(vec![layer, overlay]);
    let size = Size::new(640., 360.);
    let mut previous = None;
    for step in 0..7 {
        let edit = 32 * 256;
        match step {
            2 => {
                values[edit] = -1;
                assert!(cells.set_row(edit, -1));
                flips[edit] = 7;
                assert!(axes.set_row(edit, 7));
            }
            3 => {
                values[edit] = 0;
                assert!(cells.set_row(edit, 0));
            }
            4 => {
                values[200] = -1;
                assert!(cells.set_row(200, -1));
            }
            5 => {
                flips[edit - 129] = 6;
                assert!(axes.set_row(edit - 129, 6));
            }
            6 => {
                assert!(cells.move_row(200, 0));
                values.remove(200);
                values.insert(0, -1);
            }
            _ => {}
        }
        let layout = renderer.layout(&root, size);
        let before = renderer.display_batch_stats();
        renderer.draw_with_layout(&root, &layout, &actual, 1., &Interaction::default())?;
        let after = renderer.display_batch_stats();
        assert_eq!(
            after.reused_tile_quads - before.reused_tile_quads,
            [0, 18432, 18430, 18430, 18432, 18430, 0][step],
            "step {step}"
        );
        assert_eq!(
            after.patched_tile_cells - before.patched_tile_cells,
            [0, 0, 2, 2, 0, 2, 0][step],
            "step {step}"
        );
        let mut cold = root.clone();
        for item in cold.children_mut() {
            item.write_input("tiles", values.clone());
            item.write_input("tile-transforms", flips.clone());
        }
        reference.draw_with_layout(&cold, &layout, &expected, 1., &Interaction::default())?;
        let pixels = gpu_readback::read_texture(&renderer, &actual)?;
        assert!(
            pixels == gpu_readback::read_texture(&reference, &expected)?,
            "pixels at {step}"
        );
        if let Some(prior) = previous {
            assert_eq!(
                prior == pixels,
                step == 1 || step == 4,
                "visual edit {step}"
            );
        }
        previous = Some(pixels);
    }
    Ok(())
}
