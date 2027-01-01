//! Mixed built-in and application drawing, measured through queue completion.
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::{Duration, Instant},
};
use xrack_layout::{Interaction, PageIndicatorGeometry, Size, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer, WindowDamage};
use xrack_runtime::{
    Color, CustomItem, CustomItemDrawing, CustomItemRect as Rect, GeometryHandle, ItemKind, Length,
    Node, PaintGeometry, PaintNode, PaintNodeContext, PaintVertex, register_custom_item,
};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 512;
const WARM: usize = 16;
const FRAMES: usize = 96;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn ticker(paint: &mut PaintNode, phase: i64) {
    for i in 0..500 {
        let x = (i * 2) as f32;
        let y = 60. + ((i * 13 + i * i / 3) % 320) as f32 + (phase % 16) as f32;
        let ink = Color(if i % 2 == 0 { 0x107664ff } else { 0xd95640ff });
        paint.fill(Rect::new(x, y - 8., 1., 40.), ink);
        paint.fill(Rect::new(x, y, 2., 20.), ink);
    }
}
fn cursor(paint: &mut PaintNode, step: i64) {
    paint.fill(
        Rect::new((step * 7 % 990) as f32, 0., 1., 500.),
        Color(0x122136ff),
    );
    paint.fill(
        Rect::new(0., (step * 5 % 492) as f32, 1000., 1.),
        Color(0x122136ff),
    );
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChartPart {
    Candles,
    Cursor,
}

struct Chart {
    recordings: Rc<Cell<usize>>,
}
impl CustomItem for Chart {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, paint: &mut PaintNode) {
        let phase = if cx.data == "active" { cx.revision } else { 0 };
        let mut parts = cx.parts(paint);
        parts.retain_part(ChartPart::Candles, phase, |p| {
            self.recordings.set(self.recordings.get() + 1);
            ticker(p, phase);
        });
        if cx.revision % 17 != 0 {
            parts.retain_part(ChartPart::Cursor, cx.revision, |p| cursor(p, cx.revision));
        }
        parts.finish().unwrap();
    }
}

struct Mixed;
impl CustomItem for Mixed {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, paint: &mut PaintNode) {
        paint.clear();
        for i in 0..16 {
            paint.fill(Rect::new(i as f32 * 16., 1., 12., 17.), Color(0x298076ff));
        }
        paint.push(CustomItemDrawing::Polyline {
            points: vec![[2., 10.], [248., 15.]],
            width: 2.,
            color: Color(0x303030ff),
        });
        for i in 0..16 {
            paint.fill(
                Rect::new(i as f32 * 16. + 4., 10., 8., 8.),
                Color(if cx.revision % 2 == 0 {
                    0x02add1b0
                } else {
                    0xff843eb0
                }),
            );
        }
    }
}

struct EditableRibbon(PaintGeometry);

impl CustomItem for EditableRibbon {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        if node.is_empty() {
            node.mesh(self.0.clone(), Color(0x366e9fff));
        }
        let Some(CustomItemDrawing::Mesh { geometry, .. }) = node.get_mut(0) else {
            panic!("missing ribbon")
        };
        let last = geometry.vertex_count() - 2;
        let edits = if cx.data == "sparse" {
            vec![0, last]
        } else if cx.data == "dense" {
            (0..=last).step_by(2).collect()
        } else {
            vec![last / 2]
        };
        let mut verts = if cx.data == "dense" {
            geometry.vertices().to_vec()
        } else {
            vec![]
        };
        for offset in edits {
            let mut vertex = geometry.vertices()[offset];
            vertex.position[1] = if cx.revision % 2 == 0 { 128. } else { 184. };
            if !verts.is_empty() {
                verts[offset] = vertex;
            } else {
                geometry.update_vertices(offset, &[vertex]).unwrap();
            }
        }
        if !verts.is_empty() {
            geometry.update_vertices(0, &verts).unwrap();
        }
    }
}

