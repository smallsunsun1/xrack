//! CPU-only frame preparation. The wide viewport keeps every group visible.
//! Use the same binary arguments and typography on both revisions.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_layout::{
    FrameCache, Interaction, IntrinsicMeasurements, RowLayoutCache, Size, TextMeasurer,
    layout_with_input_cached,
};
use xrack_runtime::{
    Color, ItemKind, Length, Node, NodeEdit, PropertyId, SceneIndex, TextWrap, Value,
};

#[derive(Default)]
struct Metrics {
    calls: u64,
    rev: Rc<()>,
    intrinsic: IntrinsicMeasurements,
}
impl TextMeasurer for Metrics {
    fn measure(&mut self, text: &str, _: f32, max: f32) -> Size {
        self.calls += 1;
        Size::new((text.chars().count() as f32 * 8.).min(max), 10.)
    }
    fn typography_revision(&self) -> Option<Rc<()>> {
        Some(self.rev.clone())
    }
    fn intrinsic_measurements(&mut self) -> Option<&mut IntrinsicMeasurements> {
        Some(&mut self.intrinsic)
    }
    fn frame_intrinsic_measurements(&mut self) -> Option<&mut IntrinsicMeasurements> {
        Some(&mut self.intrinsic)
    }
}
fn scene(kind: ItemKind, groups: usize, rows: usize) -> Node {
    let unique = std::env::args().any(|a| a == "--unique");
    let mut root = Node::new(ItemKind::Window, None);
    for i in 0..groups {
        let mut g = Node::new(kind, None);
        for (key, n) in [("width", 200), ("height", 20 * rows), ("x", 200 * i)] {
            g.properties.insert(key, Length(n as f64).into());
        }
        for j in 0..rows {
            let mut n = Node::new(ItemKind::Label, None);
            n.properties.insert("font-size", Length(10.).into());
            let label = if unique && i + j > 0 {
                format!("{:018}", i * rows + j)
            } else {
                "abcdefghijklmnopqr".to_string()
            };
            n.properties.insert("text", label.into());
            n.properties.insert("wrap", TextWrap::CharWrap.into());
            if kind == ItemKind::GridLayout {
                n.properties.insert("row", Value::Int(j as i64));
                n.properties.insert("col", Value::Int(0));
            }
            g.children.push(n.into_shared());
        }
        root.children.push(g.into_shared());
    }
    root
}
fn run(kind: ItemKind, groups: usize, rows: usize, count: usize) {
    let mut root = Rc::new(scene(kind, groups, rows));
    let mut text = Metrics::default();
    let mut frames = FrameCache::default();
    let mut cache = RowLayoutCache::default();
    let input = Interaction::default();
    let size = Size::new(200. * groups as f32, 20. * rows as f32);
    let mut times = Vec::new();
    let mut calls = 0;
    let mut hits = 0;
    let mut cold = 0;
    for i in 0..=count + 5 {
        let value = if i % 2 == 1 {
            "xyz"
        } else {
            "abcdefghijklmnopqr"
        };
        if i > 0 {
            Rc::make_mut(&mut root).children[0].children[0]
                .properties
                .insert("text", value.to_owned().into());
        }
        text.calls = 0;
        let prior = cache.stats().subtree_reuses;
        let start = Instant::now();
        let f = frames.prepare(root.clone(), size, &input, |scene| {
            let layout = layout_with_input_cached(&scene, size, &mut text, &input, &mut cache);
            (scene, layout)
        });
        black_box(f.layout());
        let ns = start.elapsed().as_nanos();
        if i == 0 {
            cold = ns;
        }
        if i > 5 {
            times.push(ns);
            calls += text.calls;
            hits += cache.stats().subtree_reuses - prior;
        }
        assert_eq!(f.scene().children[0].children[0].text("text"), Some(value));
        assert_eq!(f.layout().children.len(), groups);
    }
    times.sort_unstable();
    println!(
        "{kind:?},{groups},{rows},{},{cold},{},{},{:.1},{:.1}",
        1 + groups * (1 + rows),
        times[count / 2],
        times[(count * 95).div_ceil(100) - 1],
        calls as f64 / count as f64,
        hits as f64 / count as f64
    );
}
// Keep the original measurement-only CSV stable. This optional workload
// also times the writes and synchronization with a retained previous scene.
#[derive(Clone, Copy, Debug)]
enum Update {
    Direct,
    Repeated,
    Grouped,
}

