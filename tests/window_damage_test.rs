mod gpu_readback;
mod paint_nodes;

use std::rc::Rc;
use window_damage_ui::{
    CanvasDamageDemo, CanvasFractionalDamageDemo, CanvasInheritedDamageDemo, DamageDemo,
    FixedCaptionDemo, MixedDamageDemo,
};
use xrack_layout::{FrameCache, Interaction, Point, Size, StackTransitions, TextAreaMotion};
use xrack_renderer_wgpu::{RenderDevice, Renderer, WindowDamage};
use xrack_runtime::ItemKind;
use xrack_runtime::{Component, Length, Node};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Harness {
    incremental: Renderer,
    reference: Renderer,
    scale: f32,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    sample: xrack_runtime::update_profile::UpdateSample,
}

impl Harness {
    fn compare(
        &mut self,
        scene: &Node,
        input: &Interaction,
        copy: bool,
    ) -> TestResult<(WindowDamage, Vec<u8>)> {
        let viewport = Size::new(
            self.width as f32 / self.scale,
            self.height as f32 / self.scale,
        );
        let layout = Rc::new(self.incremental.layout_with_input(scene, viewport, input));
        self.compare_prepared(scene, &layout, input, copy)
    }

    fn compare_prepared(
        &mut self,
        scene: &Node,
        layout: &Rc<xrack_layout::LayoutNode>,
        input: &Interaction,
        copy: bool,
    ) -> TestResult<(WindowDamage, Vec<u8>)> {
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        if copy {
            usage |= wgpu::TextureUsages::COPY_DST;
        }
        // A different target on each frame exercises swapchain rotation.
        let target = self
            .incremental
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("window damage test destination"),
                size: wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage,
                view_formats: &[],
            });
        let mut work = Ok(WindowDamage::Full);
        let sample = xrack_runtime::update_profile::measure(|| {
            work = self.incremental.draw_window_prepared(
                scene,
                layout,
                &target,
                self.scale,
                input,
                &StackTransitions::default(),
            );
        })
        .ok_or("window damage profiling was already active")?;
        self.sample = sample;
        let work = work?;
        let expected = self.reference.snapshot_prepared(
            scene,
            layout.as_ref().clone(),
            self.width,
            self.height,
            self.scale,
            input,
        )?;
        let mut pixels = gpu_readback::read_texture(&self.incremental, &target)?;
        if self.format == wgpu::TextureFormat::Bgra8Unorm {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        if let Some(index) = pixels
            .chunks_exact(4)
            .zip(expected.rgba.chunks_exact(4))
            .position(|(pixel, reference)| pixel != reference)
        {
            let byte = index * 4;
            panic!(
                "{work:?} at scale {} differs at ({}, {}): {:?} != {:?}",
                self.scale,
                index % self.width as usize,
                index / self.width as usize,
                &pixels[byte..byte + 4],
                &expected.rgba[byte..byte + 4],
            );
        }
        Ok((work, pixels))
    }
}

#[track_caller]
fn assert_small(work: WindowDamage, screen: [u32; 2]) {
    let WindowDamage::Partial { width, height, .. } = work else {
        panic!("expected partial redraw, got {work:?}");
    };
    assert!(width * height < screen[0] * screen[1] / 4, "{work:?}");
}

fn dashboard_scene(columns: usize, rows: usize, overlays: bool) -> Node {
    use xrack_runtime::Color;
    let place = |kind, bounds: [f64; 4]| {
        let mut node = Node::new(kind, None);
        for (name, value) in ["x", "y", "width", "height"].into_iter().zip(bounds) {
            node.properties.insert(name, Length(value).into());
        }
        node
    };
    let mut panel = place(
        ItemKind::Rectangle,
        [0.0, 0.0, columns as f64 * 15.0, rows as f64 * 8.0],
    );
    panel
        .properties
        .insert("background", Color(0xf4f4f9ff).into());
    panel.properties.insert("clip", true.into());
    for index in 0..columns * rows {
        let x = (index % columns * 15 + 2) as f64;
        let y = (index / columns * 8 + 2) as f64;
        let mut tile = place(ItemKind::Rectangle, [x, y, 12.0, 5.0]);
        tile.properties.insert(
            "background",
            Color([0x6484a0ff, 0x759da6ff, 0x251c42ff, 0x5681a9ff][index % 4]).into(),
        );
        tile.mark_paint_only_background();
        panel.children.push(tile);
    }
    if overlays {
        let mut card = place(ItemKind::Rectangle, [188.0, 1.0, 105.0, 33.0]);
        card.properties
            .insert("background", Color(0x345989a0).into());
        card.properties.insert("border-radius", Length(5.0).into());
        let mut shade = place(ItemKind::Rectangle, [210.0, 10.0, 104.0, 28.0]);
        shade
            .properties
            .insert("background", Color(0xffb74277).into());
        let mut label = place(ItemKind::Label, [193.0, 1.0, 120.0, 18.0]);
        label
            .properties
            .insert("text", "Rendering status".to_owned().into());
        label.properties.insert("font-size", Length(12.0).into());
        label.properties.insert("color", Color(0x342259ff).into());
        panel.children.extend([card, shade, label]);
    }
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0xffffffff).into());
    scene.children.push(panel);
    scene
}

#[test]
#[ignore]
fn benchmark_independent_damaged_tiles() -> TestResult {
    use std::time::{Duration, Instant};
    use xrack_runtime::Color;

    let updates = std::env::var("XRACK_DAMAGE_BENCH_UPDATES")
        .map_or(Ok(8), |value| value.parse::<usize>())?;
    assert!((1..=256).contains(&updates));
    let overlays = std::env::var_os("XRACK_DAMAGE_BENCH_OVERLAYS").is_some();
    let unique_colors = std::env::var_os("XRACK_DAMAGE_BENCH_UNIQUE_COLORS").is_some();
    let copy_target = std::env::var_os("XRACK_DAMAGE_BENCH_COPY_TARGET").is_some();
    let force_damage = std::env::var_os("XRACK_DAMAGE_BENCH_FORCE_DAMAGE").is_some();
    let stride = if std::env::var_os("XRACK_DAMAGE_BENCH_CLUSTERED").is_some() {
        1
    } else {
        341
    };
    let scale = 2.0;
    let viewport = Size::new(960.0, 540.0);
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let mut cache = FrameCache::default();
    let mut scene = Rc::new(dashboard_scene(64, 64, overlays));
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    renderer.set_window_damage_forced(force_damage);
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if copy_target {
        usage |= wgpu::TextureUsages::COPY_DST;
    }
    let targets = [(); 2].map(|()| {
        renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dashboard benchmark destination"),
            size: wgpu::Extent3d {
                width: 1920,
                height: 1080,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage,
            view_formats: &[],
        })
    });
    let mut times = Vec::new();
    let mut phases = [Vec::new(), Vec::new(), Vec::new()];
    let mut pieces = 0;
    let mut full = 0;
    let mut partial = 0;
    let mut unchanged = 0;
    for step in 0..192 {
        let start = Instant::now();
        let tint = if unique_colors {
            Color(0x465381ff + step as u32 * 0x00010300)
        } else {
            Color([0x818ac4ff, 0xc6934fff][step / 16 % 2])
        };
        let base = (step % 16) * 249 + 13;
        let tiles = &mut Rc::make_mut(&mut scene).children[0].children;
        for offset in 0..updates {
            let index = (base + offset * stride) % 4096;
            tiles[index].properties.insert("background", tint.into());
        }
        let prepared = cache.prepare_reusing(scene.clone(), viewport, &input, |scene, _| {
            let layout = renderer.layout_with_input(&scene, viewport, &input);
            (scene, layout)
        });
        let prepared_at = Instant::now();
        let work = renderer.draw_window_prepared(
            prepared.scene(),
            prepared.layout(),
            &targets[step % 2],
            scale,
            &input,
            &transitions,
        )?;
        let submitted_at = Instant::now();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        if step >= 32 {
            let finished_at = Instant::now();
            times.push((finished_at - start).as_secs_f64() * 1000.0);
            phases[0].push(prepared_at - start);
            phases[1].push(submitted_at - prepared_at);
            phases[2].push(finished_at - submitted_at);
            match work {
                WindowDamage::Full => full += 1,
                WindowDamage::Unchanged => unchanged += 1,
                WindowDamage::Partial { .. } => {
                    partial += 1;
                    pieces += 1;
                }
                WindowDamage::PartialRegions(regions) => {
                    partial += 1;
                    pieces += regions.rectangles().len();
                }
            }
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "dashboard updates={updates} overlays={overlays} unique_colors={unique_colors} force_damage={force_damage} full={full} partial={partial} unchanged={unchanged} regions={pieces} p50={:.6} p95={:.6}",
        times[79], times[151],
    );
    for (phase, samples) in ["prepare", "draw", "gpu_wait"].into_iter().zip(&mut phases) {
        samples.sort_unstable();
        println!(
            "{phase}_ms p50={:.6} p95={:.6}",
            samples[79].as_secs_f64() * 1000.0,
            samples[151].as_secs_f64() * 1000.0,
        );
    }
    Ok(())
}

