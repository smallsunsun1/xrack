//! Metal/Vulkan offscreen window benchmark. 24 warmup frames, 120 measured,
//! one completed submission per sample. Pixel probes are outside the timer.
use serde_json::json;
use std::{rc::Rc, time::Instant};
use xrack_layout::{FrameCache, FramePreparation, Interaction, Size, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer};
use xrack_runtime::{Image, ImageFormat, ItemKind, Length, Node, Value};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const WARM: u32 = 24;
const FRAMES: u32 = 120;

fn sprites(mut root: Node) -> Node {
    root.children.clear();
    let mut sprite = Node::new(ItemKind::Sprite2D, None);
    sprite.set_property("width", Length(14.).into());
    sprite.set_property("height", Length(14.).into());
    sprite.set_property(
        "source",
        Value::Image(Image::Embedded {
            format: ImageFormat::Rgba8,
            size: [2, 2],
            bytes: &[
                255, 180, 55, 255, 92, 186, 224, 255, 55, 119, 255, 220, 240, 255, 255, 255,
            ],
        }),
    );
    for index in 0..800 {
        let mut child = sprite.clone();
        child.set_property("x", Length((index % 40 * 16) as f64).into());
        child.set_property("y", Length((index / 40 * 18) as f64).into());
        root.children.push(child);
    }
    root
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

fn run(device: RenderDevice, name: &str) -> Result {
    let mut renderer = Renderer::with_device(device)?;
    let mut app = frame_regions_ui::Regions::new();
    app.set_direct(name.starts_with("inline"));
    let mut root = app.render();
    if name == "sprites" {
        root = sprites(root);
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
    let mut inline = 0;
    let mut draws = 0;
    let mut pixels = Vec::new();
    for tick in 0..WARM + FRAMES {
        let before = renderer.scene_draw_stats();
        let start = Instant::now();
        if name == "sprites" {
            for (i, sprite) in root.children.iter_mut().enumerate().step_by(40) {
                sprite.set_property("x", Length(((tick * 5 + i as u32) % 620) as f64).into());
            }
        } else {
            root.children[1].set_property("x", Length((tick * 3) as f64).into());
            if name.ends_with("moving") {
                root.children[0].set_property("camera-yaw", Value::Float(tick as f64));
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
    let times = samples.map(|mut v| {
        v.sort_unstable();
        [v[v.len() / 2], v[v.len() * 95 / 100]]
    });
    println!(
        "{}",
        json!({"name":name,"frames":FRAMES,"ns_p50_p95":times,"pixels":pixels,"projections":projections,"hits":hits,"draws":draws,"inline":inline})
    );
    Ok(())
}
#[test]
fn changing_hud_is_independent_of_the_world_and_cached_frames_match_live_pixels() -> Result {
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
    for i in 0..13 {
        scene.children[1].set_property("x", Length(15. * i as f64).into());
        match i {
            5 => {
                scene.children[0].set_property("camera-yaw", Value::Float(27.));
            }
            9 => {
                scene.children[0].set_property("cache-rendering", false.into());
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
        uncached.children[0].set_property("cache-rendering", false.into());
        let layout = Rc::new(reference.layout(&uncached, size));
        reference.draw_window_prepared(&uncached, &layout, &check, 1., &input, &transitions)?;
        assert!(
            gpu_readback::read_texture(&retained, &shown)?
                == gpu_readback::read_texture(&reference, &check)?,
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
            root.children[1].set_property("y", Length(66.).into());
            let view = &mut root.children[0];
            view.set_property("width", Length(560.).into());
            view.set_property("x", Length(if step < 5 { 22. } else { 29. }).into());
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
                root.children[0].set_property("cache-rendering", false.into());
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
        root.children[1].set_property("x", Length(step as f64).into());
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
fn moving_sprites_with_alpha_and_overlap_match_the_uncached_frame() -> Result {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut window = Renderer::with_device(gpu.clone())?;
    window.set_window_damage_forced(true);
    let mut oracle = Renderer::with_device(gpu)?;
    let presented = target(&window);
    let expected = target(&oracle);
    let mut scene = sprites(frame_regions_ui::Regions::new().render());
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let size = Size::new(640., 360.);
    let mut cache = FrameCache::default();
    let mut last = None;
    for (i, x) in [0., -8., 12.5, 29., 633., 0.].into_iter().enumerate() {
        scene.children[0].set_property("x", Length(x).into());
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
    let scenarios: &[&str] = if options.iter().any(|s| s == "--direct") {
        &["inline-hud", "inline-moving"]
    } else {
        &["sprites", "hud", "moving"]
    };
    for &name in scenarios {
        run(gpu.clone(), name)?;
    }
    Ok(())
}
