use super::*;
use xrack_runtime::{
    Color, ListRowRenderer, Property, RowSelection, SelectionTarget, StandardTableRowCache,
    TableHeader, TableRowOrder, TableSelection, TableSelectionAction, VecModel,
};

struct View;
impl Component for View {
    fn render(&self) -> Node {
        Node::hidden()
    }
    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
}

fn table(
    model: Rc<VecModel<i64>>,
    reads: Rc<std::cell::Cell<usize>>,
    revision: Rc<Property<i64>>,
) -> Node {
    let rows = TableRowOrder::default().rows(model);
    let projection = StandardTableRowCache::default();
    let mut view = node("TableView", "stock");
    length(&mut view, "width", 200.);
    length(&mut view, "height", 150.);
    length(&mut view, "row-height", 24.);
    view.set_visible_rows(
        ListMetrics {
            row_count: 20,
            first_row: 0,
        },
        0,
    );
    view.table_view_mut().header = Some(TableHeader {
        columns: vec![node("TableColumn", "value"), node("TableColumn", "other")].into(),
        column_widths: Default::default(),
        sort: None,
    });
    view.set_list_row_renderer(ListRowRenderer::tracked_window(
        move |window, columns, _| {
            reads.set(reads.get() + 1);
            revision.get(|| 0);
            window.render(|range| {
                projection.render(
                    || rows.clone(),
                    range,
                    columns,
                    None,
                    2,
                    |_| None,
                    |value, _| value.to_string(),
                    |_| None,
                )
            })
        },
    ));
    view
}

#[test]
fn a_paint_change_outside_a_table_reuses_projection_but_not_the_old_parent() {
    let model = Rc::new(VecModel::from((0..20).collect::<Vec<i64>>()));
    let reads = Rc::new(std::cell::Cell::default());
    let revision = Rc::new(Property::default());
    let mut panel = node("Rectangle", "panel");
    panel.mark_paint_only_background();
    panel.push_child(table(model, reads.clone(), revision.clone()));
    panel.set_natural_paint_order();
    let mut base = Rc::new(panel.into_shared());
    let mut cache = FrameCache::default();
    let size = Size::new(300., 180.);
    let input = Interaction::default();
    let solve = |base| prepare_scene_with_input(&View, base, size, &mut Text, &input);
    let old = cache.prepare(base.clone(), size, &input, solve);
    assert!(!old.uses_base_scene());
    let visits = reads.get();
    assert!(visits > 0);
    for tint in [Color(0xff1111ff), Color(0x2266ffff)] {
        Rc::make_mut(&mut base).write_input("background", tint);
        let next = cache.prepare(base.clone(), size, &input, solve);
        assert_eq!(reads.get(), visits);
        assert_eq!(next.preparation(), FramePreparation::Reused);
        assert_eq!(next.scene().color("background"), Some(tint));
        assert_ne!(old.scene().color("background"), Some(tint));
        assert!(next.scene().children[0].shares_storage_with(&old.scene().children[0]));
        assert!(Rc::ptr_eq(old.layout(), next.layout()));
        assert_eq!(next.scene_delta().updates().len(), 1);
        assert!(next.scene_delta().changes().unwrap().paint);
    }
    revision.set(1);
    let refreshed = cache.prepare(base.clone(), size, &input, solve);
    assert!(reads.get() > visits);
    assert_eq!(refreshed.preparation(), FramePreparation::LaidOut);
    let mut changed = (*base).clone();
    length(&mut changed.children_mut()[0], "row-height", 32.);
    let changed = Rc::new(changed);
    let result = cache.prepare(changed.clone(), size, &input, solve);
    let (fresh, layout) = solve(changed);
    assert_eq!(result.scene().as_ref(), fresh.as_ref());
    assert_eq!(result.layout().as_ref(), &layout);
}

#[test]
fn cell_selection_detaches_only_rows_whose_visible_marks_change() {
    let model = Rc::new(VecModel::from((0..20).collect::<Vec<i64>>()));
    let mut view = table(model.clone(), Default::default(), Default::default());
    let selection = TableSelection::default();
    let state = || selection.snapshot(&*model, None, SelectionTarget::Cells, 2, false);
    let input = Interaction::default();
    let size = Size::new(200., 150.);
    let mut rows = RowLayoutCache::default();
    let mut render = |view: &Node| {
        prepare_scene_with_row_cache(
            &View,
            Rc::new(view.clone()),
            size,
            &mut Text,
            &input,
            &mut rows,
        )
    };
    view.list_view_mut().selection = Some(Rc::new(state()));
    render(&view);
    let (old, _) = render(&view);
    selection
        .apply(
            &*model,
            &state(),
            None,
            TableSelectionAction::Cell {
                row: 1,
                column: 0,
                operation: RowSelection::Replace,
            },
        )
        .unwrap();
    view.list_view_mut().selection = Some(Rc::new(state()));
    let (selected, layout) = render(&view);
    assert!(selected.children[0].shares_storage_with(&old.children[0]));
    assert!(!selected.children[1].shares_storage_with(&old.children[1]));
    assert!(
        selected
            .at_path(&[1, 0, 0])
            .unwrap()
            .boolean("table-selected", false)
    );
    assert!(
        !old.at_path(&[1, 0, 0])
            .unwrap()
            .boolean("table-selected", false)
    );
    let (fresh, expected) = prepare_scene_with_input(&View, Rc::new(view), size, &mut Text, &input);
    assert_eq!(*selected, *fresh);
    assert_eq!(layout, expected);
}