#[test]
fn independently_updated_tiles_keep_disjoint_damage_regions() -> TestResult {
    use xrack_runtime::Color;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 2.0,
        width: 640,
        height: 400,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = dashboard_scene(20, 20, false);
    let mut wide = Node::new(ItemKind::Rectangle, None);
    for (name, value) in [("x", 7.0), ("y", 170.0), ("width", 35.0), ("height", 3.0)] {
        wide.properties.insert(name, Length(value).into());
    }
    wide.properties
        .insert("background", Color(0xf8e2aaff).into());
    wide.mark_paint_only_background();
    scene.children.push(wide);
    let input = Interaction::default();
    let layout = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(320.0, 200.0),
        &input,
    ));
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        WindowDamage::Full
    );
    // Give every update distinct pixels and exercise both 256- and 512-byte
    // staging pitches over successive submissions.
    for frame in 0..2 {
        for offset in 0..63 {
            let tint = Color(0x204860ff + (frame * 63 + offset) * 0x01010000);
            scene.children[0].children[((offset * 31 + 1) % 400) as usize]
                .properties
                .insert("background", tint.into());
        }
        scene.children[1].properties.insert(
            "background",
            Color([0x2745a4ff, 0x73a828ff][frame as usize]).into(),
        );
        let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
        let WindowDamage::PartialRegions(regions) = work else {
            panic!("expected disjoint damage, got {work:?}");
        };
        let regions = regions.rectangles();
        assert_eq!(regions.len(), 64);
        assert_eq!(
            regions
                .iter()
                .filter(|rect| rect.width == 24 && rect.height == 10)
                .count(),
            63,
        );
        assert!(
            regions
                .iter()
                .any(|rect| rect.width == 70 && rect.height == 6)
        );
        assert_eq!(harness.sample.window_geometry_builds, 0);
        if harness.sample.texture_upload_bytes == 0 {
            assert_eq!(harness.sample.geometry_upload_bytes, 64 * 32);
        } else {
            assert_eq!(
                harness.sample.texture_upload_bytes,
                (63 * 24 * 10 + 70 * 6) * 4
            );
        }
        assert_eq!(harness.sample.gpu_submissions, 1);
    }
    let recolor_cluster = |scene: &mut Node, frame: u32| {
        for (index, tile) in scene.children[0].children[..128].iter_mut().enumerate() {
            let color = Color(0x22553dff + (index as u32 + frame * 4) * 0x01008000);
            tile.properties.insert("background", color.into());
        }
    };
    for frame in 0..2 {
        recolor_cluster(&mut scene, frame);
        let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
        let WindowDamage::PartialRegions(regions) = work else {
            panic!("clustered updates should remain partial, got {work:?}");
        };
        assert_eq!(regions.rectangles().len(), 64);
        assert!(
            regions
                .rectangles()
                .iter()
                .any(|rect| rect.width > 24 || rect.height > 10)
        );
        assert_eq!(harness.sample.window_geometry_builds, 0);
        assert_eq!(harness.sample.gpu_submissions, 1);
    }

    let mut overlay = Node::new(ItemKind::Rectangle, None);
    for (name, value) in [("x", 76.0), ("y", 2.0), ("width", 90.0), ("height", 28.0)] {
        overlay.properties.insert(name, Length(value).into());
    }
    overlay
        .properties
        .insert("border-radius", Length(3.0).into());
    overlay
        .properties
        .insert("background", Color(0x74365c99).into());
    scene.children[0].children.push(overlay);
    let layout = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(320.0, 200.0),
        &input,
    ));
    harness.compare_prepared(&scene, &layout, &input, true)?;
    harness.compare_prepared(&scene, &layout, &input, true)?;
    recolor_cluster(&mut scene, 2);
    let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    Ok(())
}

#[test]
fn scattered_updates_remain_independent_past_the_compaction_threshold() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 2.0,
        width: 720,
        height: 400,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = dashboard_scene(24, 24, false);
    let input = Interaction::default();
    let layout = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(360.0, 200.0),
        &input,
    ));
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        WindowDamage::Full
    );
    for (frame, updates) in [128, 256].into_iter().enumerate() {
        for (index, tile) in scene.children[0]
            .children
            .iter_mut()
            .enumerate()
            .filter(|(index, _)| (index / 24 + index % 24) % 2 == 0)
            .take(updates)
        {
            let color = Color(0x1b284cff + (index + frame) as u32 * 0x00010300);
            tile.properties.insert("background", color.into());
        }
        let (work, _) = harness.compare_prepared(&scene, &layout, &input, frame == 0)?;
        let WindowDamage::PartialRegions(regions) = work else {
            panic!("expected independent updates, got {work:?}");
        };
        assert_eq!(regions.rectangles().len(), updates);
        assert!(
            regions
                .rectangles()
                .iter()
                .all(|rect| rect.width == 24 && rect.height == 10)
        );
        if harness.sample.texture_upload_bytes == 0 {
            assert_eq!(harness.sample.geometry_upload_bytes, updates * 32);
        } else {
            assert_eq!(harness.sample.texture_upload_bytes, updates * 24 * 10 * 4);
        }
        assert_eq!(harness.sample.window_geometry_builds, 0);
        assert_eq!(harness.sample.gpu_submissions, 1);
    }
    // Adjacent pairs introduce gap fills alongside the independent updates.
    // This frame needs more records than the preceding 256-rectangle frame.
    let used_compute = harness.sample.texture_upload_bytes == 0;
    let clustered = (0..24 * 12).filter(|index| index % 24 % 4 < 2).take(128);
    let scattered = (24 * 12..24 * 24)
        .filter(|index| (index / 24 + index % 24) % 2 == 0)
        .take(128);
    for index in clustered.chain(scattered) {
        let color = Color(0x21357bff + index as u32 * 0x00020100);
        scene.children[0].children[index]
            .properties
            .insert("background", color.into());
    }
    let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    if used_compute {
        assert_eq!(harness.sample.texture_upload_bytes, 0);
        assert!(harness.sample.geometry_upload_bytes > 256 * 32);
    }
    assert_eq!(harness.sample.gpu_submissions, 1);
    Ok(())
}

