use charts_ui::{ChartsDemo, ExpandedChartsDemo};
use dashboard_ui::ChartsDashboard;
use runfiles::Runfiles;
use xrack_interpreter::{HostValue, Program};
use xrack_layout::{HoverObservers, Interaction, Point, Size, prepare_scene_with_input};
use xrack_runtime::{Color, Component, Node, PointerEvent, PointerEventKind};
use xrack_testing::FixedText;

fn paths(node: &Node) -> Vec<String> {
    let mut paths = Vec::new();
    visit(node, &mut |node| {
        if let Some(commands) = node.text("commands").filter(|text| !text.is_empty()) {
            paths.push(commands.to_owned());
        }
    });
    paths
}

fn visit(node: &Node, action: &mut impl FnMut(&Node)) {
    action(node);
    for child in &node.children {
        visit(child, action);
    }
}

fn colored_marks(node: &Node, color: Color) -> usize {
    let mut count = 0;
    visit(node, &mut |node| {
        count += usize::from(node.color("background") == Some(color));
    });
    count
}

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn chart_program(source_variable: &str) -> TestResult<Program> {
    let path = Runfiles::create()?
        .rlocation(std::env::var(source_variable)?)
        .ok_or_else(|| format!("missing chart runfile for {source_variable}"))?;
    let source = std::fs::read_to_string(&path)?;
    let filename = path.to_str().ok_or("chart path must be UTF-8")?;
    let mut preview = xrack_compiler::prepare_preview(&source, filename, Default::default())?;
    let translations = preview.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&preview.module, &path, translations)?;
    Ok(program)
}

fn chart_node<'a>(root: &'a Node, id: &str) -> TestResult<&'a Node> {
    root.find(id)
        .ok_or_else(|| format!("missing chart node {id}").into())
}

#[test]
fn chart_projection_and_canvas_edits_match_in_both_backends() -> TestResult {
    let program = chart_program("XRACK_CHARTS_SOURCE")?;
    let interpreted = program.create("ChartsDemo").unwrap();
    let mut compiled = ChartsDemo::new();
    let snapshot = |aot: &Node, dynamic: &Node| {
        for (id, expected) in [("line", 6), ("area", 12), ("pie", 3), ("drawing", 3)] {
            let aot = paths(aot.find(id).unwrap());
            assert_eq!(aot.len(), expected, "{id}: {aot:?}");
            assert_eq!(aot, paths(dynamic.find(id).unwrap()), "{id}");
        }
        for id in ["bars", "scatter"] {
            let blue = Color(0x2563ebff);
            assert_eq!(colored_marks(aot.find(id).unwrap(), blue), 5, "{id}");
            assert_eq!(colored_marks(dynamic.find(id).unwrap(), blue), 5, "{id}");
        }
    };

    let initial = compiled.render();
    let original_line = paths(initial.find("line").unwrap());
    snapshot(&initial, &interpreted.try_render().unwrap());
    compiled.set_latest(91.0);
    interpreted.set("latest", HostValue::Float(91.0)).unwrap();
    let updated = compiled.render();
    assert_ne!(paths(updated.find("line").unwrap()), original_line);
    snapshot(&updated, &interpreted.try_render().unwrap());

    compiled.invoke_redraw();
    interpreted.invoke("redraw", &[]).unwrap();
    let updated = compiled.render();
    let dynamic = interpreted.try_render().unwrap();
    let drawing = updated.find("drawing").unwrap();
    let rendered = paths(drawing);
    assert_eq!(rendered, paths(dynamic.find("drawing").unwrap()));
    assert_eq!(rendered.len(), 3);
    assert!(rendered.iter().all(|path| path.contains(" a ")));
    let mut has_caption = false;
    visit(drawing, &mut |node| {
        has_caption |= node.text("text") == Some("From .xr Callback paint");
    });
    assert!(has_caption);
    Ok(())
}

const BLUE: Color = Color(0x2563ebff);
const GREEN: Color = Color(0x0d9488ff);
const RED: Color = Color(0xe11d48ff);

