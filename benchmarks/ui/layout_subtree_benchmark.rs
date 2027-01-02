//! CPU-only frame preparation. The wide viewport keeps every group visible.
//! Use the same binary arguments and typography on both revisions.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_layout::{
    FrameCache, Interaction, IntrinsicMeasurements, RowLayoutCache, Size, TextMeasurer,
    layout_with_input_cached,
};
use xrack_runtime::{Color, ItemKind, Length, Node, NodeEdit, PropertyId, SceneIndex, TextWrap};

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
            g.write_input(key, Length(n as f64));
        }
        for j in 0..rows {
            let mut n = Node::new(ItemKind::Label, None);
            n.write_input("font-size", Length(10.));
            let label = if unique && i + j > 0 {
                format!("{:018}", i * rows + j)
            } else {
                "abcdefghijklmnopqr".to_string()
            };
            n.write_input("text", label);
            n.write_input("wrap", TextWrap::CharWrap);
            if kind == ItemKind::GridLayout {
                n.write_input("row", j as i64);
                n.write_input("col", 0_i64);
            }
            g.push_child(n.into_shared());
        }
        root.push_child(g.into_shared());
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
            Rc::make_mut(&mut root).children_mut()[0].children_mut()[0]
                .write_input("text", value.to_owned());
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
                .input(PropertyId::X, Length(20. * index as f64))
                .input(PropertyId::WIDTH, Length(20.))
                .input(PropertyId::HEIGHT, Length(8. * leaves as f64))
                .children((0..leaves).map(|_| {
                    let mut leaf = Node::builder(ItemKind::Rectangle, None)
                        .input(PropertyId::WIDTH, Length(12.))
                        .input(PropertyId::HEIGHT, Length(8.))
                        .input(PropertyId::BACKGROUND, Color(0xff0101ff))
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
            cell.write_input(PropertyId::BACKGROUND, color);
        };
        let start = Instant::now();
        match method {
            Update::Direct => {
                for i in 0..CHANGED {
                    scene.children_mut()[0].children_mut()[i]
                        .write_input(PropertyId::BACKGROUND, color);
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
        let changes = index.synchronize_delta(frame.scene(), 1, frame.scene_delta());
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
        .input(PropertyId::WIDTH, Length(80.))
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
            edit.write_input(PropertyId::BACKGROUND, value);
        }
    }

    let mut node = Node::builder(ItemKind::Rectangle, None)
        .input(PropertyId::BACKGROUND, Color(0xff))
        .build();
    node.mark_paint_only_background();
    let slot = fanout / 2;
    for _ in 0..depth {
        let mut parent = Node::new(ItemKind::VerticalLayout, None);
        parent.set_children(
            (0..fanout)
                .map(|_| Node::new(ItemKind::Rectangle, None))
                .collect(),
        );
        parent.children_mut()[slot] = node;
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
    if std::env::args().any(|arg| arg == "--incremental") {
        return incremental(count);
    }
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

// Each sample retains the previous version until after the edit. This
// exercises the COW cost paid by a frame still held by a renderer.
fn incremental(count: usize) {
    println!("workload,items,p50_ns,p95_ns");
    for n in [128, 1024, 10_000, 65_536] {
        let mut tree = Node::builder(ItemKind::Window, None)
            .children((0..n).map(|_| {
                let mut child = Node::builder(ItemKind::Rectangle, None)
                    .input(PropertyId::WIDTH, Length(8.))
                    .input(PropertyId::HEIGHT, Length(8.))
                    .input(PropertyId::BACKGROUND, Color(0x102030ff))
                    .build();
                child.mark_paint_only_background();
                child
            }))
            .build()
            .into_shared();
        let size = Size::new(600., 320.);
        let input = Interaction::default();
        let mut text = Metrics::default();
        let mut rows = RowLayoutCache::default();
        let mut frames = FrameCache::default();
        let mut resolve = |scene: Rc<Node>| {
            let layout = layout_with_input_cached(&scene, size, &mut text, &input, &mut rows);
            (scene, layout)
        };
        let mut previous = frames.prepare(Rc::new(tree.clone()), size, &input, &mut resolve);
        let mut index = SceneIndex::default();
        index.synchronize(&tree, 1);
        let (p50, p95) = time_snapshot(count, 1, |tick| {
            let color = Color(0x102031ffu32.wrapping_add((tick as u32) << 8));
            let slot = tick.wrapping_mul(997) % n;
            tree.edit(|root| {
                root.child(slot, |child| {
                    child.write_input(PropertyId::BACKGROUND, color)
                })
            });
            let frame = frames.prepare(Rc::new(tree.clone()), size, &input, &mut resolve);
            let change = index.synchronize_delta(frame.scene(), 1, frame.scene_delta());
            assert_eq!((change.paint, change.measure), (1, 0));
            assert!(Rc::ptr_eq(previous.layout(), frame.layout()));
            assert_ne!(
                previous.scene().children[slot].color(PropertyId::BACKGROUND),
                Some(color)
            );
            previous = frame;
        });
        println!("sparse_scene,{n},{p50},{p95}");
    }
    for layout in ["anchor", "grid", "transform"] {
        let n = 1024;
        let mut window = Node::new(ItemKind::Window, None);
        let mut container = Node::new(
            if layout == "grid" {
                ItemKind::GridLayout
            } else {
                ItemKind::Rectangle
            },
            None,
        );
        container.write_input("width", Length(1280.));
        container.write_input("height", Length(1000.));
        for i in 0..n {
            let mut item = Node::new(ItemKind::Rectangle, None);
            item.write_input("width", Length(20.));
            item.write_input("height", Length(16.));
            match layout {
                "grid" => {
                    item.write_input("row", (i / 32) as i64);
                    item.write_input("col", (i % 32) as i64);
                }
                "anchor" => {
                    item.set_owned_id(Some(format!("n{i}").into()));
                    let target = if i % 8 == 0 {
                        "parent.left".to_string()
                    } else {
                        format!("n{}.right", i - 1)
                    };
                    item.write_input("anchor-left", target);
                    item.write_input("anchor-top", "parent.top".to_string());
                }
                _ => {
                    item.write_input("x", Length((i % 32) as f64 * 25.));
                    item.write_input("y", Length((i / 32) as f64 * 19.));
                }
            }
            container.push_child(item);
        }
        if layout == "transform" {
            // Move one of 32 groups, leaving other local coordinate spaces intact.
            let mut children = container.take_children().unwrap_or_default().into_iter();
            for i in 0..32 {
                let group = Node::builder(ItemKind::Rectangle, None)
                    .input(PropertyId::X, Length(i as f64))
                    .input(PropertyId::WIDTH, Length(1000.))
                    .input(PropertyId::HEIGHT, Length(900.))
                    .children(children.by_ref().take(32))
                    .build();
                window.push_child(group);
            }
        } else {
            window.push_child(container);
        }
        let mut tree = window.into_shared();
        let size = Size::new(1280., 1000.);
        let input = Interaction::default();
        let mut text = Metrics::default();
        let mut rows = RowLayoutCache::default();
        let mut frames = FrameCache::default();
        let mut resolve = |scene: Rc<Node>| {
            let layout = layout_with_input_cached(&scene, size, &mut text, &input, &mut rows);
            (scene, layout)
        };
        let mut previous = frames.prepare(Rc::new(tree.clone()), size, &input, &mut resolve);
        let (p50, p95) = time_snapshot(count, 1, |tick| {
            if layout == "transform" {
                tree.children_mut()[2]
                    .write_input("transform-rotation", if tick % 2 == 0 { 11. } else { 7. });
            } else {
                tree.children_mut()[0].children_mut()[16]
                    .write_input("width", Length(20. + ((tick + 1) % 2) as f64));
            }
            let next = frames.prepare(Rc::new(tree.clone()), size, &input, &mut resolve);
            black_box(next.layout());
            assert_ne!(previous.generation(), next.generation());
            previous = next;
        });
        let expected = layout_with_input_cached(
            &tree,
            size,
            &mut Metrics::default(),
            &input,
            &mut RowLayoutCache::default(),
        );
        assert_eq!(previous.layout().as_ref(), &expected);
        println!("{layout},{n},{p50},{p95}");
    }
    for edit_vertices in [true, false] {
        use xrack_runtime::{PaintGeometry, PaintVertex};
        let n = 65536;
        let Ok(mut mesh) = PaintGeometry::new(vec![PaintVertex::new(0., 0.); n], vec![0; n * 3])
        else {
            panic!("invalid mesh fixture");
        };
        let (p50, p95) = time_snapshot(count, 1, |tick| {
            let old = mesh.clone();
            if edit_vertices {
                let value = PaintVertex::new((tick + 1) as f32, 0.);
                assert!(mesh.update_vertices(0, &[value]).is_ok());
                assert_ne!(old.vertices()[0], mesh.vertices()[0]);
            } else {
                assert!(mesh.update_indices(0, &[((tick + 1) % n) as u32]).is_ok());
                assert_ne!(old.indices()[0], mesh.indices()[0]);
            }
            black_box(old);
        });
        let label = if edit_vertices {
            "mesh_vertex"
        } else {
            "mesh_index"
        };
        println!("{label},{n},{p50},{p95}");
    }
    for changed in [false, true] {
        use xrack_runtime::Property;
        struct State {
            input: Property<i64>,
            flag: Property<bool>,
            result: Property<u64>,
        }
        impl State {
            fn flag(&self) -> bool {
                self.flag.get(|| self.input.get(|| 0) > 0)
            }
        }
        let state = Rc::new_cyclic(|weak: &std::rc::Weak<State>| {
            let owner = weak.clone();
            State {
                input: Property::default(),
                flag: Property::formula(bool::eq, move || {
                    if let Some(s) = owner.upgrade() {
                        s.flag();
                    }
                }),
                result: Property::default(),
            }
        });
        let (p50, p95) = time_snapshot(count, 256, |tick| {
            let positive = !changed || tick.is_multiple_of(2);
            let x = tick as i64 + 1;
            state.input.set(if positive { x } else { -x });
            let value = state.result.get(|| {
                // Stand in for a formatter or a renderer that walks a small list.
                let flag = state.flag();
                let v = (0u64..128).fold(0u64, |v, i| v.wrapping_add(black_box(i)));
                if flag { v } else { 0 }
            });
            assert_eq!(value > 0, positive);
        });
        let label = if changed {
            "derived_changed"
        } else {
            "derived_equal"
        };
        println!("{label},128,{p50},{p95}");
    }
}