#[test]
fn large_mixed_damage_shares_the_canvas_pass_without_changing_pixels() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 2.0,
        width: 1920,
        height: 1080,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = dashboard_scene(64, 64, true);
    let input = Interaction::default();
    let layout = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(960.0, 540.0),
        &input,
    ));
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, false)?.0,
        WindowDamage::Full
    );
    for (frame, tint) in [Color(0x465381ff), Color(0xa75e32ff)]
        .into_iter()
        .enumerate()
    {
        for offset in 0..256 {
            let index = (13 + offset * 341) % 4096;
            scene.children[0].children[index]
                .properties
                .insert("background", tint.into());
        }
        let (work, _) = harness.compare_prepared(&scene, &layout, &input, frame == 0)?;
        let WindowDamage::PartialRegions(regions) = work else {
            panic!("expected mixed regions, got {work:?}");
        };
        assert!(regions.rectangles().len() >= 128);
        // The same canvas records both the overlay and the batched opaque
        // fills. The texture transfer does not upload or dispatch any fills.
        assert!(harness.sample.draw_primitives > 0);
        assert!(harness.sample.quad_batches > 0);
        assert!(harness.sample.vertex_bytes >= 128 * 6 * 16);
        assert_eq!(harness.sample.geometry_upload_bytes, 0);
        assert!(harness.sample.texture_upload_bytes < 8192);
        assert_eq!(harness.sample.gpu_submissions, 1);
    }
    Ok(())
}

