//! Scenes shared by pixel regressions and opt-in renderer measurements.
use xrack_layout::Size;
use xrack_renderer_wgpu::{RenderDevice, Renderer};
use xrack_runtime::{
    Color, CustomItem, GeometryHandle, ItemKind, Length, Node, PaintNode, PaintNodeContext,
};

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub fn dashboard_scene(columns: usize, rows: usize, overlays: bool) -> Node {
    use xrack_runtime::Color;
    let place = |kind, bounds: [f64; 4]| {
        let mut node = Node::new(kind, None);
        for (name, value) in ["x", "y", "width", "height"].into_iter().zip(bounds) {
            node.write_input(name, Length(value));
        }
        node
    };
    let mut panel = place(
        ItemKind::Rectangle,
        [0.0, 0.0, columns as f64 * 15.0, rows as f64 * 8.0],
    );
    panel.write_input("background", Color(0xf4f4f9ff));
    panel.write_input("clip", true);
    for index in 0..columns * rows {
        let x = (index % columns * 15 + 2) as f64;
        let y = (index / columns * 8 + 2) as f64;
        let mut tile = place(ItemKind::Rectangle, [x, y, 12.0, 5.0]);
        tile.write_input(
            "background",
            Color([0x6484a0ff, 0x759da6ff, 0x251c42ff, 0x5681a9ff][index % 4]),
        );
        tile.mark_paint_only_background();
        panel.push_child(tile);
    }
    if overlays {
        let mut card = place(ItemKind::Rectangle, [188.0, 1.0, 105.0, 33.0]);
        card.write_input("background", Color(0x345989a0));
        card.write_input("border-radius", Length(5.0));
        let mut shade = place(ItemKind::Rectangle, [210.0, 10.0, 104.0, 28.0]);
        shade.write_input("background", Color(0xffb74277));
        let mut label = place(ItemKind::Label, [193.0, 1.0, 120.0, 18.0]);
        label.write_input("text", "Rendering status".to_owned());
        label.write_input("font-size", Length(12.0));
        label.write_input("color", Color(0x342259ff));
        panel.extend_children([card, shade, label]);
    }
    let mut scene = Node::new(ItemKind::Window, None);
    scene.write_input("background", Color(0xffffffff));
    scene.push_child(panel);
    scene
}

pub fn device() -> TestResult<RenderDevice> {
    Ok(pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?)
}

pub fn place(node: &mut Node, x: f32, y: f32, w: f32, h: f32) {
    for (key, n) in [("x", x), ("y", y), ("width", w), ("height", h)] {
        node.write_input(key, Length(f64::from(n)));
    }
}

pub struct Badge;

pub fn tiles(clips: bool, handles: &[GeometryHandle]) -> Node {
    let mut scene = Node::new(ItemKind::Window, None);
    scene.write_input("background", Color(0xffffffff));
    for (i, handle) in handles.iter().enumerate() {
        let mut badge = Node::new(ItemKind::CustomItem, None);
        badge.set_geometry_handle(handle);
        badge.write_input("implementation", "bench-badge".to_owned());
        let x = (i % 16 * 32 + 2) as f32;
        let y = (i / 16 * 32 + 2) as f32;
        if clips {
            place(&mut badge, -4., -4., 28., 28.);
            for width in [20., 24., 28.] {
                let mut clip = Node::new(ItemKind::Rectangle, None);
                clip.write_input("clip", true);
                place(&mut clip, 2., 2., width, width);
                clip.push_child(badge);
                badge = clip;
            }
        }
        place(&mut badge, x, y, 28., 28.);
        scene.push_child(badge);
    }
    scene
}

pub fn frame_target(renderer: &Renderer) -> wgpu::Texture {
    renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("retained node fixture"),
        size: wgpu::Extent3d {
            width: 512,
            height: 288,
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
    })
}

pub fn moving_group(angle: f64, zoom: f64, shift: f32, columns: usize) -> Node {
    let mut scene = Node::new(ItemKind::Window, None);
    scene.write_input("background", Color(0x102030ff));
    let mut group = Node::new(ItemKind::Rectangle, None);
    place(&mut group, 132. + shift, 68., 224., 144.);
    group.write_input("transform-rotation", angle);
    group.write_input("transform-scale", zoom);
    group.write_input("background", Color(0x183645ff));
    for i in 0..columns {
        let mut tile = Node::new(ItemKind::Rectangle, None);
        place(
            &mut tile,
            12. + (i % 10) as f32 * 20.,
            10. + (i / 10) as f32 * 20.,
            14.,
            14.,
        );
        tile.write_input(
            "background",
            Color(if i % 2 == 0 { 0x18c0aaff } else { 0xdc465599 }),
        );
        group.push_child(tile);
    }
    scene.push_child(group);
    scene
}

