mod frame_benchmark_support;

use frame_benchmark_support::{SCALE, milliseconds, offscreen_target, percentiles};
use std::{
    env,
    fmt::Write as _,
    fs,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use xrack_layout::{FrameCache, Interaction, Size};
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::{Color, Component, Length, Node, TextVerticalAlignment, TextWrap};

struct Document;

impl Component for Document {
    fn render(&self) -> Node {
        Node::hidden()
    }

    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
}

#[test]
fn wrapped_document_reflows_through_distinct_widths() -> Result<(), Box<dyn std::error::Error>> {
    const PARAGRAPHS: u32 = 289;

    let mut text = String::new();
    for paragraph in 0..PARAGRAPHS {
        text.push_str("混排文档 CJK 研发说明：");
        for word in 0..11 {
            let identifier = 17_693 * paragraph + 19_991 * word;
            write!(text, "release-{identifier:08x}-identifier ")?;
        }
        text.push_str("。\n");
    }
    benchmark_document(
        text,
        (0..73).map(|phase| (328 + 4 * phase, None)),
        "wrapped_document_distinct_widths",
        "wrapped-document-benchmark.json",
    )
    .map(|_| ())
}

#[test]
fn wrapped_document_scrolls_at_fixed_width() -> Result<(), Box<dyn std::error::Error>> {
    let mut text = String::new();
    for section in 1..=120 {
        writeln!(
            text,
            "第{section}节 这个示例持续更新文本颜色，验证长文档中的字形批次、排版边界和稳定的绘制顺序。"
        )?;
    }
    benchmark_document(
        text,
        (0..112).map(|phase| (476, Some(-8 * (phase % 73)))),
        "wrapped_document_fixed_width_scroll",
        "wrapped-document-scroll-benchmark.json",
    )
    .map(|_| ())
}

#[cfg(target_os = "macos")]
#[test]
fn wrapped_document_with_many_distinct_glyphs_keeps_batching()
-> Result<(), Box<dyn std::error::Error>> {
    // Exercise the system CJK fallback with enough different glyphs to
    // exceed the budget for retained positions while seeding the atlas.
    let mut text = String::new();
    for row in 0..700 {
        text.extend(
            (0..44).filter_map(|column| char::from_u32(0x4e00 + (row * 44 + column) % 0x4f00)),
        );
        text.push('\n');
    }
    let batches = benchmark_document(
        text,
        (0..73).map(|phase| (328 + 4 * phase as u32, Some(-125 * phase - 8))),
        "wrapped_document_distinct_glyphs",
        "wrapped-document-distinct-glyphs-benchmark.json",
    )?;
    assert_eq!(batches, 73, "expected batched text from the first frame");
    Ok(())
}

fn benchmark_document(
    text: String,
    placements: impl ExactSizeIterator<Item = (u32, Option<i32>)>,
    scenario: &str,
    filename: &str,
) -> Result<u64, Box<dyn std::error::Error>> {
    const EARLY_FRAMES: usize = 16;

    let text_bytes = text.len();
    let mut label = Node::new("Label", None);
    label.properties.insert("height", Length(20_000.0).into());
    label.properties.insert("font-size", Length(12.0).into());
    label
        .properties
        .insert("font-family", "Menlo".to_owned().into());
    label.properties.insert("wrap", TextWrap::WordWrap.into());
    label
        .properties
        .insert("vertical-alignment", TextVerticalAlignment::Top.into());
    label.properties.insert("color", Color(0x101010ff).into());
    label.properties.insert("text", text.into());
    let mut root = Node::new("Window", None);
    root.properties
        .insert("background", Color(0xffffffff).into());
    root.children.push(label);

    let viewport = Size::new(640.0, 480.0);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let target = offscreen_target(&renderer, viewport, "XRack wrapped document workload");
    let input = Interaction::default();
    let mut scene = Rc::new(root.into_shared());
    let mut cache = FrameCache::default();
    let mut frames = Vec::with_capacity(placements.len());
    let measured = placements.len() - EARLY_FRAMES;
    let mut prepare = Vec::with_capacity(measured);
    let mut submit = Vec::with_capacity(measured);
    let mut wait = Vec::with_capacity(measured);
    let mut total = Vec::with_capacity(measured);
    let mut previous_width = None;

    for (phase, (width, y)) in placements.enumerate() {
        let started = Instant::now();
        let properties = &mut Rc::make_mut(&mut scene).children[0].properties;
        if previous_width != Some(width) {
            properties.insert("width", Length(width.into()).into());
            previous_width = Some(width);
        }
        if let Some(y) = y {
            properties.insert("y", Length(y.into()).into());
        }
        let (render_scene, layout) = cache
            .prepare_reusing(scene.clone(), viewport, &input, |source, previous| {
                renderer.prepare_scene_recycling(&Document, source, viewport, &input, previous)
            })
            .into_parts();
        let prepared = Instant::now();
        renderer.draw_with_layout(&render_scene, &layout, &target, SCALE as f32, &input)?;
        let submitted = Instant::now();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        let completed = Instant::now();
        let prepare_ms = milliseconds(prepared - started);
        let submit_ms = milliseconds(submitted - prepared);
        let wait_ms = milliseconds(completed - submitted);
        let total_ms = milliseconds(completed - started);
        frames.push(serde_json::json!({
            "width": width,
            "y": y,
            "prepare_ms": prepare_ms,
            "draw_and_submit_ms": submit_ms,
            "gpu_wait_ms": wait_ms,
            "total_ms": total_ms,
        }));
        if phase >= EARLY_FRAMES {
            prepare.push(prepare_ms);
            submit.push(submit_ms);
            wait.push(wait_ms);
            total.push(total_ms);
        }
    }

    let info = renderer.adapter.get_info();
    let glyph_batches = renderer.display_batch_stats().glyph_batches;
    let report = serde_json::json!({
        "scenario": scenario,
        "mode": "offscreen_serialized_gpu",
        "adapter": info.name,
        "backend": format!("{:?}", info.backend),
        "viewport": [viewport.width, viewport.height],
        "scale": SCALE,
        "text_bytes": text_bytes,
        "early_frames": EARLY_FRAMES,
        "glyph_batches": glyph_batches,
        "prepare_ms": percentiles(prepare),
        "draw_and_submit_ms": percentiles(submit),
        "gpu_wait_ms": percentiles(wait),
        "total_ms": percentiles(total),
        "frames": frames,
    });
    if let Some(directory) = env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
        fs::write(
            PathBuf::from(directory).join(filename),
            serde_json::to_vec_pretty(&report)?,
        )?;
    }
    println!("{report}");
    Ok(glyph_batches)
}