fn batch(method: Update, groups: usize, leaves: usize, count: usize) {
    const CHANGED: usize = 32;
    let mut scene = Node::builder(ItemKind::Window, None)
        .children((0..groups).map(|index| {
            Node::builder(ItemKind::VerticalLayout, None)
                .property(PropertyId::X, Length(20. * index as f64).into())
                .property(PropertyId::WIDTH, Length(20.).into())
                .property(PropertyId::HEIGHT, Length(8. * leaves as f64).into())
                .children((0..leaves).map(|_| {
                    let mut leaf = Node::builder(ItemKind::Rectangle, None)
                        .property(PropertyId::WIDTH, Length(12.).into())
                        .property(PropertyId::HEIGHT, Length(8.).into())
                        .property(PropertyId::BACKGROUND, Color(0xff0101ff).into())
                        .build();
                    leaf.mark_paint_only_background();
                    leaf.into_shared()
                }))
                .build()
                .into_shared()
        }))
        .build();
    let mut cache = RowLayoutCache::default();
    let mut frames = FrameCache::default();
    let mut index = SceneIndex::default();
    let mut text = Metrics::default();
    let input = Interaction::default();
    let size = Size::new(20. * groups as f32, 8. * leaves as f32);
    let mut resolve = |scene: Rc<Node>| {
        let layout = layout_with_input_cached(&scene, size, &mut text, &input, &mut cache);
        (scene, layout)
    };
    let mut previous = frames.prepare(Rc::new(scene.clone()), size, &input, &mut resolve);
    index.synchronize(&scene, 1);
    let mut times = Vec::with_capacity(count);
    for tick in 0..count + 10 {
        let color = Color(if tick % 2 == 0 {
            0x004422ff
        } else {
            0x104422ff
        });
        let update_cell = |cell: &mut NodeEdit<'_>| {
            cell.set_property(PropertyId::BACKGROUND, color.into());
        };
        let start = Instant::now();
        match method {
            Update::Direct => {
                for i in 0..CHANGED {
                    scene.children[0].children[i]
                        .set_property(PropertyId::BACKGROUND, color.into());
                }
            }
            Update::Repeated => scene.edit(|root| {
                for i in 0..CHANGED {
                    root.child(0, |group| group.child(i, update_cell));
                }
            }),
            Update::Grouped => scene.edit(|root| {
                root.child(0, |group| {
                    for i in 0..CHANGED {
                        group.child(i, update_cell);
                    }
                });
            }),
        }
        let frame = frames.prepare(Rc::new(scene.clone()), size, &input, &mut resolve);
        let changes = index.synchronize(frame.scene(), 1);
        black_box(frame.item_at(&[0, 0]));
        let elapsed = start.elapsed().as_nanos();
        assert_eq!((changes.paint, changes.measure), (CHANGED, 0));
        assert!(Rc::ptr_eq(previous.layout(), frame.layout()));
        assert_ne!(
            previous.scene().children[0].children[0].color(PropertyId::BACKGROUND),
            Some(color)
        );
        previous = frame;
        if tick >= 10 {
            times.push(elapsed);
        }
    }
    times.sort_unstable();
    println!(
        "{method:?},{groups},{leaves},{CHANGED},{},{}",
        times[count / 2],
        times[(count * 95).div_ceil(100) - 1]
    );
}

/// Each timed operation publishes a new state while the old one is still
/// readable, then releases the old state. Keep validation outside the timer.
fn time_snapshot(count: usize, batch: usize, mut edit: impl FnMut(usize)) -> (u128, u128) {
    let mut samples = Vec::with_capacity(count);
    for round in 0..count + 10 {
        let start = Instant::now();
        for slot in 0..batch {
            edit(round * batch + slot);
        }
        let elapsed = start.elapsed().as_nanos();
        if round >= 10 {
            samples.push(elapsed / batch as u128);
        }
    }
    samples.sort_unstable();
    (samples[count / 2], samples[(count * 95).div_ceil(100) - 1])
}

#[derive(Debug, Clone, Copy)]
enum TableEdit {
    Scroll,
    Model,
    Selection,
    Sort,
    Width,
}

