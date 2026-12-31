use library_ui::Library;
use std::time::{Duration, Instant};
use xrack_interpreter::load_mlir_file;
use xrack_layout::{
    Interaction, PreparedFrame, ScrollGestureKind, WindowSession, prepare_scene_with_input,
};
use xrack_runtime::{Component, ControlAction, Node, Value, VecModel, group_index};
use xrack_testing::{FixedText, Point, Size, UiDriver};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn reading_offset<C: Component>(ui: &UiDriver<C>) -> Result<f32> {
    let path = ui.path("reading");
    let item = ui.layout_at(&path).ok_or("missing reading layout")?;
    Ok(item.scroll.ok_or("missing vertical scroll range")?.offset)
}

fn verify<C: Component>(
    component: C,
    select: impl Fn(&mut C, &str),
    replace_first: impl Fn(&mut C),
) -> Result<()> {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 700.0));
    assert!(ui.scroll("reading", Point { x: 0.0, y: 237.0 }));
    assert_eq!(reading_offset(&ui)?, 237.0);
    ui.update(|app| select(app, "Forest"));
    assert_eq!(reading_offset(&ui)?, 0.0);
    assert!(ui.scroll("reading", Point { x: 0.0, y: 123.0 }));
    ui.update(|app| select(app, "Coast"));
    assert_eq!(reading_offset(&ui)?, 237.0);
    ui.update(|app| select(app, "Forest"));
    assert_eq!(reading_offset(&ui)?, 123.0);
    let forest = ui
        .node("reading")
        .mounted_item()
        .ok_or("missing reading mount")?
        .clone();
    ui.click("pin");
    assert_eq!(reading_offset(&ui)?, 123.0);
    assert_eq!(ui.node("reading").mounted_item(), Some(&forest));
    ui.update(|app| select(app, "Coast"));
    assert_eq!(reading_offset(&ui)?, 237.0);
    ui.update(|app| select(app, "Forest"));
    ui.update(replace_first);
    assert_eq!(reading_offset(&ui)?, 0.0);
    assert_ne!(ui.node("reading").mounted_item(), Some(&forest));
    ui.update(|app| select(app, "Coast"));
    assert_eq!(reading_offset(&ui)?, 237.0);
    ui.update(|app| select(app, "Hills"));
    ui.resize(Size::new(720.0, 1200.0));
    ui.update(|app| select(app, "Coast"));
    let clamped = reading_offset(&ui)?;
    assert!(clamped < 237.0, "reading position after resize: {clamped}");
    ui.resize(Size::new(390.0, 700.0));
    assert_eq!(reading_offset(&ui)?, clamped);
    Ok(())
}

fn check_layout(mode: i64) -> Result<()> {
    let mut app = Library::new();
    app.set_mode(mode);
    verify(
        app,
        |app, name| app.set_selected(name.into()),
        |app| {
            let model = app.model_shelves();
            let Some(first) = model.remove(0) else {
                panic!("missing first shelf")
            };
            assert_eq!(first.name, "Forest");
            assert!(model.insert(0, first));
        },
    )?;
    let program = load_mlir_file("examples/mobile-session/library.mlir")?;
    let app = program.create("Library")?;
    app.set("mode", Value::Int(mode))?;
    let rows = app.record_model("shelves")?;
    verify(
        app,
        |app, name| assert!(app.set("selected", Value::String(name.into())).is_ok()),
        |_| {
            let model = rows.model();
            let Some(first) = model.remove(0) else {
                panic!("missing first shelf")
            };
            assert!(model.insert(0, first));
        },
    )
}

#[test]
fn swipe_pages_remember_scroll_by_record() -> Result<()> {
    check_layout(0)
}

#[test]
fn tabs_remember_scroll_by_record() -> Result<()> {
    check_layout(1)
}

#[test]
fn stacked_items_remember_scroll_by_record() -> Result<()> {
    check_layout(2)
}

fn article_title(list: &Node, slot: usize) -> Option<&str> {
    list.children
        .get(slot)?
        .children
        .first()?
        .children
        .last()?
        .text("text")
}

fn check_article(list: &Node, first: usize) -> Result<()> {
    let metrics = list.list_view().metrics.ok_or("missing virtual list")?;
    assert_eq!(metrics.first_row, first);
    assert!(
        list.children.len() <= 6,
        "prepared {} rows",
        list.children.len()
    );
    assert_eq!(article_title(list, 0), Some("Report 5000"));
    assert_eq!(article_title(list, 1), Some("Report 5001"));
    Ok(())
}

