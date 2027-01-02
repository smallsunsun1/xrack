//! Compare retained local commands with a fresh, non-batched renderer.
use super::{Harness, TestResult};
use paint_fixtures::{device, place};
use std::{cell::Cell, rc::Rc};
use xrack_layout::{Interaction, Point, Size};
use xrack_renderer_wgpu::{Renderer, WindowDamage};
use xrack_runtime::{
    Color, CustomItem, CustomItemDrawing, CustomItemRect as Rect, GeometryHandle, ItemKind, Node,
    PaintNode, PaintNodeContext, register_custom_item,
};

fn harness(scale: f32) -> TestResult<Harness> {
    let gpu = device()?;
    let mut fast = Renderer::with_device(gpu.clone())?;
    fast.set_window_damage_forced(true);
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_subtree_geometry_enabled(false);
    reference.set_rectangle_optimization_enabled(false);
    reference.set_display_batching_enabled(false);
    Ok(Harness {
        incremental: fast,
        reference,
        width: (200. * scale) as u32,
        height: (112. * scale) as u32,
        scale,
        format: wgpu::TextureFormat::Rgba8Unorm,
        sample: Default::default(),
    })
}

#[derive(PartialEq, Eq)]
enum Region {
    Plot,
    Cursor,
}
struct Plot(Rc<Cell<usize>>);
impl CustomItem for Plot {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let mut p = cx.parts(node);
        p.retain_part(Region::Plot, cx.revision / 10, |layer| {
            self.0.set(self.0.get() + 1);
            for i in 0..80 {
                let y = 10. + (i * 17 % 31) as f32;
                layer.fill(
                    Rect::new(i as f32 * 2., y, 2., 30.),
                    if i % 2 == 0 {
                        Color(0xff8844ff)
                    } else {
                        Color(0x087641ff)
                    },
                );
            }
        });
        if cx.revision % 4 != 0 {
            p.retain_part(Region::Cursor, cx.revision, |layer| {
                layer.fill(
                    Rect::new((cx.revision * 9 % 155) as f32, 0., 1., 80.),
                    Color(0x000000ff),
                );
                layer.fill(
                    Rect::new(0., (cx.revision * 7 % 74) as f32, 160., 1.),
                    Color(0x132952ff),
                );
            });
        }
        p.finish().unwrap();
    }
}

fn plot(handle: &GeometryHandle, name: &'static str) -> Node {
    let mut item = Node::builder(ItemKind::CustomItem, Some("chart"))
        .input("implementation", name)
        .build();
    item.set_geometry_handle(handle);
    place(&mut item, 16., 12., 160., 80.);
    item
}

fn pixels(work: WindowDamage) -> u32 {
    match work {
        WindowDamage::Full => u32::MAX,
        WindowDamage::Partial { width, height, .. } => width * height,
        WindowDamage::PartialRegions(regions) => regions
            .rectangles()
            .iter()
            .map(|r| r.width * r.height)
            .sum(),
        WindowDamage::Unchanged => 0,
    }
}

#[test]
fn moving_and_removing_a_cursor_restores_the_underlying_series() -> TestResult {
    let calls = Rc::new(Cell::new(0));
    let _definition = register_custom_item("retained-chart", Plot(calls.clone()))?;
    for (scale, focusable) in [(1., true), (2., false)] {
        calls.set(0);
        let mut h = harness(scale)?;
        let input = Interaction::default();
        let handle = GeometryHandle::default();
        let mut chart = plot(&handle, "retained-chart");
        chart.write_input("focusable", focusable);
        let mut scene = Node::builder(ItemKind::Window, None)
            .input("background", Color(0xeeeeeeff))
            .child(chart)
            .build();
        let layout = Rc::new(h.incremental.layout_with_input(
            &scene,
            Size::new(200., 112.),
            &input,
        ));
        let mut last = None;
        for step in 0..=11i64 {
            scene.children_mut()[0].write_input("revision", step);
            let (work, image) = h.compare_prepared(&scene, &layout, &input, true)?;
            if let Some(previous) = last {
                assert!(previous != image);
            }
            last = Some(image);
            if step > 0 && step != 10 {
                let want = if step % 4 == 0 || step % 4 == 1 {
                    239
                } else {
                    476
                };
                assert_eq!(
                    pixels(work),
                    want * (scale as u32).pow(2),
                    "step {step}: {work:?}"
                );
            }
            assert_eq!(calls.get(), 1 + step as usize / 10);
        }
        let stats = h.incremental.paint_node_stats();
        assert!(
            stats.prepared_updates >= 10 && stats.recorded_parts >= 11 && stats.removed_parts >= 2,
            "{stats:?}"
        );
        let changed = GeometryHandle::default();
        scene.children_mut()[0].set_geometry_handle(&changed);
        h.compare_prepared(&scene, &layout, &input, true)?;
        assert_eq!(calls.get(), 3);
        // A half-pixel placement and group opacity must safely leave the
        // retained rectangle path without keeping the previous cursor.
        scene.children_mut()[0].write_input("opacity", 0.5);
        place(&mut scene.children_mut()[0], 16.5, 12., 160., 80.);
        h.compare(&scene, &input, true)?;
    }
    Ok(())
}

