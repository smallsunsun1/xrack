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
    label.write_input("height", Length(20_000.0));
    label.write_input("font-size", Length(12.0));
    label.write_input("font-family", "Menlo".to_owned());
    label.write_input("wrap", TextWrap::WordWrap);
    label.write_input("vertical-alignment", TextVerticalAlignment::Top);
    label.write_input("color", Color(0x101010ff));
    label.write_input("text", text);
    let mut root = Node::new("Window", None);
    root.write_input("background", Color(0xffffffff));
    root.push_child(label);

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
        Rc::make_mut(&mut scene)
            .edit(|root| {
                root.child(0, |label| {
                    if previous_width != Some(width) {
                        label.write_input("width", Length(width.into()));
                    }
                    if let Some(y) = y {
                        label.write_input("y", Length(y.into()));
                    }
                })
            })
            .ok_or("missing document label")?;
        previous_width = Some(width);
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
        // Check the prepared geometry outside the timed region. A stale
        // layout would make a width or scroll update look artificially fast.
        let bounds = layout.children[0].bounds;
        assert_eq!(
            bounds.width, width as f32,
            "document width at frame {phase}"
        );
        if let Some(y) = y {
            assert_eq!(bounds.y, y as f32, "scroll offset at frame {phase}");
        }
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
struct RichEditor(xrack_runtime::StyledText);
impl Component for RichEditor {
    fn render(&self) -> Node {
        Node::hidden()
    }
    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
    fn route_input(
        &mut self,
        scene: &Node,
        path: &[usize],
        input: xrack_runtime::InputRoute<'_>,
    ) -> bool {
        let Some(node) = scene.interactive_at_path(path) else {
            return false;
        };
        let Some(doc) = input.event().styled_update(node, &self.0, 0) else {
            return false;
        };
        self.0 = doc;
        true
    }
}