struct Ribbon {
    geometry: PaintGeometry,
}
impl CustomItem for Ribbon {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, paint: &mut PaintNode) {
        let color = Color(if cx.revision % 2 == 0 {
            0x2e648bff
        } else {
            0x9754bbff
        });
        if !paint.set_color(0, color) {
            paint.mesh(self.geometry.clone(), color);
        }
    }
}
fn ribbon(n: u32) -> Result<Ribbon> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for i in 0..=n {
        let y = 200. + ((i * 13) % 120) as f32;
        vertices.push(PaintVertex::new(1000. * i as f32 / n as f32, y));
        vertices.push(PaintVertex::new(1000. * i as f32 / n as f32, 480.));
        if i != 0 {
            let k = i * 2;
            indices.extend([k - 2, k - 1, k, k, k - 1, k + 1]);
        }
    }
    Ok(Ribbon {
        geometry: PaintGeometry::new(vertices, indices)?,
    })
}

fn place(n: &mut Node, b: Rect) {
    for (name, value) in [
        ("x", b.x),
        ("y", b.y),
        ("width", b.width),
        ("height", b.height),
    ] {
        n.write_input(name, Length(f64::from(value)));
    }
}

fn fixture(case: &str, mounts: &mut Vec<GeometryHandle>) -> Node {
    let mut scene = Node::new(ItemKind::Window, None);
    scene.write_input("background", Color(0xf4f6fbff));
    let mut custom = |name: &str, b: Rect| {
        let mut item = Node::new(ItemKind::CustomItem, None);
        let handle = GeometryHandle::default();
        item.set_geometry_handle(&handle);
        mounts.push(handle);
        item.write_input("implementation", name);
        item.write_input("revision", 0_i64);
        place(&mut item, b);
        item
    };
    match case {
        "rectangles" => {
            for i in 0..1000 {
                let mut n = Node::new(ItemKind::Rectangle, None);
                place(
                    &mut n,
                    Rect::new((i % 40 * 25) as f32, (i / 40 * 20) as f32, 22., 17.),
                );
                n.write_input("background", Color(0x358e78ff));
                scene.push_child(n);
            }
        }
        "mixed" => {
            for i in 0..20 {
                let y = i as f32 * 24.;
                for j in 0..16 {
                    let mut n = Node::new(ItemKind::Rectangle, None);
                    place(&mut n, Rect::new((j * 14) as f32, y, 12., 18.));
                    n.write_input("background", Color(0x3f5c94ff));
                    scene.push_child(n);
                }
                scene.push_child(custom("mixed-fills", Rect::new(240., y, 256., 20.)));
            }
        }
        "page-small" | "page-wide" | "page-tint" => {
            let mut pager = Node::new(ItemKind::PageIndicator, None);
            place(&mut pager, Rect::new(0., 0., 1024., 32.));
            pager.write_input("count", if case != "page-small" { 64i64 } else { 7i64 });
            pager.write_input("interactive", true);
            pager.write_input("current-index", 0i64);
            scene.push_child(pager);
        }
        "dashboard" | "terminal" | "terminal-forced" => {
            let rows = if case == "dashboard" { 4 } else { 18 };
            for i in 0..30 * rows {
                let mut label = Node::new(ItemKind::Label, None);
                place(
                    &mut label,
                    Rect::new((i % 30 * 37) as f32, (i / 30 * 18) as f32, 36., 18.),
                );
                label.write_input("text", format!("{:02}.{:01}", i % 100, i % 10));
                label.write_input("font-size", Length(11.));
                label.write_input("color", Color(0x213242ff));
                scene.push_child(label);
            }
            scene.push_child(custom(
                "stock-chart",
                Rect::new(12., (12 + rows * 18) as f32, 1000., 500.),
            ));
        }
        "sparse" | "point" | "dense" => {
            let mut n = custom("edit-ribbon", Rect::new(12., 6., 1000., 500.));
            n.write_input("data", case.to_owned());
            scene.push_child(n);
        }
        "active" => {
            let mut n = custom("stock-chart", Rect::new(12., 6., 1000., 500.));
            n.write_input("data", "active");
            scene.push_child(n);
        }
        "tint" => {
            scene.push_child(custom("ribbon", Rect::new(12., 6., 1000., 500.)));
        }
        _ => {
            scene.push_child(custom("stock-chart", Rect::new(12., 6., 1000., 500.)));
        }
    }
    scene
}

