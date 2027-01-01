use canvas_playground_ui::{CanvasPaintLifecycle, CanvasPlayground};
use runfiles::Runfiles;
use xrack_interpreter::{HostValue, Program};
use xrack_layout::{FrameCache, Interaction, Size, prepare_scene_with_input};
use xrack_runtime::{Component, ItemKind, Length, Node, PropertyRef, TimerQueue};
use xrack_testing::FixedText;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn shapes(node: &Node) -> Vec<&Node> {
    let mut nodes = vec![node];
    for child in &node.children {
        nodes.extend(shapes(child));
    }
    nodes
}

fn dashes(node: &Node) -> Vec<i64> {
    match node.properties.get("stroke-dashes") {
        Some(PropertyRef::IntList(model)) => model.clone(),
        Some(PropertyRef::IntModel(model)) => model.snapshot(),
        _ => Vec::new(),
    }
}

fn canvas_node(scene: &Node) -> TestResult<&Node> {
    scene
        .find("drawing")
        .ok_or_else(|| "missing Canvas drawing".into())
}

fn paint_on_next_frame(component: &impl Component) -> TestResult {
    let time = std::time::Instant::now();
    let input = Interaction::default();
    let size = Size::new(590.0, 330.0);
    let mut cache = FrameCache::default();
    let mut sync = |timers: &mut TimerQueue| {
        let frame = cache.prepare(component.render_shared(), size, &input, |scene| {
            prepare_scene_with_input(component, scene, size, &mut FixedText, &input)
        });
        timers.sync(time, frame.window_effects().timers());
    };
    let mut timers = TimerQueue::default();
    sync(&mut timers);
    let mut deliveries = timers.frame_deliveries(time).into_iter();
    let delivery = deliveries
        .next()
        .ok_or("expected a Canvas frame delivery")?;
    assert!(deliveries.next().is_none());
    assert!(delivery.fire());
    sync(&mut timers);
    assert!(!timers.has_frame_animations());
    Ok(())
}

#[test]
fn canvas_styles_images_and_saved_state_match_in_aot_and_interpreter() -> TestResult {
    let path = Runfiles::create()
        .unwrap()
        .rlocation(std::env::var("XRACK_CANVAS_SOURCE").unwrap())
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let mut prepared =
        xrack_compiler::prepare_preview(&source, path.to_str().unwrap(), Default::default())
            .unwrap();
    let translations = prepared.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&prepared.module, &path, translations).unwrap();
    let interpreted = program.create("CanvasPlayground").unwrap();
    let mut compiled = CanvasPlayground::new();
    assert!(compiled.get_hits_outline());
    assert!(!compiled.get_hits_hole());
    assert!(compiled.get_hits_winding());
    for (name, expected) in [
        ("hits-outline", true),
        ("hits-hole", false),
        ("hits-winding", true),
    ] {
        assert_eq!(interpreted.get(name).unwrap(), HostValue::Bool(expected));
    }

    let compare = |aot: &Node, dynamic: &Node| -> TestResult {
        let a = shapes(canvas_node(aot)?);
        let b = shapes(canvas_node(dynamic)?);
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b.iter()) {
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.text("commands"), b.text("commands"));
            assert_eq!(a.text("text"), b.text("text"));
            for key in [
                "transform",
                "clip",
                "opacity",
                "__canvas-clip-x",
                "__canvas-clip-y",
                "__canvas-clip-w",
                "__canvas-clip-h",
                "__canvas-paint-alpha",
                "source-clip-x",
                "source-clip-width",
            ] {
                assert_eq!(a.properties.get(key), b.properties.get(key), "{key}");
            }
            assert_eq!(dashes(a), dashes(b));
        }
        Ok(())
    };
    let initial = compiled.render();
    compare(&initial, interpreted.try_render()?.as_ref())?;
    let initial_shapes = shapes(canvas_node(&initial)?);
    let image = initial_shapes
        .iter()
        .find(|node| node.kind == ItemKind::Image)
        .unwrap();
    assert_eq!(image.int("source-clip-x"), Some(4));
    assert_eq!(image.int("source-clip-width"), Some(4));
    assert!(
        initial_shapes
            .iter()
            .any(|node| node.kind == ItemKind::Path && node.boolean("fill-even-odd", false))
    );
    assert!(
        initial_shapes
            .iter()
            .any(|node| node.text("stroke-line-cap") == Some("round")
                && node.text("stroke-line-join") == Some("bevel"))
    );

    compiled.invoke_stamp();
    interpreted.invoke("stamp", &[]).unwrap();
    assert_eq!(compiled.get_command_count(), 7);
    assert_eq!(interpreted.get("command-count").unwrap(), HostValue::Int(7));
    let updated = compiled.render();
    assert!(
        shapes(canvas_node(&updated)?).iter().any(|node| {
            node.length("__canvas-clip-x") == Some(350.0)
                && node.length("__canvas-clip-y") == Some(26.0)
                && node.length("__canvas-clip-w") == Some(150.0)
                && node.length("__canvas-clip-h") == Some(64.0)
                && node
                    .number("__canvas-paint-alpha")
                    .is_some_and(|opacity| (opacity - 0.62).abs() < 0.0001)
        }),
        "the stamp lost its clip or per-paint opacity"
    );
    compare(&updated, interpreted.try_render()?.as_ref())?;

    compiled.invoke_request();
    compiled.invoke_request();
    interpreted.invoke("request", &[]).unwrap();
    interpreted.invoke("request", &[]).unwrap();
    paint_on_next_frame(&compiled)?;
    paint_on_next_frame(&interpreted)?;
    assert_eq!(compiled.get_paint_count(), 1);
    assert_eq!(interpreted.get("paint-count").unwrap(), HostValue::Int(1));
    assert_eq!(compiled.get_paint_width().0, 558.0);
    compare(&compiled.render(), interpreted.try_render()?.as_ref())?;

    compiled.invoke_request_tiles();
    interpreted.invoke("request-tiles", &[]).unwrap();
    paint_on_next_frame(&compiled)?;
    paint_on_next_frame(&interpreted)?;
    assert_eq!(compiled.get_paint_count(), 2);
    assert_eq!(compiled.get_paint_x().0, -5.0);
    assert_eq!(compiled.get_paint_width().0, 585.0);
    assert_eq!(
        interpreted.get("paint-width").unwrap(),
        HostValue::Length(xrack_runtime::Length(585.0))
    );
    let moved = xrack_runtime::Length(17.0);
    compiled.set_pan_x(moved);
    interpreted.set("pan-x", HostValue::Length(moved)).unwrap();
    paint_on_next_frame(&compiled)?;
    paint_on_next_frame(&interpreted)?;
    assert_eq!(compiled.get_paint_count(), 2);
    assert_eq!(interpreted.get("paint-count").unwrap(), HostValue::Int(2));
    compiled.invoke_request();
    interpreted.invoke("request", &[]).unwrap();
    paint_on_next_frame(&compiled)?;
    paint_on_next_frame(&interpreted)?;
    assert_eq!(compiled.get_paint_count(), 3);
    assert_eq!(compiled.get_paint_x(), moved);
    assert_eq!(compiled.get_paint_width().0, 558.0);
    assert_eq!(interpreted.get("paint-count").unwrap(), HostValue::Int(3));
    assert_eq!(
        interpreted.get("paint-x").unwrap(),
        HostValue::Length(moved)
    );
    exercise_paint_lifecycle(&program)
}