#[test]
fn rich_editor_frames() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::Point;
    use xrack_runtime::StyledText;
    let Some(path) = env::var_os("XRACK_RICH_WORKLOAD") else {
        return Ok(());
    };
    let dir = PathBuf::from(path);
    let markup = fs::read_to_string(dir.join("source.html"))?;
    let image = if let Ok(src) = env::var("XRACK_RICH_ICON") {
        let pixel = xrack_runtime::LoadedImage::from_rgba8([1, 1], vec![8, 178, 175, 255])
            .ok_or("cannot construct inline fixture")?;
        Some((src, xrack_runtime::ImageAsset::Loaded(pixel)))
    } else {
        None
    };
    let count: usize = env::var("XRACK_RICH_FRAMES")?.parse()?;
    let warm: usize = env::var("XRACK_RICH_WARMUP")?.parse()?;
    let compact = env::var_os("XRACK_RICH_COMPACT").is_some();
    let mut selection = xrack_renderer_wgpu::GpuSelection::from_env()?;
    if compact {
        selection.memory_hint = xrack_renderer_wgpu::GpuMemoryHint::Compact;
    }
    let (mut renderer, _device) = pollster::block_on(Renderer::new_with_render_device(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        None,
        selection,
    ))?;
    let info = renderer.adapter.get_info();
    let profile = env::var_os("XRACK_RICH_GPU_PASSES").is_some();
    let direct = env::var_os("XRACK_RICH_DIRECT").is_some();
    renderer.text.set_editor_ink_enabled(!direct);
    let gpu_supported = renderer
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    let capture = (profile && gpu_supported).then(xrack_renderer_wgpu::GpuPassCapture::default);
    if profile && count.saturating_add(warm) > 1365 {
        return Err("A pass capture holds at most 4096 frames".into());
    }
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
    let stride = (target.width() * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Rich editor verification"),
        size: u64::from(stride) * u64::from(target.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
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
        body.write_input(name, Length(size));
    }
    body.write_input("font-family", "Segoe UI".to_owned());
    body.write_input("wrap", TextWrap::WordWrap);
    body.write_input("background", Color(0xffffffff));
    body.write_input("color", Color(0x101010ff));
    let mut doc = StyledText::from_html("<p>Warm up <b>text</b> with <i>italics</i> and 中文</p>")?;
    body.set_editable_styled_text(doc.clone());
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0xffffffff));
    window.push_child(body);
    let mut scene = Rc::new(window.into_shared());
    let mut cache = FrameCache::default();
    let mut scroll_target = None;
    let mut frames = Vec::new();
    let mut geometry = serde_json::Value::Null;
    let mut limit = 0.;
    let tail = env::var_os("XRACK_RICH_TAIL").is_some();
    let mut position = 0usize;
    for (operation, n) in [
        ("prime", 4),
        ("load", 1),
        ("edit", count + warm),
        ("scroll", count + warm),
        ("width", count + warm),
    ] {
        if operation == "edit" {
            let target = scroll_target.clone().ok_or("unmounted text area")?;
            input.accessibility_focus(target);
            input.sync_editor(&scene);
            input.apply_text_selection(
                &scene,
                xrack_runtime::TextCommand::SetSelection {
                    anchor: position as i64,
                    focus: position as i64,
                },
            );
            if tail {
                input.set_text_scroll(
                    scroll_target.as_ref().ok_or("unmounted text area")?,
                    Point { x: 0., y: limit },
                );
            }
        } else if operation == "scroll" {
            input.clear_focus();
            input.sync_editor(&scene);
        }
        for tick in 0..n {
            let serial = frames.len() as u64 + 1;
            if let Some(capture) = &capture
                && operation != "prime"
            {
                capture.sample(&mut renderer, serial, 1);
            }
            let t0 = Instant::now();
            match operation {
                "load" => {
                    doc = match &image {
                        Some((key, asset)) => {
                            StyledText::from_html_with_inline_images(&markup, |s| {
                                if s == key {
                                    Ok(asset.clone())
                                } else {
                                    Err("unknown inline fixture".into())
                                }
                            })?
                        }
                        None => StyledText::from_html(&markup)?,
                    };
                    Rc::make_mut(&mut scene).children_mut()[0]
                        .set_editable_styled_text(doc.clone());
                }
                "edit" => {
                    // Include the focused control, UTF-8 selection, change
                    // notification and undo history in every input sample.
                    let mut component = RichEditor(doc);
                    input.sync_editor(&scene);
                    let action = if tick % 16 < 8 {
                        xrack_layout::EditAction::Insert("x")
                    } else {
                        xrack_layout::EditAction::Backspace
                    };
                    if !input.edit_text(
                        &mut component,
                        &scene,
                        action,
                        xrack_layout::EditSource::Keyboard,
                        t0,
                    ) {
                        return Err("focused editor did not handle a keystroke".into());
                    }
                    doc = component.0;
                    Rc::make_mut(&mut scene).children_mut()[0]
                        .set_editable_styled_text(doc.clone());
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
                    Rc::make_mut(&mut scene).children_mut()[0].write_input("width", Length(width));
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
            let fence = renderer.submit_with_layout(&shown, &layout, &target, 1., &input)?;
            let submitted = Instant::now();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: fence.clone(),
                timeout: Some(Duration::from_secs(30)),
            })?;
            let done = Instant::now();
            if capture.is_some() {
                renderer.poll_viewport_gpu_timing();
            }
            if operation == "load" {
                let part = &layout.children[0];
                let (area, _) =
                    renderer
                        .text
                        .text_area_caret(&shown.children[0], part.bounds, None);
                limit = area.max_scroll.y;
                let (pattern, offset) = if doc.text().contains("R0000") {
                    ("R0000", 2)
                } else {
                    ("Log ", 4)
                };
                position = if tail {
                    doc.text().rfind(pattern)
                } else {
                    doc.text().find(pattern)
                }
                .ok_or("missing editable text")?
                    + offset;
                scroll_target = input.accessibility_target(&shown, &layout, &[0]);
                geometry = serde_json::json!({"rows":area.lines.len(),"height":area.content_height(),"utf16":doc.text().encode_utf16().count()});
                fs::write(dir.join("text.txt"), doc.text())?;
                rich_barrier(&dir, "loaded")?;
            }
            if operation == "edit" && tick == 0 {
                fs::write(dir.join("first-edit.txt"), doc.text())?;
            }
            if operation != "prime" {
                frames.push(serde_json::json!({
                    "op":operation,"tick":tick,"serial":serial,"warm":tick<warm && operation!="load",
                    "change":milliseconds(changed-t0),"prepare":milliseconds(ready-changed),
                    "submit":milliseconds(submitted-ready),"wait":milliseconds(done-submitted),
                    "total":milliseconds(done-t0),"submitted":fence.is_some()
                }));
            }
            if tick + 1 == n {
                // Read the timed texture itself. Repainting to take a snapshot
                // would prime the next phase with a different output target.
                let mut encoder = renderer.device.create_command_encoder(&Default::default());
                encoder.copy_texture_to_buffer(
                    target.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(stride),
                            rows_per_image: Some(target.height()),
                        },
                    },
                    target.size(),
                );
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |status| {
                    let _ = tx.send(status);
                });
                let index = renderer.queue.submit([encoder.finish()]);
                renderer.device.poll(wgpu::PollType::Wait {
                    submission_index: Some(index),
                    timeout: Some(Duration::from_secs(30)),
                })?;
                rx.recv_timeout(Duration::from_secs(3))??;
                let rgba = readback
                    .slice(..)
                    .get_mapped_range()?
                    .chunks_exact(stride as usize)
                    .flat_map(|row| row[..(target.width() * 4) as usize].iter().copied())
                    .collect();
                readback.unmap();
                xrack_renderer_wgpu::Snapshot {
                    width: target.width(),
                    height: target.height(),
                    rgba,
                    layout: layout.as_ref().clone(),
                }
                .save_png(dir.join(format!("{operation}.png")))?;
                if operation == "prime" {
                    rich_barrier(&dir, "ready")?;
                }
                if operation == "edit" || operation == "scroll" {
                    rich_barrier(&dir, operation)?;
                }
            }
        }
    }
    if let Some(capture) = capture {
        renderer.poll_viewport_gpu_timing();
        capture.write_ui_csv(fs::File::create(dir.join("gpu-passes.csv"))?)?;
    }
    let ink = renderer.text.editor_ink_stats();
    let result = serde_json::json!({
        "engine":"XRack","gpu":info.name,"api":format!("{:?}",info.backend),"geometry":geometry,"frames":frames,"textEnd":doc.text(),
        "driver": [info.vendor, info.device, info.driver, info.driver_info],
        "memoryHint":if compact {"compact"}else{"performance"},
        "gpuTiming":if !profile{"off"}else if !gpu_supported{"unsupported"}else{"requested"},
        "ink":{"enabled":!direct,"recorded":ink.recorded,"replayed":ink.replayed,"bytes":ink.retained_bytes}
    });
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