struct Strip;
impl CustomItem for Strip {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, p: &mut PaintNode) {
        p.clear();
        p.fill(Rect::new(-4., 0., 104., 68.), Color(0x227766ff));
        p.push(CustomItemDrawing::Polyline {
            points: vec![[0., 32.], [160., 60.]],
            width: 5.,
            color: Color(0x071124ff),
        });
        p.fill(
            Rect::new(80., 20., 64., 56.),
            Color(if cx.revision == 0 {
                0xff472980
            } else {
                0x7534a9bf
            }),
        );
        p.fill(Rect::new(114.25, 24.5, 43.5, 16.), Color(0xa5bbd0ff));
        p.fill(Rect::new(136., 12., 29., 28.), Color(0x90c25eff));
    }
}

#[test]
fn mixed_fills_keep_their_place_between_paths_and_siblings() -> TestResult {
    let _definition = register_custom_item("mixed-retained-test", Strip)?;
    let mut h = harness(1.)?;
    let input = Interaction::default();
    let handle = GeometryHandle::default();
    let mut earlier = Node::new(ItemKind::Rectangle, None);
    place(&mut earlier, 9., 5., 172., 97.);
    earlier.write_input("background", Color(0xeeb842ff));
    let mut later = Node::new(ItemKind::Rectangle, None);
    place(&mut later, 156., 34., 33., 29.);
    later.write_input("background", Color(0xb6657780));
    let mut root = Node::builder(ItemKind::Window, None)
        .child(earlier)
        .child(plot(&handle, "mixed-retained-test"))
        .child(later)
        .build();
    let mut prior = None;
    for step in 0..3i64 {
        let item = &mut root.children_mut()[1];
        item.write_input("revision", step);
        if step == 2 {
            item.write_input("transform-rotation", 7.5);
        }
        let (_, image) = h.compare(&root, &input, true)?;
        if let Some(before) = prior {
            assert!(before != image);
        }
        prior = Some(image);
    }
    let stats = h.incremental.paint_node_stats();
    assert!(
        stats.local_barriers >= 2 && stats.collected_fills >= 3,
        "{stats:?}"
    );
    assert!(
        stats.barrier_reasons.path > 0 && stats.barrier_reasons.coverage > 0,
        "{stats:?}"
    );
    Ok(())
}

