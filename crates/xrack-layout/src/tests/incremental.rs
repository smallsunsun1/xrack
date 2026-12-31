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

#[test]
fn nested_node_edits_match_fresh_geometry_features_and_hits() {
    use xrack_runtime::{FocusHandle, Percent, PropertyId as Id, SceneFeature, StyledText};

    // Deliberately overlap the three groups to make stale z order observable.
    let mut fresh = Node::new(ItemKind::Window, None);
    for group in 0..3 {
        let mut column = Node::builder(ItemKind::VerticalLayout, None)
            .property(Id::X, Length(group as f64 * 38.).into())
            .property(Id::WIDTH, Length(82.).into())
            .property(Id::HEIGHT, Length(132.).into())
            .build();
        for i in 0..4 {
            let kind = if i == 3 {
                ItemKind::StyledText
            } else {
                ItemKind::Button
            };
            let cell = Node::builder(kind, None)
                .property(Id::WIDTH, Length(74.).into())
                .property(Id::HEIGHT, Length(24.).into())
                .build();
            column.push_child(cell);
        }
        fresh.push_child(column);
    }
    let mut current = fresh.clone().into_shared();
    let mut frames = FrameCache::default();
    let input = Interaction::default();
    let viewport = Size::new(200., 164.);
    let handles = [FocusHandle::default(), FocusHandle::default()];
    let link = StyledText::from_markdown("[link](https://example.org)").unwrap();
    let mut seed = 27_012_027_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        seed >> 32
    };
    for step in 0..384 {
        let old = current.clone();
        let linked = old.contains_scene_feature(SceneFeature::TextLinks);
        current.edit(|root| {
            for _ in 0..1 + next() % 4 {
                let group = (next() % 3) as usize;
                let index = (next() % 4) as usize;
                let v = next() % 8;
                let value = v as f64;
                let (key, property): (Id, Option<Value>) = match next() % 12 {
                    0 => (Id::VISIBLE, Some((v % 2 == 0).into())),
                    1 => (Id::ENABLED, Some((v % 2 == 0).into())),
                    2 => (Id::HEIGHT, Some(Length(value + 19.).into())),
                    3 => (Id::HEIGHT, Some(Percent(value + 17.).into())),
                    4 => (Id::Z, Some((value - 3.).into())),
                    5 => (Id::TRANSFORM_ROTATION, Some((value * 3. - 8.).into())),
                    6 => (Id::TRANSFORM_ROTATION, None),
                    7 => (Id::CLIP, Some((v % 2 == 0).into())),
                    8 => (Id::OPACITY, Some((0.15 + value / 10.).into())),
                    9 if index == 3 => (Id::TEXT, Some(link.clone().into())),
                    10 => (Id::TEXT, None),
                    _ => {
                        let h = &handles[v as usize % 2];
                        fresh.children[group].children[index].set_focus_handle(h);
                        root.child(group, |row| {
                            row.child(index, |cell| cell.set_focus_handle(h))
                        })
                        .flatten()
                        .unwrap();
                        continue;
                    }
                };
                let expected = &mut fresh.children[group].children[index];
                let prior = if let Some(property) = &property {
                    expected.properties.insert(key, property.clone())
                } else {
                    expected.properties.remove(key)
                };
                let actual = root
                    .child(group, |row| {
                        row.child(index, |cell| {
                            if let Some(property) = property {
                                cell.set_property(key, property)
                            } else {
                                cell.remove_property(key)
                            }
                        })
                    })
                    .flatten()
                    .unwrap();
                assert_eq!(actual, prior);
            }
        });
        assert_eq!(old.contains_scene_feature(SceneFeature::TextLinks), linked);
        let frame = frames.prepare(Rc::new(current.clone()), viewport, &input, |scene| {
            let layout = layout_with_input(&scene, viewport, &mut Text, &input);
            (scene, layout)
        });
        let expected = layout_with_input(&fresh, viewport, &mut Text, &input);
        assert_eq!(frame.layout().as_ref(), &expected, "step {step}");
        assert_eq!(
            current.contains_scene_feature(SceneFeature::TextLinks),
            fresh.contains_scene_feature(SceneFeature::TextLinks)
        );
        for _ in 0..6 {
            let point = Point {
                x: (next() % 180) as f32 + 0.125,
                y: (next() % 140) as f32 + 0.5,
            };
            assert_eq!(
                input
                    .target_at(frame.scene(), frame.layout(), point)
                    .map(|t| t.path),
                input.target_at(&fresh, &expected, point).map(|t| t.path),
                "step {step}, {point:?}"
            );
        }
    }
}