#[test]
fn unknown_host_reads_prevent_projection_reuse() {
    let model = Rc::new(VecModel::from((0..20).collect::<Vec<i64>>()));
    let reads = Rc::new(std::cell::Cell::default());
    let mut view = table(model, reads.clone(), Rc::new(Property::default()));
    let tracked = view.list_row_renderer().unwrap();
    view.set_list_row_renderer(ListRowRenderer::with_columns(move |range, columns| {
        tracked.render_in_columns(range, columns)
    }));
    let mut panel = node("Rectangle", "panel");
    panel.mark_paint_only_background();
    panel.push_child(view);
    let mut base = Rc::new(panel.into_shared());
    let mut cache = FrameCache::default();
    let size = Size::new(300., 180.);
    let input = Interaction::default();
    let solve = |base| prepare_scene_with_input(&View, base, size, &mut Text, &input);
    let first = cache.prepare(base.clone(), size, &input, solve);
    let previous = reads.get();
    Rc::make_mut(&mut base).write_input("background", Color(0x222222ff));
    let next = cache.prepare(base, size, &input, solve);
    assert!(previous > 0 && reads.get() > previous);
    assert_ne!(next.generation(), first.generation());
    assert_eq!(next.preparation(), FramePreparation::LaidOut);
}

#[test]
fn a_dirty_table_does_not_request_its_neighbors_delegates() {
    let (reads_a, reads_b) = (
        Rc::new(std::cell::Cell::default()),
        Rc::new(std::cell::Cell::default()),
    );
    let (state_a, state_b) = (Rc::new(Property::default()), Rc::new(Property::default()));
    let mut window = node("Window", "root");
    for (i, (counter, state)) in [
        (reads_a.clone(), state_a.clone()),
        (reads_b.clone(), state_b.clone()),
    ]
    .into_iter()
    .enumerate()
    {
        let mut view = table(
            Rc::new(VecModel::from((0..20).collect::<Vec<i64>>())),
            counter,
            state,
        );
        length(&mut view, "x", i as f64 * 220.);
        view.set_static_id(Some(if i == 0 { "left" } else { "right" }));
        window.push_child(view);
    }
    let scene = Rc::new(window.into_shared());
    let mut rows = RowLayoutCache::default();
    let mut frames = FrameCache::default();
    let input = Interaction::default();
    let viewport = Size::new(450., 170.);
    let mut frame = || {
        frames.prepare(scene.clone(), viewport, &input, |scene| {
            prepare_scene_with_row_cache(&View, scene, viewport, &mut Text, &input, &mut rows)
        })
    };
    let initial = frame();
    let first = (reads_a.get(), reads_b.get());
    assert!(first.0 > 0 && first.1 > 0);
    state_a.set(1);
    let left = frame();
    assert_eq!(left.preparation(), FramePreparation::LaidOut);
    assert_eq!((reads_a.get(), reads_b.get()), (first.0 + 1, first.1));
    assert_eq!(left.layout(), initial.layout());
    state_b.set(1);
    let right = frame();
    assert_eq!((reads_a.get(), reads_b.get()), (first.0 + 1, first.1 + 1));
    assert_eq!(frame().preparation(), FramePreparation::Reused);
    assert_eq!(rows.stats().table_projection_reuses, 2);
    let (fresh, expected) = prepare_scene_with_input(&View, scene, viewport, &mut Text, &input);
    assert_eq!(right.scene(), &fresh);
    assert_eq!(right.layout().as_ref(), &expected);
}

#[test]
fn retained_table_rechecks_model_rows_and_the_order_stamp() {
    let model = Rc::new(VecModel::from((0..20).collect::<Vec<i64>>()));
    let reads = Rc::new(std::cell::Cell::default());
    let mut view = table(model.clone(), reads.clone(), Default::default());
    let mut rows = RowLayoutCache::default();
    let input = Interaction::default();
    let viewport = Size::new(240., 160.);
    let mut get = |view: &Node| {
        prepare_scene_with_row_cache(
            &View,
            Rc::new(view.clone()),
            viewport,
            &mut Text,
            &input,
            &mut rows,
        )
        .0
    };
    let first = get(&view);
    let old = reads.get();
    let same = get(&view);
    assert_eq!(reads.get(), old);
    assert_eq!(first, same);
    assert!(model.set_row(1, 777));
    let edited = get(&view);
    assert_eq!(reads.get(), old + 1);
    assert_ne!(edited, first);
    let (fresh, _) =
        prepare_scene_with_input(&View, Rc::new(view.clone()), viewport, &mut Text, &input);
    assert_eq!(edited, fresh);
    view.set_model_stamp(Some((99, 2)));
    get(&view);
    assert_eq!(reads.get(), old + 3);
}