fn table_edit(edit: TableEdit, columns: usize, count: usize) {
    use xrack_runtime::{ListMetrics, SelectionTarget, TableHeader, TableSelection, TableSort};

    let mut table = Node::new(ItemKind::TableView, Some("items"));
    let column = Node::builder(ItemKind::TableColumn, None)
        .property(PropertyId::WIDTH, Length(80.).into())
        .build()
        .into_shared();
    table.table_view_mut().header = Some(TableHeader {
        columns: std::iter::repeat_n(column, columns).collect(),
        sort: None,
        column_widths: Default::default(),
    });
    let metrics = |first_row| ListMetrics {
        first_row,
        row_count: 10_000,
    };
    table.set_visible_rows(metrics(0), 0);
    let source = table.clone();
    let selected = TableSelection::default();
    let mut measured = 0;
    let mut painted = 0;
    const BATCH: usize = 32;
    let (p50, p95) = time_snapshot(count, BATCH, |tick| {
        let previous = black_box(table.clone());
        match edit {
            TableEdit::Scroll => table.set_visible_rows(metrics(1 + tick % 5000), 0),
            TableEdit::Model => table.set_model_stamp(Some((1, tick as u64))),
            TableEdit::Selection => {
                let state = selected.snapshot(
                    &10_000_i64,
                    Some(tick % 5000),
                    SelectionTarget::Rows,
                    columns,
                    false,
                );
                table.list_view_mut().selection = Some(Rc::new(state));
            }
            TableEdit::Sort => {
                table.table_view_mut().header.as_mut().unwrap().sort = Some(TableSort {
                    column: 0,
                    descending: tick % 2 == 0,
                });
            }
            TableEdit::Width => {
                table
                    .table_view_mut()
                    .header
                    .as_mut()
                    .unwrap()
                    .column_widths = vec![Some(90 + (tick % 2) as u32)].into();
            }
        }
        let delta = black_box(previous.changes_to(&table));
        measured += usize::from(delta.measure);
        painted += usize::from(delta.paint);
    });
    let operations = (count + 10) * BATCH;
    assert_eq!(
        measured,
        usize::from(matches!(edit, TableEdit::Scroll | TableEdit::Width)) * operations
    );
    assert_eq!(
        painted,
        usize::from(!matches!(edit, TableEdit::Model)) * operations
    );
    assert!(Rc::ptr_eq(
        &source.table_view().header.as_ref().unwrap().columns,
        &table.table_view().header.as_ref().unwrap().columns
    ));
    assert_eq!(source.list_view().metrics, Some(metrics(0)));
    println!("{edit:?},{columns},0,0,{p50},{p95}");
}

fn retained_path(depth: usize, fanout: usize, count: usize) {
    fn write(edit: &mut NodeEdit<'_>, path: &[usize], value: Color) {
        if let Some((&slot, rest)) = path.split_first() {
            edit.child(slot, |child| write(child, rest, value)).unwrap();
        } else {
            edit.set_property(PropertyId::BACKGROUND, value.into());
        }
    }

    let mut node = Node::builder(ItemKind::Rectangle, None)
        .property(PropertyId::BACKGROUND, Color(0xff).into())
        .build();
    node.mark_paint_only_background();
    let slot = fanout / 2;
    for _ in 0..depth {
        let mut parent = Node::new(ItemKind::VerticalLayout, None);
        parent.children = (0..fanout)
            .map(|_| Node::new(ItemKind::Rectangle, None))
            .collect();
        parent.children[slot] = node;
        node = parent;
    }
    let path = vec![slot; depth];
    let original = node.clone();
    let (p50, p95) = time_snapshot(count, 16, |tick| {
        let previous = black_box(node.clone());
        let color = if tick % 2 == 0 {
            Color(0xff00ffff)
        } else {
            Color(0xffff00ff)
        };
        node.edit(|root| write(root, &path, color));
        black_box(previous);
    });
    assert_eq!(
        original
            .at_path(&path)
            .unwrap()
            .color(PropertyId::BACKGROUND),
        Some(Color(0xff))
    );
    assert_eq!(
        node.at_path(&path).unwrap().color(PropertyId::BACKGROUND),
        Some(Color(0xffff00ff))
    );
    println!("Retained,0,{depth},{fanout},{p50},{p95}");
}

fn item_views(count: usize) {
    println!("operation,columns,depth,fanout,p50_ns,p95_ns");
    for columns in [16, 4096] {
        for edit in [
            TableEdit::Scroll,
            TableEdit::Model,
            TableEdit::Selection,
            TableEdit::Sort,
            TableEdit::Width,
        ] {
            table_edit(edit, columns, count);
        }
    }
    for (depth, fanout) in [(8, 1), (32, 1), (64, 8)] {
        retained_path(depth, fanout, count);
    }
}

fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse::<usize>().ok())
        .unwrap_or(31)
        .max(1);
    if std::env::args().any(|arg| arg == "--item-views") {
        return item_views(count);
    }
    if std::env::args().any(|arg| arg == "--batch-edits") {
        println!("method,groups,leaves,changed,p50_ns,p95_ns");
        for (groups, leaves) in [(100, 99), (1, 10_000)] {
            for method in [Update::Direct, Update::Repeated, Update::Grouped] {
                batch(method, groups, leaves, count);
            }
        }
        return;
    }
    println!("kind,groups,rows,nodes,cold_ns,p50_ns,p95_ns,measure_calls,subtree_hits");
    for k in [ItemKind::VerticalLayout, ItemKind::GridLayout] {
        for (g, r) in [(100, 99), (80, 127), (80, 128), (50, 199)] {
            run(k, g, r, count);
        }
    }
}