#[test]
fn flat_opaque_rectangles_replay_local_damage_in_paint_order() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let rectangle = |x, y, width, height, color: Color| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.properties.insert(name, Length(value).into());
        }
        node.properties.insert("background", color.into());
        node
    };
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xffffffff).into());
    // The first child paints last and overlaps the tile that will change.
    let mut foreground = rectangle(21.0, 4.0, 10.0, 8.0, Color(0x45acdbff));
    foreground.properties.insert("z", 10.0.into());
    scene.children.push(foreground);
    for index in 0..240 {
        let x = 2.0 + 16.0 * f64::from(index % 20);
        let y = 2.0 + 16.0 * f64::from(index / 20);
        let mut tile = rectangle(x, y, 12.0, 12.0, Color(0x923bb1ff));
        tile.mark_paint_only_background();
        scene.children.push(tile);
    }

    let input = Interaction::default();
    let viewport = Size::new(320.0, 200.0);
    let mut scene = Rc::new(scene);
    let mut cache = FrameCache::default();
    let prepare = |cache: &mut FrameCache, renderer: &mut Renderer, scene: &Rc<Node>| {
        cache
            .prepare_reusing(scene.clone(), viewport, &input, |scene, _| {
                let layout = renderer.layout_with_input(&scene, viewport, &input);
                (scene, layout)
            })
            .into_parts()
            .1
    };
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (work, initial) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_eq!(work, WindowDamage::Full);
    Rc::make_mut(&mut scene).children[2]
        .properties
        .insert("background", Color(0xd4612dff).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (work, recolored) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_small(work, [320, 200]);
    assert_ne!(initial, recolored);
    assert_eq!(harness.sample.window_geometry_builds, 0);

    let children = &mut Rc::make_mut(&mut scene).children;
    children[2].properties.insert("x", Length(19.0).into());
    children[2]
        .properties
        .insert("background", Color(0xd49b51ff).into());
    children[61]
        .properties
        .insert("background", Color(0x719742ff).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (work, moved) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    assert_ne!(recolored, moved);
    assert_eq!(harness.sample.window_geometry_builds, 0);
    assert!(harness.sample.texture_upload_bytes > 0);

    // Prepare without painting, then move another tile into a new grid cell.
    // The painter must include both changes when its last frame is older.
    Rc::make_mut(&mut scene).children[50]
        .properties
        .insert("x", Length(147.0).into());
    prepare(&mut cache, &mut harness.incremental, &scene);
    Rc::make_mut(&mut scene).children[2]
        .properties
        .insert("x", Length(48.0).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (work, moved_across_cells) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    assert_ne!(moved, moved_across_cells);
    assert_eq!(harness.sample.window_geometry_builds, 0);

    Rc::make_mut(&mut scene).children[2]
        .properties
        .insert("background", Color(0x6a914cff).into());
    let (work, recolored_after_move) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_small(work, [320, 200]);
    assert_ne!(moved_across_cells, recolored_after_move);
    assert_eq!(harness.sample.window_geometry_builds, 0);

    // A subpixel edge takes the usual antialiased paint path.
    Rc::make_mut(&mut scene).children[2]
        .properties
        .insert("x", Length(48.25).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (_, fractional) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_ne!(recolored_after_move, fractional);
    assert_eq!(harness.sample.window_geometry_builds, 1);

    Rc::make_mut(&mut scene).children[2]
        .properties
        .insert("x", Length(48.0).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    harness.compare_prepared(&scene, &layout, &input, true)?;

    let tile = &mut Rc::make_mut(&mut scene).children[2];
    tile.properties.insert("x", Length(49.0).into());
    tile.properties
        .insert("background", Color(0x6a914c80).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene);
    let (_, translucent) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_ne!(recolored_after_move, translucent);
    assert_eq!(harness.sample.window_geometry_builds, 1);
    Ok(())
}

#[test]
fn opaque_tile_damage_stays_local_under_text_and_translucent_overlays() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let placed = |kind, x, y, width, height| {
        let mut node = Node::new(kind, None);
        for (key, length) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.properties.insert(key, Length(length).into());
        }
        node
    };
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xf8f8fcff).into());
    for index in 0..240 {
        let mut tile = placed(
            "Rectangle",
            2.0 + 16.0 * f64::from(index % 20),
            2.0 + 16.0 * f64::from(index / 20),
            12.0,
            12.0,
        );
        tile.properties
            .insert("background", Color(0x458abaff).into());
        tile.mark_paint_only_background();
        scene.children.push(tile);
    }
    let mut card = placed("Rectangle", 16.0, 1.0, 46.0, 27.0);
    card.properties
        .insert("background", Color(0x68308f88).into());
    card.properties.insert("border-radius", Length(6.0).into());
    let mut shade = placed("Rectangle", 24.0, 4.0, 43.0, 22.0);
    shade
        .properties
        .insert("background", Color(0xdda16377).into());
    let mut label = placed("Label", 17.0, 1.0, 59.0, 18.0);
    label.properties.insert("text", "Status".to_owned().into());
    label.properties.insert("color", Color(0x312642ff).into());
    let mut button = placed("Button", 200.0, 125.0, 68.0, 30.0);
    button.properties.insert("text", "Apply".to_owned().into());
    scene.children.extend([card, shade, label, button]);

    let mut scene = Rc::new(scene);
    let mut input = Interaction::default();
    let mut cache = FrameCache::default();
    let viewport = Size::new(320.0, 200.0);
    let prepare =
        |cache: &mut FrameCache, renderer: &mut Renderer, scene: &Rc<Node>, input: &Interaction| {
            cache
                .prepare_reusing(scene.clone(), viewport, input, |scene, _| {
                    let layout = renderer.layout_with_input(&scene, viewport, input);
                    (scene, layout)
                })
                .into_parts()
                .1
        };
    let mut layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
    let (work, mut previous) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_eq!(work, WindowDamage::Full);
    // Exercise both a tile underneath the overlays and a distant tile.
    for index in [1, 189] {
        Rc::make_mut(&mut scene).children[index]
            .properties
            .insert("background", Color(0x4bb564ff).into());
        layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
        let (work, updated) = harness.compare_prepared(&scene, &layout, &input, true)?;
        assert_small(work, [320, 200]);
        assert_ne!(updated, previous);
        assert_eq!(harness.sample.window_geometry_builds, 0);
        previous = updated;
    }

    // A moving tile and an unrelated hover both contribute to the same plan.
    input.pointer_move(&scene, &layout, Point { x: 231.0, y: 137.0 });
    assert!(input.is_hovered(&[243]));
    Rc::make_mut(&mut scene).children[1]
        .properties
        .insert("x", Length(19.0).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
    let (work, moved) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    assert_ne!(previous, moved);
    assert_eq!(harness.sample.window_geometry_builds, 0);

    input.pointer_move(&scene, &layout, Point { x: 319.0, y: 199.0 });
    assert!(!input.is_hovered(&[243]));
    Rc::make_mut(&mut scene).children[1]
        .properties
        .insert("x", Length(18.0).into());
    let layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
    let (work, restored) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
    assert_eq!(restored, previous);
    assert_eq!(harness.sample.window_geometry_builds, 0);

    let tints = [Color(0x517abaff), Color(0x355794ff)];
    let changed_tiles = [
        1, 61, 79, 92, 104, 117, 123, 135, 143, 151, 168, 189, 197, 203, 225, 237,
    ];
    let mut states = [Vec::new(), Vec::new()];
    for step in 0..6 {
        let state = step % tints.len();
        // Only one of these disjoint regions has translucent paint.
        for index in changed_tiles {
            Rc::make_mut(&mut scene).children[index]
                .properties
                .insert("background", tints[state].into());
        }
        let (work, pixels) = harness.compare_prepared(&scene, &layout, &input, step % 2 == 0)?;
        let WindowDamage::PartialRegions(regions) = work else {
            panic!("expected mixed regions, got {work:?}");
        };
        assert_eq!(regions.rectangles().len(), changed_tiles.len());
        if harness.sample.texture_upload_bytes == 0 {
            assert!(harness.sample.geometry_upload_bytes >= (changed_tiles.len() - 1) * 32);
        } else {
            assert_eq!(
                harness.sample.texture_upload_bytes,
                (changed_tiles.len() - 1) * 12 * 12 * 4
            );
        }
        assert_eq!(harness.sample.gpu_submissions, 1);
        if step < tints.len() {
            states[state] = pixels;
        } else {
            assert_eq!(pixels, states[state]);
        }
        if step >= 4 {
            assert_eq!(harness.sample.draw_primitives, 0);
        }
    }
    // New foreground content invalidates pixels recorded for an earlier scene.
    Rc::make_mut(&mut scene).children[242]
        .properties
        .insert("text", "Updated".to_owned().into());
    for index in changed_tiles {
        Rc::make_mut(&mut scene).children[index]
            .properties
            .insert("background", tints[0].into());
    }
    let layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
    let (_, updated) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_ne!(updated, states[0]);
    assert_eq!(harness.sample.window_geometry_builds, 1);

    // Keep the full rectangle batch when a separate opacity would be
    // rounded to a byte by the color atlas.
    Rc::make_mut(&mut scene).children.truncate(240);
    let mut shade = placed("Rectangle", 20.0, 4.0, 6.0, 6.0);
    shade
        .properties
        .insert("background", Color(0xcca052ff).into());
    shade.properties.insert("opacity", 0.433.into());
    Rc::make_mut(&mut scene).children.push(shade);
    harness.incremental.set_window_damage_forced(false);
    harness.incremental.set_window_damage_forced(true);
    let input = Interaction::default();
    let layout = prepare(&mut cache, &mut harness.incremental, &scene, &input);
    harness.compare_prepared(&scene, &layout, &input, true)?;
    Rc::make_mut(&mut scene).children[1]
        .properties
        .insert("background", Color(0x3d5267ff).into());
    let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_eq!(work, WindowDamage::Full);
    Ok(())
}

#[test]
fn nested_opaque_panels_repaint_only_intersecting_tiles_and_surfaces() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let rectangle = |x, y, width, height, tint: Color| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.properties.insert(name, Length(value).into());
        }
        node.properties.insert("background", tint.into());
        node
    };
    let mut outer = rectangle(0.0, 0.0, 318.0, 197.0, Color(0xe6edf6ff));
    outer.properties.insert("clip", true.into());
    let mut inner = rectangle(4.0, 4.0, 304.0, 180.0, Color(0xf2f5faff));
    inner.properties.insert("clip", true.into());
    for index in 0..240 {
        let x = 2.0 + 16.0 * f64::from(index % 20);
        let y = 2.0 + 16.0 * f64::from(index / 20);
        let mut tile = rectangle(x, y, 12.0, 12.0, Color(0x5092bbff));
        tile.mark_paint_only_background();
        inner.children.push(tile);
    }
    outer.children.push(inner);

    // This panel partially covers the first tile. Its text is away from the
    // update, so only the panel fill should repaint over the tile.
    let mut cover = rectangle(12.0, 4.0, 128.0, 36.0, Color(0x39465fff));
    cover.properties.insert("clip", true.into());
    let mut label = Node::new("Label", None);
    for (name, value) in [("x", 28.0), ("y", 5.0), ("width", 96.0), ("height", 20.0)] {
        label.properties.insert(name, Length(value).into());
    }
    label.properties.insert("text", "Summary".to_owned().into());
    cover.children.push(label);
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xf9fafcff).into());
    scene.children.extend([outer, cover]);

    let input = Interaction::default();
    let viewport = Size::new(320.0, 200.0);
    let prepare = |cache: &mut FrameCache, renderer: &mut Renderer, scene: &Rc<Node>| {
        cache
            .prepare_reusing(scene.clone(), viewport, &input, |scene, _| {
                let layout = renderer.layout_with_input(&scene, viewport, &input);
                (scene, layout)
            })
            .into_parts()
            .1
    };
    for format in [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
    ] {
        harness.format = format;
        harness.incremental.set_window_damage_forced(false);
        harness.incremental.set_window_damage_forced(true);
        let mut cache = FrameCache::default();
        let mut scene = Rc::new(scene.clone());
        let mut layout = prepare(&mut cache, &mut harness.incremental, &scene);
        let (work, mut previous) = harness.compare_prepared(&scene, &layout, &input, true)?;
        assert_eq!(work, WindowDamage::Full);
        // Visible pixels come from opaque fills even where panels overlap.
        for (index, visible, uploaded) in [
            (0, true, 12 * 12 * 4),
            (19, false, 0),
            (165, true, 12 * 12 * 4),
        ] {
            Rc::make_mut(&mut scene).children[0].children[0].children[index]
                .properties
                .insert("background", Color(0xab6e24ff).into());
            layout = prepare(&mut cache, &mut harness.incremental, &scene);
            let (work, pixels) = harness.compare_prepared(&scene, &layout, &input, true)?;
            if visible {
                assert_small(work, [320, 200]);
                assert_ne!(previous, pixels);
            } else {
                assert_eq!(work, WindowDamage::Unchanged);
                assert_eq!(previous, pixels);
            }
            assert_eq!(harness.sample.window_geometry_builds, 0);
            assert_eq!(harness.sample.texture_upload_bytes, uploaded);
            previous = pixels;
        }
        for (index, x, visible, builds) in [
            (0, 3.0, true, 0),
            (19, 307.0, false, 0),
            (19, 298.0, true, 1),
        ] {
            Rc::make_mut(&mut scene).children[0].children[0].children[index]
                .properties
                .insert("x", Length(x).into());
            layout = prepare(&mut cache, &mut harness.incremental, &scene);
            let (work, pixels) = harness.compare_prepared(&scene, &layout, &input, true)?;
            if visible {
                if builds == 0 {
                    assert_small(work, [320, 200]);
                    assert_eq!(harness.sample.texture_upload_bytes, 13 * 12 * 4);
                } else {
                    // Rebuilding also resolves paint changes since the old
                    // index was captured, which can produce disjoint regions.
                    assert!(
                        matches!(
                            work,
                            WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
                        ),
                        "{work:?}",
                    );
                }
                assert_ne!(previous, pixels);
            } else {
                assert_eq!(work, WindowDamage::Unchanged);
                assert_eq!(previous, pixels);
            }
            assert_eq!(harness.sample.window_geometry_builds, builds);
            previous = pixels;
        }
    }
    Ok(())
}

