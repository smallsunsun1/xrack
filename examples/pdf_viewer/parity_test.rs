use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use pdf_viewer_ui::PdfViewerDemo;
use runfiles::Runfiles;
use xrack_interpreter::{HostValue, Program};
use xrack_layout::{Interaction, Point, Size, WindowEffects};
use xrack_pdf::PdfDocument;
use xrack_renderer_femtovg::{RenderDevice, Renderer};
use xrack_runtime::{
    Component, Image, ImageFormat, Length, LoadedImage, Node, PointerEvent, PointerEventKind,
    TimerQueue,
};

fn encoded_png(size: [u32; 2], rgba: &[u8]) -> Result<Image, String> {
    let mut png = Vec::new();
    xrack_assets::write_rgba_png(&mut png, size, rgba)?;
    Ok(Image::Loaded(LoadedImage::new(ImageFormat::Png, png, size)))
}

fn press_visible_page(
    component: &mut impl Component,
    renderer: &mut Renderer,
) -> Result<(), Box<dyn Error>> {
    let scene = component.render_shared();
    let layout = renderer.layout(&scene, Size::new(840.0, 720.0));
    let mut input = Interaction::default();
    input.pointer_move(&scene, &layout, Point { x: 350.0, y: 242.0 });
    let target = input
        .hovered
        .as_ref()
        .ok_or("missing PDF page pointer target")?;
    let event = PointerEvent {
        kind: PointerEventKind::Down,
        inside: true,
        x: Length(35.0),
        y: Length(70.0),
        ..Default::default()
    };
    assert!(component.pointer_event_at(&scene, &target.path, &event));
    Ok(())
}

fn tick(renderer: &mut Renderer, node: &Node) {
    let layout = renderer.layout(node, Size::new(840.0, 720.0));
    let effects = WindowEffects::collect(node, &layout);
    let mut queue = TimerQueue::default();
    let now = Instant::now();
    queue.sync(now, effects.timers());
    for delivery in queue.frame_deliveries(now) {
        assert!(delivery.fire());
    }
}

