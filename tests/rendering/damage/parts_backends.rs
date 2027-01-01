//! Both execution engines must reproduce the non-retained painting, hit
//! target and focus while the same mounted control changes independently.
use super::{Harness, TestResult};
use paint_fixtures::device;
use std::{cell::Cell, rc::Rc};
use xrack_layout::{Interaction, LayoutNode, Point, Size};
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::{
    Color, Component, CustomItem, CustomItemDrawing, CustomItemRect as Rect, ImageAsset,
    ImageFormat, Length, LoadedImage, Node, PaintNode, PaintNodeContext, register_custom_item,
};

#[derive(PartialEq, Eq)]
enum Part {
    Plot,
    Picture,
    Caption,
    Caret,
}

struct Probe {
    images: [ImageAsset; 2],
    series: Rc<Cell<u32>>,
}

fn series(paint: &mut PaintNode) {
    for i in 0..100 {
        let y = 15. + (i * 13 % 42) as f32;
        paint.fill(Rect::new(i as f32 * 2., y, 2., 24.), Color(0x5c9e78ff));
    }
}

fn picture(paint: &mut PaintNode, image: &ImageAsset) {
    paint.push(CustomItemDrawing::Image {
        bounds: Rect::new(14., 10., 30., 30.),
        image: image.clone(),
    });
}

fn caption(paint: &mut PaintNode, total: i64) {
    paint.push(CustomItemDrawing::Text {
        origin: [45., 11.],
        text: format!("Series {total}"),
        size: 13.,
        color: Color(0x152340ff),
    });
}

fn caret(paint: &mut PaintNode, frame: i64) {
    paint.fill(
        Rect::new((frame * 11 % 190) as f32, 1., 2., 80.),
        Color(0x2b4257ff),
    );
}

impl CustomItem for Probe {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, out: &mut PaintNode) {
        let frame = cx.revision;
        let index = (frame / 3 % 2) as usize;
        let total = frame / 4;
        let visible = frame % 5 != 0;
        if cx.data == "direct" {
            out.clear();
            series(out);
            picture(out, &self.images[index]);
            caption(out, total);
            if visible {
                caret(out, frame);
            }
            return;
        }
        let mut p = cx.parts(out);
        p.retain_part(Part::Plot, (), |layer| {
            self.series.set(self.series.get() + 1);
            series(layer);
        });
        p.retain_part(Part::Picture, index, |layer| {
            picture(layer, &self.images[index])
        });
        p.retain_part(Part::Caption, total, |layer| caption(layer, total));
        if visible {
            p.retain_part(Part::Caret, frame, |layer| caret(layer, frame));
        }
        p.finish().unwrap();
    }
}

fn exercise(
    input: &mut Interaction,
    root: &Node,
    layout: &LayoutNode,
    step: i64,
) -> TestResult<Vec<usize>> {
    let point = Point { x: 189., y: 114. };
    let button = input
        .target_at(root, layout, point)
        .ok_or("missing button")?;
    let hit = button.path.clone();
    assert_eq!(
        root.at_path(&hit).and_then(Node::element_id),
        Some("confirm")
    );
    input.focus_target(root, layout, button);
    assert!(input.is_focused(&hit));
    input.pointer_move(
        root,
        layout,
        Point {
            x: 25. + 12. * (step % 7) as f32,
            y: 114.,
        },
    );
    Ok(hit)
}

#[test]
fn retained_and_fresh_painting_agree_in_aot_and_interpreter() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
    let program = xrack_interpreter::load_mlir(&compiled.mlir)?;
    let gpu = device()?;
    let series = Rc::new(Cell::new(0));
    let images = [[220, 70, 45, 255], [54, 71, 151, 255]].map(|pixel| {
        ImageAsset::Loaded(LoadedImage::new(
            ImageFormat::Rgba8,
            pixel.repeat(4),
            [2, 2],
        ))
    });
    let _registration = register_custom_item(
        "local-probe",
        Probe {
            images,
            series: series.clone(),
        },
    )?;
    for interpreted_retained in [false, true] {
        let mut generated = window_damage_ui::LocalPaintProbe::new();
        let live = program.create("LocalPaintProbe")?;
        generated.set_direct(interpreted_retained);
        live.set("direct", (!interpreted_retained).into())?;
        let mut h = Harness {
            incremental: Renderer::with_device(gpu.clone())?,
            reference: Renderer::with_device(gpu.clone())?,
            width: 240,
            height: 144,
            scale: 1.,
            format: wgpu::TextureFormat::Rgba8Unorm,
            sample: Default::default(),
        };
        h.incremental.set_window_damage_forced(true);
        let mut full = Renderer::with_device(gpu.clone())?;
        full.set_subtree_geometry_enabled(false);
        full.set_rectangle_optimization_enabled(false);
        full.set_display_batching_enabled(false);
        let (mut input, mut other) = (Interaction::default(), Interaction::default());
        let size = Size::new(240., 144.);
        series.set(0);
        for step in 0..18i64 {
            let shown = !(5..=6).contains(&step);
            let dim = (9..=10).contains(&step);
            let shift = Length(if (3..=8).contains(&step) {
                -18.
            } else if step == 12 {
                0.5
            } else {
                0.
            });
            let scale = if (13..=15).contains(&step) { 2. } else { 1. };
            let page = step % 7;
            generated.set_frame_number(step);
            generated.set_page(page);
            generated.set_shown(shown);
            generated.set_shift(shift);
            generated.set_dim(dim);
            live.set("frame-number", step.into())?;
            live.set("page", page.into())?;
            live.set("shown", shown.into())?;
            live.set("shift", shift.into())?;
            live.set("dim", dim.into())?;
            if step == 11 {
                h.incremental.trim_render_caches();
            }
            h.scale = scale;
            h.width = 240 * scale as u32;
            h.height = 144 * scale as u32;
            let (a, b) = if interpreted_retained {
                (live.render_shared(), generated.render_shared())
            } else {
                (generated.render_shared(), live.render_shared())
            };
            let layout = Rc::new(h.incremental.layout_with_input(&a, size, &input));
            let other_layout = full.layout_with_input(&b, size, &other);
            assert_eq!(
                exercise(&mut input, &a, &layout, step)?,
                exercise(&mut other, &b, &other_layout, step)?
            );
            let (_, image) = h.compare_prepared(&a, &layout, &input, true)?;
            let expected =
                full.snapshot_prepared(&b, other_layout, h.width, h.height, h.scale, &other)?;
            assert!(
                image == expected.rgba,
                "frame {step}, interpreter retained {interpreted_retained}"
            );
            if step == 2 {
                assert_eq!(series.get(), 1);
            }
        }
        assert!(series.get() >= 3 && series.get() < 12);
    }
    Ok(())
}