fn area(work: WindowDamage, width: u32, height: u32) -> u64 {
    match work {
        WindowDamage::Full => u64::from(width * height),
        WindowDamage::Unchanged => 0,
        WindowDamage::Partial { width, height, .. } => u64::from(width * height),
        WindowDamage::PartialRegions(regions) => regions
            .rectangles()
            .iter()
            .map(|r| u64::from(r.width * r.height))
            .sum(),
    }
}

fn times(mut values: Vec<u128>) -> [u128; 2] {
    values.sort_unstable();
    [
        values[values.len() / 2],
        values[(values.len() * 95).div_ceil(100) - 1],
    ]
}

#[test]
#[ignore = "manual mixed primitive and retained drawing regression"]
fn retained_drawing_work() -> Result<()> {
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let gpu_dir = std::env::var_os("XRACK_PAINT_GPU_CSV").map(std::path::PathBuf::from);
    if let Some(folder) = &gpu_dir {
        std::fs::create_dir_all(folder)?;
    }
    let recordings = Rc::new(Cell::new(0));
    let _chart = register_custom_item(
        "stock-chart",
        Chart {
            recordings: recordings.clone(),
        },
    )?;
    let _mixed = register_custom_item("mixed-fills", Mixed)?;
    let _ribbon = register_custom_item("ribbon", ribbon(500)?)?;
    let _edit = register_custom_item("edit-ribbon", EditableRibbon(ribbon(8192)?.geometry))?;
    for case in [
        "rectangles",
        "mixed",
        "page-small",
        "page-wide",
        "page-tint",
        "tint",
        "point",
        "sparse",
        "dense",
        "candles",
        "active",
        "cursor-window",
        "cursor-auto",
        "dashboard",
        "terminal",
        "terminal-forced",
    ] {
        let (width, height) = match case {
            "dashboard" => (1120, 600),
            "terminal" | "terminal-forced" => (1120, 850),
            _ => (WIDTH, HEIGHT),
        };
        recordings.set(0);
        let mut renderer = Renderer::with_device(gpu.clone())?;
        let capture = if let Some(folder) = &gpu_dir {
            if !renderer
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY)
            {
                return Err("This adapter cannot timestamp UI render passes".into());
            }
            Some((xrack_renderer_wgpu::GpuPassCapture::default(), folder))
        } else {
            None
        };
        let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("local drawing replay"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut input = Interaction::default();
        let mut mounts = Vec::new();
        let mut scene = fixture(case, &mut mounts);
        let layout = Rc::new(renderer.layout_with_input(
            &scene,
            Size::new(width as f32, height as f32),
            &input,
        ));
        let window = matches!(
            case,
            "cursor-window" | "cursor-auto" | "dashboard" | "terminal" | "terminal-forced"
        );
        renderer.set_window_damage_forced(matches!(case, "cursor-window" | "terminal-forced"));
        let transitions = StackTransitions::default();
        let mut submit = Vec::new();
        let mut total = Vec::new();
        let mut damage = 0;
        let mut start = None;
        let mut first = 0;
        for i in 0..WARM + FRAMES {
            if i == WARM {
                start = Some((
                    renderer.subtree_geometry_stats(),
                    renderer.paint_node_stats(),
                    renderer.rectangle_batch_draws(),
                    renderer.stream_uploads(),
                    recordings.get(),
                ));
            }
            if let Some((profile, _)) = &capture {
                profile.sample(&mut renderer, (i + 1).saturating_sub(WARM) as u64, 1);
            }
            let now = Instant::now();
            match case {
                "rectangles" => {
                    scene.children_mut()[i].write_input("background", Color(0x4870cfff));
                }
                "page-tint" => {
                    scene.children_mut()[0].write_input(
                        "color",
                        Color(if i % 2 == 0 { 0xab542eff } else { 0x245f8dff }),
                    );
                }
                "page-small" | "page-wide" => {
                    let g =
                        PageIndicatorGeometry::new(&scene.children[0], layout.children[0].bounds)
                            .ok_or("no markers")?;
                    let point = g.markers().nth(1 + i % 5).ok_or("missing marker")?.center;
                    input.pointer_move(&scene, &layout, point);
                    assert!(input.page_marker_hovered(&[0], 1 + i % 5));
                }
                "mixed" => {
                    for item in scene.children_mut().iter_mut().skip(16).step_by(17) {
                        item.write_input("revision", i as i64);
                    }
                }
                _ => {
                    scene
                        .children_mut()
                        .last_mut()
                        .unwrap()
                        .write_input("revision", i as i64);
                }
            }
            let work = if window {
                renderer.draw_window_prepared(&scene, &layout, &target, 1., &input, &transitions)?
            } else {
                renderer.draw_with_layout(&scene, &layout, &target, 1., &input)?;
                WindowDamage::Full
            };
            let encoded = now.elapsed().as_nanos();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
            let elapsed = now.elapsed().as_nanos();
            if capture.is_some() {
                renderer.poll_viewport_gpu_timing();
            }
            if i == 0 {
                first = elapsed;
            }
            if i >= WARM {
                submit.push(encoded);
                total.push(elapsed);
                damage += area(work, width, height);
            }
        }
        if let Some((profile, folder)) = capture {
            renderer.poll_viewport_gpu_timing();
            profile.write_ui_csv(std::fs::File::create(folder.join(format!("{case}.csv")))?)?;
        }
        let (meshes, nodes, draws, stream, records) = start.ok_or("missing warmup")?;
        let m = renderer.subtree_geometry_stats();
        let n = renderer.paint_node_stats();
        let batches = renderer.rectangle_batch_draws() - draws;
        let uploaded = renderer.stream_uploads();
        let image =
            renderer.snapshot_prepared(&scene, (*layout).clone(), width, height, 1., &input)?;
        let mut hash = DefaultHasher::new();
        image.rgba.hash(&mut hash);
        println!(
            "{}",
            serde_json::json!({
                "case":case,"adapter":renderer.adapter.get_info().name,"frames":FRAMES,"first_ns":first,
                "cpu_ns":times(submit),"total_ns":times(total),"pixels":hash.finish(),
                "damage":damage,"paths":n.path_builds-nodes.path_builds,"batches":batches,
                "uploads":m.mesh_uploads-meshes.mesh_uploads,"mesh_bytes":m.mesh_bytes-meshes.mesh_bytes,
                "mesh_patch":m.mesh_patch_bytes-meshes.mesh_patch_bytes,"mesh_writes":m.mesh_writes-meshes.mesh_writes,"mesh_builds":n.mesh_builds-nodes.mesh_builds,
                "stream_bytes":uploaded.copied_vertex_bytes+uploaded.mapped_vertex_bytes-stream.copied_vertex_bytes-stream.mapped_vertex_bytes,
                "fills":n.collected_fills-nodes.collected_fills,"records":recordings.get()-records,
                "prepared_patch":n.mesh_patches-nodes.mesh_patches,
                "packed_vertices":n.packed_vertices-nodes.packed_vertices,
                "packed":n.packed_fills-nodes.packed_fills,"retained":n.retained_fills-nodes.retained_fills,
                "local_barriers":n.local_barriers-nodes.local_barriers,
                "reused_parts":n.reused_parts-nodes.reused_parts,"recorded_parts":n.recorded_parts-nodes.recorded_parts,
                "removed_parts":n.removed_parts-nodes.removed_parts,
            })
        );
    }
    Ok(())
}
