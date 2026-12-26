use super::*;
use std::rc::Rc;

#[derive(Default)]
struct Counter {
    calls: usize,
    revision: Rc<()>,
    metrics: IntrinsicMeasurements,
}
impl TextMeasurer for Counter {
    fn measure(&mut self, s: &str, size: f32, width: f32) -> Size {
        self.calls += 1;
        Text.measure(s, size, width)
    }
    fn typography_revision(&self) -> Option<Rc<()>> {
        Some(self.revision.clone())
    }
    fn intrinsic_measurements(&mut self) -> Option<&mut IntrinsicMeasurements> {
        Some(&mut self.metrics)
    }
    fn frame_intrinsic_measurements(&mut self) -> Option<&mut IntrinsicMeasurements> {
        Some(&mut self.metrics)
    }
}

fn window(kind: ItemKind, rows: usize) -> Node {
    let mut window = Node::new(ItemKind::Window, None);
    for i in 0..4 {
        let mut group = Node::new(kind, None);
        length(&mut group, "width", 200.);
        length(&mut group, "height", rows as f64 * 24.);
        length(&mut group, "x", i as f64 * 210.);
        for j in 0..rows {
            let mut label = Node::new(ItemKind::Label, None);
            length(&mut label, "font-size", 10.);
            label
                .properties
                .insert("text", "abcdefghijklmnopqr".to_string().into());
            label
                .properties
                .insert("wrap", xrack_runtime::TextWrap::CharWrap.into());
            if kind == ItemKind::GridLayout {
                label.properties.insert("row", Value::Int(j as i64));
                label.properties.insert("col", Value::Int(0));
            }
            group.children.push(label.into_shared());
        }
        window.children.push(group.into_shared());
    }
    window
}

#[test]
fn local_budget_has_no_per_group_cutoff_and_new_fonts_miss() {
    for kind in [ItemKind::VerticalLayout, ItemKind::GridLayout] {
        for rows in [127, 128, 199] {
            let mut root = window(kind, rows);
            let viewport = Size::new(840., rows as f32 * 24.);
            let mut cache = RowLayoutCache::default();
            let mut text = Counter::default();
            let input = Interaction::default();
            let old = layout_with_input_cached(&root, viewport, &mut text, &input, &mut cache);
            let cold = text.calls;
            let before = cache.stats().subtree_reuses;
            root.children[0].children[0]
                .properties
                .insert("text", "Short".to_string().into());
            text.calls = 0;
            let fresh = layout_with_input_cached(&root, viewport, &mut text, &input, &mut cache);
            assert_eq!(
                cache.stats().subtree_reuses - before,
                3,
                "{kind:?}, rows={rows}"
            );
            assert!(
                text.calls > 0 && text.calls < 40,
                "{kind:?}, rows={rows}, measured {}",
                text.calls
            );
            assert_eq!(fresh, layout(&root, viewport, &mut Text));
            assert_eq!(old, layout(&window(kind, rows), viewport, &mut Text));
            text.revision = Rc::new(());
            text.calls = 0;
            let changed = layout_with_input_cached(&root, viewport, &mut text, &input, &mut cache);
            assert!(text.calls > cold / 2);
            assert_eq!(changed, fresh);
        }
    }
}

#[test]
fn nested_measurements_survive_unrelated_edits_but_respect_constraints() {
    for kind in [
        ItemKind::HorizontalLayout,
        ItemKind::FlexboxLayout,
        ItemKind::GridLayout,
        ItemKind::FlowLayout,
    ] {
        let mut root = window(ItemKind::VerticalLayout, 12);
        let mut outer = Node::new(kind, None);
        outer.children = std::mem::take(&mut root.children);
        for child in &mut outer.children {
            child.properties.remove("width");
            child.properties.remove("height");
            child.properties.remove("x");
        }
        // The clip rules out whole-subtree placement reuse. The individual
        // metric entries must still serve the unchanged labels.
        outer.properties.insert("clip", true.into());
        root.children.push(outer);
        let input = Interaction::default();
        let mut cache = RowLayoutCache::default();
        let mut text = Counter::default();
        let mut cold = 0;
        for (step, width) in [640., 640., 410., 640.].into_iter().enumerate() {
            if step == 1 {
                root.children[0].children[2].children[4].properties.insert(
                    "text",
                    "different paragraph with more letters".to_string().into(),
                );
            }
            let size = Size::new(width, 530.);
            text.calls = 0;
            let actual = layout_with_input_cached(&root, size, &mut text, &input, &mut cache);
            assert_eq!(
                actual,
                layout(&root, size, &mut Text),
                "{kind:?} step {step}"
            );
            if step == 0 {
                cold = text.calls;
            }
            if step == 1 {
                assert!(
                    text.calls < cold,
                    "{kind:?} warm {} cold {cold}",
                    text.calls
                );
            }
        }
    }
}