#[test]
fn background_updates_reuse_geometry_and_remain_dirty_across_a_rebuild() -> TestResult {
    use xrack_runtime::Color;

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 2.0,
        width: 640,
        height: 400,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0x18202bff).into());
    let mut badge = Node::new("Rectangle", None);
    for (name, value) in [("x", 8.0), ("y", 8.0), ("width", 56.0), ("height", 14.0)] {
        badge.properties.insert(name, Length(value).into());
    }
    let first = Color(0x57cf82a0);
    badge.properties.insert("background", first.into());
    badge.mark_paint_only_background();
    scene.children.push(badge);

    let mut card = Node::new("Rectangle", None);
    for (name, value) in [("x", 120.0), ("y", 65.0), ("width", 96.0), ("height", 40.0)] {
        card.properties.insert(name, Length(value).into());
    }
    card.properties
        .insert("background", Color(0xe8edf3ff).into());
    let mut label = Node::new("Text", None);
    label.properties.insert("text", "Static".to_owned().into());
    card.children.push(label);
    scene.children.push(card);
    for index in 1..8 {
        let mut badge = scene.children[0].clone();
        badge
            .properties
            .insert("x", Length(8.0 + 72.0 * f64::from(index % 4)).into());
        badge
            .properties
            .insert("y", Length(8.0 + 24.0 * f64::from(index / 4)).into());
        scene.children.push(badge);
    }

    let input = Interaction::default();
    let viewport = Size::new(320.0, 200.0);
    let layout = Rc::new(
        harness
            .incremental
            .layout_with_input(&scene, viewport, &input),
    );
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        WindowDamage::Full
    );
    scene.children[0]
        .properties
        .insert("background", Color(0xf2ab567a).into());
    assert_small(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        [640, 400],
    );
    assert_eq!(harness.sample.window_geometry_builds, 0);
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        WindowDamage::Unchanged
    );

    // Separate paint-only updates can fill the history without filling the
    // current frame's damage. Keep using the prepared geometry in that case.
    for index in 2..scene.children.len() {
        scene.children[index]
            .properties
            .insert("background", Color(0x5d94aba0).into());
        assert_small(
            harness.compare_prepared(&scene, &layout, &input, true)?.0,
            [640, 400],
        );
        assert_eq!(harness.sample.window_geometry_builds, 0);
    }

    // The rebuilt geometry has the same badge color as the original index.
    // The current backing still contains the second color and needs repainting.
    scene.children[0]
        .properties
        .insert("background", first.into());
    scene.children[1]
        .properties
        .insert("x", Length(128.0).into());
    let (work, _) = harness.compare(&scene, &input, true)?;
    assert!(matches!(
        work,
        WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
    ));
    assert_eq!(harness.sample.window_geometry_builds, 1);
    Ok(())
}

#[test]
fn caption_changes_reuse_fixed_geometry_through_aot_and_interpreter() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("FixedCaptionDemo")?;
    let mut aot = FixedCaptionDemo::new();
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let viewport = Size::new(320.0, 200.0);
    let input = Interaction::default();

    for interpreted in [false, true] {
        let mut harness = Harness {
            incremental: Renderer::with_device(gpu.clone())?,
            reference: Renderer::with_device(gpu.clone())?,
            scale: 2.0,
            width: 640,
            height: 400,
            format: wgpu::TextureFormat::Bgra8Unorm,
            sample: Default::default(),
        };
        harness.incremental.set_window_damage_forced(true);
        let mut frame = FrameCache::default();
        let scene = if interpreted {
            dynamic.render_shared()
        } else {
            aot.render_shared()
        };
        let (before, layout) = frame
            .prepare(scene, viewport, &input, |scene| {
                if interpreted {
                    harness
                        .incremental
                        .prepare_scene(&dynamic, scene, viewport, &input)
                } else {
                    harness
                        .incremental
                        .prepare_scene(&aot, scene, viewport, &input)
                }
            })
            .into_parts();
        let (_, first) = harness.compare_prepared(&before, &layout, &input, true)?;

        let message = "Queue 41, pending";
        let scene = if interpreted {
            dynamic.set("caption", message.to_owned().into())?;
            dynamic.render_shared()
        } else {
            aot.set_caption(message.into());
            aot.render_shared()
        };
        assert!(!before.children[0].same_frame_inputs(&scene.children[0]));
        let (changed, reused) = frame
            .prepare(scene, viewport, &input, |_| {
                panic!("text in a fixed child box should keep the layout")
            })
            .into_parts();
        assert!(Rc::ptr_eq(&layout, &reused));
        assert_eq!(changed.children[0].text("text"), Some(message));
        let (work, updated) = harness.compare_prepared(&changed, &reused, &input, true)?;
        assert_small(work, [640, 400]);
        assert_ne!(first, updated);

        let scene = if interpreted {
            dynamic.set("caption-width", Length(68.0).into())?;
            dynamic.render_shared()
        } else {
            aot.set_caption_width(Length(68.0));
            aot.render_shared()
        };
        let (_, resized) = frame
            .prepare(scene, viewport, &input, |scene| {
                if interpreted {
                    harness
                        .incremental
                        .prepare_scene(&dynamic, scene, viewport, &input)
                } else {
                    harness
                        .incremental
                        .prepare_scene(&aot, scene, viewport, &input)
                }
            })
            .into_parts();
        assert_eq!(resized.children[0].bounds.width, 68.0);
    }
    Ok(())
}

#[test]
fn dirty_regions_match_full_frames_through_aot_and_interpreter() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("DamageDemo")?;
    let mut aot = DamageDemo::new();
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    for (scale, format) in [
        (1.0, wgpu::TextureFormat::Rgba8Unorm),
        (1.5, wgpu::TextureFormat::Rgba8Unorm),
        (2.0, wgpu::TextureFormat::Bgra8Unorm),
    ] {
        let width = (320.0 * scale) as u32;
        let height = (200.0 * scale) as u32;
        let mut harness = Harness {
            incremental: Renderer::with_device(device.clone())?,
            reference: Renderer::with_device(device.clone())?,
            scale,
            width,
            height,
            format,
            sample: Default::default(),
        };
        harness.incremental.set_window_damage_forced(true);
        for use_interpreter in [false, true] {
            aot.set_tile_x(Length(34.0));
            aot.set_show_tile(true);
            aot.set_show_custom(false);
            dynamic.set("tile-x", Length(34.0).into())?;
            dynamic.set("show-tile", true.into())?;
            dynamic.set("show-custom", false.into())?;
            let mut input = Interaction::default();
            let select = |aot: &mut DamageDemo| {
                if use_interpreter {
                    dynamic.render_shared()
                } else {
                    aot.render_shared()
                }
            };
            let scene = select(&mut aot);
            assert_eq!(harness.compare(&scene, &input, true)?.0, WindowDamage::Full);
            let full_draws = harness.sample.draw_primitives;
            let (work, original) = harness.compare(&scene, &input, false)?;
            assert_eq!(work, WindowDamage::Unchanged);
            assert_eq!(harness.sample.draw_primitives, 0);
            let layout =
                harness
                    .incremental
                    .layout_with_input(&scene, Size::new(320.0, 200.0), &input);
            input.pointer_move(&scene, &layout, Point { x: 28.0, y: 24.0 });
            let (hover_work, hover_pixels) = harness.compare(&scene, &input, true)?;
            assert_small(hover_work, [width, height]);
            assert_eq!(harness.sample.window_image_transfers, 1);
            assert_eq!(harness.sample.gpu_submissions, 1);

            assert!(harness.sample.draw_primitives < full_draws);
            if scale == 1.0 && !use_interpreter {
                println!(
                    "hover: {hover_work:?} of {width}x{height}, primitive dispatches {} -> {}",
                    full_draws, harness.sample.draw_primitives,
                );
            }
            assert_ne!(hover_pixels, original);
            input.pointer_move(&scene, &layout, Point { x: 294.0, y: 116.0 });
            assert_small(harness.compare(&scene, &input, false)?.0, [width, height]);

            aot.set_tile_x(Length(68.0));
            dynamic.set("tile-x", Length(68.0).into())?;
            let (work, moved) = harness.compare(&select(&mut aot), &input, false)?;
            assert_small(work, [width, height]);
            assert_ne!(moved, original);

            aot.set_show_tile(false);
            dynamic.set("show-tile", false.into())?;
            let scene = select(&mut aot);
            let (work, removed) = harness.compare(&scene, &input, true)?;
            assert_small(work, [width, height]);
            assert_ne!(removed, moved);

            let layout =
                harness
                    .incremental
                    .layout_with_input(&scene, Size::new(320.0, 200.0), &input);
            input.pointer_move(&scene, &layout, Point { x: 176.0, y: 40.0 });
            input.pointer_press_in_scene(&scene, &layout);
            let (work, focused) = harness.compare(&scene, &input, false)?;
            assert_small(work, [width, height]);
            assert_ne!(focused, removed);
            let layout = Rc::new(layout);
            input.sync_editor(&scene);
            let (_, before_caret) = harness.compare_prepared(&scene, &layout, &input, true)?;
            assert!(harness.incremental.text.move_editor_caret(
                &mut input,
                &scene,
                &layout,
                TextAreaMotion::Left,
                false,
            ));
            let (work, caret) = harness.compare_prepared(&scene, &layout, &input, false)?;
            assert_small(work, [width, height]);
            assert_ne!(caret, before_caret);
            assert_eq!(harness.sample.window_geometry_builds, 0);

            aot.set_show_custom(true);
            dynamic.set("show-custom", true.into())?;
            assert_eq!(
                harness.compare(&select(&mut aot), &input, true)?.0,
                WindowDamage::Full
            );
            harness.width += 2;
            assert_eq!(
                harness.compare(&scene, &input, false)?.0,
                WindowDamage::Full
            );
            harness.width = width;
            assert_eq!(harness.sample.window_image_transfers, 0);
        }
    }
    Ok(())
}