pub fn mixed_icon(inverted: bool) -> TestResult<xrack_runtime::Image> {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let accent = (x < 8) ^ (y < 8) ^ inverted;
            rgba.extend_from_slice(if accent {
                &[24, 192, 170, 255]
            } else {
                &[235, 117, 74, 255]
            });
        }
    }
    Ok(xrack_runtime::Image::Loaded(
        xrack_runtime::LoadedImage::from_rgba8([16, 16], rgba).ok_or("bad test icon")?,
    ))
}

pub fn mixed_group() -> TestResult<Node> {
    let mut scene = Node::new(ItemKind::Window, None);
    scene.write_input("background", Color(0x102030ff));
    let mut group = Node::new(ItemKind::Rectangle, None);
    place(&mut group, 12., 16., 464., 256.);
    group.write_input("background", Color(0x183645ff));
    let icon = mixed_icon(false)?;
    for i in 0..24 {
        let x = 8. + (i % 3) as f32 * 152.;
        let y = 6. + (i / 3) as f32 * 31.;
        let mut image = Node::new(ItemKind::Image, None);
        place(&mut image, x, y + 4., 16., 16.);
        image.write_input("source", icon.clone());
        let mut label = Node::new(ItemKind::Text, None);
        place(&mut label, x + 24., y, 118., 24.);
        label.write_input("font-size", Length(14.));
        label.write_input("font-family", "Arial".to_owned());
        label.write_input("color", Color(0xffffffff));
        label.write_input("text", format!("Sensor {i:02}"));
        group.extend_children([image, label]);
    }
    scene.push_child(group);
    Ok(scene)
}

// Eight independent readouts on each frame. Every sampled value is new,
// even when the same panel location is visited again.
pub fn edit_many(group: &mut Node, step: usize) {
    let count = if step == 0 { 24 } else { 8 };
    for n in 0..count {
        let index = if step == 0 { n } else { 3 * n + (step - 1) % 3 };
        let value = if step == 0 {
            n
        } else {
            24 + (step - 1) * 8 + n
        };
        group.children_mut()[2 * index + 1].write_input("text", format!("Sensor {value:04}"));
    }
}

pub fn edit_translated(group: &mut Node, step: usize, bidi: bool) {
    let words = if bidi {
        [
            "حرارة",
            "מהירות",
            "A לחץ",
            "جهد V",
            "أداء",
            "מצב",
            "سرعة",
            "קו B",
        ]
    } else {
        [
            "温度",
            "東京",
            "速率",
            "서울",
            "Δείγμα",
            "Café",
            "Датчик",
            "München",
        ]
    };
    for (row, word) in words.iter().enumerate() {
        for col in 0..3 {
            if step != 0 && col != (step - 1) % 3 {
                continue;
            }
            let index = 3 * row + col;
            let value = if step == 0 {
                index
            } else {
                24 + (step - 1) * 8 + row
            };
            group.children_mut()[2 * index + 1].write_input("text", format!("{word} {value:04}"));
        }
    }
}

impl CustomItem for Badge {
    fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let tint = if ctx.revision % 2 == 1 {
            Color(0xdc281eff)
        } else {
            Color(0x2378beff)
        };
        if !node.set_color(0, tint) {
            node.fill(ctx.bounds, tint);
        }
    }
}

pub fn long_styled_text_markdown(paragraphs: usize) -> Result<String, std::fmt::Error> {
    use std::fmt::Write;
    let mut source = String::new();
    for index in 0..paragraphs {
        writeln!(
            source,
            "**{index:04}** 构建日志 · `cargo test` · [source](https://example.invalid/{index}) · שלום 🌐\n"
        )?;
    }
    Ok(source)
}

pub fn long_styled_text_scene(
    size: Size,
    paragraphs: usize,
) -> Result<xrack_runtime::Node, Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, StyledText};

    let mut document = Node::new("StyledText", None);
    document.write_input(
        "text",
        StyledText::from_markdown(&long_styled_text_markdown(paragraphs)?)?,
    );
    document.write_input("width", Length(f64::from(size.width - 40.0)));
    document.write_input("selectable", true);
    document.write_input("color", Color(0x18233dff));
    let mut scroll = Node::new("ScrollView", None);
    scroll.write_input("width", Length(f64::from(size.width)));
    scroll.write_input("height", Length(f64::from(size.height)));
    scroll.push_child(document);
    let mut scene = Node::new("Window", None);
    scene.push_child(scroll);
    Ok(scene)
}