fn rectangles(node: &Node, color: Color) -> Vec<[f32; 4]> {
    let mut rectangles = Vec::new();
    visit(node, &mut |node| {
        if node.color("background") == Some(color)
            && let [Some(x), Some(y), Some(width), Some(height)] =
                ["x", "y", "width", "height"].map(|property| node.length(property))
        {
            rectangles.push([x, y, width, height]);
        }
    });
    rectangles
}

fn bars(node: &Node, color: Color) -> Vec<[f32; 4]> {
    rectangles(node, color)
        .into_iter()
        .filter(|&[_, _, width, height]| width != 10.0 || height != 10.0)
        .collect()
}

fn approx(left: f32, right: f32) {
    assert!((left - right).abs() < 0.001, "{left} vs {right}");
}

fn check_expanded_charts(compiled: &Node, interpreted: &Node, amount: f32) -> TestResult {
    for id in ["spline", "donut", "polar"] {
        let compiled_paths = paths(chart_node(compiled, id)?);
        assert_eq!(compiled_paths, paths(chart_node(interpreted, id)?), "{id}");
    }
    let spline = paths(chart_node(compiled, "spline")?);
    assert_eq!(spline.len(), 6);
    assert!(spline.iter().all(|path| path.contains(" C ")));
    let donut = paths(chart_node(compiled, "donut")?);
    assert_eq!(donut.len(), 3);
    assert!(donut.iter().all(|path| path.contains(" 0 0 0 ")));
    let polar = chart_node(compiled, "polar")?;
    assert_eq!(paths(polar).len(), 12);
    assert_eq!(colored_marks(polar, Color(0x7c3aedff)), 6);

    for id in [
        "stacked",
        "percent",
        "horizontal",
        "horizontal-stacked",
        "horizontal-percent",
    ] {
        let chart = chart_node(compiled, id)?;
        let dynamic = chart_node(interpreted, id)?;
        for color in [BLUE, GREEN, RED] {
            let marks = bars(chart, color);
            assert_eq!(marks.len(), 3, "{id}: {marks:?}");
            assert_eq!(marks, bars(dynamic, color), "{id}");
        }
        let [blue_x, blue_y, blue_width, blue_height] = bars(chart, BLUE)[0];
        let [green_x, green_y, green_width, green_height] = bars(chart, GREEN)[0];
        let [red_x, red_y, red_width, red_height] = bars(chart, RED)[0];
        if id == "horizontal" {
            assert!(blue_y < green_y && green_y < red_y);
            approx(blue_x, green_x);
            approx(red_x + red_width, blue_x);
        } else if id.starts_with("horizontal") {
            approx(blue_y, green_y);
            approx(blue_y, red_y);
            approx(blue_x + blue_width, green_x);
            approx(red_x + red_width, blue_x);
            approx(green_width / blue_width, 20.0 / amount);
            if id == "horizontal-percent" {
                approx(blue_width + green_width, red_width);
            }
        } else {
            approx(blue_x, green_x);
            approx(blue_x, red_x);
            approx(green_y + green_height, blue_y);
            approx(blue_y + blue_height, red_y);
            approx(green_height / blue_height, 20.0 / amount);
            if id == "percent" {
                approx(blue_height + green_height, red_height);
            }
        }
    }

    for (id, color, count) in [
        ("box", Color(0xbfdbfeff), 3),
        ("box", Color(0x1d4ed8ff), 12),
        ("candles", GREEN, 6),
        ("candles", Color(0xdc2626ff), 2),
    ] {
        let marks = rectangles(chart_node(compiled, id)?, color);
        assert_eq!(marks.len(), count, "{id}: {marks:?}");
        assert_eq!(marks, rectangles(chart_node(interpreted, id)?, color));
    }
    Ok(())
}