fn exercise_paint_lifecycle(program: &Program) -> TestResult {
    let mut compiled = CanvasPaintLifecycle::new();
    let interpreted = program.create("CanvasPaintLifecycle")?;
    let check = |compiled: &CanvasPaintLifecycle, count, region: [i64; 4]| -> TestResult {
        paint_on_next_frame(compiled)?;
        paint_on_next_frame(&interpreted)?;
        assert_eq!(compiled.get_paint_count(), count);
        assert_eq!(interpreted.get("paint-count")?, HostValue::Int(count));
        assert_eq!(
            [
                compiled.get_paint_x(),
                compiled.get_paint_y(),
                compiled.get_paint_width(),
                compiled.get_paint_height(),
            ],
            region,
        );
        for (field, expected) in ["paint-x", "paint-y", "paint-width", "paint-height"]
            .into_iter()
            .zip(region)
        {
            assert_eq!(interpreted.get(field)?, HostValue::Int(expected), "{field}");
        }
        Ok(())
    };

    compiled.set_viewport_width(Length(0.0));
    interpreted.set("viewport-width", HostValue::Length(Length(0.0)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert!(scene.timers().is_empty());
    }
    compiled.set_viewport_width(Length(16.0));
    interpreted.set("viewport-width", HostValue::Length(Length(16.0)))?;

    // Qt Quick 6.11.3 expands the first visible region and a sparse redraw
    // to the tile grid of the logical canvas, including offscreen tile edges.
    check(&compiled, 1, [0, 0, 24, 24])?;
    let dirty = |compiled: &mut CanvasPaintLifecycle, rect: [f64; 4]| -> TestResult {
        let [x, y, width, height] = rect.map(Length);
        compiled.invoke_request_region(x, y, width, height);
        interpreted.invoke(
            "request-region",
            &rect.map(|value| HostValue::Length(Length(value))),
        )?;
        Ok(())
    };
    dirty(&mut compiled, [6.0, 5.0, 2.0, 2.0])?;
    check(&compiled, 2, [0, 0, 8, 8])?;
    dirty(&mut compiled, [10.0, 9.0, 1.0, 1.0])?;
    dirty(&mut compiled, [17.0, 12.0, 1.0, 1.0])?;
    dirty(&mut compiled, [40.0, 21.0, 5.0, 5.0])?;
    check(&compiled, 3, [8, 8, 16, 16])?;

    compiled.set_origin_x(Length(13.0));
    interpreted.set("origin-x", HostValue::Length(Length(13.0)))?;
    check(&compiled, 3, [8, 8, 16, 16])?;

    compiled.set_tile_width(Length(6.0));
    compiled.set_tile_height(Length(4.0));
    interpreted.set("tile-width", HostValue::Length(Length(6.0)))?;
    interpreted.set("tile-height", HostValue::Length(Length(4.0)))?;
    dirty(&mut compiled, [14.0, 5.0, 2.0, 2.0])?;
    check(&compiled, 4, [12, 4, 6, 4])
}