#[test]
fn pdf_view_requests_ready_pages_and_ignores_stale_results() -> Result<(), Box<dyn Error>> {
    let source = Runfiles::create()?
        .rlocation(std::env::var("XRACK_PDF_VIEWER_SOURCE")?)
        .ok_or("missing PDF viewer source")?;
    let text = std::fs::read_to_string(&source)?;
    let mut prepared =
        xrack_compiler::prepare_preview(&text, &source.to_string_lossy(), Default::default())?;
    let translations = prepared.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&prepared.module, &source, translations)?;
    let mut interpreted = program.create("PdfViewerDemo")?;
    let mut compiled = PdfViewerDemo::new();

    let aot_requests = Rc::new(RefCell::new(Vec::new()));
    let mlir_requests = Rc::new(RefCell::new(Vec::new()));
    let requests = aot_requests.clone();
    compiled.on_page_requested(move |document, page, zoom| {
        requests.borrow_mut().push((document, page, zoom));
    });
    let requests = mlir_requests.clone();
    interpreted.on_mut("page-requested", move |values| {
        let [
            HostValue::Int(document),
            HostValue::Int(page),
            HostValue::Float(zoom),
        ] = values
        else {
            return Err("invalid PDF view request types".into());
        };
        requests.borrow_mut().push((*document, *page, *zoom));
        Ok(None)
    })?;

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let mut renderer =
        Renderer::with_device(pollster::block_on(RenderDevice::request(instance, None))?)?;
    let compiled_ticks = Rc::new(std::cell::Cell::new(0));
    let dynamic_ticks = Rc::new(std::cell::Cell::new(0));
    let counts = compiled_ticks.clone();
    compiled.on_tile_frame_ready(move || counts.set(counts.get() + 1));
    let counts = dynamic_ticks.clone();
    interpreted.on_mut("tile-frame-ready", move |args| {
        assert!(args.is_empty());
        counts.set(counts.get() + 1);
        Ok(None)
    })?;
    compiled.invoke_schedule_tile_frame();
    interpreted.invoke("schedule-tile-frame", &[])?;
    assert_eq!(compiled_ticks.get(), 0);
    assert_eq!(dynamic_ticks.get(), 0);
    for _ in 0..2 {
        tick(&mut renderer, &compiled.render());
        tick(&mut renderer, interpreted.try_render()?.as_ref());
    }
    assert_eq!(compiled_ticks.get(), 1);
    assert_eq!(dynamic_ticks.get(), 1);
    let pdf = PdfDocument::from_bytes(include_bytes!("sample.pdf").to_vec())?;
    compiled.invoke_begin_open(String::new());
    interpreted.invoke("begin-open", &[HostValue::String(String::new())])?;
    compiled.invoke_open_result(1, 2, String::new());
    interpreted.invoke(
        "open-result",
        &[
            HostValue::Int(1),
            HostValue::Int(2),
            HostValue::String(String::new()),
        ],
    )?;

    let mut last_pixels = None;
    for (page, zoom, ink) in [
        (0, 1.0, [26, 74, 148]),
        (1, 1.0, [33, 117, 79]),
        (1, 1.5, [33, 117, 79]),
    ] {
        if page != compiled.get_current_page() {
            compiled.invoke_go_next();
            interpreted.invoke("go-next", &[])?;
        }
        if zoom != compiled.get_current_zoom() {
            compiled.invoke_set_zoom(zoom);
            interpreted.invoke("set-zoom", &[HostValue::Float(zoom)])?;
        }
        assert!(compiled.get_rendering());
        assert_eq!(interpreted.get("rendering")?, HostValue::Bool(true));

        tick(&mut renderer, &compiled.render());
        tick(&mut renderer, interpreted.try_render()?.as_ref());
        let expected = Some((1, page, zoom));
        assert_eq!(aot_requests.borrow_mut().pop(), expected);
        assert_eq!(mlir_requests.borrow_mut().pop(), expected);
        assert!(aot_requests.borrow().is_empty());
        assert!(mlir_requests.borrow().is_empty());

        compiled.invoke_page_result(
            0,
            page,
            zoom,
            Length(0.0),
            Length(0.0),
            Image::default(),
            "stale".into(),
        );
        interpreted.invoke(
            "page-result",
            &[
                HostValue::Int(0),
                HostValue::Int(page),
                HostValue::Float(zoom),
                HostValue::Length(Length(0.0)),
                HostValue::Length(Length(0.0)),
                HostValue::Image(Image::default()),
                HostValue::String("stale".into()),
            ],
        )?;
        assert!(compiled.get_rendering());
        assert_eq!(interpreted.get("rendering")?, HostValue::Bool(true));

        let [width, height] = pdf.page_size(page as usize)?;
        let image = pdf.render_image(
            page as usize,
            [(width * zoom) as u32, (height * zoom) as u32],
        )?;
        compiled.invoke_page_result(
            1,
            page,
            zoom,
            Length(width),
            Length(height),
            image.clone(),
            String::new(),
        );
        interpreted.invoke(
            "page-result",
            &[
                HostValue::Int(1),
                HostValue::Int(page),
                HostValue::Float(zoom),
                HostValue::Length(Length(width)),
                HostValue::Length(Length(height)),
                HostValue::Image(image),
                HostValue::String(String::new()),
            ],
        )?;
        assert!(!compiled.get_rendering());
        assert_eq!(interpreted.get("rendering")?, HostValue::Bool(false));

        let input = Interaction::default();
        let aot = renderer
            .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
            .rgba;
        let mlir = renderer
            .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
            .rgba;
        assert_eq!(aot, mlir);
        assert!(
            aot.chunks_exact(4)
                .any(|pixel| pixel[..3].iter().zip(ink).all(|(&a, b)| a.abs_diff(b) <= 2))
        );
        assert_ne!(last_pixels.as_ref(), Some(&aot));
        last_pixels = Some(aot);
    }
    // Both pages fit into the continuous viewport at half scale.
    compiled.set_continuous(true);
    interpreted.set("continuous", HostValue::Bool(true))?;
    compiled.invoke_multi_size(Length(840.0), Length(576.0));
    interpreted.invoke(
        "multi-size",
        &[
            HostValue::Length(Length(840.0)),
            HostValue::Length(Length(576.0)),
        ],
    )?;
    for (page, y) in [(0, 12.0), (1, 294.0)] {
        let raster = pdf.render_page(page as usize, [210, 270])?;
        let reference = encoded_png(raster.size, &raster.rgba)?;
        let bitmap = Image::Loaded(
            LoadedImage::from_rgba8(raster.size, raster.rgba).ok_or("invalid test raster")?,
        );
        compiled.invoke_multi_page(
            page,
            Length(315.0),
            Length(y),
            Length(210.0),
            Length(270.0),
            bitmap.clone(),
        );
        interpreted.invoke(
            "multi-page",
            &[
                HostValue::Int(page),
                HostValue::Length(Length(315.0)),
                HostValue::Length(Length(y)),
                HostValue::Length(Length(210.0)),
                HostValue::Length(Length(270.0)),
                HostValue::Image(reference),
            ],
        )?;
    }
    let input = Interaction::default();
    let stacked = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let dynamic = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert_eq!(stacked, dynamic);
    for ink in [[26, 74, 148], [33, 117, 79]] {
        assert!(
            stacked
                .chunks_exact(4)
                .any(|pixel| pixel[..3].iter().zip(ink).all(|(&a, b)| a.abs_diff(b) <= 2))
        );
    }

    // Compose real page regions with one pixel of sampling overlap across each seam.
    let mut tile_keys = Vec::new();
    for (page, y) in [(0, 12.0), (1, 294.0)] {
        compiled.invoke_multi_page(
            page,
            Length(315.0),
            Length(y),
            Length(210.0),
            Length(270.0),
            Image::default(),
        );
        interpreted.invoke(
            "multi-page",
            &[
                HostValue::Int(page),
                HostValue::Length(Length(315.0)),
                HostValue::Length(Length(y)),
                HostValue::Length(Length(210.0)),
                HostValue::Length(Length(270.0)),
                HostValue::Image(Image::default()),
            ],
        )?;
        for (start, end) in [(0_u32, 105_u32), (105, 210)] {
            let bitmap =
                pdf.render_tile_image(page as usize, [210, 270], [start, 0, end - start, 270])?;
            let key = format!("{page}:{start}");
            let x = Length(315.0 + f64::from(start));
            let width = Length(f64::from(end - start));
            compiled.invoke_multi_tile(
                key.clone(),
                x,
                Length(y),
                width,
                Length(270.0),
                bitmap.clone(),
            );
            interpreted.invoke(
                "multi-tile",
                &[
                    HostValue::String(key.clone()),
                    HostValue::Length(x),
                    HostValue::Length(Length(y)),
                    HostValue::Length(width),
                    HostValue::Length(Length(270.0)),
                    HostValue::Image(bitmap),
                ],
            )?;
            tile_keys.push(key);
        }
    }
    let tiled = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let dynamic = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert!(
        tiled == dynamic,
        "AOT and interpreter differ on tiled PDF pixels"
    );
    let largest_channel_delta = tiled
        .iter()
        .zip(&stacked)
        .map(|(&a, &b)| a.abs_diff(b))
        .max();
    assert!(
        largest_channel_delta.is_some_and(|delta| delta <= 2),
        "tiled PDF composition diverged from the full-page reference: {largest_channel_delta:?}"
    );

    compiled.invoke_highlight(Length(334.0), Length(365.0), Length(52.0), Length(16.0));
    interpreted.invoke(
        "highlight",
        &[
            HostValue::Length(Length(334.0)),
            HostValue::Length(Length(365.0)),
            HostValue::Length(Length(52.0)),
            HostValue::Length(Length(16.0)),
        ],
    )?;
    let highlighted = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let dynamic = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert_eq!(highlighted, dynamic);
    assert_ne!(highlighted, stacked);

    let compiled_pointer = Rc::new(RefCell::new(Vec::new()));
    let dynamic_pointer = Rc::new(RefCell::new(Vec::new()));
    let calls = compiled_pointer.clone();
    compiled.on_page_pointer(move |index, event| calls.borrow_mut().push((index, event.kind)));
    let calls = dynamic_pointer.clone();
    interpreted.on_mut("page-pointer", move |values| {
        let [HostValue::Int(index), HostValue::PointerEvent(event)] = values else {
            return Err("wrong page-pointer argument types".into());
        };
        calls.borrow_mut().push((*index, event.kind));
        Ok(None)
    })?;
    press_visible_page(&mut compiled, &mut renderer)?;
    press_visible_page(&mut interpreted, &mut renderer)?;
    assert_eq!(&*compiled_pointer.borrow(), &[(0, PointerEventKind::Down)]);
    assert_eq!(&*dynamic_pointer.borrow(), &*compiled_pointer.borrow());

    compiled.invoke_selection_rect(Length(350.0), Length(99.0), Length(65.0), Length(20.0));
    interpreted.invoke(
        "selection-rect",
        &[
            HostValue::Length(Length(350.0)),
            HostValue::Length(Length(99.0)),
            HostValue::Length(Length(65.0)),
            HostValue::Length(Length(20.0)),
        ],
    )?;
    let selected = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let dynamic = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert_eq!(selected, dynamic);
    assert_ne!(selected, highlighted);

    for bounds in [[365.0, 107.0, 42.0, 12.0], [397.0, 120.0, 55.0, 18.0]] {
        let [x, y, width, height] = bounds.map(Length);
        compiled.invoke_set_selection_box("page:0".into(), x, y, width, height);
        interpreted.invoke(
            "set-selection-box",
            &[
                HostValue::String("page:0".into()),
                HostValue::Length(x),
                HostValue::Length(y),
                HostValue::Length(width),
                HostValue::Length(height),
            ],
        )?;
        let aot = renderer
            .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
            .rgba;
        let mlir = renderer
            .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
            .rgba;
        assert!(aot == mlir, "keyed selection pixels differ");
        assert!(aot != selected, "updated selection should be visible");
    }
    compiled.invoke_remove_selection_box("page:0".into());
    interpreted.invoke(
        "remove-selection-box",
        &[HostValue::String("page:0".into())],
    )?;
    let aot = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let mlir = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert!(
        aot == selected && aot == mlir,
        "removing a selection box should preserve other boxes"
    );

    for key in tile_keys {
        compiled.invoke_remove_multi_tile(key.clone());
        interpreted.invoke("remove-multi-tile", &[HostValue::String(key)])?;
    }

    // An unassociated-alpha upload must blend exactly like the PNG path.
    let rgba = [255, 0, 0, 128];
    let raw = Image::Loaded(
        LoadedImage::from_rgba8([1, 1], rgba.to_vec()).ok_or("invalid RGBA8 fixture")?,
    );
    let png = encoded_png([1, 1], &rgba)?;
    compiled.invoke_multi_page(
        0,
        Length(315.0),
        Length(12.0),
        Length(210.0),
        Length(270.0),
        raw,
    );
    interpreted.invoke(
        "multi-page",
        &[
            HostValue::Int(0),
            HostValue::Length(Length(315.0)),
            HostValue::Length(Length(12.0)),
            HostValue::Length(Length(210.0)),
            HostValue::Length(Length(270.0)),
            HostValue::Image(png),
        ],
    )?;
    let alpha = renderer
        .snapshot(&compiled.render(), 840, 720, 1.0, &input)?
        .rgba;
    let png = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 840, 720, 1.0, &input)?
        .rgba;
    assert_eq!(alpha, png);
    assert!(alpha.chunks_exact(4).any(|pixel| pixel[0] == 255
        && pixel[1].abs_diff(127) <= 1
        && pixel[2].abs_diff(127) <= 1
        && pixel[3] == 255));

    compiled.invoke_multi_page(
        0,
        Length(315.0),
        Length(12.0),
        Length(210.0),
        Length(270.0),
        Image::default(),
    );
    interpreted.invoke(
        "multi-page",
        &[
            HostValue::Int(0),
            HostValue::Length(Length(315.0)),
            HostValue::Length(Length(12.0)),
            HostValue::Length(Length(210.0)),
            HostValue::Length(Length(270.0)),
            HostValue::Image(Image::default()),
        ],
    )?;
    // A seam on a pixel center must sample both tiles' border pixels without
    // blending two partial coverage masks against the paper.
    let pixels = [128, 24, 50, 128].repeat(32);
    let left = Image::Loaded(
        LoadedImage::from_rgba8_window([4, 8], pixels.clone(), [0, 0, 3, 8])
            .ok_or("invalid left tile")?,
    );
    let right = Image::Loaded(
        LoadedImage::from_rgba8_window([4, 8], pixels, [1, 0, 3, 8]).ok_or("invalid right tile")?,
    );
    for (key, x, bitmap) in [("left", 350.25, left), ("right", 353.25, right)] {
        compiled.invoke_multi_tile(
            key.into(),
            Length(x),
            Length(39.0),
            Length(3.0),
            Length(8.0),
            bitmap.clone(),
        );
        interpreted.invoke(
            "multi-tile",
            &[
                HostValue::String(key.into()),
                HostValue::Length(Length(x)),
                HostValue::Length(Length(39.0)),
                HostValue::Length(Length(3.0)),
                HostValue::Length(Length(8.0)),
                HostValue::Image(bitmap),
            ],
        )?;
    }
    let fractional = renderer
        .snapshot(&compiled.render(), 1680, 1440, 2.0, &input)?
        .rgba;
    let dynamic = renderer
        .snapshot(interpreted.try_render()?.as_ref(), 1680, 1440, 2.0, &input)?
        .rgba;
    assert!(
        fractional == dynamic,
        "AOT and interpreter differ at fractional tile seams"
    );
    let mut seam_rows = 0;
    for row in fractional.chunks_exact(1680 * 4) {
        let left = &row[705 * 4..706 * 4];
        if left[0].abs_diff(191) <= 1 && left[1].abs_diff(139) <= 1 && left[2].abs_diff(152) <= 1 {
            assert_eq!(&row[706 * 4..707 * 4], left);
            assert_eq!(&row[707 * 4..708 * 4], left);
            seam_rows += 1;
        }
    }
    assert_eq!(seam_rows, 16, "the semi-transparent tiles must be visible");

    Ok(())
}

