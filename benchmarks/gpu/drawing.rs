//! Opt-in GPU, rich text and table workloads.
#![cfg(test)]
use navigation_ui::StackDemo;
use paint_fixtures::{long_styled_text_markdown, long_styled_text_scene};
use xrack_layout::{Interaction, Point, Size};
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::{Component, ItemKind};

#[test]
#[ignore = "manual GPU measurement for animated vector paths"]
fn benchmark_vector_geometry() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_runtime::{Brush, Color, GradientStop, Length, Node, Value};

    let gradient = std::env::var_os("XRACK_VECTOR_BENCH_GRADIENT").is_some();
    let dynamic = std::env::var_os("XRACK_VECTOR_BENCH_DYNAMIC").is_some();
    let cold = std::env::var_os("XRACK_VECTOR_BENCH_COLD").is_some();
    let single_contour = std::env::var_os("XRACK_VECTOR_BENCH_SINGLE_CONTOUR").is_some();
    let viewport = Size::new(640.0, 480.0);
    let mut scene = Node::new("Window", None);
    for row in 0..12 {
        for column in 0..16 {
            let mut icon = Node::new("Path", None);
            for (name, length) in [
                ("x", f64::from(column * 40 + 2)),
                ("y", f64::from(row * 40 + 2)),
                ("width", 36.0),
                ("height", 36.0),
            ] {
                icon.properties.insert(name, Length(length).into());
            }
            icon.properties.insert("viewbox-width", 24.0_f64.into());
            icon.properties.insert("viewbox-height", 24.0_f64.into());
            icon.properties.insert("stroke-width", Length(1.0).into());
            icon.properties.insert("stroke", Color(0x121728ff).into());
            scene.children.push(icon);
        }
    }
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Vector geometry benchmark"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if cold {
            wgpu::TextureFormat::Bgra8Unorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let shape_counts: &[usize] = if dynamic { &[48] } else { &[1, 12, 48, 96] };
    // Explicit subpath starts keep the shape compatible with Qt Quick and Slint.
    let commands_for = |control| {
        let copies = if single_contour { 1 } else { 8 };
        format!("M12 4 C{control} 1 23 7 20 12 C23 17 17 23 12 20 C7 23 1 17 4 12 C1 7 7 1 12 4 Z ")
            .repeat(copies)
    };
    for &shapes in shape_counts {
        let commands: Vec<_> = (0..shapes)
            .map(|index| commands_for(17.0 + index as f32 / 4.0))
            .collect();
        for (index, icon) in scene.children.iter_mut().enumerate() {
            icon.properties
                .insert("commands", commands[index % shapes].clone().into());
        }
        for (mode, retained, masks) in [
            ("direct", false, false),
            ("paths", true, false),
            ("masks", true, true),
        ] {
            if cold && !masks {
                continue;
            }
            renderer.set_vector_path_cache_enabled(retained);
            renderer.set_vector_mask_cache_enabled(masks);
            let before = renderer.vector_mask_stats();
            let mut submit = Vec::with_capacity(60);
            let mut total = Vec::with_capacity(60);
            let warmup = if !dynamic && shapes > 12 { 100 } else { 10 };
            let sequence: Vec<Vec<_>> = if dynamic {
                (0..warmup + 60)
                    .map(|frame| {
                        (0..shapes)
                            .map(|shape| {
                                commands_for(15.0 + shape as f32 / 8.0 + frame as f32 / 64.0)
                            })
                            .collect()
                    })
                    .collect()
            } else {
                Vec::new()
            };
            for index in 0..warmup + 60 {
                let rgb = if index % 2 == 0 {
                    0x526ff4ff
                } else {
                    0xf9775cff
                };
                let fill: Value = if gradient {
                    Brush::Linear {
                        angle_degrees: 90.0,
                        stops: [
                            GradientStop {
                                color: Color(rgb),
                                offset: 0.0,
                            },
                            GradientStop {
                                color: Color(0x663aacff),
                                offset: 0.45,
                            },
                            GradientStop {
                                color: Color(0xf5e7afff),
                                offset: 1.0,
                            },
                        ]
                        .into(),
                    }
                    .into()
                } else {
                    Color(rgb).into()
                };
                for (position, icon) in scene.children.iter_mut().enumerate() {
                    icon.properties.insert("fill", fill.clone());
                    if dynamic {
                        icon.properties.insert(
                            "commands",
                            sequence[index][position % shapes].clone().into(),
                        );
                    }
                }
                let start = Instant::now();
                renderer.draw_with_layout(&scene, &layout, &texture, 2.0, &input)?;
                let submitted = start.elapsed();
                renderer.device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(10)),
                })?;
                if cold {
                    println!(
                        "vector first frame shapes={shapes} gradient={gradient} dynamic={dynamic} submit={:.3}ms complete={:.3}ms",
                        submitted.as_secs_f64() * 1000.0,
                        start.elapsed().as_secs_f64() * 1000.0,
                    );
                    return Ok(());
                }
                if index >= warmup {
                    submit.push(submitted);
                    total.push(start.elapsed());
                }
            }
            for (label, samples) in [("submit", &mut submit), ("GPU completion", &mut total)] {
                samples.sort_unstable();
                println!(
                    "vector geometry shapes={shapes} gradient={gradient} mode={mode} {label}: p50={:.2}ms p95={:.2}ms",
                    samples[29].as_secs_f64() * 1000.0,
                    samples[56].as_secs_f64() * 1000.0,
                );
            }
            let after = renderer.vector_mask_stats();
            if masks && !dynamic && !single_contour {
                assert_eq!(after.rasterized - before.rasterized, shapes as u64 * 2);
                assert!(after.reused - before.reused > 10_000);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU measurement of rectangle motion and opacity"]
fn benchmark_rectangle_animation() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_runtime::{Color, Length, Node};

    let viewport = Size::new(640.0, 480.0);
    let rounded = std::env::var_os("XRACK_RECTANGLE_BENCH_ROUNDED").is_some();
    let subpixel = std::env::var_os("XRACK_RECTANGLE_BENCH_SUBPIXEL").is_some();
    let mixed = std::env::var_os("XRACK_RECTANGLE_BENCH_MIXED").is_some();
    let overlap = std::env::var("XRACK_RECTANGLE_BENCH_OVERLAP").ok();
    let column_spacing = match overlap.as_deref() {
        Some("tight") => 9,
        Some(_) => 14,
        None => 21,
    };
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Rectangle animation benchmark"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xffff_ffff).into());
    for index in 0..600 {
        let mut tile = Node::new("Rectangle", None);
        let (width, height, radius) = if mixed {
            (
                12.0 + (index % 3) as f64,
                14.0 + (index / 3 % 2) as f64,
                1.5 + (index % 2) as f64,
            )
        } else {
            (16.0, 14.0, 2.0)
        };
        tile.properties.insert("width", Length(width).into());
        tile.properties.insert("height", Length(height).into());
        if rounded {
            tile.properties
                .insert("border-radius", Length(radius).into());
        }
        tile.properties.insert(
            "background",
            Color([0x2868_d4ff, 0xb83c_5aff, 0x25a7_6aff, 0xdd9b_28ff][index % 4]).into(),
        );
        scene.children.push(tile);
    }
    let update = |scene: &mut Node, phase, fading| {
        for (n, tile) in scene.children.iter_mut().enumerate() {
            let shift = if subpixel {
                ((phase * 137 + n * 27) % 1000) as f64 * 0.001
            } else {
                0.0
            };
            let x = ((n % 30) * column_spacing + 3 + (phase + n) % 5) as f64 + shift;
            let y = ((n / 30) * 22 + 3 + (phase / 3 + n * 3) % 5) as f64 + shift;
            tile.properties.insert("x", Length(x).into());
            tile.properties.insert("y", Length(y).into());
            let alpha = if fading {
                0.50 + ((phase + n) % 8) as f64 * 0.05
            } else {
                1.0
            };
            tile.properties.insert("opacity", alpha.into());
        }
    };
    update(&mut scene, 0, false);
    let proof = renderer.snapshot(&scene, 1280, 960, 2.0, &input)?;
    assert_eq!(proof.pixel(12, 12), Some([0x28, 0x68, 0xd4, 255]));
    update(&mut scene, 1, true);
    let proof = renderer.snapshot(&scene, 1280, 960, 2.0, &input)?;
    let blended = proof.pixel(12, 12).ok_or("missing animated tile")?;
    assert!(blended[0] > 0x28 && blended[0] < 0xff);
    for fading in [false, true] {
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        for phase in 0..70 {
            let start = Instant::now();
            update(&mut scene, phase, fading);
            let layout = renderer.layout_with_input(&scene, viewport, &input);
            let prepared = start.elapsed();
            renderer.draw_with_layout(&scene, &layout, &texture, 2.0, &input)?;
            let submitted = start.elapsed();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
            if phase >= 10 {
                for (series, elapsed) in
                    samples
                        .iter_mut()
                        .zip([prepared, submitted - prepared, start.elapsed()])
                {
                    series.push(elapsed);
                }
            }
        }
        for (stage, samples) in ["prepare", "submit", "total"].into_iter().zip(&mut samples) {
            samples.sort_unstable();
            println!(
                "rectangle animation fading={fading} {stage}: p50={:.3}ms p95={:.3}ms",
                samples[29].as_secs_f64() * 1000.0,
                samples[56].as_secs_f64() * 1000.0,
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU measurement; XRACK_IMAGE_BENCH_ASSETS contains numbered 16×16 PNGs"]
fn benchmark_moving_image_grid() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        path::PathBuf,
        rc::Rc,
        time::{Duration, Instant},
    };
    use xrack_runtime::{
        Color, Component, Image, ImageFormat, Length, LoadedImage, Node, Orientation,
    };

    struct GridScene(Rc<Node>);
    impl Component for GridScene {
        fn render(&self) -> Node {
            self.0.as_ref().clone()
        }

        fn render_shared(&self) -> Rc<Node> {
            self.0.clone()
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let assets = PathBuf::from(
        std::env::var_os("XRACK_IMAGE_BENCH_ASSETS").ok_or("set XRACK_IMAGE_BENCH_ASSETS")?,
    );
    let frame_period = std::env::var("XRACK_IMAGE_BENCH_PERIOD_US")
        .ok()
        .map(|value| value.parse::<u64>())
        .transpose()?
        .map_or(Duration::ZERO, Duration::from_micros);
    let asynchronous = std::env::var_os("XRACK_IMAGE_BENCH_ASYNC").is_some();
    const TILES: usize = 600;
    const FRAMES: usize = 70;
    let scaled = std::env::var_os("XRACK_IMAGE_BENCH_SCALED").is_some();
    let scrolling = std::env::var_os("XRACK_IMAGE_BENCH_SCROLL").is_some();
    let fading = std::env::var_os("XRACK_IMAGE_BENCH_FADING").is_some();
    let chrome = scrolling && std::env::var_os("XRACK_IMAGE_BENCH_CHROME").is_some();
    let split = scrolling && std::env::var_os("XRACK_IMAGE_BENCH_SPLIT").is_some();
    let split_churn = split && std::env::var_os("XRACK_IMAGE_BENCH_SPLIT_CHURN").is_some();
    let split_fractional =
        split && std::env::var_os("XRACK_IMAGE_BENCH_SPLIT_FRACTIONAL").is_some();
    let dynamic_title = chrome && std::env::var_os("XRACK_IMAGE_BENCH_DYNAMIC_TITLE").is_some();
    let hidden_slots = std::env::var_os("XRACK_IMAGE_BENCH_HIDDEN").is_some();
    let labeled = std::env::var_os("XRACK_IMAGE_BENCH_LABELED").is_some();
    let label_room = std::env::var_os("XRACK_IMAGE_BENCH_LABEL_ROOM").is_some();
    let subpixel = std::env::var_os("XRACK_IMAGE_BENCH_SUBPIXEL");
    let continuous = subpixel.as_deref().is_some_and(|mode| mode == "continuous");
    let subpixel = subpixel.is_some();
    let labels_only = labeled && std::env::var_os("XRACK_IMAGE_BENCH_LABELS_ONLY").is_some();
    let opaque_backgrounds = std::env::var_os("XRACK_IMAGE_BENCH_MIXED_OPAQUE").is_some();
    let mixed =
        labeled || opaque_backgrounds || std::env::var_os("XRACK_IMAGE_BENCH_MIXED").is_some();
    let grouped = mixed || std::env::var_os("XRACK_IMAGE_BENCH_GROUPED").is_some();
    let fade_images =
        grouped && !labels_only && std::env::var_os("XRACK_IMAGE_BENCH_FADE_IMAGES").is_some();
    let prepare_scene = std::env::var_os("XRACK_IMAGE_BENCH_PREPARED").is_some();
    let factor = if scaled { 2.0 } else { 1.0 };
    // Keep the first tile visible and scroll by 100 images each frame. This
    // requires 7,500 assets and eventually fills the atlas with retired images.
    let advance = if std::env::var_os("XRACK_IMAGE_BENCH_CHURN").is_some() {
        100
    } else {
        0
    };
    let images = (0..TILES + (FRAMES - 1) * advance)
        .map(|index| {
            let bytes = std::fs::read(assets.join(format!("{index}.png")))?;
            Ok(Image::Loaded(LoadedImage::new(
                ImageFormat::Png,
                bytes,
                [16, 16],
            )))
        })
        .collect::<Result<Vec<_>, std::io::Error>>()?;
    let viewport = Size::new(
        (if chrome { 744.0 } else { 640.0 }) + if split { 640.0 } else { 0.0 },
        if chrome { 524.0 } else { 480.0 },
    );
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if std::env::var_os("XRACK_IMAGE_BENCH_FORCE_CANVAS").is_some() {
        renderer.set_cached_layer_compositing_enabled(false);
    }
    let adapter = renderer.adapter.get_info();
    println!(
        "moving images adapter: {} ({:?})",
        adapter.name, adapter.backend
    );
    let mut input = Interaction::default();
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Moving image grid benchmark"),
        size: wgpu::Extent3d {
            width: (viewport.width * 2.0) as u32,
            height: (viewport.height * 2.0) as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xffff_ffff).into());
    if scaled || scrolling {
        let mut grid = Node::new(if scrolling { "Flickable" } else { "Rectangle" }, None);
        for (name, value) in [
            ("width", 640.0 / factor),
            ("height", if scrolling { 350.0 } else { 480.0 } / factor),
            ("transform-origin-x", 0.0),
            ("transform-origin-y", 0.0),
        ] {
            grid.properties.insert(name, Length(value).into());
        }
        if scrolling {
            grid.properties
                .insert("content-height", Length(480.0 / factor).into());
        }
        if chrome {
            grid.properties.insert("x", Length(104.0).into());
            grid.properties.insert("y", Length(44.0).into());
        }
        grid.properties.insert("transform-scale", factor.into());
        scene.children.push(grid);
    }
    let tiles = if scaled || scrolling {
        &mut scene.children[0].children
    } else {
        &mut scene.children
    };
    for (index, asset) in images[..TILES].iter().enumerate() {
        let mut image = Node::new("Image", None);
        image.properties.insert("source", asset.clone().into());
        image
            .properties
            .insert("width", Length(16.0 / factor).into());
        image
            .properties
            .insert("height", Length(16.0 / factor).into());
        let mut tile = if grouped {
            let mut cell = Node::new("Rectangle", None);
            cell.properties
                .insert("width", Length(16.0 / factor).into());
            cell.properties
                .insert("height", Length(16.0 / factor).into());
            if mixed {
                let mut background = Node::new("Rectangle", None);
                background
                    .properties
                    .insert("width", Length(16.0 / factor).into());
                background
                    .properties
                    .insert("height", Length(16.0 / factor).into());
                let tint = if opaque_backgrounds {
                    0x2038_62ff
                } else {
                    0x2038_6266
                };
                background
                    .properties
                    .insert("background", Color(tint).into());
                cell.children.push(background);
            }
            if !labels_only {
                cell.children.push(image);
            }
            if labeled {
                let mut label = Node::new("Label", None);
                let (y, height) = if label_room { (2.0, 14.0) } else { (8.0, 8.0) };
                for (name, value) in [
                    ("x", 1.0),
                    ("y", y),
                    ("width", 14.0),
                    ("height", height),
                    ("font-size", 7.0),
                ] {
                    label.properties.insert(name, Length(value / factor).into());
                }
                label
                    .properties
                    .insert("text", (index % 10).to_string().into());
                label.properties.insert("color", Color(0x1929_5aff).into());
                cell.children.push(label);
            }
            cell
        } else {
            image
        };
        if scrolling {
            let x = (index % 30) * 21 + 3;
            let y = (index / 30) * 22 + 3;
            tile.properties
                .insert("x", Length(x as f64 / factor).into());
            tile.properties
                .insert("y", Length(y as f64 / factor).into());
        }
        tiles.push(tile);
        if hidden_slots && index + 1 < TILES {
            tiles.push(Node::hidden());
        }
    }
    if chrome {
        for (title, y, width, height, tint) in [
            (
                "Images",
                0.0,
                f64::from(viewport.width),
                44.0,
                Color(0xe1e8_f4ff),
            ),
            ("Library", 44.0, 104.0, 480.0, Color(0xedf1_f7ff)),
        ] {
            let mut panel = Node::new("Rectangle", None);
            for (name, value) in [("y", y), ("width", width), ("height", height)] {
                panel.properties.insert(name, Length(value).into());
            }
            panel.properties.insert("background", tint.into());
            let mut label = Node::new("Label", None);
            for (name, value) in [
                ("x", 12.0),
                ("y", 10.0),
                ("width", 80.0),
                ("height", 24.0),
                ("font-size", 16.0),
            ] {
                label.properties.insert(name, Length(value).into());
            }
            label.properties.insert("color", Color(0x2432_46ff).into());
            label.properties.insert("text", title.to_owned().into());
            panel.children.push(label);
            scene.children.push(panel);
        }
    }
    let second_view = split.then(|| {
        let mut gallery = scene.children[0].clone();
        gallery
            .properties
            .insert("x", Length(if chrome { 744.0 } else { 640.0 }).into());
        let index = scene.children.len();
        scene.children.push(gallery);
        index
    });
    let mut grid = GridScene(Rc::new(if prepare_scene {
        scene.into_shared()
    } else {
        scene
    }));
    let mut layout = renderer.layout_with_input(&grid.0, viewport, &input);
    let mut samples: [Vec<Duration>; 6] = std::array::from_fn(|_| Vec::new());
    let wait = || wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(10)),
    };
    let before = renderer.display_batch_stats();
    for phase in 0..FRAMES {
        let start = Instant::now();
        if dynamic_title {
            Rc::make_mut(&mut grid.0).children[1].children[0]
                .properties
                .insert("text", format!("Images {phase}").into());
        }
        if split_churn && !labels_only {
            let tile = &mut Rc::make_mut(&mut grid.0).children[0].children[TILES / 2];
            let image = if grouped {
                &mut tile.children[usize::from(mixed)]
            } else {
                tile
            };
            image
                .properties
                .insert("source", images[phase].clone().into());
        }
        if scrolling && phase > 0 {
            let (index, offset) = match second_view {
                Some(index) if phase % 2 == 1 => (index, phase.div_ceil(2) * 2),
                Some(_) => (0, (phase / 2) * 3),
                None => (0, (phase * 3) % 120),
            };
            assert!(input.accessibility_scroll_to(
                &layout,
                &[index],
                Orientation::Vertical,
                (offset as f32
                    + if split_fractional && index == 0 {
                        0.2375
                    } else {
                        0.0
                    })
                    / factor as f32,
            ));
        }
        if !scrolling || advance != 0 {
            let scene = Rc::make_mut(&mut grid.0);
            let tiles = if scaled || scrolling {
                &mut scene.children[0].children
            } else {
                &mut scene.children
            };
            for (index, tile) in tiles
                .iter_mut()
                .filter(|tile| tile.kind != ItemKind::Empty)
                .enumerate()
            {
                if !scrolling {
                    let shift = if continuous {
                        (phase as f64 * 0.137 + index as f64 * 0.027).fract()
                    } else if subpixel {
                        ((phase + index) % 4) as f64 * 0.125
                    } else {
                        0.0
                    };
                    let x = ((index % 30) * 21 + 3 + (phase + index) % 5) as f64 + shift;
                    let y = ((index / 30) * 22 + 3 + (phase / 3 + index * 3) % 5) as f64 + shift;
                    tile.properties.insert("x", Length(x / factor).into());
                    tile.properties.insert("y", Length(y / factor).into());
                    if fading {
                        let opacity = 0.35 + 0.55 * ((phase + index * 7) % 31) as f64 / 30.0;
                        let fading_item = if fade_images {
                            &mut tile.children[usize::from(mixed)]
                        } else {
                            &mut *tile
                        };
                        fading_item.properties.insert("opacity", opacity.into());
                    }
                }
                if index != 0 && advance != 0 && !labels_only {
                    let image = if grouped {
                        &mut tile.children[usize::from(mixed)]
                    } else {
                        tile
                    };
                    image
                        .properties
                        .insert("source", images[phase * advance + index].clone().into());
                }
            }
        }
        let scene;
        (scene, layout) = if prepare_scene {
            renderer.prepare_scene(&grid, grid.render_shared(), viewport, &input)
        } else {
            (
                grid.render_shared(),
                renderer.layout_with_input(&grid.0, viewport, &input),
            )
        };
        let prepared = start.elapsed();
        renderer.draw_with_layout(&scene, &layout, &target, 2.0, &input)?;
        let submitted = start.elapsed();
        let completed = if asynchronous {
            None
        } else {
            renderer.device.poll(wait())?;
            Some(start.elapsed())
        };
        if phase == 0
            && let Some(completed) = completed
        {
            println!(
                "moving images first frame: submit={:.3}ms render={:.3}ms total={:.3}ms",
                (submitted - prepared).as_secs_f64() * 1000.0,
                (completed - prepared).as_secs_f64() * 1000.0,
                completed.as_secs_f64() * 1000.0,
            );
        }
        if phase >= 10 {
            for (series, elapsed) in
                samples
                    .iter_mut()
                    .zip([prepared, submitted - prepared, submitted])
            {
                series.push(elapsed);
            }
            if let Some(completed) = completed {
                for (series, elapsed) in samples[3..].iter_mut().zip([
                    completed - prepared,
                    completed - submitted,
                    completed,
                ]) {
                    series.push(elapsed);
                }
            }
        }
        if !frame_period.is_zero() {
            std::thread::sleep(frame_period.saturating_sub(start.elapsed()));
        }
    }
    if asynchronous {
        renderer.device.poll(wait())?;
    }
    let after = renderer.display_batch_stats();
    println!(
        "moving images: {} quads in {} batches over 70 frames",
        after.images - before.images,
        after.image_batches - before.image_batches
    );
    if labeled {
        println!(
            "moving labels: {} runs in {} glyph batches over 70 frames",
            after.text_runs - before.text_runs,
            after.glyph_batches - before.glyph_batches,
        );
    }
    for (stage, samples) in ["prepare", "submit", "cpu-total", "render", "wait", "total"]
        .into_iter()
        .zip(&mut samples)
    {
        if samples.is_empty() {
            continue;
        }
        samples.sort_unstable();
        println!(
            "moving images {stage}: p50={:.3}ms p95={:.3}ms",
            samples[29].as_secs_f64() * 1000.0,
            samples[56].as_secs_f64() * 1000.0,
        );
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU measurement of animated groups with static contents"]
fn benchmark_translucent_card_animation() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        rc::Rc,
        time::{Duration, Instant},
    };
    use xrack_runtime::{
        Color, Component, Image, ImageFit, ImageFormat, Length, LoadedImage, Node,
    };

    struct Cards;
    impl Component for Cards {
        fn render(&self) -> Node {
            Node::hidden()
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let window_entry = std::env::var_os("XRACK_CARD_BENCH_WINDOW_ENTRY").is_some();
    let sample_frames = std::env::var_os("XRACK_CARD_BENCH_SAMPLE_FRAMES").is_some();
    if sample_frames {
        println!(
            "layout node bytes={}",
            size_of::<xrack_layout::LayoutNode>()
        );
    }
    let shadow_mode = std::env::var("XRACK_CARD_BENCH_SHADOW").ok();
    let shadow = shadow_mode.is_some();
    let animate_shadow = shadow && std::env::var_os("XRACK_CARD_BENCH_ANIMATE_SHADOW").is_some();
    let fading = shadow_mode.as_deref() != Some("opaque");
    let dynamic = std::env::var_os("XRACK_CARD_BENCH_DYNAMIC").is_some();
    let distinct_titles = std::env::var_os("XRACK_CARD_BENCH_DISTINCT_TITLES").is_some();
    let scroll_progress = std::env::var_os("XRACK_CARD_BENCH_SCROLL_PROGRESS").is_some();
    let moving_clip = scroll_progress && std::env::var_os("XRACK_CARD_BENCH_MOVING_CLIP").is_some();
    let static_scroll_content =
        scroll_progress && std::env::var_os("XRACK_CARD_BENCH_STATIC_SCROLL_CONTENT").is_some();
    let painted_clip =
        scroll_progress && std::env::var_os("XRACK_CARD_BENCH_PAINTED_CLIP").is_some();
    let dense_grid = scroll_progress && std::env::var_os("XRACK_CARD_BENCH_DENSE_GRID").is_some();
    let opaque_overlay =
        painted_clip && std::env::var_os("XRACK_CARD_BENCH_OPAQUE_OVERLAY").is_some();
    let viewport_background = if opaque_overlay {
        0xeef4ffff
    } else {
        0xffffffff
    };
    let steady_scroll =
        scroll_progress && std::env::var_os("XRACK_CARD_BENCH_STEADY_SCROLL").is_some();
    let live_progress =
        scroll_progress || std::env::var_os("XRACK_CARD_BENCH_LIVE_PROGRESS").is_some();
    let live_stripe = std::env::var_os("XRACK_CARD_BENCH_LIVE_STRIPE").is_some();
    let cache_layers = std::env::var_os("XRACK_CARD_BENCH_CACHE_LAYERS").is_some();
    println!("card animation cache_rendering_hint={cache_layers} window_entry={window_entry}");
    let rounded_clip = std::env::var_os("XRACK_CARD_BENCH_ROUNDED_CLIP").is_some();
    let clipped = rounded_clip || std::env::var_os("XRACK_CARD_BENCH_CLIPPED").is_some();
    let nested = clipped || std::env::var_os("XRACK_CARD_BENCH_NESTED").is_some();
    let widgets = nested || std::env::var_os("XRACK_CARD_BENCH_WIDGETS").is_some();
    let mixed = widgets || std::env::var_os("XRACK_CARD_BENCH_MIXED").is_some();
    let subpixel = std::env::var("XRACK_CARD_BENCH_SUBPIXEL").ok();
    let card_count = std::env::var("XRACK_CARD_BENCH_COUNT")
        .ok()
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(24);
    if !(1..=24).contains(&card_count) {
        return Err("XRACK_CARD_BENCH_COUNT must be between 1 and 24".into());
    }

    let rect = |[x, y, width, height, radius]: [f64; 5], color| {
        let mut node = Node::new("Rectangle", None);
        for (name, length) in [
            ("x", x),
            ("y", y),
            ("width", width),
            ("height", height),
            ("border-radius", radius),
        ] {
            node.properties.insert(name, Length(length).into());
        }
        node.properties.insert("background", Color(color).into());
        node
    };
    let mut scene = Node::new("Window", None);
    scene
        .properties
        .insert("background", Color(0xffff_ffff).into());
    for index in 0..card_count {
        let width = if shadow { 94.0 } else { 100.0 };
        let mut card = rect([0.0, 0.0, width, 93.0, 8.0], 0x2638_54ff);
        if cache_layers {
            card.properties.insert("cache-rendering-hint", true.into());
        }
        if shadow {
            card.properties
                .insert("drop-shadow-blur", Length(12.0).into());
            card.properties
                .insert("drop-shadow-offset-y", Length(4.0).into());
            card.properties
                .insert("drop-shadow-color", Color(0x1017_2666).into());
        }
        let mut title = Node::new("Text", None);
        for (name, value) in [
            ("x", 7.0),
            ("y", 5.0),
            ("width", 88.0),
            ("height", 16.0),
            ("font-size", 12.0),
        ] {
            title.properties.insert(name, Length(value).into());
        }
        title
            .properties
            .insert("font-family", "Menlo".to_owned().into());
        title
            .properties
            .insert("text", "CPU load".to_owned().into());
        title.mark_paint_only("text");
        title.properties.insert("color", Color(0xffff_ffff).into());
        card.children.push(title);
        for dot in 0..25 {
            let x = (dot % 5 * 18 + 7) as f64;
            let y = (dot / 5 * 12 + 26) as f64;
            let color = [0x659b_e7ff, 0xc778_9aff, 0x5eb9_9eff, 0xf2bc_60ff][(index + dot) % 4];
            card.children.push(rect([x, y, 14.0, 9.0, 2.0], color));
        }
        scene.children.push(card);
    }
    if mixed {
        let mut divider = rect([5.0, 196.0, 630.0, 41.0, 4.0], 0x722a648c);
        divider.set_static_id(Some("divider"));
        scene.children.insert(card_count / 2, divider);
    }
    if widgets {
        let mut label = Node::new("Label", Some("status"));
        for (name, value) in [
            ("x", 28.0),
            ("y", 208.0),
            ("width", 176.0),
            ("height", 18.0),
            ("font-size", 12.0),
        ] {
            label.properties.insert(name, Length(value).into());
        }
        label
            .properties
            .insert("text", "Ready · 24 panels".to_owned().into());
        label
            .properties
            .insert("font-family", "Menlo".to_owned().into());
        label.properties.insert("color", Color(0xffffffff).into());
        label.properties.insert(
            "vertical-alignment",
            xrack_runtime::TextVerticalAlignment::Top.into(),
        );

        let mut image = Node::new("Image", Some("badge"));
        for (name, value) in [
            ("x", 560.0),
            ("y", 202.0),
            ("width", 32.0),
            ("height", 24.0),
        ] {
            image.properties.insert(name, Length(value).into());
        }
        let source = Image::Loaded(LoadedImage::new(
            ImageFormat::Png,
            std::fs::read("examples/media/assets/color-mask.png")?,
            [16, 12],
        ));
        image.properties.insert("source", source.into());
        image.properties.insert("image-fit", ImageFit::Fill.into());
        let after_divider = card_count / 2 + 1;
        scene
            .children
            .splice(after_divider..after_divider, [label, image]);
    }
    if nested {
        let last_cards = scene.children.split_off(card_count / 2 + 3);
        let decorations = scene.children.split_off(card_count / 2);
        let panel = |children, y, height| {
            let mut panel = Node::new("Rectangle", Some("panel"));
            let width = if clipped { 629.0 } else { 640.0 };
            for (name, value) in [("y", y), ("width", width), ("height", height)] {
                panel.properties.insert(name, Length(value).into());
            }
            if clipped {
                panel.properties.insert("clip", true.into());
            }
            if rounded_clip {
                panel
                    .properties
                    .insert("border-radius", Length(32.0).into());
            }
            panel.children = children;
            panel
        };
        let first = panel(std::mem::take(&mut scene.children), 0.0, 220.0);
        scene.children.push(first);
        scene.children.extend(decorations);
        scene.children.push(panel(last_cards, 220.0, 260.0));
    }
    if live_stripe {
        let mut status = rect([90.0, 417.0, 460.0, 10.0, 0.0], 0x68c8aa9c);
        status.set_static_id(Some("live-stripe"));
        scene.children.insert(card_count / 2, status);
    }
    if live_progress {
        let mut status = Node::new("ProgressIndicator", Some("live-progress"));
        for (name, value) in [
            ("x", if scroll_progress { 8.0 } else { 90.0 }),
            ("y", if scroll_progress { 8.0 } else { 417.0 }),
            ("width", 460.0),
            ("height", 10.0),
        ] {
            status.properties.insert(name, Length(value).into());
        }
        status.properties.insert("color", Color(0x68c8aaff).into());
        status
            .properties
            .insert("track-color", Color(0x17263bac).into());
        scene.children.push(status);
    }
    if scroll_progress {
        let mut viewport = Node::new("Rectangle", None);
        viewport.properties.insert("clip", true.into());
        viewport
            .properties
            .insert("border-radius", Length(32.0).into());
        if painted_clip {
            viewport
                .properties
                .insert("background", Color(viewport_background).into());
        }
        let mut scroll = Node::new("Flickable", None);
        for (name, value) in [
            ("width", 638.0),
            ("height", 450.0),
            ("content-height", 480.0),
        ] {
            scroll.properties.insert(name, Length(value).into());
        }
        viewport.properties.insert("width", Length(638.0).into());
        viewport.properties.insert("height", Length(450.0).into());
        scroll.children = std::mem::take(&mut scene.children);
        viewport.children.push(scroll);
        scene.children.push(viewport);
    }
    if dense_grid {
        for index in 0..288 {
            let x = (index % 48 * 13 + 8) as f64;
            let y = (index / 48 * 4 + 452) as f64;
            let color = [0x4f77_8cff, 0xab8d_61ff, 0x6d8b_74ff, 0x745a_8aff][index % 4];
            scene.children.push(rect([x, y, 8.0, 3.0, 0.0], color));
        }
    }
    if opaque_overlay {
        scene
            .children
            .push(rect([350.0, 44.0, 288.0, 306.0, 0.0], 0x52637aff));
    }
    let update_card = |card: &mut Node, index: usize, origin_y: f64, frame: usize, moving| {
        let (dx, dy) = if moving {
            if let Some(mode) = &subpixel {
                let phase_offset = if mode == "independent" {
                    (index % 4) as f64 * 0.63
                } else {
                    0.0
                };
                let phase = frame as f64 * 0.14 + phase_offset;
                (2.0 + 1.75 * phase.sin(), 2.0 + 1.65 * phase.cos())
            } else {
                (
                    ((frame + index) % 5) as f64,
                    ((frame / 3 + index) % 5) as f64,
                )
            }
        } else {
            (0.0, 0.0)
        };
        let (left, top, stride_x, stride_y) = if shadow {
            (22, 22, 100, 106)
        } else {
            (2, 6, 105, 111)
        };
        let x = ((index % 6) * stride_x + left) as f64 + dx;
        let y = ((index / 6) * stride_y + top) as f64 + dy - origin_y;
        card.properties.insert("x", Length(x).into());
        card.properties.insert("y", Length(y).into());
        card.properties.insert(
            "opacity",
            (if fading {
                0.55 + ((frame + index) % 5) as f64 * 0.08
            } else {
                1.0
            })
            .into(),
        );
        if animate_shadow {
            let blur = 7.35 + ((frame + index * 5) % 23) as f64 * 0.0275;
            card.properties
                .insert("drop-shadow-blur", Length(blur).into());
        }
        if dynamic {
            let text = if distinct_titles {
                format!("C{index:02} {frame:02}%")
            } else {
                format!("CPU {frame:02}%")
            };
            card.children[0].properties.insert("text", text.into());
        }
    };
    let move_viewport = |scene: &mut Node, frame, moving| {
        if moving_clip {
            let y = if moving {
                (frame % 31) as f64 * 0.5
            } else {
                0.0
            };
            scene.children[0].properties.insert("y", Length(y).into());
        }
    };
    let update = |scene: &mut Node, frame, moving| {
        move_viewport(scene, frame, moving);

        let mut index = 0;
        let children = if scroll_progress {
            &mut scene.children[0].children[0].children
        } else {
            &mut scene.children
        };
        for node in children {
            match node.element_id() {
                None => {
                    update_card(node, index, 0.0, frame, moving);
                    index += 1;
                }
                Some("panel") => {
                    let y = f64::from(node.length("y").unwrap());
                    for card in &mut node.children {
                        update_card(card, index, y, frame, moving);
                        index += 1;
                    }
                }
                Some("live-progress") => {
                    node.properties
                        .insert("progress", (0.2 + (frame % 60) as f64 / 90.0).into());
                }
                Some("live-stripe") => {
                    node.properties
                        .insert("width", Length(92.0 + (frame % 60) as f64 * 5.0).into());
                    node.properties
                        .insert("opacity", (0.55 + (frame % 5) as f64 * 0.08).into());
                }
                Some(_) => {}
            }
        }
    };
    let viewport = Size::new(640.0, 480.0);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer
        .set_opacity_atlas_enabled(std::env::var_os("XRACK_CARD_BENCH_NO_OPACITY_ATLAS").is_none());
    renderer.set_opacity_tile_sharing_enabled(
        std::env::var_os("XRACK_CARD_BENCH_NO_TILE_SHARING").is_none(),
    );
    renderer.set_atlas_batching_enabled(std::env::var_os("XRACK_CARD_BENCH_EAGER_ATLAS").is_none());
    renderer.set_cached_layer_compositing_enabled(
        std::env::var_os("XRACK_CARD_BENCH_NO_LAYER_COMPOSITING").is_none(),
    );
    renderer.set_hinted_layer_sharing_enabled(
        std::env::var_os("XRACK_CARD_BENCH_NO_LAYER_SHARING").is_none(),
    );
    renderer.set_fractional_rounded_tile_retention_enabled(
        std::env::var_os("XRACK_CARD_BENCH_NO_ROUNDED_RETENTION").is_none(),
    );
    renderer.set_capsule_warmup_enabled(
        std::env::var_os("XRACK_CARD_BENCH_NO_CAPSULE_WARMUP").is_none(),
    );
    let mut input = Interaction::default();
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Card animation benchmark"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    update(&mut scene, 0, false);
    if animate_shadow {
        let start = Instant::now();
        let layout = Rc::new(renderer.layout_with_input(&scene, viewport, &input));
        let prepared = start.elapsed();
        renderer.draw_window_prepared(
            &scene,
            &layout,
            &texture,
            2.0,
            &input,
            &Default::default(),
        )?;
        let submitted = start.elapsed();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        println!(
            "card animation window first frame: layout={:.3}ms submit={:.3}ms total={:.3}ms masks={}",
            prepared.as_secs_f64() * 1000.0,
            (submitted - prepared).as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            renderer.shadow_mask_stats().rasterized,
        );
    }
    let start = Instant::now();
    let proof = renderer.snapshot(&scene, 1280, 960, 2.0, &input)?;
    if dense_grid {
        assert_eq!(proof.pixel(18, 906), Some([0x4f, 0x77, 0x8c, 0xff]));
    }
    if opaque_overlay {
        assert_eq!(proof.pixel(1024, 200), Some([0x52, 0x63, 0x7a, 0xff]));
    }
    if live_progress {
        let point = if scroll_progress {
            (144, 26)
        } else {
            (208, 844)
        };
        assert_eq!(proof.pixel(point.0, point.1), Some([104, 200, 170, 255]));
    }
    if rounded_clip {
        assert_eq!(proof.pixel(9, 21), Some([255; 4]));
    }
    println!(
        "card animation first frame: {:.3}ms, layer captures={}",
        start.elapsed().as_secs_f64() * 1000.0,
        renderer.opacity_layer_stats().rasterized
    );
    for (point, source) in [
        ((64, 54), [0x26_u8, 0x38, 0x54]),
        ((30, 69), [0x65, 0x9b, 0xe7]),
    ] {
        let point = if shadow {
            (point.0 + 40, point.1 + 32)
        } else {
            point
        };
        let actual = proof.pixel(point.0, point.1).ok_or("missing card pixel")?;
        for ((actual, source), background) in actual
            .iter()
            .zip(source)
            .zip(viewport_background.to_be_bytes())
        {
            let opacity = if fading { 0.55 } else { 1.0 };
            let expected = (f32::from(source) * opacity + f32::from(background) * (1.0 - opacity))
                .round() as u8;
            assert!(
                actual.abs_diff(expected) <= 2,
                "{point:?}: {actual} vs {expected}"
            );
        }
    }
    if shadow {
        let shadow_pixel = proof.pixel(138, 246).ok_or("missing shadow pixel")?;
        assert!(
            shadow_pixel[0] < 250 && shadow_pixel[0] > 150,
            "{shadow_pixel:?}"
        );
    }
    let mut base = Rc::new(scene);
    let mut previous_layout = Rc::new(proof.layout);
    let mut frame_cache = xrack_layout::FrameCache::default();
    let mut paint_frame = |renderer: &mut Renderer,
                           base: &mut Rc<Node>,
                           frame,
                           moving|
     -> Result<[Duration; 4], Box<dyn std::error::Error>> {
        let start = Instant::now();
        if scroll_progress && moving {
            let offset = (frame % 24) as f32 * 0.5 + (frame % 2) as f32 * 0.25;
            input.accessibility_scroll_to(
                &previous_layout,
                &[0, 0],
                xrack_runtime::Orientation::Vertical,
                offset,
            );
        }
        if static_scroll_content {
            move_viewport(Rc::make_mut(base), frame, moving);
        } else {
            update(Rc::make_mut(base), frame, moving);
        }
        let updated = if sample_frames {
            start.elapsed()
        } else {
            Duration::ZERO
        };
        let (scene, layout) = if window_entry {
            frame_cache
                .prepare_reusing(base.clone(), viewport, &input, |base, previous| {
                    renderer.prepare_scene_recycling(&Cards, base, viewport, &input, previous)
                })
                .into_parts()
        } else {
            let (scene, layout) = renderer.prepare_scene(&Cards, base.clone(), viewport, &input);
            (scene, Rc::new(layout))
        };
        let prepared = start.elapsed();
        if window_entry {
            renderer.draw_window_prepared(
                &scene,
                &layout,
                &texture,
                2.0,
                &input,
                &Default::default(),
            )?;
        } else {
            renderer.draw_with_layout(&scene, &layout, &texture, 2.0, &input)?;
        }
        let submitted = start.elapsed();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        if scroll_progress {
            previous_layout = layout;
        }
        Ok([prepared, submitted - prepared, start.elapsed(), updated])
    };
    for moving in [false, true] {
        if moving && steady_scroll {
            // Populate the recurring scroll and fill phases before timing.
            for frame in 0..120 {
                paint_frame(&mut renderer, &mut base, frame, true)?;
            }
        }
        let before = renderer.opacity_layer_stats();
        let before_masks = renderer.shadow_mask_stats();
        let before_atlas = renderer.opacity_atlas_stats();
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        let mut rounded_tiles = 0;
        let mut frame_samples = Vec::new();
        for frame in 0..70 {
            let elapsed = paint_frame(&mut renderer, &mut base, frame, moving)?;
            let tiles = renderer.rounded_tile_rasterizations();
            if sample_frames {
                frame_samples.push((frame, tiles, elapsed));
            }
            if frame >= 10 {
                rounded_tiles += tiles;
                for (series, duration) in samples.iter_mut().zip(elapsed) {
                    series.push(duration);
                }
            }
        }
        for (frame, tiles, [prepared, submitted, total, updated]) in frame_samples {
            let wait = total.saturating_sub(prepared + submitted);
            let layout = prepared - updated;
            println!(
                "card frame moving={moving} frame={frame} tiles={tiles} total_us={} prepare_us={} submit_us={} wait_us={} update_us={} layout_us={}",
                total.as_micros(),
                prepared.as_micros(),
                submitted.as_micros(),
                wait.as_micros(),
                updated.as_micros(),
                layout.as_micros()
            );
        }
        let after = renderer.opacity_layer_stats();
        let after_masks = renderer.shadow_mask_stats();
        let after_atlas = renderer.opacity_atlas_stats();
        println!("card animation moving={moving} rounded tiles rasterized={rounded_tiles}");
        println!(
            "card animation moving={moving} dynamic={dynamic} rasterizations={} reuses={}",
            after.rasterized - before.rasterized,
            after.reused - before.reused
        );
        if shadow {
            println!(
                "card animation moving={moving} shadow masks rasterized={} reused={}",
                after_masks.rasterized - before_masks.rasterized,
                after_masks.reused - before_masks.reused
            );
        }
        println!(
            "card animation moving={moving} opacity atlas groups={} submissions={}",
            after_atlas.groups - before_atlas.groups,
            after_atlas.submissions - before_atlas.submissions
        );
        println!(
            "card animation moving={moving} opacity tiles reused={}",
            after_atlas.reused_tiles - before_atlas.reused_tiles,
        );
        println!(
            "card animation moving={moving} retained opacity tiles reused={}",
            after_atlas.retained_hits - before_atlas.retained_hits,
        );
        for (stage, samples) in ["prepare", "submit", "total"].into_iter().zip(&mut samples) {
            samples.sort_unstable();
            println!(
                "card animation moving={moving} {stage}: p50={:.3}ms p95={:.3}ms",
                samples[29].as_secs_f64() * 1000.0,
                samples[56].as_secs_f64() * 1000.0
            );
        }
    }
    if shadow {
        for cache in [false, true] {
            let budget = if cache { 32 * 1024 * 1024 } else { 0 };
            let mut samples = Vec::new();
            for frame in 0..24 {
                renderer.set_layer_budget(budget);
                let [_, _, total, _] = paint_frame(&mut renderer, &mut base, frame, true)?;
                if frame >= 4 {
                    samples.push(total);
                }
            }
            samples.sort_unstable();
            println!(
                "shadow frame with empty layer cache enabled={cache}: p50={:.3}ms p95={:.3}ms",
                samples[9].as_secs_f64() * 1000.0,
                samples[18].as_secs_f64() * 1000.0,
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU measurement of clipped long rich-text output"]
fn benchmark_long_styled_text_paint() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_runtime::Orientation;

    let size = Size::new(640.0, 480.0);
    let scene = long_styled_text_scene(size, 1200)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Long rich-text paint benchmark"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    for enabled in [false, true] {
        renderer.set_styled_text_culling_enabled(enabled);
        let mut input = Interaction::default();
        let mut layout = renderer.layout_with_input(&scene, size, &input);
        let mut prepare = Vec::with_capacity(40);
        let mut submission = Vec::with_capacity(40);
        let mut completed = Vec::with_capacity(40);
        let before = renderer.styled_text_culled_fragments();
        for index in 0..50 {
            let start = Instant::now();
            assert!(input.accessibility_scroll_to(
                &layout,
                &[0],
                Orientation::Vertical,
                720.0 + index as f32 * 62.0,
            ));
            layout = renderer.layout_with_input(&scene, size, &input);
            let prepared = start.elapsed();
            renderer.draw_with_layout(&scene, &layout, &texture, 2.0, &input)?;
            let submitted = start.elapsed();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
            if index == 0 {
                println!(
                    "long rich-text culling={enabled} first frame after layout: {:.2}ms",
                    (start.elapsed() - prepared).as_secs_f64() * 1000.0
                );
            } else if index >= 10 {
                prepare.push(prepared);
                submission.push(submitted - prepared);
                completed.push(start.elapsed());
            }
        }
        for (stage, samples) in [
            ("layout", &mut prepare),
            ("submit", &mut submission),
            ("total", &mut completed),
        ] {
            samples.sort_unstable();
            println!(
                "long rich-text culling={enabled} 1200 paragraphs {stage}: p50={:.2}ms p95={:.2}ms",
                samples[19].as_secs_f64() * 1000.0,
                samples[37].as_secs_f64() * 1000.0,
            );
        }
        let culled = renderer.styled_text_culled_fragments() - before;
        println!("long rich-text culling={enabled} skipped fragments: {culled}");
        if enabled && !cfg!(any(target_os = "ios", target_os = "android")) {
            assert!(culled > 100_000);
        }
    }
    Ok(())
}

#[test]
#[ignore = "manual timing of rich-text links and selection near the end of a document"]
fn benchmark_long_styled_text_interaction() -> Result<(), Box<dyn std::error::Error>> {
    use std::{hint::black_box, time::Instant};
    use xrack_layout::{TextAreaMotion, TextEdit};
    use xrack_runtime::{Length, Orientation, ViewportHandle};

    let size = Size::new(640.0, 480.0);
    let mut scene = long_styled_text_scene(size, 10_000)?;
    let handle = ViewportHandle::default();
    handle.bind_offset(
        Orientation::Vertical,
        || Length(-f64::from(f32::MAX)),
        |_| {},
    );
    scene.children[0].set_viewport_handle(&handle);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    fn measure(stage: &str, mut action: impl FnMut(usize)) {
        let mut samples = Vec::with_capacity(200);
        for index in 0..210 {
            let start = Instant::now();
            action(index);
            if index >= 10 {
                samples.push(start.elapsed());
            }
        }
        samples.sort_unstable();
        println!(
            "{stage}: p50={:.3}ms p95={:.3}ms",
            samples[99].as_secs_f64() * 1000.0,
            samples[189].as_secs_f64() * 1000.0
        );
    }

    for angle in [0.0, 7.0] {
        scene.children[0]
            .properties
            .insert("transform-rotation", angle.into());
        let mut input = Interaction::default();
        let layout = renderer.layout_with_input(&scene, size, &input);
        let item = layout.at_path(&[0, 0]).ok_or("missing rich-text layout")?;
        let plan = item.styled_text.as_ref().ok_or("missing text geometry")?;
        let text = scene.children[0].children[0]
            .text("text")
            .ok_or("missing rich text")?;
        let points: Vec<_> = item
            .text_link_regions()
            .filter_map(|(link, rect)| {
                let center = Point {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                };
                let window = item.map_to_window(center);
                (item.contains_clip_point(window)
                    && window.x >= 0.0
                    && window.x < size.width
                    && window.y >= 0.0
                    && window.y < size.height)
                    .then_some((
                        link,
                        window,
                        Point {
                            x: center.x - item.bounds.x,
                            y: center.y - item.bounds.y,
                        },
                    ))
            })
            .collect();
        assert!(points.len() > 3 && points[0].0 > 9900);
        let mut editor = TextEdit::default();
        editor.place_caret(
            text,
            plan.selection_hit(points[points.len() / 2].2)
                .ok_or("missing caret")?,
            false,
        );
        println!(
            "rich-text interaction: rotation={angle}, fragments={}, visible links={}",
            plan.fragments.len(),
            points.len()
        );
        measure("link regions", |_| {
            black_box(item.text_link_regions().count());
        });
        measure("pointer move", |i| {
            let (link, point, _) = points[i % points.len()];
            input.pointer_move(&scene, &layout, point);
            assert_eq!(
                input
                    .hovered
                    .as_ref()
                    .and_then(|target| target.text_link_index()),
                Some(link)
            );
        });
        measure("tab focus", |_| {
            black_box(input.focus_next(&scene, &layout, false));
        });
        assert!(
            input
                .focused
                .as_ref()
                .and_then(|target| target.text_link_index())
                .is_some()
        );
        measure("selection hit", |i| {
            black_box(plan.selection_hit(points[i % points.len()].2));
        });
        measure("caret step", |i| {
            let motion = if i % 2 == 0 {
                TextAreaMotion::Right
            } else {
                TextAreaMotion::Left
            };
            assert!(plan.move_selection(text, &mut editor, motion, false));
        });
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU measurement of continuously updated rich-text output"]
fn benchmark_styled_text_append() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        fmt::Write as _,
        time::{Duration, Instant},
    };
    use xrack_runtime::{Length, MarkdownStream, Orientation, StyledText, ViewportHandle};

    let paragraphs = std::env::var("XRACK_STYLED_TEXT_PARAGRAPHS")
        .map_or(Ok(1200_usize), |value| value.parse())?;
    if !(100..=12_000).contains(&paragraphs) {
        return Err("XRACK_STYLED_TEXT_PARAGRAPHS must be between 100 and 12000".into());
    }
    let modes: &[bool] = if std::env::var_os("XRACK_STYLED_TEXT_OPTIMIZED_ONLY").is_some() {
        &[true]
    } else {
        &[false, true]
    };
    let follow_latest = std::env::var_os("XRACK_STYLED_TEXT_LATEST").is_some();
    let streaming = std::env::var_os("XRACK_STYLED_TEXT_STREAM").is_some();
    let transform = std::env::var("XRACK_STYLED_TEXT_TRANSFORM").unwrap_or_default();
    if !matches!(transform.as_str(), "" | "rotate" | "zoom") {
        return Err("XRACK_STYLED_TEXT_TRANSFORM must be rotate or zoom".into());
    }
    let size = Size::new(640.0, 480.0);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Rich-text append benchmark"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    println!(
        "rich-text append: {paragraphs} paragraphs, follow_latest={follow_latest}, transform={transform}, streaming={streaming}"
    );
    for &enabled in modes {
        renderer.set_styled_text_incremental_enabled(enabled);
        let before = renderer.styled_text_reused_fragments();
        let before_culling = renderer.styled_text_culled_fragments();
        let mut source = long_styled_text_markdown(paragraphs)?;
        let mut scene = long_styled_text_scene(size, paragraphs)?;
        let mut stream = streaming.then(MarkdownStream::default);
        if let Some(stream) = &mut stream {
            scene.children[0].children[0]
                .properties
                .insert("text", stream.update(&source)?.into());
        }
        if follow_latest {
            let handle = ViewportHandle::default();
            handle.bind_offset(
                Orientation::Vertical,
                || Length(-f64::from(f32::MAX)),
                |_| {},
            );
            scene.children[0].set_viewport_handle(&handle);
        }
        let mut input = Interaction::default();
        let mut layout = renderer.layout_with_input(&scene, size, &input);
        let mut stats: [Vec<Duration>; 5] = std::array::from_fn(|_| Vec::new());
        for index in 0..35 {
            let start = Instant::now();
            let viewport = &mut scene.children[0];
            match transform.as_str() {
                "rotate" => {
                    let angle = 7.0 * (f64::from(index) * 0.17).sin();
                    viewport
                        .properties
                        .insert("transform-rotation", angle.into());
                }
                "zoom" => {
                    let scale = 0.75 + f64::from(index) / 68.0;
                    viewport.properties.insert("transform-scale", scale.into());
                }
                _ => {}
            }
            writeln!(
                source,
                "**{index}** 继续输出 · `bazel test` · [报告](report-{index}) · שלום\n"
            )?;
            let document = match &mut stream {
                Some(stream) => stream.update(&source)?,
                None => StyledText::from_markdown(&source)?,
            };
            scene.children[0].children[0]
                .properties
                .insert("text", document.into());
            let parsed = start.elapsed();
            if !follow_latest {
                assert!(input.accessibility_scroll_to(
                    &layout,
                    &[0],
                    Orientation::Vertical,
                    720.0 + index as f32 * 33.0,
                ));
            }
            layout = renderer.layout_with_input(&scene, size, &input);
            let prepared = start.elapsed();
            renderer.draw_with_layout(&scene, &layout, &texture, 2.0, &input)?;
            let submitted = start.elapsed();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
            let finished = start.elapsed();
            if index >= 5 {
                for (samples, value) in stats.iter_mut().zip([
                    parsed,
                    prepared - parsed,
                    submitted - prepared,
                    finished - submitted,
                    finished,
                ]) {
                    samples.push(value);
                }
            }
        }
        if follow_latest {
            let scroll = layout.children[0]
                .scroll_on(Orientation::Vertical)
                .ok_or("missing rich-text viewport")?;
            assert!(scroll.max_offset > 0.0 && scroll.offset == scroll.max_offset);
        }
        for (stage, samples) in ["markdown", "layout", "submit", "gpu wait", "total"]
            .into_iter()
            .zip(&mut stats)
        {
            samples.sort_unstable();
            println!(
                "rich-text append incremental={enabled} {stage}: p50={:.2}ms p95={:.2}ms",
                samples[14].as_secs_f64() * 1000.0,
                samples[28].as_secs_f64() * 1000.0
            );
        }
        let reused = renderer.styled_text_reused_fragments() - before;
        println!(
            "rich-text append incremental={enabled} reused fragments: {reused}, culled fragments: {}",
            renderer.styled_text_culled_fragments() - before_culling
        );
        if enabled && paragraphs == 1200 {
            assert!(reused > 100_000);
        }
    }
    Ok(())
}

#[test]
#[ignore = "manual GPU performance measurement"]
fn benchmark_stack_compositing() {
    use std::time::{Duration, Instant};
    use xrack_layout::StackTransitions;
    use xrack_runtime::{Length, Node, StackNavigation};

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut ui = StackDemo::new();
    let input = Interaction::default();
    let viewport = Size::new(590.0, 324.0);
    let mut outgoing = ui.render();
    let page = outgoing
        .child_at_mut(0)
        .unwrap()
        .child_at_mut(2)
        .unwrap()
        .child_at_mut(0)
        .unwrap();
    for row in 0..14 {
        for column in 0..10 {
            let mut text = Node::new("Text", None);
            text.properties
                .insert("x", Length(4.0 + f64::from(column) * 47.0).into());
            text.properties
                .insert("y", Length(5.0 + f64::from(row) * 15.0).into());
            text.properties
                .insert("text", format!("{row}.{column}").into());
            page.children.push(text);
        }
    }
    let outgoing_layout = renderer.layout_with_input(&outgoing, viewport, &input);
    assert!(ui.navigate_stack("navigation", StackNavigation::Push("details")));
    let incoming = ui.render_shared();
    let incoming_layout = renderer.layout_with_input(&incoming, viewport, &input);
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Stack compositor benchmark"),
        size: wgpu::Extent3d {
            width: 1180,
            height: 648,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    let mut measure = |budget| {
        renderer.set_layer_budget(budget);
        let stats = renderer.stack_layer_stats();
        let start = Instant::now();
        let mut slides = StackTransitions::default();
        slides.update(
            (&outgoing, &outgoing_layout),
            (&incoming, &incoming_layout),
            start,
        );
        let mut submit = Vec::new();
        let mut completed = Vec::new();
        for step in 0..60 {
            slides.advance(start + Duration::from_millis(1 + step * 3));
            let begin = Instant::now();
            renderer
                .draw_with_transitions(&incoming, &incoming_layout, &texture, 2.0, &input, &slides)
                .unwrap();
            let submitted = begin.elapsed().as_secs_f64() * 1000.0;
            renderer
                .device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(10)),
                })
                .unwrap();
            if step >= 8 {
                submit.push(submitted);
                completed.push(begin.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let p95 = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values[(values.len() * 95).div_ceil(100) - 1]
        };
        let end = renderer.stack_layer_stats();
        (
            p95(submit),
            p95(completed),
            end.rasterized - stats.rasterized,
            end.reused - stats.reused,
            end.direct - stats.direct,
        )
    };
    let direct = measure(0);
    let cached = measure(32 * 1024 * 1024);
    assert_eq!((direct.2, direct.3, direct.4), (0, 0, 60));
    assert_eq!((cached.2, cached.3, cached.4), (1, 59, 0));
    println!(
        "stack direct: submit p95 {:.3} ms, GPU completion p95 {:.3} ms",
        direct.0, direct.1
    );
    println!(
        "stack cached: submit p95 {:.3} ms, GPU completion p95 {:.3} ms",
        cached.0, cached.1
    );
}

#[test]
#[ignore = "manual scroll layout performance measurement"]
fn benchmark_scroll_row_layout() {
    use std::time::Instant;
    use xrack_layout::{RowLayoutCache, prepare_scene_with_input, prepare_scene_with_row_cache};
    use xrack_renderer_wgpu::TextSystem;
    use xrack_runtime::{
        Component, Length, ListMetrics, ListRowRenderer, Node, Orientation, VecModel,
    };

    struct View(Node);
    impl Component for View {
        fn render(&self) -> Node {
            self.0.clone()
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let model = VecModel::from((0..50_000).collect::<Vec<_>>());
    let mut list = Node::new("ListView", None);
    list.properties.insert("row-height", Length(24.0).into());
    list.list_view_mut().metrics = Some(ListMetrics {
        row_count: model.len(),
        first_row: 0,
    });
    list.set_list_row_renderer(ListRowRenderer::new(move |range| {
        range
            .map(|index| {
                let mut row = Node::new("HorizontalLayout", None);
                row.row_key = model.row_key(index);
                for column in 0..8 {
                    let mut label = Node::new("Text", None);
                    label
                        .properties
                        .insert("text", format!("Record {index}, field {column}").into());
                    row.children.push(label);
                }
                row
            })
            .collect()
    }));
    let view = View(list);
    let base = view.render_shared();
    let viewport = Size::new(1200.0, 1152.0);
    let measure = |cached| {
        let mut text = TextSystem::system().unwrap();
        let mut input = Interaction::default();
        let mut cache = RowLayoutCache::default();
        let mut layout = xrack_layout::layout(&base, viewport, &mut text);
        let mut times = Vec::new();
        for step in 1..=120 {
            assert!(input.accessibility_scroll_to(
                &layout,
                &[],
                Orientation::Vertical,
                step as f32 * 4.0,
            ));
            let start = Instant::now();
            let result = if cached {
                prepare_scene_with_row_cache(
                    &view,
                    base.clone(),
                    viewport,
                    &mut text,
                    &input,
                    &mut cache,
                )
            } else {
                prepare_scene_with_input(&view, base.clone(), viewport, &mut text, &input)
            };
            if step > 20 {
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            layout = result.1;
        }
        times.sort_by(f64::total_cmp);
        (times[(times.len() * 95).div_ceil(100) - 1], cache.stats())
    };
    let direct = measure(false);
    let cached = measure(true);
    assert!(cached.1.reused > 5000);
    println!(
        "scroll layout p95 direct {:.3} ms, cached {:.3} ms; {:?}",
        direct.0, cached.0, cached.1
    );
    profile_scroll_frames(
        "dense list",
        &view,
        viewport,
        &[],
        Orientation::Vertical,
        4.0,
        FRAME_PROFILE_COUNT,
    );
    profile_scroll_frames(
        "dense list fast scroll",
        &view,
        viewport,
        &[],
        Orientation::Vertical,
        36.0,
        FRAME_PROFILE_COUNT,
    );
    profile_scroll_frames(
        "wide table",
        &table_ui::WideTableDemo::new(),
        Size::new(620.0, 320.0),
        &[1],
        Orientation::Horizontal,
        4.0,
        FRAME_PROFILE_COUNT,
    );
}

#[test]
#[ignore = "manual GPU measurement of a large table's scrolling"]
fn benchmark_wide_table_scroll() {
    benchmark_wide_table(false);
}

#[test]
#[ignore = "manual GPU measurement of a large table's column resizing"]
fn benchmark_wide_table_resize() {
    benchmark_wide_table(true);
}

fn benchmark_wide_table(resize: bool) {
    use std::rc::Rc;
    use xrack_runtime::{
        Component, ControlAction, LayoutDirection, Length, ListMetrics, ListRowRenderer, Node,
        Orientation, Property, StandardTableRowCache, TableColumnWindow, TableHeader,
        TableRowOrder, TextHorizontalAlignment, VecModel, resize_table_column,
    };

    struct Sheet(Rc<Node>);
    impl Component for Sheet {
        fn render(&self) -> Node {
            (*self.0).clone()
        }
        fn render_shared(&self) -> Rc<Node> {
            self.0.clone()
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let proof = std::env::var_os("XRACK_TABLE_BENCH_PIXELS").is_some();
    let text = std::env::var("XRACK_TABLE_BENCH_TEXT").ok();
    let (mixed, cjk) = match text.as_deref() {
        Some("ascii") => (false, false),
        Some("mixed") => (true, false),
        Some("cjk") => (false, true),
        None => (proof, false),
        Some(value) => panic!("unsupported table benchmark text: {value}"),
    };
    let vertical = std::env::var_os("XRACK_TABLE_BENCH_VERTICAL").is_some();
    let horizontal_step = std::env::var("XRACK_TABLE_BENCH_STEP").ok().map(|value| {
        let step = value.parse::<f32>().expect("expected a table scroll step");
        assert!(step.is_finite() && step > 0.0);
        step
    });
    for (count, step) in [(512, 137.0), (8192, 1229.0)] {
        let model = Rc::new(VecModel::from((0..50_000).collect::<Vec<usize>>()));
        let rows = TableRowOrder::default().rows(model);
        let mut table = Node::new("TableView", None);
        table.properties.insert("__standard-table", true.into());
        if proof && std::env::var_os("XRACK_TABLE_BENCH_RTL").is_some() {
            table
                .properties
                .insert("layout-direction", LayoutDirection::RightToLeft.into());
        }
        table.properties.insert("frozen-columns", 2_i64.into());
        table.properties.insert("row-height", Length(24.0).into());
        table.properties.insert("resizable-columns", true.into());
        table.list_view_mut().metrics = Some(ListMetrics {
            row_count: 50_000,
            first_row: 0,
        });
        table.table_view_mut().header = Some(TableHeader {
            columns: (0..count)
                .map(|index| {
                    let mut column = Node::new("TableColumn", None);
                    column
                        .properties
                        .insert("width", Length(80.0 + (index % 5) as f64).into());
                    column
                        .properties
                        .insert("title", format!("Field {index}").into());
                    column
                        .properties
                        .insert("visible", (index % 19 != 7).into());
                    column.into_shared()
                })
                .collect(),
            sort: None,
            column_widths: Default::default(),
        });
        let cache = StandardTableRowCache::default();
        table.set_list_row_renderer(ListRowRenderer::with_columns(
            move |range, columns: &TableColumnWindow| {
                let mut projected = cache.render(
                    || rows.clone(),
                    range,
                    columns,
                    None,
                    count,
                    |_| None,
                    |row, column| {
                        if cjk {
                            // Vary the character range across the scrolled rows.
                            let start = 0x4e00 + (row / 24) % 160 * 96;
                            let letters: String = (0..4)
                                .map(|index| {
                                    let offset = (row * 7 + column * 13 + index * 17) % 96;
                                    char::from_u32((start + offset) as u32).unwrap()
                                })
                                .collect();
                            format!("{letters}{}", row % 100)
                        } else if mixed {
                            format!("{row}:{column} שלום · 构建")
                        } else {
                            format!("{row}:{column}")
                        }
                    },
                    |_| None,
                );
                if mixed {
                    for row in &mut projected {
                        let indices = columns.materialized_indices(row.children.len());
                        for (index, cell) in indices.zip(&mut row.children) {
                            if index % 2 == 0 {
                                cell.properties.insert(
                                    "horizontal-alignment",
                                    TextHorizontalAlignment::Center.into(),
                                );
                            }
                        }
                    }
                }
                assert!(projected.len() <= 25);
                assert!(projected.iter().all(|row| row.children.len() <= 15));
                projected
            },
        ));
        let viewport = Size::new(950.0, 580.0);
        let sheet = Sheet(Rc::new(table));
        if resize {
            let widths = Property::default();
            let mut grip = None;
            profile_frames(
                &format!("50,000 rows x {count} columns, resize"),
                &sheet,
                viewport,
                FRAME_PROFILE_COUNT,
                |input, scene, layout, frame| {
                    let (start, direction) = *grip.get_or_insert_with(|| {
                        let table = layout.table.as_ref().unwrap();
                        let column = table.columns[0];
                        let rtl = sheet.0.layout_direction() == Some(LayoutDirection::RightToLeft);
                        let point = xrack_layout::Point {
                            x: if rtl {
                                column.x + 1.0
                            } else {
                                column.x + column.width - 1.0
                            },
                            y: table.header.y + 12.0,
                        };
                        input.pointer_move(scene, layout, point);
                        assert_eq!(input.table_resize_column(&[]), Some(0));
                        input.pointer_press();
                        (point, if rtl { -1.0 } else { 1.0 })
                    });
                    let phase = ((frame - 1) % 60 + 1) as i32;
                    let delta = (30 - (30 - phase).abs()) * 3 + 3;
                    assert_eq!(layout.table.as_ref().unwrap().columns[0].width, {
                        widths
                            .get(Vec::new)
                            .first()
                            .copied()
                            .flatten()
                            .unwrap_or(80) as f32
                    });
                    input.pointer_move(
                        scene,
                        layout,
                        xrack_layout::Point {
                            x: start.x + direction * delta as f32,
                            y: start.y,
                        },
                    );
                    let action = input.table_resize_drag(scene, layout).unwrap().action;
                    assert_eq!(
                        action,
                        ControlAction::ResizeColumn {
                            column: 0,
                            width: (80 + delta) as u32,
                        }
                    );
                    assert!(resize_table_column(&widths, 0, (80 + delta) as u32));
                    let mut table = sheet.render();
                    table
                        .table_view_mut()
                        .header
                        .as_mut()
                        .unwrap()
                        .column_widths = widths.get(Vec::new).into();
                    Rc::new(table)
                },
            );
        } else {
            let (axis, step) = if vertical {
                (Orientation::Vertical, 17.0)
            } else {
                (Orientation::Horizontal, horizontal_step.unwrap_or(step))
            };
            profile_scroll_frames(
                &format!("50,000 rows x {count} columns"),
                &sheet,
                viewport,
                &[],
                axis,
                step,
                if vertical && cjk {
                    1080
                } else {
                    FRAME_PROFILE_COUNT
                },
            );
        }
    }
}

const FRAME_PROFILE_COUNT: usize = 120;

fn profile_scroll_frames(
    label: &str,
    component: &impl xrack_runtime::Component,
    viewport: Size,
    path: &[usize],
    axis: xrack_runtime::Orientation,
    pixels_per_frame: f32,
    frames: usize,
) {
    let base = component.render_shared();
    profile_frames(
        label,
        component,
        viewport,
        frames,
        |input, _, layout, step| {
            assert!(input.accessibility_scroll_to(
                layout,
                path,
                axis,
                step as f32 * pixels_per_frame
            ));
            base.clone()
        },
    );
}

fn profile_frames(
    label: &str,
    component: &impl xrack_runtime::Component,
    viewport: Size,
    frames: usize,
    mut update: impl FnMut(
        &mut Interaction,
        &xrack_runtime::Node,
        &xrack_layout::LayoutNode,
        usize,
    ) -> std::rc::Rc<xrack_runtime::Node>,
) {
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    use xrack_layout::StackTransitions;
    use xrack_renderer_wgpu::WindowDamage;

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let window_entry = std::env::var_os("XRACK_TABLE_BENCH_WINDOW_ENTRY").is_some();
    let capture = std::env::var_os("XRACK_TABLE_BENCH_PIXELS");
    let target_format = std::env::var("XRACK_TABLE_BENCH_TARGET").ok();
    let format = match target_format.as_deref() {
        None | Some("rgba") => wgpu::TextureFormat::Rgba8Unorm,
        Some("rgba-srgb") => wgpu::TextureFormat::Rgba8UnormSrgb,
        Some("bgra") => wgpu::TextureFormat::Bgra8Unorm,
        Some("bgra-srgb") => wgpu::TextureFormat::Bgra8UnormSrgb,
        Some(value) => panic!("unsupported table benchmark target: {value}"),
    };
    println!("{label}: {frames} frames, {format:?}");
    let scale = 2.0;
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if capture.is_some() {
        usage |= wgpu::TextureUsages::COPY_SRC;
    }
    let descriptor = wgpu::TextureDescriptor {
        label: Some("XRack frame profile"),
        size: wgpu::Extent3d {
            width: (viewport.width * scale) as u32,
            height: (viewport.height * scale) as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    };
    let target = renderer.device.create_texture(&descriptor);
    let alternate = window_entry.then(|| renderer.device.create_texture(&descriptor));
    let mut frame_target = &target;
    let mut base = component.render_shared();
    let mut input = Interaction::default();
    let mut scene = base.clone();
    let mut layout = Rc::new(renderer.layout_with_input(&base, viewport, &input));
    let transitions = StackTransitions::default();
    let mut damage_counts = [0; 3];
    let mut first_frames = [0.0; 20];
    let mut samples: [Vec<f64>; 5] = std::array::from_fn(|_| Vec::new());
    for step in 1..=frames {
        let start = Instant::now();
        base = update(&mut input, &scene, &layout, step);
        let updated = Instant::now();
        let next;
        (scene, next) = renderer.prepare_scene(component, base.clone(), viewport, &input);
        let next = Rc::new(next);
        input.reconcile(&scene, &next);
        let prepared = Instant::now();
        frame_target = alternate
            .as_ref()
            .filter(|_| step % 2 != 0)
            .unwrap_or(&target);
        let damage = if window_entry {
            Some(
                renderer
                    .draw_window_prepared(&scene, &next, frame_target, scale, &input, &transitions)
                    .unwrap(),
            )
        } else {
            renderer
                .draw_with_layout(&scene, &next, frame_target, scale, &input)
                .unwrap();
            None
        };
        let submitted = Instant::now();
        renderer
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .unwrap();
        let complete = Instant::now();
        if step <= first_frames.len() {
            first_frames[step - 1] = (complete - start).as_secs_f64() * 1000.0;
        } else {
            if let Some(damage) = damage {
                let index = match damage {
                    WindowDamage::Full => 0,
                    WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_) => 1,
                    WindowDamage::Unchanged => 2,
                };
                damage_counts[index] += 1;
            }
            for (samples, elapsed) in samples.iter_mut().zip([
                updated - start,
                prepared - updated,
                submitted - prepared,
                complete - submitted,
                complete - start,
            ]) {
                samples.push(elapsed.as_secs_f64() * 1000.0);
            }
        }
        layout = next;
    }
    for values in &mut samples {
        values.sort_by(f64::total_cmp);
    }
    let percentile = |values: &[f64], p: usize| values[(values.len() * p).div_ceil(100) - 1];
    let [update, prepare, submit, gpu_wait, total] =
        samples.each_ref().map(|values| percentile(values, 95));
    let tail = percentile(&samples[4], 99);
    println!("{label} frame p99 at 2x: total {tail:.3} ms");
    println!(
        "{label} frame p95 at 2x: update {update:.3} ms, prepare {prepare:.3} ms, submit {submit:.3} ms, GPU wait {gpu_wait:.3} ms, total {total:.3} ms"
    );
    first_frames.sort_by(f64::total_cmp);
    let first_p95 = first_frames[(first_frames.len() * 95).div_ceil(100) - 1];
    let first_max = first_frames[first_frames.len() - 1];
    println!("{label} first 20 frames at 2x: p95 {first_p95:.3} ms, max {first_max:.3} ms");
    if window_entry {
        let [full, partial, unchanged] = damage_counts;
        println!("{label} damage: {full} full, {partial} partial, {unchanged} unchanged");
    }
    if let Some(directory) = capture {
        let mut pixels = gpu_readback::read_texture(&renderer, frame_target).unwrap();
        if matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        let path = std::path::PathBuf::from(directory).join(format!("{label}.rgba"));
        std::fs::write(path, pixels).unwrap();
    }
}