#[test]
fn window_damage_keeps_direct_frames_off_the_backing() -> TestResult {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    let mut scene = DamageDemo::new().render();
    let mut input = Interaction::default();
    // Automatic mode starts on the direct path, even if the first frame is expensive.
    for _ in 0..2 {
        assert_eq!(
            harness.compare(&scene, &input, false)?.0,
            WindowDamage::Full
        );
        assert_eq!(harness.sample.window_image_transfers, 0);
    }

    harness.incremental.set_window_damage_forced(true);
    assert_eq!(
        harness.compare(&scene, &input, false)?.0,
        WindowDamage::Full
    );
    assert_eq!(harness.sample.window_image_transfers, 1);
    assert_eq!(
        harness.compare(&scene, &input, false)?.0,
        WindowDamage::Unchanged
    );

    // Full-damage frames discard the pixel baseline, even when re-use is forced.
    let mut previous = Vec::new();
    for color in [0x667799ff, 0x334455ff].into_iter().cycle().take(12) {
        scene
            .properties
            .insert("background", xrack_runtime::Color(color).into());
        let (work, pixels) = harness.compare(&scene, &input, false)?;
        assert_eq!(work, WindowDamage::Full);
        assert_ne!(pixels, previous);
        assert_eq!(harness.sample.window_image_transfers, 0);
        previous = pixels;
    }

    let layout = harness
        .incremental
        .layout_with_input(&scene, Size::new(320.0, 200.0), &input);
    input.pointer_move(&scene, &layout, Point { x: 28.0, y: 24.0 });
    // The first local update reseeds after full damage. Its entire image must
    // match the latest direct frame and may only be reused on later frames.
    assert_eq!(
        harness.compare(&scene, &input, false)?.0,
        WindowDamage::Full
    );
    assert_eq!(harness.sample.window_image_transfers, 1);
    input.pointer_move(&scene, &layout, Point { x: 290.0, y: 110.0 });
    assert_small(harness.compare(&scene, &input, false)?.0, [320, 200]);
    assert_eq!(harness.sample.window_image_transfers, 1);
    assert_eq!(harness.sample.gpu_submissions, 1);

    // Rebind the transfer source on resize and choose the matching pipeline
    // on a format change. The reference reads the entire new image each time.
    for (width, format) in [
        (336, wgpu::TextureFormat::Bgra8Unorm),
        (336, wgpu::TextureFormat::Rgba8Unorm),
        (320, wgpu::TextureFormat::Bgra8Unorm),
    ] {
        harness.width = width;
        harness.format = format;
        scene
            .properties
            .insert("width", Length(f64::from(width)).into());
        assert_eq!(
            harness.compare(&scene, &input, false)?.0,
            WindowDamage::Full
        );
        assert_eq!(harness.sample.window_image_transfers, 0);
        assert_eq!(
            harness.compare(&scene, &input, false)?.0,
            WindowDamage::Full
        );
        assert_eq!(harness.sample.window_image_transfers, 1);
        assert_eq!(
            harness.compare(&scene, &input, false)?.0,
            WindowDamage::Unchanged
        );
        assert_eq!(harness.sample.window_image_transfers, 1);
    }
    Ok(())
}

#[test]
fn an_idle_scroll_view_repaints_after_programmatic_scroll_and_a_late_child_edit() -> TestResult {
    use std::cell::Cell;
    use xrack_runtime::{Color, Orientation, ScrollBarPolicy, ViewportHandle};

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let offset = Rc::new(Cell::new(0.0));
    let requested = offset.clone();
    let viewport = ViewportHandle::default();
    viewport.bind_offset(
        Orientation::Vertical,
        move || Length(-requested.get()),
        |_| {},
    );
    let mut view = Node::new("ScrollView", None);
    view.set_viewport_handle(&viewport);
    view.properties.insert("width", Length(96.0).into());
    view.properties.insert("height", Length(64.0).into());
    for name in ["horizontal-scroll-bar-policy", "vertical-scroll-bar-policy"] {
        view.properties
            .insert(name, ScrollBarPolicy::AlwaysOff.into());
    }
    for index in 0..128_u32 {
        let mut row = Node::new("Rectangle", None);
        row.properties
            .insert("y", Length(f64::from(index) * 16.0).into());
        row.properties.insert("width", Length(96.0).into());
        row.properties.insert("height", Length(16.0).into());
        row.properties
            .insert("background", Color(0x214078ff + (index << 16)).into());
        row.mark_paint_only_background();
        view.children.push(row);
    }
    let mut scene = Node::new("Window", None);
    scene.children.push(view);
    let mut badge = Node::new("Rectangle", None);
    for (name, length) in [
        ("x", 180.0),
        ("y", 100.0),
        ("width", 30.0),
        ("height", 18.0),
    ] {
        badge.properties.insert(name, Length(length).into());
    }
    badge
        .properties
        .insert("background", Color(0x8892d6ff).into());
    scene.children.push(badge);
    let input = Interaction::default();
    let (work, first) = harness.compare(&scene, &input, true)?;
    assert_eq!(work, WindowDamage::Full);

    scene.children[1]
        .properties
        .insert("x", Length(190.0).into());
    let (work, moved) = harness.compare(&scene, &input, false)?;
    assert!(
        matches!(work, WindowDamage::Partial { x, .. } if x >= 96),
        "{work:?}"
    );
    assert_ne!(first, moved);

    offset.set(1984.0);
    let layout = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(320.0, 200.0),
        &input,
    ));
    assert_eq!(layout.children[0].scroll.unwrap().offset, 1984.0);
    let (work, scrolled) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_small(work, [320, 200]);
    assert_ne!(moved, scrolled);

    scene.children[0].children[127]
        .properties
        .insert("background", Color(0x4332f8ff).into());
    let (work, edited) = harness.compare_prepared(&scene, &layout, &input, true)?;
    assert_small(work, [320, 200]);
    assert_ne!(scrolled, edited);
    assert_eq!(
        harness.compare_prepared(&scene, &layout, &input, true)?.0,
        WindowDamage::Unchanged,
    );
    Ok(())
}

