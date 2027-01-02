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
            label.write_input("text", "abcdefghijklmnopqr".to_string());
            label.write_input("wrap", xrack_runtime::TextWrap::CharWrap);
            if kind == ItemKind::GridLayout {
                label.write_input("row", j as i64);
                label.write_input("col", 0_i64);
            }
            group.push_child(label.into_shared());
        }
        window.push_child(group.into_shared());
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
            root.children_mut()[0].children_mut()[0].write_input("text", "Short".to_string());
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
        outer.set_children(root.take_children().unwrap());
        for child in outer.children_mut() {
            child.remove_input("width");
            child.remove_input("height");
            child.remove_input("x");
        }
        // The clip rules out whole-subtree placement reuse. The individual
        // metric entries must still serve the unchanged labels.
        outer.write_input("clip", true);
        root.push_child(outer);
        let input = Interaction::default();
        let mut cache = RowLayoutCache::default();
        let mut text = Counter::default();
        let mut cold = 0;
        for (step, width) in [640., 640., 410., 640.].into_iter().enumerate() {
            if step == 1 {
                root.children_mut()[0].children_mut()[2].children_mut()[4]
                    .write_input("text", "different paragraph with more letters".to_string());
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
            .input(Id::X, Length(group as f64 * 38.))
            .input(Id::WIDTH, Length(82.))
            .input(Id::HEIGHT, Length(132.))
            .build();
        for i in 0..4 {
            let kind = if i == 3 {
                ItemKind::StyledText
            } else {
                ItemKind::Button
            };
            let cell = Node::builder(kind, None)
                .input(Id::WIDTH, Length(74.))
                .input(Id::HEIGHT, Length(24.))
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
                let (key, property): (Id, Option<xrack_runtime::PropertyValue>) = match next() % 12
                {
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
                        fresh.children_mut()[group].children_mut()[index].set_focus_handle(h);
                        root.child(group, |row| {
                            row.child(index, |cell| cell.set_focus_handle(h))
                        })
                        .flatten()
                        .unwrap();
                        continue;
                    }
                };
                let expected = fresh
                    .child_at_mut(group)
                    .unwrap()
                    .child_at_mut(index)
                    .unwrap();
                let prior = if let Some(property) = &property {
                    expected.replace_input(key, property.clone())
                } else {
                    expected.remove_input(key)
                };
                let actual = root
                    .child(group, |row| {
                        row.child(index, |cell| {
                            if let Some(property) = property {
                                cell.replace_input(key, property)
                            } else {
                                cell.remove_input(key)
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

#[test]
fn grid_edits_resolve_only_connected_tracks_and_keep_cold_results() {
    let mut grid = Node::builder(ItemKind::GridLayout, None)
        .input("width", Length(480.))
        .input("height", Length(320.))
        .input("spacing", Length(3.))
        .build();
    for row in 0..8_i64 {
        for col in 0..4_i64 {
            if row == 0 && col == 1 {
                continue;
            }
            let mut label = Node::builder(ItemKind::Label, None)
                .input("row", row)
                .input("col", col)
                .input("text", format!("Row {row} col {col}"))
                .input("wrap", xrack_runtime::TextWrap::CharWrap)
                .build();
            if row == 0 && col == 0 {
                label.write_input("colspan", 2_i64);
            }
            grid.push_child(label.into_shared());
        }
    }
    let mut scene = Node::builder(ItemKind::Window, None)
        .child(grid)
        .build()
        .into_shared();
    let input = Interaction::default();
    let size = Size::new(480., 320.);
    let mut text = Counter::default();
    let mut rows = RowLayoutCache::default();
    for step in 0..6 {
        match step {
            1 => {
                scene.stored_at_mut(&[0, 0]).unwrap().write_input(
                    "text",
                    "A much longer text for the spanning cell".to_string(),
                );
            }
            2 => {
                scene
                    .stored_at_mut(&[0, 3])
                    .unwrap()
                    .write_input("min-width", Length(137.));
            }
            3 => {
                scene.stored_at_mut(&[0]).unwrap().write_input(
                    "layout-direction",
                    xrack_runtime::LayoutDirection::RightToLeft,
                );
            }
            4 => {
                scene
                    .stored_at_mut(&[0, 0])
                    .unwrap()
                    .write_input("colspan", 1_i64);
            }
            5 => text.revision = Rc::new(()),
            _ => {}
        }
        let stats = text.metrics.constraint_stats();
        let next = layout_with_input_cached(&scene, size, &mut text, &input, &mut rows);
        assert_eq!(next, layout(&scene, size, &mut Text), "step {step}");
        let end = text.metrics.constraint_stats();
        if step == 1 || step == 2 {
            assert!(end.grid_reused > stats.grid_reused, "{end:?}");
            assert!(end.grid_solved > stats.grid_solved, "{end:?}");
        }
        if step == 4 || step == 5 {
            assert!(end.grid_solved > stats.grid_solved);
        }
    }
}

#[test]
fn anchor_dependents_refresh_without_recomputing_the_other_chain() {
    let mut root = Node::new(ItemKind::Window, None);
    for (id, target) in [
        ("a", "parent.left"),
        ("b", "a.right"),
        ("c", "b.right"),
        ("x", "parent.left"),
        ("y", "x.right"),
        ("z", "y.right"),
    ] {
        let mut box_node = node("Rectangle", id);
        length(&mut box_node, "width", 30.);
        length(&mut box_node, "height", 16.);
        box_node.write_input("anchor-left", target.to_string());
        box_node.write_input("anchor-top", "parent.top".to_string());
        root.push_child(box_node.into_shared());
    }
    let input = Interaction::default();
    let mut text = Counter::default();
    let mut rows = RowLayoutCache::default();
    let size = Size::new(420., 160.);
    let mut first = 0.;
    for step in 0..6 {
        match step {
            1 => length(&mut root.children_mut()[0], "width", 44.),
            2 => length(&mut root.children_mut()[1], "anchor-left-margin", 7.),
            3 => {
                root.children_mut()[0].write_input("anchor-left", "c.right".to_string());
            }
            4 => boolean(&mut root.children_mut()[2], "visible", false),
            5 => text.revision = Rc::new(()),
            _ => {}
        }
        let prev = text.metrics.constraint_stats();
        let projected = layout_with_input_cached(&root, size, &mut text, &input, &mut rows);
        assert_eq!(projected, layout(&root, size, &mut Text), "step {step}");
        if step == 0 {
            first = projected.children[2].bounds.x;
        }
        if step == 1 || step == 2 {
            let next = text.metrics.constraint_stats();
            assert!(
                next.anchor_reused >= prev.anchor_reused + 3,
                "{prev:?} {next:?}"
            );
            assert!(next.anchor_solved > prev.anchor_solved);
            assert_ne!(projected.children[2].bounds.x, first);
        }
    }
}

#[test]
fn nested_transform_reuses_the_unaffected_branch_without_aliasing_a_later_edit() {
    let mut scene = Rc::new(
        Node::builder(ItemKind::Window, None)
            .children((0..2).map(|group| {
                Node::builder(ItemKind::Rectangle, None)
                    .input("x", Length(group as f64 * 160.))
                    .input("width", Length(140.))
                    .input("height", Length(120.))
                    .children((0..12).map(|i| {
                        Node::builder(ItemKind::Rectangle, None)
                            .input("x", Length(i as f64 * 7.))
                            .input("width", Length(8.))
                            .input("height", Length(12.))
                            .build()
                    }))
                    .build()
            }))
            .build()
            .into_shared(),
    );
    let mut cache = FrameCache::default();
    let input = Interaction::default();
    let viewport = Size::new(320., 150.);
    let resolve = |s: Rc<Node>| {
        let l = layout(&s, viewport, &mut Text);
        (s, l)
    };
    let original = cache.prepare(scene.clone(), viewport, &input, resolve);
    for step in [11., 24., 0.] {
        Rc::make_mut(&mut scene)
            .stored_at_mut(&[0, 5])
            .unwrap()
            .write_input("transform-rotation", step);
        let next = cache.prepare(scene.clone(), viewport, &input, resolve);
        assert_eq!(next.preparation(), FramePreparation::Reprojected);
        assert_eq!(next.layout().as_ref(), &resolve(scene.clone()).1);
        assert!(next.layout().children[1].shares_children_with(&original.layout().children[1]));
        assert!(
            original
                .layout()
                .at_path(&[0, 5])
                .unwrap()
                .world_transform()
                .is_identity()
        );
    }
}

#[test]
fn changing_track_and_anchor_constraints_match_a_cold_solver_over_many_frames() {
    use xrack_runtime::{LayoutDirection, Percent, TextWrap};
    let mut grid = Node::new(ItemKind::GridLayout, Some("sheet"));
    grid.write_input("width", Percent(0.8));
    length(&mut grid, "height", 280.);
    grid.write_input("anchor-left", "parent.left".to_owned());
    for i in 0..48 {
        let mut cell = Node::new(ItemKind::Label, None);
        cell.write_input("col", (i % 6) as i64);
        cell.write_input("row", (i / 6) as i64);
        cell.write_input("text", format!("sample {i}"));
        cell.write_input("wrap", TextWrap::CharWrap);
        grid.push_child(cell);
    }
    let mut window = Node::new(ItemKind::Window, None);
    window.push_child(grid);
    for (id, target) in [
        ("first", "sheet.right"),
        ("second", "first.right"),
        ("third", "parent.left"),
        ("fourth", "third.right"),
    ] {
        let mut label = node("Label", id);
        label.write_input("text", id.to_owned());
        label.write_input("anchor-left", target.to_owned());
        label.write_input("anchor-top", "parent.top".to_owned());
        window.push_child(label);
    }
    let mut tree = window.into_shared();
    let mut measure = Counter::default();
    let mut rows = RowLayoutCache::default();
    let mut cache = FrameCache::default();
    let input = Interaction::default();
    for i in 0..96 {
        let index = i * 37 % 48;
        let direction = if (i / 12) % 2 == 0 {
            LayoutDirection::LeftToRight
        } else {
            LayoutDirection::RightToLeft
        };
        let size = Size::new(460. + ((i / 12) % 3) as f32 * 40., 340.);
        let before = tree.clone();
        match i % 12 {
            0 => {
                tree.write_input("layout-direction", direction);
            }
            1 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("text", "multi-line words ".repeat(i % 5 + 1));
            }
            2 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("min-width", Length(38. + i as f64));
            }
            3 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("max-width", Length(56.));
            }
            4 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("colspan", 2_i64);
            }
            5 => {
                tree.children_mut()[1].write_input("anchor-margin", Length(i as f64 * 0.3));
            }
            6 => {
                tree.children_mut()[3].write_input(
                    "anchor-left",
                    if i % 24 == 6 {
                        "second.right"
                    } else {
                        "parent.left"
                    }
                    .to_owned(),
                );
            }
            7 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("visible", i % 24 == 7);
            }
            8 => {
                tree.children_mut()[0].write_input("spacing", Length((i % 5) as f64));
            }
            9 => {
                tree.stored_at_mut(&[0, index])
                    .unwrap()
                    .write_input("rowspan", 2_i64);
            }
            10 => {
                tree.children_mut()[4].write_input("transform-rotation", i as f64);
            }
            _ => {
                measure.revision = Rc::new(());
                cache.invalidate_geometry();
            }
        }
        let frame = cache.prepare(Rc::new(tree.clone()), size, &input, |scene| {
            let layout = layout_with_input_cached(&scene, size, &mut measure, &input, &mut rows);
            (scene, layout)
        });
        let fresh = layout_with_input(&tree, size, &mut Text, &input);
        assert_eq!(frame.layout().as_ref(), &fresh, "frame {i}");
        for point in [Point { x: 10., y: 20. }, Point { x: 358., y: 4. }] {
            assert_eq!(
                input
                    .target_at(&tree, frame.layout(), point)
                    .map(|hit| hit.path),
                input.target_at(&tree, &fresh, point).map(|hit| hit.path),
                "frame {i}"
            );
        }
        drop(before);
    }
}

#[test]
fn linear_contributions_revalidate_order_visibility_and_wrapped_widths() {
    use xrack_runtime::{LayoutDirection, TextWrap};
    for kind in [ItemKind::HorizontalLayout, ItemKind::VerticalLayout] {
        let mut group = Node::builder(kind, None)
            .input("width", Length(340.))
            .input("height", Length(300.))
            .children((0..14).map(|i| {
                Node::builder(ItemKind::Label, None)
                    .input("text", format!("line {i}"))
                    .input("wrap", TextWrap::CharWrap)
                    .build()
            }))
            .build()
            .into_shared();
        let input = Interaction::default();
        let mut text = Counter::default();
        let mut rows = RowLayoutCache::default();
        let size = Size::new(400., 330.);
        for tick in 0..10 {
            match tick {
                0 => {}
                1 => {
                    group.children_mut()[3].write_input("text", "one two three four ".repeat(4));
                }
                2 => {
                    group.children_mut()[4].write_input("layout-order", -2_i64);
                }
                3 => {
                    group.children_mut()[5].write_input("visible", false);
                }
                4 => {
                    group.children_mut()[6].write_input("min-width", Length(48.));
                }
                5 => {
                    group.write_input("cross-axis-alignment", CrossAxisAlignment::Center);
                }
                6 => {
                    group.write_input("layout-direction", LayoutDirection::RightToLeft);
                }
                7 => {
                    group.write_input("width", Length(201.));
                }
                8 => {
                    group.write_input("spacing", Length(2.));
                }
                _ => {
                    text.revision = Rc::new(());
                }
            }
            let scene = Node::builder(ItemKind::Window, None)
                .child(group.clone())
                .build()
                .into_shared();
            let old = text.metrics.constraint_stats();
            let placed = layout_with_input_cached(&scene, size, &mut text, &input, &mut rows);
            assert_eq!(
                placed,
                layout_with_input(&scene, size, &mut Text, &input),
                "{kind:?} step {tick}"
            );
            let current = text.metrics.constraint_stats();
            if tick == 1 {
                assert!(
                    current.linear_reused >= old.linear_reused + 13,
                    "{kind:?} {old:?} -> {current:?}"
                );
                assert!(current.linear_solved > old.linear_solved);
            }
        }
    }
}