fn verify_live_feed<C: Component>(
    component: C,
    reports: &VecModel<String>,
    mode: i64,
    select: impl Fn(&mut C, &str),
) -> Result<()> {
    let size = Size::new(390.0, 700.0);
    let mut ui = UiDriver::headless(component, size);
    const OFFSET: f32 = 5000.0 * 112.0 + 17.0;
    assert!(ui.scroll("reading", Point { x: 0.0, y: OFFSET }));
    assert_eq!(reading_offset(&ui)?, OFFSET);
    check_article(ui.node("reading"), 5000)?;
    ui.update(|app| select(app, "Forest"));
    assert!(ui.scroll("reading", Point { x: 0.0, y: 73.0 }));
    assert_eq!(reading_offset(&ui)?, 73.0);
    ui.update(|_| assert!(reports.insert(0, "Breaking news".into())));
    if mode != 0 {
        ui.click("pin");
        ui.update(|app| select(app, "Coast"));
        assert_eq!(reading_offset(&ui)?, OFFSET + 112.0);
        check_article(ui.node("reading"), 5001)?;
        // The former first record disappears while the page is hidden.
        // The next surviving row should remain at its previous screen y.
        ui.update(|app| select(app, "Forest"));
        assert_eq!(reading_offset(&ui)?, 73.0);
        assert_eq!(reports.remove(5001).as_deref(), Some("Report 5000"));
        ui.update(|app| select(app, "Coast"));
        assert_eq!(reading_offset(&ui)?, OFFSET);
        assert_eq!(article_title(ui.node("reading"), 0), Some("Report 4999"));
        assert_eq!(article_title(ui.node("reading"), 1), Some("Report 5001"));
        return Ok(());
    }

    let mut input = ui.input().clone();
    let now = Instant::now();
    let start = Point { x: 44.0, y: 320.0 };
    let end = Point { x: 300.0, y: 320.0 };
    assert!(input.begin_scroll_gesture(
        ui.scene(),
        ui.layout(),
        start,
        now,
        ScrollGestureKind::Touch
    ));
    assert!(input.move_scroll_gesture(
        ui.scene(),
        ui.layout(),
        end,
        now + Duration::from_millis(75)
    ));
    let mut session = WindowSession::default();
    session.publish_size(ui.component(), size);
    let path = ui.path("pages");
    let reading = ui.path("reading");
    let nested = &reading[path.len() + 1..];
    let mut preview = |input: &mut Interaction, inserted: usize| -> Result<PreparedFrame> {
        let frame = session.prepare_component(
            ui.component(),
            ui.component().render_shared(),
            input,
            None,
            |scene, viewport, _| {
                prepare_scene_with_input(ui.component(), scene, viewport, &mut FixedText, input)
            },
        );
        input.reconcile_frame(&frame, None);
        let pages = frame.scene().at_path(&path).ok_or("missing pages")?;
        assert_eq!(group_index(pages), Some(1));
        assert!(pages.children[0].children.is_empty());
        assert!(pages.children[2].children.is_empty());
        let (slot, neighbor) = pages
            .stack_view()
            .swipe_preview
            .as_ref()
            .and_then(|preview| preview.page.as_ref())
            .ok_or("missing adjacent page")?;
        assert_eq!(*slot, 0);
        let list = neighbor.find("reading").ok_or("missing adjacent list")?;
        check_article(list, 5000 + inserted)?;
        let layout = frame.layout();
        let scroll = layout
            .at_path(&path)
            .and_then(|item| item.swipe_preview.as_ref())
            .and_then(|page| page.at_path(nested))
            .and_then(|item| item.scroll)
            .ok_or("missing adjacent scroll")?;
        assert_eq!(scroll.offset, OFFSET + 112.0 * inserted as f32);
        assert_eq!(
            layout
                .at_path(&reading)
                .and_then(|item| item.scroll)
                .map(|s| s.offset),
            Some(73.0)
        );
        Ok(frame)
    };
    preview(&mut input, 1)?;
    // Even without another pointer movement, a live update must refresh the
    // adjacent page without changing the active page or losing the gesture.
    assert!(reports.insert(0, "Another update".into()));
    let drag = preview(&mut input, 2)?;
    let action = input
        .end_scroll_gesture(
            drag.scene(),
            drag.layout(),
            end,
            now + Duration::from_millis(140),
        )
        .control
        .ok_or("page swipe did not commit")?;
    ui.update(|app| assert!(app.control_at(drag.scene(), &action.path, action.action)));
    assert_eq!(reading_offset(&ui)?, OFFSET + 224.0);
    check_article(ui.node("reading"), 5002)?;
    Ok(())
}