/// Read the offscreen peer's real clipboard flavors. This runs in the
/// benchmark binary so the peer SDK stays out of framework tests.
#[test]
fn rich_editor_exchange() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{
        DocumentImages, DocumentImport, DocumentMarkup, ImageAsset, LoadedImage, StyledText,
    };
    let Some(path) = env::var_os("XRACK_RICH_EXCHANGE") else {
        return Ok(());
    };
    let dir = PathBuf::from(path);
    let cases: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(dir.join("peer.json"))?)?;
    let image = ImageAsset::Loaded(
        LoadedImage::from_rgba8([1, 1], vec![14, 119, 109, 255]).ok_or("invalid pixel")?,
    );
    let pixel = fs::read_to_string(dir.join("pixel.txt"))?;
    let approved = std::collections::HashMap::from([
        ("landscape.png".to_owned(), image.clone()),
        (format!("data:image/png;base64,{pixel}"), image),
    ]);
    let export = |doc: &StyledText| {
        let payloads = doc
            .inline_images()
            .iter()
            .map(|i| (i.start, pixel.clone()))
            .collect::<Vec<_>>();
        doc.html_fragment_with_png(0..doc.text().len(), &payloads)
    };
    let resolve = |name: &str| {
        approved
            .get(name)
            .cloned()
            .ok_or_else(|| "unknown image".to_owned())
    };
    let describe = |doc: &StyledText| {
        serde_json::json!({
            "text":doc.text(),"html":export(doc),"paragraphs":doc.paragraphs().len(),
            "tables":doc.tables().map(<[_]>::len).collect::<Vec<_>>(),
            "images":doc.inline_images().len(),
            "targets":doc.anchors().iter().map(|a|(a.start,a.name.as_ref())).collect::<Vec<_>>(),
            "links":doc.links().iter().map(|l|l.href.as_ref()).collect::<Vec<_>>(),
            "marks":doc.runs().iter().map(|r|serde_json::json!({"s":r.start,"e":r.end,"bold":r.style.bold,"italic":r.style.italic,"underline":r.style.underline})).collect::<Vec<_>>(),
        })
    };
    let mut results = Vec::new();
    for case in cases {
        let get = |key: &str| case[key].as_str().ok_or("missing exchange field");
        let markup = get("markup")?;
        let source = if get("kind")? == "md" {
            StyledText::from_markdown_with_inline_images(markup, resolve)
        } else {
            StyledText::from_html_with_inline_images(markup, resolve)
        };
        let pasted = StyledText::from_clipboard_html_with_inline_images(
            get("plain")?,
            get("clipboard")?,
            &approved,
        );
        let own = source.as_ref().ok().and_then(|value| {
            StyledText::from_html_with_inline_images(&export(value)?, resolve)
                .ok()
                .map(|doc| *value == doc)
        });
        let markdown = source.as_ref().ok().and_then(|doc| {
            doc.to_markup_with_images(DocumentMarkup::Markdown, |_| Ok("landscape.png".into()))
                .ok()
        });
        let markdown_exact =
            markdown
                .as_ref()
                .zip(source.as_ref().ok())
                .is_some_and(|(encoded, doc)| {
                    let Ok(plan) = DocumentImport::parse(
                        encoded,
                        DocumentMarkup::Markdown,
                        DocumentImages::Inline,
                    )
                    .and_then(|input| {
                        input.plan(|request| {
                            if request.source == "landscape.png" {
                                Ok(())
                            } else {
                                Err("unexpected asset".into())
                            }
                        })
                    }) else {
                        return false;
                    };
                    let mut loads = 0;
                    let parsed = plan.styled_text(|_| {
                        loads += 1;
                        resolve("landscape.png")
                    });
                    loads == usize::from(!doc.inline_images().is_empty())
                        && parsed.as_ref().is_ok_and(|restored| restored == doc)
                });
        results.push(serde_json::json!({
            "id": get("id")?,
            "markdown":markdown,
            "markdown_exact":markdown_exact,
            "source": source.as_ref().ok().map(describe),
            "error": source.err().map(|e| e.to_string()),
            "paste": pasted.as_ref().map(describe),
            "exact": own
        }));
    }
    fs::write(dir.join("exchange.json"), serde_json::to_vec(&results)?)?;
    Ok(())
}