#[test]
fn long_local_fills_join_adjacent_squares_without_crossing_other_draws() -> TestResult {
    struct Columns;
    impl CustomItem for Columns {
        fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
            node.clear();
            let count = match cx.revision {
                0 => 63,
                1 => 64,
                _ => 80,
            };
            for i in 0..count {
                if i == 72 && cx.revision == 4 {
                    node.push(CustomItemDrawing::Polyline {
                        points: vec![[0., 8.], [160., 40.]],
                        width: 3.,
                        color: Color(0x172638ff),
                    });
                }
                if i == 72 && cx.revision == 5 {
                    node.push(CustomItemDrawing::Text {
                        origin: [115., 10.],
                        text: "total".into(),
                        size: 17.,
                        color: Color(0xf7f4ffff),
                    });
                }
                let x = if cx.revision == 3 && i == 72 {
                    i as f32 * 2. + 0.25
                } else {
                    i as f32 * 2.
                };
                let ink = if i % 2 == 0 { 0x146473ff } else { 0xde612fff };
                node.fill(Rect::new(x, 4., 2., 53.), Color(ink));
            }
        }
    }

    let _definition = register_custom_item("local-columns", Columns)?;
    let handles = [GeometryHandle::default(), GeometryHandle::default()];
    let mut under = Node::new(ItemKind::Rectangle, None);
    place(&mut under, 10., 6., 180., 94.);
    under.write_input("background", Color(0xefd492ff));
    let mut upper = plot(&handles[1], "local-columns");
    place(&mut upper, 26., 22., 160., 80.);
    let mut over = Node::new(ItemKind::Rectangle, None);
    place(&mut over, 54., 30., 88., 41.);
    over.write_input("background", Color(0x98466280));
    let mut scene = Node::builder(ItemKind::Window, None)
        .child(under)
        .child(plot(&handles[0], "local-columns"))
        .child(upper)
        .child(over)
        .build();
    let input = Interaction::default();
    let mut h = harness(1.)?;
    for step in 0..=5_i64 {
        for index in [1, 2] {
            scene.children_mut()[index].write_input("revision", step);
        }
        if step == 4 {
            scene.children_mut()[3].write_input("border-radius", xrack_runtime::Length(12.));
        }
        let batches = h.incremental.rectangle_batch_draws();
        let fills = h.incremental.paint_node_stats().collected_fills;
        let got = h.incremental.snapshot(&scene, 200, 112, 1., &input)?;
        let expected = h.reference.snapshot(&scene, 200, 112, 1., &input)?;
        assert!(
            got.rgba == expected.rgba,
            "local fills changed order at step {step}"
        );
        if step <= 2 {
            let count = [63, 64, 80][step as usize];
            assert_eq!(
                h.incremental.paint_node_stats().collected_fills - fills,
                2 * count
            );
            assert_eq!(h.incremental.rectangle_batch_draws() - batches, 1);
        }
    }
    let barriers = h.incremental.paint_node_stats().barrier_reasons;
    assert!(
        barriers.coverage > 0 && barriers.path > 0 && barriers.text > 0,
        "{barriers:?}"
    );
    Ok(())
}

#[test]
fn page_markers_keep_unaffected_paths_and_match_uncached_pixels() -> TestResult {
    let mut h = harness(1.)?;
    let mut input = Interaction::default();
    let mut pager = Node::builder(ItemKind::PageIndicator, None)
        .input("interactive", true)
        .input("count", 7i64)
        .input("current-index", 0i64)
        .build();
    place(&mut pager, 0., 0., 200., 40.);
    let mut root = Node::builder(ItemKind::Window, None).child(pager).build();
    let layout = Rc::new(
        h.incremental
            .layout_with_input(&root, Size::new(200., 112.), &input),
    );
    let geom =
        xrack_layout::PageIndicatorGeometry::new(&root.children[0], layout.children[0].bounds)
            .unwrap();
    for marker in geom.markers().skip(1) {
        input.pointer_move(&root, &layout, marker.center);
        let previous = h.incremental.paint_node_stats();
        let actual =
            h.incremental
                .snapshot_prepared(&root, (*layout).clone(), 200, 112, 1., &input)?;
        let expected =
            h.reference
                .snapshot_prepared(&root, (*layout).clone(), 200, 112, 1., &input)?;
        assert!(actual.rgba == expected.rgba);
        if marker.index > 1 {
            assert!(h.incremental.paint_node_stats().path_builds - previous.path_builds <= 2);
        }
    }
    let prior = h.incremental.paint_node_stats();
    root.children_mut()[0].write_input("current-color", Color(0x147554ff));
    let actual = h
        .incremental
        .snapshot_prepared(&root, (*layout).clone(), 200, 112, 1., &input)?;
    assert_eq!(
        h.incremental.paint_node_stats().path_builds,
        prior.path_builds
    );
    input.pointer_move(&root, &layout, Point { x: 0., y: 80. });
    let mut rtl = root;
    rtl.children_mut()[0].write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    rtl.children_mut()[0].write_input("count", 128i64);
    rtl.children_mut()[0].write_input("current-index", 66i64);
    let (_, changed) = h.compare(&rtl, &input, true)?;
    assert!(actual.rgba != changed);
    rtl.children_mut()[0].write_input("enabled", false);
    h.compare(&rtl, &input, true)?;
    rtl.children_mut()[0].write_input("count", 0i64);
    h.compare(&rtl, &input, true)?;
    Ok(())
}

use std::cell::RefCell;
use xrack_runtime::{PaintGeometry, PaintVertex};

struct Surface {
    geometry: Rc<RefCell<PaintGeometry>>,
    rebuild: bool,
}