fn live_feed(mode: i64) -> Result<()> {
    let reports = || {
        VecModel::from(
            (0..10_000)
                .map(|i| format!("Report {i}"))
                .collect::<Vec<_>>(),
        )
    };
    let titles = reports();
    let mut app = Library::new();
    app.set_mode(mode);
    let mut shelves = app.get_shelves();
    shelves[0].titles = titles.clone();
    app.set_shelves(shelves);
    verify_live_feed(app, &titles, mode, |app, name| {
        app.set_selected(name.into())
    })?;

    let titles = reports();
    let program = load_mlir_file("examples/mobile-session/library.mlir")?;
    let app = program.create("Library")?;
    app.set("mode", Value::Int(mode))?;
    let shelves = app.record_model("shelves")?;
    let coast = shelves
        .model()
        .row(0)
        .ok_or("missing Coast")?
        .with_overrides(vec![("titles", Value::StringModel(titles.clone()))]);
    assert!(shelves.model().set_row(0, coast));
    verify_live_feed(app, &titles, mode, |app, name| {
        assert!(app.set("selected", Value::String(name.into())).is_ok());
    })
}

#[test]
fn swipe_previews_the_same_virtual_rows_as_the_committed_page() -> Result<()> {
    live_feed(0)
}

#[test]
fn tabs_restore_live_feeds_after_reorder_and_anchor_deletion() -> Result<()> {
    live_feed(1)
}

#[test]
fn stacked_pages_restore_live_feeds_after_reorder_and_anchor_deletion() -> Result<()> {
    live_feed(2)
}

fn verify_reselection<C: Component>(
    app: C,
    mode: i64,
    counters: impl Fn(&C) -> Result<(i64, i64, i64)>,
) -> Result<()> {
    use xrack_layout::{ActivationKey, NavigationKey};
    let mut ui = UiDriver::headless(app, Size::new(390.0, 700.0));
    let bar = ui.path(if mode == 1 { "tabs" } else { "bar" });
    let header = |index| {
        let mut path = bar.clone();
        path.push(index);
        path
    };
    let scroll = Point { x: 0.0, y: 235.0 };
    assert!(ui.scroll("reading", scroll));
    ui.click_at_path(&header(1));
    assert_eq!(reading_offset(&ui)?, 0.0);
    assert_eq!(counters(ui.component())?, (1, 0, -1));
    assert!(ui.scroll("reading", scroll));
    ui.click_at_path(&header(1));
    assert_eq!(reading_offset(&ui)?, 0.0);
    assert_eq!(counters(ui.component())?, (1, 1, 1));
    assert!(ui.scroll("reading", scroll));
    ui.click("pin");
    assert_eq!(reading_offset(&ui)?, 235.0);
    ui.click_at_path(&header(0));
    assert_eq!(counters(ui.component())?, (1, 2, 0));
    assert_eq!(reading_offset(&ui)?, 0.0);
    assert!(ui.scroll("reading", scroll));
    ui.navigate(NavigationKey::Home);
    assert_eq!(counters(ui.component())?, (1, 2, 0));
    assert_eq!(reading_offset(&ui)?, 235.0);
    assert!(ui.activate(ActivationKey::Enter));
    assert_eq!(counters(ui.component())?, (1, 3, 0));
    assert_eq!(reading_offset(&ui)?, 0.0);
    let forest = ui.scene().clone();
    ui.click_at_path(&header(1));
    assert_eq!(reading_offset(&ui)?, 235.0);
    ui.update(|app| assert!(!app.control_at(&forest, &bar, ControlAction::ReselectTab(0))));
    assert_eq!(reading_offset(&ui)?, 235.0);
    assert_eq!(counters(ui.component())?, (2, 3, 0));
    Ok(())
}

#[test]
fn reselecting_a_tab_scrolls_only_the_current_page_to_the_top() -> Result<()> {
    let program = load_mlir_file("examples/mobile-session/library.mlir")?;
    for mode in 0..=2 {
        let mut app = Library::new();
        app.set_mode(mode);
        verify_reselection(app, mode, |app| {
            Ok((
                app.get_selections(),
                app.get_reselections(),
                app.get_last_reselected(),
            ))
        })?;
        let app = program.create("Library")?;
        app.set("mode", Value::Int(mode))?;
        verify_reselection(app, mode, |app| {
            let read = |name| -> Result<i64> {
                let Value::Int(value) = app.get(name)? else {
                    return Err("missing tab counter".into());
                };
                Ok(value)
            };
            Ok((
                read("selections")?,
                read("reselections")?,
                read("last-reselected")?,
            ))
        })?;
    }
    Ok(())
}