#[test]
fn prepared_geometry_reuse_keeps_disjoint_damage_out_of_idle_viewports() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let interpreted = xrack_interpreter::load_mlir(&compiled.mlir)?.create("MixedDamageDemo")?;
    let aot = MixedDamageDemo::new();
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0, 1.5, 2.0] {
        for scene in [aot.render_shared(), interpreted.render_shared()] {
            let mut harness = Harness {
                incremental: Renderer::with_device(device.clone())?,
                reference: Renderer::with_device(device.clone())?,
                scale,
                width: (400.0 * scale) as u32,
                height: (240.0 * scale) as u32,
                format: wgpu::TextureFormat::Bgra8Unorm,
                sample: Default::default(),
            };
            harness.incremental.set_window_damage_forced(true);
            let mut input = Interaction::default();
            let viewport = Size::new(400.0, 240.0);
            let layout = Rc::new(
                harness
                    .incremental
                    .layout_with_input(&scene, viewport, &input),
            );
            assert_eq!(
                harness.compare_prepared(&scene, &layout, &input, false)?.0,
                WindowDamage::Full
            );
            assert_eq!(harness.sample.window_geometry_builds, 1);
            assert_eq!(harness.sample.window_image_transfers, 1);

            let left = Point { x: 40.0, y: 56.0 };
            let right = Point { x: 330.0, y: 56.0 };
            input.pointer_move(&scene, &layout, left);
            assert_small(
                harness.compare_prepared(&scene, &layout, &input, true)?.0,
                [harness.width, harness.height],
            );
            assert_eq!(harness.sample.window_geometry_builds, 0);
            input.pointer_move(&scene, &layout, right);
            let (work, _) = harness.compare_prepared(&scene, &layout, &input, false)?;
            let WindowDamage::PartialRegions(regions) = work else {
                panic!("expected two disjoint hover regions, got {work:?}");
            };
            assert_eq!(regions.rectangles().len(), 2);
            assert!(
                regions.rectangles()[0].x + regions.rectangles()[0].width < (132.0 * scale) as u32
            );
            assert!(regions.rectangles()[1].x >= (268.0 * scale) as u32);
            assert_eq!(harness.sample.window_geometry_builds, 0);
            assert_eq!(harness.sample.window_image_transfers, 1);
            assert_eq!(harness.sample.gpu_submissions, 1);

            // A button overlapping the viewport requires its full replay,
            // while the other viewports and unrelated paint groups stay cached.
            input.pointer_move(&scene, &layout, Point { x: 114.0, y: 115.0 });
            let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
            assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
            assert_eq!(harness.sample.window_image_transfers, 1);
            assert_eq!(harness.sample.window_geometry_builds, 0);

            input.pointer_move(&scene, &layout, Point { x: 160.0, y: 40.0 });
            assert!(input.scroll_y(&layout, 72.0) || input.scroll_y(&layout, -72.0));
            let scrolled = Rc::new(
                harness
                    .incremental
                    .layout_with_input(&scene, viewport, &input),
            );
            let (work, _) = harness.compare_prepared(&scene, &scrolled, &input, false)?;
            assert!(
                matches!(
                    work,
                    WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
                ),
                "{work:?}"
            );
            assert_eq!(harness.sample.window_image_transfers, 1);

            input.pointer_move(&scene, &scrolled, left);
            let (work, _) = harness.compare_prepared(&scene, &scrolled, &input, true)?;
            assert!(
                matches!(
                    work,
                    WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
                ),
                "{work:?}"
            );
            assert_eq!(harness.sample.window_image_transfers, 1);
            input.pointer_move(&scene, &scrolled, right);
            assert!(matches!(
                harness
                    .compare_prepared(&scene, &scrolled, &input, false)?
                    .0,
                WindowDamage::PartialRegions(_)
            ));
            assert_eq!(harness.sample.window_geometry_builds, 0);

            let relaid = Rc::new(
                harness
                    .incremental
                    .layout_with_input(&scene, viewport, &input),
            );
            assert_eq!(
                harness.compare_prepared(&scene, &relaid, &input, false)?.0,
                WindowDamage::Unchanged,
            );

            let pane = &scene.children[0];
            let split = pane
                .children
                .iter()
                .position(|node| node.kind == ItemKind::SplitView)
                .unwrap();
            let handle = pane.children[split]
                .children
                .iter()
                .position(|node| node.kind == ItemKind::SplitHandle)
                .unwrap();
            let bounds = relaid.at_path(&[0, split, handle]).unwrap().bounds;
            input.pointer_move(
                &scene,
                &relaid,
                Point {
                    x: bounds.x + bounds.width * 0.5,
                    y: bounds.y + bounds.height * 0.5,
                },
            );
            let (work, _) = harness.compare_prepared(&scene, &relaid, &input, true)?;
            assert!(matches!(work, WindowDamage::PartialRegions(_)), "{work:?}");
            assert_eq!(harness.sample.window_geometry_builds, 0);

            let drop_index = pane
                .children
                .iter()
                .position(|node| node.kind == ItemKind::DropArea)
                .unwrap();
            let drop_path = [0, drop_index];
            let drop_node = scene.at_path(&drop_path).unwrap();
            input.file_drag_event(
                &scene,
                &relaid,
                xrack_layout::FileDragInput::Moved {
                    sequence: 1,
                    point: Point { x: 36.0, y: 20.0 },
                    paths: vec!["/workspace/mock.txt".to_owned()].into(),
                },
            );
            assert!(input.is_drop_target(drop_node, &drop_path));
            let (work, dragged) = harness.compare_prepared(&scene, &relaid, &input, false)?;
            assert_small(work, [harness.width, harness.height]);
            input.file_drag_event(
                &scene,
                &relaid,
                xrack_layout::FileDragInput::Left { sequence: 1 },
            );
            let (work, idle) = harness.compare_prepared(&scene, &relaid, &input, true)?;
            assert_small(work, [harness.width, harness.height]);
            assert_ne!(idle, dragged);

            // Changing the background itself affects the entire Pane, so
            // its new paint must not be limited to the last hover region.
            let mut recolored = scene.as_ref().clone();
            recolored.children[0]
                .properties
                .insert("background", xrack_runtime::Color(0x624a34ff).into());
            let (work, recolored) = harness.compare_prepared(&recolored, &relaid, &input, false)?;
            assert_eq!(work, WindowDamage::Full);
            assert_ne!(recolored, idle);

            // A translucent group across both buttons joins the regions
            // and is replayed once even when both hover states change.
            let mut overlap_scene = scene.as_ref().clone();
            overlap_scene.children[0].children.truncate(2);
            let mut ribbon = Node::new("Rectangle", None);
            for (name, value) in [("x", 8.0), ("y", 41.0), ("width", 384.0), ("height", 38.0)] {
                ribbon.properties.insert(name, Length(value).into());
            }
            ribbon
                .properties
                .insert("background", xrack_runtime::Color(0x52a0e288).into());
            overlap_scene.children[0].children.insert(0, ribbon);
            harness.incremental.set_window_damage_forced(false);
            harness.incremental.set_window_damage_forced(true);
            let mut input = Interaction::default();
            let layout = Rc::new(harness.incremental.layout_with_input(
                &overlap_scene,
                viewport,
                &input,
            ));
            input.pointer_move(&overlap_scene, &layout, left);
            assert_eq!(
                harness
                    .compare_prepared(&overlap_scene, &layout, &input, false)?
                    .0,
                WindowDamage::Full
            );
            input.pointer_move(&overlap_scene, &layout, right);
            let work = harness
                .compare_prepared(&overlap_scene, &layout, &input, false)?
                .0;
            assert!(
                matches!(work, WindowDamage::Partial { width, .. } if width >= (384.0 * scale) as u32),
                "{work:?}"
            );

            // A large rounded Pane below the scroll region touches its clip
            // exactly. It must not pull the lower half of the window into a
            // scroll repaint.
            let mut touching = scene.as_ref().clone();
            let children = &mut touching.children[0].children;
            children.retain(|node| node.kind == ItemKind::ScrollView);
            let mut adjacent = Node::new("Pane", None);
            for (name, value) in [
                ("x", 0.0),
                ("y", 128.0),
                ("width", 400.0),
                ("height", 112.0),
                ("border-radius", 4.0),
                ("border-width", 1.0),
            ] {
                adjacent.properties.insert(name, Length(value).into());
            }
            adjacent
                .properties
                .insert("background", xrack_runtime::Color(0xa34168ff).into());
            children.push(adjacent);
            harness.incremental.set_window_damage_forced(false);
            harness.incremental.set_window_damage_forced(true);
            let mut input = Interaction::default();
            let layout = Rc::new(
                harness
                    .incremental
                    .layout_with_input(&touching, viewport, &input),
            );
            assert_eq!(
                harness
                    .compare_prepared(&touching, &layout, &input, false)?
                    .0,
                WindowDamage::Full,
            );
            input.pointer_move(&touching, &layout, Point { x: 160.0, y: 48.0 });
            assert!(input.scroll_y(&layout, 48.0));
            let layout = Rc::new(
                harness
                    .incremental
                    .layout_with_input(&touching, viewport, &input),
            );
            let (work, _) = harness.compare_prepared(&touching, &layout, &input, true)?;
            assert!(
                matches!(work, WindowDamage::Partial { y, height, .. } if y + height == (128.0 * scale) as u32),
                "{work:?}",
            );
            assert_eq!(harness.sample.window_image_transfers, 1);
        }
    }
    Ok(())
}