impl CustomItem for Surface {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let geometry = self.geometry.borrow();
        let draw = if self.rebuild {
            PaintGeometry::new(geometry.vertices().to_vec(), geometry.indices().to_vec()).unwrap()
        } else {
            geometry.clone()
        };
        node.clear();
        node.mesh(
            draw,
            Color(if cx.revision == 1 {
                0xa1567cff
            } else {
                0x1f8963ff
            }),
        );
    }
}

#[test]
fn a_cold_large_mesh_streams_once_before_displacing_a_resident_mesh() -> TestResult {
    fn surface(width: f32) -> TestResult<Surface> {
        // Two individually admissible geometry streams cannot coexist
        // inside the eight MiB cache. Only the first triangle is visible.
        let mut vertices = vec![PaintVertex::new(8., 8.); 110_000];
        vertices[0] = PaintVertex::new(4., 4.);
        vertices[1] = PaintVertex::new(width, 4.);
        vertices[2] = PaintVertex::new(4., 76.);
        Ok(Surface {
            geometry: Rc::new(RefCell::new(PaintGeometry::new(vertices, vec![0, 1, 2])?)),
            rebuild: false,
        })
    }
    let _a = register_custom_item("mesh-pressure-a", surface(153.)?)?;
    let _b = register_custom_item("mesh-pressure-b", surface(73.)?)?;
    let handles = [GeometryHandle::default(), GeometryHandle::default()];
    let scenes = ["mesh-pressure-a", "mesh-pressure-b"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            Node::builder(ItemKind::Window, None)
                .child(plot(&handles[i], name))
                .build()
        })
        .collect::<Vec<_>>();
    let gpu = device()?;
    let input = Interaction::default();
    let mut expected = Vec::new();
    for scene in &scenes {
        let mut fresh = Renderer::with_device(gpu.clone())?;
        expected.push(fresh.snapshot(scene, 192, 104, 1., &input)?.rgba);
    }
    assert!(expected[0] != expected[1]);
    let mut cached = Renderer::with_device(gpu)?;
    for (step, index) in [0, 1, 0, 1, 1].into_iter().enumerate() {
        let before = cached.subtree_geometry_stats();
        let actual = cached.snapshot(&scenes[index], 192, 104, 1., &input)?;
        let after = cached.subtree_geometry_stats();
        assert!(
            actual.rgba == expected[index],
            "pressure changed pixels at step {step}"
        );
        assert_eq!(
            after.admission_deferrals - before.admission_deferrals,
            u64::from(step == 1),
            "step {step} {after:?}"
        );
        assert_eq!(
            after.mesh_uploads - before.mesh_uploads,
            u64::from(matches!(step, 0 | 1 | 3)),
            "step {step} {after:?}"
        );
        assert!(after.resident_bytes <= 8 * 1024 * 1024);
    }
    Ok(())
}