#[test]
fn expanded_charts_match_and_react_to_data_in_both_backends() -> TestResult {
    let program = chart_program("XRACK_CHARTS_SOURCE")?;
    let interpreted = program.create("ExpandedChartsDemo").unwrap();
    let mut compiled = ExpandedChartsDemo::new();

    let before = compiled.render();
    check_expanded_charts(&before, interpreted.try_render()?.as_ref(), 40.0)?;
    compiled.set_amount(70.0);
    interpreted.set("amount", HostValue::Float(70.0)).unwrap();

    let updated = compiled.render();
    check_expanded_charts(&updated, interpreted.try_render()?.as_ref(), 70.0)?;
    for id in ["spline", "donut"] {
        assert_ne!(
            paths(before.find(id).unwrap()),
            paths(updated.find(id).unwrap())
        );
    }
    Ok(())
}

#[test]
fn model_sum_requires_a_constant_numeric_field_path() {
    for (field, expected) in [
        ("root.field", "must be a constant string path"),
        (r#""label""#, "requires an int or float field"),
        (r#""missing""#, "requires an int or float field"),
    ] {
        let source = format!(
            r#"
            struct SumRecord {{ label: string, value: float }}
            export component Demo inherits Window {{
                private property <[SumRecord]> rows: [];
                in property <string> field: "value";
                out property <float> total <- Model.sum-prefix(root.rows, {field}, 1, 0);
            }}
            "#
        );
        let error = xrack_compiler::prepare_preview(&source, "sum-prefix.xr", Default::default())
            .err()
            .unwrap();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

fn text_values(node: &Node) -> Vec<String> {
    fn collect(node: &Node, labels: &mut Vec<String>) {
        if node.boolean("visible", true) {
            if let Some(label) = node.text("text") {
                labels.push(label.to_string());
            }
            for child in &node.children {
                collect(child, labels);
            }
        }
    }

    let mut labels = Vec::new();
    collect(node, &mut labels);
    labels
}

fn chart_snapshot(compiled: &Node, interpreted: &Node) -> TestResult {
    for id in [
        "trend",
        "conversion-trend",
        "gauge",
        "radar",
        "funnel",
        "treemap",
        "sankey",
    ] {
        let aot = chart_node(compiled, id)?;
        let dynamic = chart_node(interpreted, id)?;
        assert_eq!(paths(aot), paths(dynamic), "{id}");
        assert_eq!(text_values(aot), text_values(dynamic), "{id}");
    }
    Ok(())
}

#[test]
fn dashboard_geometry_and_shared_state_match_in_both_backends() -> TestResult {
    let program = chart_program("XRACK_DASHBOARD_SOURCE")?;
    let interpreted = program.create("ChartsDashboard").unwrap();
    let mut compiled = ChartsDashboard::new();
    let scene = compiled.render();
    chart_snapshot(&scene, interpreted.try_render()?.as_ref())?;
    assert!(
        !interpreted.scene_dirty(),
        "render should reach a stable cached scene"
    );
    assert_eq!(compiled.get_view_start(), 0.0);
    assert_eq!(compiled.get_view_end(), 5.0);
    assert_eq!(compiled.get_right_axis_max(), 60.0);
    assert_eq!(paths(scene.find("funnel").unwrap()).len(), 3);
    assert_eq!(paths(scene.find("sankey").unwrap()).len(), 8);
    assert!(
        paths(scene.find("sankey").unwrap())
            .iter()
            .all(|link| link.matches(" C ").count() == 2)
    );
    assert_eq!(
        colored_marks(scene.find("treemap").unwrap(), Color(0x93c5fdff)),
        1
    );

    compiled.invoke_zoom(1.0, 4.0);
    interpreted
        .invoke("zoom", &[HostValue::Float(1.0), HostValue::Float(4.0)])
        .unwrap();
    compiled.invoke_inspect(2.25);
    interpreted
        .invoke("inspect", &[HostValue::Float(2.25)])
        .unwrap();
    assert_eq!(
        (compiled.get_view_start(), compiled.get_view_end()),
        (1.0, 4.0)
    );
    assert_eq!(
        (compiled.get_linked_start(), compiled.get_linked_end()),
        (1.0, 4.0)
    );
    assert_eq!(compiled.get_cursor_date().as_str(), "2026-11-30");
    assert_eq!(compiled.get_linked_date().as_str(), "2026-11-30");
    let hovered = compiled.render();
    chart_snapshot(&hovered, interpreted.try_render()?.as_ref())?;
    let labels = text_values(hovered.find("trend").unwrap());
    assert!(
        labels.iter().any(|label| label == "Orders · 24 orders"),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "Conversion rate · 46%"),
        "{labels:?}"
    );

    compiled.invoke_toggle_orders();
    interpreted.invoke("toggle-orders", &[]).unwrap();
    compiled.set_latest(37.0);
    interpreted.set("latest", HostValue::Float(37.0)).unwrap();
    let updated = compiled.render();
    chart_snapshot(&updated, interpreted.try_render()?.as_ref())?;
    assert_eq!(compiled.get_hidden_count(), 1);
    assert!(
        !text_values(updated.find("trend").unwrap())
            .iter()
            .any(|label| label == "Orders · 24 orders")
    );
    assert_eq!(compiled.get_gauge_value(), 0.925);
    assert_ne!(
        rectangles(scene.find("treemap").unwrap(), Color(0x93c5fdff)),
        rectangles(updated.find("treemap").unwrap(), Color(0x93c5fdff)),
    );

    compiled.invoke_reset_view();
    interpreted.invoke("reset-view", &[]).unwrap();
    compiled.invoke_clear_inspection();
    interpreted.invoke("clear-inspection", &[]).unwrap();
    assert_eq!(compiled.get_linked_start(), 0.0);
    assert_eq!(compiled.get_linked_end(), 5.0);
    assert!(compiled.get_linked_date().is_empty());
    chart_snapshot(&compiled.render(), interpreted.try_render()?.as_ref())
}

fn use_dashboard_pointer<C: Component>(ui: &mut C) -> TestResult {
    let mut observers = HoverObservers::default();
    let input = Interaction::default();
    let prepare = |ui: &C| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(1120.0, 820.0),
            &mut FixedText,
            &input,
        )
    };
    let (scene, layout) = prepare(ui);
    let point = Point { x: 280.0, y: 145.0 };
    for delivery in observers.sync(&input, &scene, &layout, Some(point)) {
        assert!(delivery.apply(ui, &scene));
    }

    let (scene, layout) = prepare(ui);
    assert!(
        text_values(chart_node(&scene, "conversion-trend")?)
            .iter()
            .any(|label| label == "View 2026-11-30")
    );
    let start = Point { x: 178.4, y: 320.0 };
    let end = Point { x: 485.6, y: 320.0 };
    let (mut sequence, down) = input
        .begin_pointer_sequence(
            &scene,
            &layout,
            start,
            PointerEvent::default(),
            std::time::Instant::now(),
        )
        .ok_or("range track rejected the pointer")?;
    assert!(down.apply(ui, &scene));
    for kind in [PointerEventKind::Move, PointerEventKind::Up] {
        let (scene, layout) = prepare(ui);
        let delivery = sequence
            .sample(&input, &scene, &layout, end, kind, Default::default())
            .ok_or("missing range track pointer delivery")?;
        assert!(delivery.apply(ui, &scene));
    }
    Ok(())
}

#[test]
fn dashboard_pointer_hover_and_brush_follow_the_same_path() -> TestResult {
    let program = chart_program("XRACK_DASHBOARD_SOURCE")?;
    let mut interpreted = program.create("ChartsDashboard").unwrap();
    let mut compiled = ChartsDashboard::new();
    use_dashboard_pointer(&mut compiled)?;
    use_dashboard_pointer(&mut interpreted)?;
    approx(compiled.get_view_start() as f32, 1.0);
    approx(compiled.get_view_end() as f32, 4.0);
    assert_eq!(
        interpreted.get("view-start").unwrap(),
        HostValue::Float(compiled.get_view_start())
    );
    assert_eq!(
        interpreted.get("linked-end").unwrap(),
        HostValue::Float(compiled.get_linked_end())
    );
    Ok(())
}