#[test]
fn pdf_tiles_avoid_reupload_during_a_short_scroll_reversal() -> Result<(), Box<dyn Error>> {
    use xrack_runtime::{ItemKind, update_profile};

    let document = PdfDocument::from_bytes(include_bytes!("sample.pdf").to_vec())?;
    let image = document.render_tile_image(0, [96, 96], [0, 0, 64, 64])?;
    let mut scene = Node::new(ItemKind::Window, None);
    let mut tile = Node::new(ItemKind::Image, None);
    tile.properties.insert("source", image.clone().into());
    tile.properties.insert("width", Length(64.0).into());
    tile.properties.insert("height", Length(64.0).into());
    scene.children.push(tile);
    let empty = Node::new(ItemKind::Window, None);
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device)?;
    let input = Interaction::default();
    let mut snapshot = |scene| -> Result<_, Box<dyn Error>> {
        let mut pixels = None;
        let profile = update_profile::measure(|| {
            pixels = Some(renderer.snapshot(scene, 96, 96, 1.0, &input));
        })
        .ok_or("missing render profile")?;
        Ok((
            pixels.ok_or("missing snapshot")??.rgba,
            profile.texture_upload_bytes,
        ))
    };

    let Image::Loaded(backing) = &image else {
        return Err("expected loaded tile".into());
    };
    let mut split = scene.clone();
    split.children.clear();
    for (x, u, v) in [(0.0, 0.0, 0.5), (32.0, 0.5, 1.0)] {
        let mut tile = scene.children[0].clone();
        let view = backing
            .clone()
            .with_sampling_clip([u, 0.0, v, 1.0])
            .ok_or("invalid tile view")?;
        tile.properties.insert("source", Image::Loaded(view).into());
        tile.properties.insert("x", Length(x).into());
        tile.properties.insert("width", Length(32.0).into());
        split.children.push(tile);
    }
    let (tiled, upload) = snapshot(&split)?;
    let expected = 65 * 65 * 4;
    assert_eq!(
        upload, expected,
        "the backing should upload once for both tiles"
    );
    let (first, upload) = snapshot(&scene)?;
    assert_eq!(upload, 0);
    assert!(tiled.iter().zip(&first).all(|(a, b)| a.abs_diff(*b) <= 1));
    snapshot(&empty)?;
    let (again, upload) = snapshot(&scene)?;
    assert_eq!(again, first);
    assert_eq!(upload, 0);
    let Image::Loaded(backing) = image else {
        return Err("expected loaded tile".into());
    };
    let clipped = backing
        .with_sampling_clip([0.25, 0.0, 0.75, 1.0])
        .ok_or("invalid fallback clip")?;
    let mut piece = scene.clone();
    piece.children[0]
        .properties
        .insert("source", Image::Loaded(clipped).into());
    piece.children[0]
        .properties
        .insert("x", Length(16.0).into());
    piece.children[0]
        .properties
        .insert("width", Length(32.0).into());
    let (cropped, upload) = snapshot(&piece)?;
    assert_eq!(upload, 0);
    for (crop, original) in cropped.chunks_exact(96 * 4).zip(first.chunks_exact(96 * 4)) {
        assert!(
            crop[17 * 4..47 * 4]
                .iter()
                .zip(&original[17 * 4..47 * 4])
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
    }
    for _ in 0..25 {
        snapshot(&empty)?;
    }
    let (after_eviction, upload) = snapshot(&scene)?;
    assert_eq!(after_eviction, first);
    assert_eq!(upload, expected);
    Ok(())
}