#[test]
fn fractional_canvas_replays_its_blends_together_during_window_damage() -> TestResult {
    let mut aot = CanvasFractionalDamageDemo::new();
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let input = Interaction::default();
    let point = (320 * 13 + 14) * 4;
    let (_, before) = harness.compare(&aot.render(), &input, true)?;
    aot.set_ink(xrack_runtime::Color(0x00ff0080));
    let (work, after) = harness.compare(&aot.render(), &input, true)?;
    assert_small(work, [320, 200]);
    assert_eq!(&before[point..point + 4], &[239, 159, 175, 255]);
    assert_eq!(&after[point..point + 4], &[239, 175, 159, 255]);
    Ok(())
}

#[test]
fn canvas_replays_inherited_corner_during_window_damage() -> TestResult {
    let mut aot = CanvasInheritedDamageDemo::new();
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.0,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Bgra8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let input = Interaction::default();
    harness.compare(&aot.render(), &input, true)?;
    aot.set_ink(xrack_runtime::Color(0x00ff0080));
    let (work, _) = harness.compare(&aot.render(), &input, true)?;
    assert_small(work, [320, 200]);
    Ok(())
}

#[test]
fn canvas_damage_includes_path_ink_outside_its_transformed_frame() -> TestResult {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Color;

    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("CanvasDamageDemo")?;
    let mut aot = CanvasDamageDemo::new();
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let point = (320 * 8 + 15) * 4;
    for interpreter in [false, true] {
        let mut harness = Harness {
            incremental: Renderer::with_device(gpu.clone())?,
            reference: Renderer::with_device(gpu.clone())?,
            scale: 1.0,
            width: 320,
            height: 200,
            format: wgpu::TextureFormat::Bgra8Unorm,
            sample: Default::default(),
        };
        harness.incremental.set_window_damage_forced(true);
        let mut draw = |ink| -> TestResult<Rc<Node>> {
            if interpreter {
                dynamic.invoke("draw-sample", &[HostValue::Color(ink)])?;
                Ok(dynamic.render_shared())
            } else {
                aot.invoke_draw_sample(ink);
                Ok(aot.render_shared())
            }
        };

        let (_, before) = harness.compare(draw(Color(0xff0000ff))?.as_ref(), &input, true)?;
        assert_eq!(&before[point..point + 4], &[255, 0, 0, 255]);
        let (work, after) = harness.compare(draw(Color(0x00ff00ff))?.as_ref(), &input, true)?;
        assert_small(work, [320, 200]);
        assert_eq!(&after[point..point + 4], &[0, 255, 0, 255]);
    }
    Ok(())
}

#[test]
fn custom_items_replay_local_damage_and_expire_with_the_registration() -> TestResult {
    use xrack_runtime::{
        Color, CustomItem, CustomItemRect, GeometryHandle, PaintNode, PaintNodeContext,
        register_custom_item,
    };
    struct Badge(Color);
    impl CustomItem for Badge {
        fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
            node.clear();
            // Deliberately extend beyond every edge. Parent and item clips must still win.
            node.fill(
                CustomItemRect::new(-8., -8., ctx.bounds.width + 16., ctx.bounds.height + 16.),
                if ctx.data == "hot" {
                    Color(0xff4455ff)
                } else {
                    self.0
                },
            );
        }
    }
    let registration = register_custom_item("damage-badge", Badge(Color(0x44dd77ff)))?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        scale: 1.,
        width: 320,
        height: 200,
        format: wgpu::TextureFormat::Rgba8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0x112233ff).into());
    let handles = [GeometryHandle::default(), GeometryHandle::default()];
    for (x, handle) in [20., 200.].into_iter().zip(&handles) {
        let mut badge = Node::new(ItemKind::CustomItem, None);
        badge.set_geometry_handle(handle);
        badge
            .properties
            .insert("implementation", "damage-badge".to_owned().into());
        for (key, n) in [("x", x), ("y", 20.), ("width", 40.), ("height", 32.)] {
            badge.properties.insert(key, Length(n).into());
        }
        scene.children.push(badge);
    }
    let input = Interaction::default();
    let prepared = Rc::new(harness.incremental.layout_with_input(
        &scene,
        Size::new(320., 200.),
        &input,
    ));
    let (_, initial) = harness.compare_prepared(&scene, &prepared, &input, true)?;
    let pixel = |image: &[u8], x: usize| image[(30 * 320 + x) * 4..(30 * 320 + x) * 4 + 4].to_vec();
    assert_eq!(pixel(&initial, 19), [0x11, 0x22, 0x33, 255]);
    assert_eq!(pixel(&initial, 20), [0x44, 0xdd, 0x77, 255]);
    let (work, _) = harness.compare_prepared(&scene, &prepared, &input, true)?;
    assert_eq!(work, WindowDamage::Unchanged);
    let before = harness.incremental.paint_node_stats();
    scene.children[0]
        .properties
        .insert("data", "hot".to_owned().into());
    let (work, hot) = harness.compare_prepared(&scene, &prepared, &input, true)?;
    assert_small(work, [320, 200]);
    assert_eq!(harness.sample.window_geometry_builds, 0);
    assert_eq!(pixel(&hot, 20), [255, 0x44, 0x55, 255]);
    let after = harness.incremental.paint_node_stats();
    assert_eq!(after.updates - before.updates, 1);
    assert_eq!(after.reuses, before.reuses, "the distant badge was culled");
    scene.children[0].properties.insert("x", Length(28.).into());
    let (work, moved) = harness.compare(&scene, &input, true)?;
    assert_small(work, [320, 200]);
    assert_eq!(pixel(&moved, 20), [0x11, 0x22, 0x33, 255]);
    assert_eq!(pixel(&moved, 28), [255, 0x44, 0x55, 255]);
    assert_eq!(
        harness.incremental.paint_node_stats().updates,
        after.updates
    );
    drop(registration);
    let _next = register_custom_item("damage-badge", Badge(Color(0x3366eeff)))?;
    let (_, replaced) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&replaced, 200), [0x33, 0x66, 0xee, 255]);
    Ok(())
}