#[test]
fn sparse_vertex_color_and_index_updates_match_fresh_meshes_on_two_devices() -> TestResult {
    let mut vertices = vec![PaintVertex::new(30., 10.); 1024];
    vertices[0] = PaintVertex::new(5., 4.);
    vertices[1] = PaintVertex::new(154., 4.);
    vertices[2] = PaintVertex::new(5., 76.);
    vertices[1023] = PaintVertex::new(154., 76.);
    let original = PaintGeometry::new(vertices, vec![0, 1, 2, 2, 1, 1023])?;
    let geometry = Rc::new(RefCell::new(original.clone()));
    let _a = register_custom_item(
        "sparse-series",
        Surface {
            geometry: geometry.clone(),
            rebuild: false,
        },
    )?;
    let _b = register_custom_item(
        "full-series",
        Surface {
            geometry: geometry.clone(),
            rebuild: true,
        },
    )?;
    let a = GeometryHandle::default();
    let b = GeometryHandle::default();
    let mut incremental = Node::builder(ItemKind::Window, None)
        .child(plot(&a, "sparse-series"))
        .build();
    let mut fresh = Node::builder(ItemKind::Window, None)
        .child(plot(&b, "full-series"))
        .build();
    let mut h = harness(1.)?;
    // The second device skips several revisions. Its resident mesh can be
    // older than the base used to patch the shared CPU preparation.
    let mut other = Renderer::with_device(device()?)?;
    let input = Interaction::default();
    let mut initial = Vec::new();
    let mut last = Vec::new();
    for step in 0..=8i64 {
        let mut model = geometry.borrow_mut();
        match step {
            2 => {
                model.update_vertices(0, &[PaintVertex::new(38., 4.)])?;
                model.update_vertices(1023, &[PaintVertex::new(126., 76.)])?;
            }
            3 => model.update_vertices(
                2,
                &[PaintVertex::new(5., 76.).with_color(Color(0xfb2173ff))],
            )?,
            4 => model.update_indices(2, &[3])?,
            5 => model.update_vertices(3, &[PaintVertex::new(60., 55.)])?,
            6 => *model = original.clone(),
            7 => model.update_vertices(1, &[PaintVertex::new(88., 4.)])?,
            8 => {
                *model =
                    PaintGeometry::new(original.vertices().to_vec(), original.indices().to_vec())?
            }
            _ => {}
        }
        drop(model);
        let scale = if step == 7 { 2. } else { 1. };
        let (w, hgt) = ((200. * scale) as u32, (112. * scale) as u32);
        incremental.children_mut()[0].write_input("revision", step);
        fresh.children_mut()[0].write_input("revision", step);
        let before = h.incremental.subtree_geometry_stats();
        let stats = h.incremental.paint_node_stats();
        let draw = |renderer: &mut Renderer, root: &Node| {
            let layout = renderer.layout_with_input(root, Size::new(200., 112.), &input);
            renderer.snapshot_prepared(root, layout, w, hgt, scale, &input)
        };
        let pixels = draw(&mut h.incremental, &incremental)?.rgba;
        let expected = draw(&mut h.reference, &fresh)?.rgba;
        assert!(pixels == expected, "step {step}");
        if step == 0 {
            initial = pixels.clone()
        }
        if step == 6 || step == 8 {
            assert!(pixels == initial)
        }
        assert!(pixels != last, "step {step}");
        last = pixels;
        if matches!(step, 0 | 5 | 7 | 8) {
            assert!(
                draw(&mut other, &incremental)?.rgba == expected,
                "skipped to {step}"
            );
        }
        let after = h.incremental.subtree_geometry_stats();
        let records = h.incremental.paint_node_stats();
        if step == 1 {
            assert_eq!(after.mesh_patch_bytes, before.mesh_patch_bytes);
            assert_eq!(records.mesh_builds, stats.mesh_builds);
        }
        if (2..=5).contains(&step) {
            assert_eq!(after.mesh_uploads, before.mesh_uploads);
            assert_eq!(records.mesh_patches - stats.mesh_patches, 1);
            assert_eq!(
                records.packed_vertices - stats.packed_vertices,
                match step {
                    2 => 2,
                    4 => 0,
                    _ => 1,
                }
            );
        }
        if step == 2 {
            assert_eq!(after.mesh_patch_bytes - before.mesh_patch_bytes, 8);
        }
        if step == 4 {
            assert_eq!(after.mesh_patch_bytes - before.mesh_patch_bytes, 4);
        }
    }
    Ok(())
}

use xrack_runtime::{Brush, GradientStop, Length, PaintBorder, RectPaint};
fn panel(step: i64) -> RectPaint {
    let mut desc = RectPaint::solid(Rect::new(0., 0., 80., 48.), Color(0xd18335ff));
    if step > 0 {
        desc.radii = if step == 1 {
            [7.; 4]
        } else {
            [9., 50., 16., 18.]
        };
    }
    let stops = [
        GradientStop {
            offset: 0.,
            color: Color(0x298073ff),
        },
        GradientStop {
            offset: 1.,
            color: Color(0xcf8f47c0),
        },
    ];
    if step > 1 {
        desc.fill = if step == 2 {
            Brush::Radial {
                stops: stops.into(),
            }
        } else {
            Brush::Linear {
                angle_degrees: 38.,
                stops: stops.into(),
            }
        };
    }
    if step > 2 {
        desc.border = Some(PaintBorder {
            width: if step == 3 { 3. } else { 55. },
            brush: Brush::Solid(Color(0x671775ff)),
        });
    }
    desc
}

struct Panel;
impl CustomItem for Panel {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, paint: &mut PaintNode) {
        paint.clear();
        paint.rect(panel(cx.revision));
    }
}

