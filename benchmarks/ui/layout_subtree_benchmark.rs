//! CPU-only frame preparation. The wide viewport keeps every group visible.
//! Use the same binary arguments and typography on both revisions.
use std::{hint::black_box, rc::Rc, time::Instant};
use xrack_layout::{
    FrameCache, Interaction, IntrinsicMeasurements, RowLayoutCache, Size, TextMeasurer,
    layout_with_input_cached,
};
use xrack_runtime::{ItemKind, Length, Node, TextWrap, Value};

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
fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse::<usize>().ok())
        .unwrap_or(31)
        .max(1);
    println!("kind,groups,rows,nodes,cold_ns,p50_ns,p95_ns,measure_calls,subtree_hits");
    for k in [ItemKind::VerticalLayout, ItemKind::GridLayout] {
        for (g, r) in [(100, 99), (80, 127), (80, 128), (50, 199)] {
            run(k, g, r, count);
        }
    }
}