/// Offscreen rich editing with one GPU completion per sample. The comparison
/// driver supplies the same UTF-8 file, geometry and operations to Qt Quick.
#[test]
fn rich_editor_frames() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::Point;
    use xrack_runtime::StyledText;
    let Some(path) = env::var_os("XRACK_RICH_WORKLOAD") else {
        return Ok(());
    };
    let dir = PathBuf::from(path);
    let markup = fs::read_to_string(dir.join("source.html"))?;
    let count: usize = env::var("XRACK_RICH_FRAMES")?.parse()?;
    let warm: usize = env::var("XRACK_RICH_WARMUP")?.parse()?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let info = renderer.adapter.get_info();
    let viewport = Size::new(800., 480.);
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Rich editor frame"),
        size: wgpu::Extent3d {
            width: 800,
            height: 480,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut input = Interaction::default();
    let mut body = Node::new("TextArea", Some("body"));
    for (name, size) in [
        ("width", 800.),
        ("height", 480.),
        ("font-size", 16.),
        ("padding", 0.),
        ("border-width", 0.),
    ] {
        body.set_property(name, Length(size).into());
    }
    body.set_property("font-family", "Segoe UI".to_owned().into());
    body.set_property("wrap", TextWrap::WordWrap.into());
    body.set_property("background", Color(0xffffffff).into());
    body.set_property("color", Color(0x101010ff).into());
    let mut doc = StyledText::from_html("<p>Warm up <b>text</b> with <i>italics</i> and 中文</p>")?;
    body.set_editable_styled_text(doc.clone());
    let mut window = Node::new("Window", None);
    window.set_property("background", Color(0xffffffff).into());
    window.children.push(body);
    let mut scene = Rc::new(window.into_shared());
    let mut cache = FrameCache::default();
    let mut scroll_target = None;
    let mut frames = Vec::new();
    let mut geometry = serde_json::Value::Null;
    let mut limit = 0.;
    for (operation, n) in [
        ("prime", 4),
        ("load", 1),
        ("edit", count + warm),
        ("scroll", count + warm),
        ("width", count + warm),
    ] {
        for tick in 0..n {
            let t0 = Instant::now();
            match operation {
                "load" => {
                    doc = StyledText::from_html(&markup)?;
                    Rc::make_mut(&mut scene).children[0].set_editable_styled_text(doc.clone());
                }
                "edit" => {
                    // Insert a sequence, then remove it in reverse order.
                    let i = tick % 16;
                    let (bytes, content) = if i < 8 {
                        (4 + i..4 + i, "x")
                    } else {
                        (19 - i..20 - i, "")
                    };
                    doc = doc.with_typed_text(bytes, content, None)?;
                    Rc::make_mut(&mut scene).children[0].set_editable_styled_text(doc.clone());
                }
                "scroll" => {
                    let y = rich_scroll(tick, limit);
                    input.set_text_scroll(
                        scroll_target.as_ref().ok_or("editor must be mounted")?,
                        Point { x: 0., y },
                    );
                }
                "width" => {
                    let width = 480. + (tick * 37 % 300) as f64;
                    Rc::make_mut(&mut scene).children[0]
                        .set_property("width", Length(width).into());
                    input.set_text_scroll(
                        scroll_target.as_ref().ok_or("editor must be mounted")?,
                        Point::default(),
                    );
                }
                _ => {}
            }
            let changed = Instant::now();
            let (shown, layout) = cache
                .prepare_reusing(scene.clone(), viewport, &input, |source, prev| {
                    renderer.prepare_scene_recycling(&Document, source, viewport, &input, prev)
                })
                .into_parts();
            let ready = Instant::now();
            renderer.draw_with_layout(&shown, &layout, &target, 1., &input)?;
            let submitted = Instant::now();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(30)),
            })?;
            let done = Instant::now();
            if operation == "prime" && tick == n - 1 {
                rich_barrier(&dir, "ready")?;
            }
            if operation == "load" {
                let part = &layout.children[0];
                let (area, _) =
                    renderer
                        .text
                        .text_area_caret(&shown.children[0], part.bounds, None);
                limit = area.max_scroll.y;
                scroll_target = input.accessibility_target(&shown, &layout, &[0]);
                geometry = serde_json::json!({"rows":area.lines.len(),"height":area.content_height(),"utf16":doc.text().encode_utf16().count()});
                fs::write(dir.join("text.txt"), doc.text())?;
                rich_barrier(&dir, "loaded")?;
            }
            if operation != "prime" {
                frames.push(serde_json::json!({
                    "op":operation,"tick":tick,"warm":tick<warm && operation!="load",
                    "change":milliseconds(changed-t0),"prepare":milliseconds(ready-changed),
                    "submit":milliseconds(submitted-ready),"wait":milliseconds(done-submitted),
                    "total":milliseconds(done-t0)
                }));
            }
            if operation == "load"
                || (tick + 1 == n && matches!(operation, "edit" | "scroll" | "width"))
            {
                renderer
                    .snapshot_prepared(&shown, layout.as_ref().clone(), 800, 480, 1., &input)?
                    .save_png(dir.join(format!("{operation}.png")))?;
            }
        }
    }
    let result = serde_json::json!({"engine":"XRack","gpu":info.name,"api":format!("{:?}",info.backend),"geometry":geometry,"frames":frames,"textEnd":doc.text()});
    fs::write(dir.join("result.json"), serde_json::to_vec(&result)?)?;
    rich_barrier(&dir, "complete")?;
    Ok(())
}

fn rich_scroll(tick: usize, max: f32) -> f32 {
    let last = ((max / 12.) as usize).clamp(1, 80);
    let phase = tick % (last * 2);
    ((phase.min(2 * last - phase) * 12) as f32).min(max)
}

fn rich_barrier(dir: &std::path::Path, phase: &str) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(dir.join(phase), b"")?;
    let until = Instant::now() + Duration::from_secs(20);
    while !dir.join(format!("{phase}.ack")).exists() {
        if Instant::now() >= until {
            return Err("comparison driver stopped".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