#[test]
fn rectangle_native_and_custom_render_share_background_and_border_order() -> TestResult {
    let _panel = register_custom_item("panel-test", Panel)?;
    let _immediate = xrack_renderer_wgpu::register_geometry("immediate-panel", |cx| {
        vec![panel(cx.revision).into()]
    })?;
    let mut h = harness(1.)?;
    let input = Interaction::default();
    let handle = GeometryHandle::default();
    let mut native = plot(&handle, "panel-test");
    let mut immediate = Node::builder(ItemKind::CustomRender, None)
        .input("renderer", "immediate-panel")
        .build();
    let mut solid = Node::new(ItemKind::Rectangle, None);
    for scale in [1., 1.5, 2.] {
        for step in 0..=4i64 {
            let desc = panel(step);
            solid.write_input("background", desc.fill);
            for (key, radius) in [
                "border-top-left-radius",
                "border-top-right-radius",
                "border-bottom-right-radius",
                "border-bottom-left-radius",
            ]
            .into_iter()
            .zip(desc.radii)
            {
                solid.write_input(key, Length(radius.into()));
            }
            if let Some(border) = desc.border {
                solid.write_input("border-width", Length(border.width.into()));
                solid.write_input("border-color", border.brush);
            } else {
                solid.remove_input("border-color");
                solid.remove_input("border-width");
            }
            native.write_input("revision", step);
            immediate.write_input("revision", step);
            for offset in [10., 10.5] {
                let scene = |item: &mut Node| {
                    place(item, offset, 6., 80., 48.);
                    let mut root = Node::builder(ItemKind::Window, None)
                        .input("background", Color(0xedeff1ff))
                        .child(item.clone())
                        .build();
                    let mut overlay = Node::builder(ItemKind::Rectangle, None)
                        .input("background", Color(0x8162dd80))
                        .build();
                    place(&mut overlay, 75., 4., 20., 20.);
                    root.push_child(overlay);
                    root
                };
                let draw = |renderer: &mut Renderer, item: &mut Node| {
                    renderer.snapshot(
                        &scene(item),
                        (120. * scale) as u32,
                        (64. * scale) as u32,
                        scale,
                        &input,
                    )
                };
                let expected = draw(&mut h.reference, &mut solid)?.rgba;
                for (name, source) in [("native", &mut native), ("custom-render", &mut immediate)] {
                    let actual = draw(&mut h.incremental, source)?.rgba;
                    if let Some(index) = actual.iter().zip(&expected).position(|(a, b)| a != b) {
                        panic!(
                            "{name} step {step} scale {scale} x={offset}: byte {index} differs, {} != {}",
                            actual[index], expected[index]
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn many_equal_keys_stay_local_to_their_mount_and_reordering_preserves_coverage() -> TestResult {
    struct Tile;
    impl CustomItem for Tile {
        fn update_paint_node(&self, cx: PaintNodeContext<'_>, out: &mut PaintNode) {
            let mut p = cx.parts(out);
            for key in if cx.revision % 2 == 0 {
                [0u8, 1]
            } else {
                [1, 0]
            } {
                p.retain_part(key, (), |layer| {
                    let (x, tint) = if key == 0 {
                        (0., Color(0x30a86fff))
                    } else {
                        (3., Color(0xdf624bff))
                    };
                    layer.fill(Rect::new(x, 1., 9., 8.), tint);
                });
            }
            p.finish().unwrap();
        }
    }
    let _tile = register_custom_item("retained-z-test", Tile)?;
    let mut h = harness(1.)?;
    let input = Interaction::default();
    let handles: Vec<_> = (0..10).map(|_| GeometryHandle::default()).collect();
    let mut root = Node::builder(ItemKind::Window, None)
        .input("background", Color(0x13243dff))
        .build();
    for (i, handle) in handles.iter().enumerate() {
        let mut tile = plot(handle, "retained-z-test");
        place(&mut tile, 6. + i as f32 * 18., 12., 16., 12.);
        root.push_child(tile);
    }
    let layout = Rc::new(
        h.incremental
            .layout_with_input(&root, Size::new(200., 112.), &input),
    );
    let (_, initial) = h.compare_prepared(&root, &layout, &input, true)?;
    for i in [9, 1, 5, 0] {
        root.children_mut()[i].write_input("revision", 1_i64);
        let (work, after) = h.compare_prepared(&root, &layout, &input, true)?;
        assert!(after != initial);
        assert_eq!(pixels(work), 12 * 8, "changed tile {i}: {work:?}");
        let pixel = (16 * 200 + 6 + i * 18 + 5) * 4;
        assert_eq!(&after[pixel..pixel + 4], &[0x30, 0xa8, 0x6f, 0xff]);
    }
    for i in [0, 5, 1, 9] {
        root.children_mut()[i].write_input("revision", 2_i64);
    }
    let (_, restored) = h.compare_prepared(&root, &layout, &input, true)?;
    assert!(restored == initial);
    Ok(())
}
