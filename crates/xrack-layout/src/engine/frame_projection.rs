use crate::{
    ClipChain, LayoutNode, LayoutSpace, Rect, RoundedClip, Transform2D, TransformPlacement,
    TransformSpace,
};
use std::rc::Rc;
use xrack_runtime::ItemKind;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{Node, PaintComparison};

pub(crate) fn apply(
    node: &Node,
    bounds: Rect,
    clip: Rect,
    camera_projection: Option<Transform2D<LayoutSpace, LayoutSpace>>,
    space: &mut Option<Rc<TransformSpace>>,
    shapes: &mut Option<Rc<ClipChain>>,
) -> (Rect, Option<Box<TransformPlacement>>) {
    let authored = Transform2D::for_node(node, bounds);
    let local = camera_projection.map_or(authored, |projection| authored.then(projection));
    apply_local(node, local, clip, space, shapes)
}

fn apply_local(
    node: &Node,
    local: Transform2D<LayoutSpace, LayoutSpace>,
    clip: Rect,
    space: &mut Option<Rc<TransformSpace>>,
    shapes: &mut Option<Rc<ClipChain>>,
) -> (Rect, Option<Box<TransformPlacement>>) {
    if local.is_identity() {
        return (clip, None);
    }
    // Canvas commands and export layouts can greatly reduce the drawing
    // while its transform still has a finite inverse.
    let threshold = if node.boolean("__canvas-command-state", false)
        || node.boolean(xrack_runtime::PropertyId::CANVAS_LAYOUT, false)
    {
        0.0
    } else {
        1e-6
    };
    let parent_space = space.clone();
    let world = local.then(
        parent_space
            .as_deref()
            .map_or(Transform2D::IDENTITY, |space| space.world),
    );
    *shapes = Some(Rc::new(ClipChain {
        shape: RoundedClip {
            bounds: clip,
            radii: [0.0; 4],
        },
        parent: shapes.clone(),
        space: parent_space.clone(),
    }));
    *space = Some(Rc::new(TransformSpace {
        world,
        inverse: world.inverse_with_threshold(threshold),
    }));
    let transform = TransformPlacement {
        local,
        parent_clip: clip,
        parent_space,
    };
    let clip = local
        .inverse_with_threshold(threshold)
        .map_or(Rect::default(), |inverse| inverse.map_rect(clip));
    (clip, Some(Box::new(transform)))
}

pub(crate) fn camera_transform(
    mapping: xrack_runtime::Camera2DMapping,
    bounds: Rect,
) -> Option<Transform2D<LayoutSpace, LayoutSpace>> {
    let origin = xrack_runtime::Point2D::new(
        xrack_runtime::Length(f64::from(bounds.x)),
        xrack_runtime::Length(f64::from(bounds.y)),
    );
    let transform = Transform2D::from_coefficients(
        mapping
            .world_to_view()
            .around(origin)
            .coefficients()
            .map(|v| v as f32),
    );
    (!transform.is_identity()).then_some(transform)
}

/// Reuse measured bounds for transform updates in trees without
/// viewport-driven layout or placement-dependent controls.
pub(crate) fn reproject(old: &Node, node: &Node, layout: &LayoutNode) -> Option<LayoutNode> {
    if node.kind != ItemKind::Window || !can_reproject(old, node, layout, None, false) {
        return None;
    }
    let mut projected = layout.clone();
    let clip = layout.clip;
    project(
        old,
        node,
        &mut projected,
        Projection {
            clip,
            space: None,
            shapes: None,
            camera: None,
            camera_parent: false,
            moved: false,
        },
    )?;
    Some(projected)
}

// Fixed leaves in absolute-position containers can move without measuring
// their siblings. Keep the clip, state, and paint order.
pub(crate) fn absolute_leaf_changes(
    old: &Node,
    node: &Node,
    layout: &LayoutNode,
) -> Option<Vec<(Vec<usize>, Rect)>> {
    if node.kind != ItemKind::Window
        || node.contains_scene_feature(xrack_runtime::SceneFeature::Anchor)
    {
        return None;
    }
    let mut moved = false;
    let mut changes = Vec::new();
    collect_leaf_changes(old, node, layout, &mut Vec::new(), &mut changes, &mut moved)?;
    moved.then_some(changes)
}

fn collect_leaf_changes(
    old: &Node,
    node: &Node,
    layout: &LayoutNode,
    path: &mut Vec<usize>,
    changes: &mut Vec<(Vec<usize>, Rect)>,
    moved: &mut bool,
) -> Option<()> {
    if !matches!(node.kind, ItemKind::Window | ItemKind::Rectangle)
        || node.application_window
        || node.list_view().metrics.is_some()
        || node.table_view().header.is_some()
        || layout.table_column_window != xrack_runtime::TableColumnWindow::default()
        || !layout.visible
        || !layout.world_transform().is_identity()
        || !old.same_paint_inputs(node, PaintComparison::Item)
        || layout.children.len() != node.children.len()
        || old.children.len() != node.children.len()
    {
        return None;
    }
    let content = if node.kind == ItemKind::Window {
        crate::linear::Padding::read(node).inner_rect(crate::window_safe_area(node, layout.bounds))
    } else {
        layout.bounds
    };
    let reference = crate::Size::new(content.width, content.height);
    let mut changed = |index: usize, old: &Node, child: &Node| -> Option<()> {
        let placed = &layout.children[index];
        if !child.children.is_empty() {
            path.push(index);
            collect_leaf_changes(old, child, placed, path, changes, moved)?;
            path.pop();
            return Some(());
        }
        if !matches!(
            child.kind,
            ItemKind::Rectangle | ItemKind::Image | ItemKind::Sprite2D
        ) || !crate::participates_in_flow(child)
            || !placed.visible
            || placed.details.is_some()
            || placed.space.is_some()
            || !old.same_paint_inputs(child, PaintComparison::PositionAndBackgroundResolved)
        {
            return None;
        }
        let size = crate::linear::fixed_size(child, reference)?;
        if placed.bounds != crate::absolute_child_bounds(old, content, size) {
            return None;
        }
        let bounds = crate::absolute_child_bounds(child, content, size);
        if !bounds.x.is_finite() || !bounds.y.is_finite() {
            return None;
        }
        let position_changed = placed.bounds != bounds;
        *moved |= position_changed;
        if position_changed
            || old.properties.get(Prop::BACKGROUND) != child.properties.get(Prop::BACKGROUND)
        {
            path.push(index);
            changes.push((path.clone(), bounds));
            path.pop();
        }
        Some(())
    };
    old.changed_children_match(node, |index, old, child| {
        changed(index, old, child).is_some()
    })
    .then_some(())
}

fn can_reproject(
    old: &Node,
    node: &Node,
    layout: &LayoutNode,
    parent: Option<&Node>,
    inherited: bool,
) -> bool {
    let stable = !inherited && old.same_paint_inputs(node, PaintComparison::Item);
    // Moving a sibling can resize or move an anchored item.
    crate::item::item(node.kind).reuses_placement()
        && !node.is_repeat_group()
        && !node.application_window
        && !super::anchors::has_anchors(node)
        && layout.visible
        && layout.overlay_index().is_none()
        && layout.children.len() == node.children.len()
        && old.children.len() == node.children.len()
        && parent.map_or_else(
            || old.same_measurement_inputs_at_node(node),
            |parent| old.same_measurement_inputs_as_child(node, parent),
        )
        && if stable {
            old.changed_children_match(node, |index, before, after| {
                can_reproject(before, after, &layout.children[index], Some(node), false)
            })
        } else {
            old.children
                .iter()
                .zip(&node.children)
                .zip(&layout.children)
                .all(|((before, after), child)| {
                    can_reproject(before, after, child, Some(node), true)
                })
        }
}

struct Projection {
    clip: Rect,
    space: Option<Rc<TransformSpace>>,
    shapes: Option<Rc<ClipChain>>,
    camera: Option<Transform2D<LayoutSpace, LayoutSpace>>,
    camera_parent: bool,
    moved: bool,
}

fn project(old: &Node, node: &Node, layout: &mut LayoutNode, inherited: Projection) -> Option<()> {
    let stable = !inherited.moved && old.same_paint_inputs(node, PaintComparison::Item);
    let mut space = inherited.space;
    let mut shapes = inherited.shapes;
    // A parent's transform changes world matrices and clipping, but not
    // authored local geometry. Camera children include the camera mapping.
    let (clip, transform) = if !inherited.camera_parent && old.shares_storage_with(node) {
        apply_local(
            node,
            layout.local_transform(),
            inherited.clip,
            &mut space,
            &mut shapes,
        )
    } else {
        apply(
            node,
            layout.bounds,
            inherited.clip,
            inherited.camera,
            &mut space,
            &mut shapes,
        )
    };
    // A singular ancestor can collapse the bounds of its children during
    // layout. Rebuild on that transition, including when it becomes visible.
    if space
        .as_ref()
        .is_some_and(|current| current.inverse.is_none())
    {
        return None;
    }
    layout.clip = clip;
    layout.set_transform_placement(transform);
    layout.space = space.clone();
    layout.ancestor_shapes = shapes.clone();
    if let Some(shape) = layout.child_clip_shape() {
        shapes = Some(Rc::new(ClipChain {
            shape,
            parent: shapes,
            space: space.clone(),
        }));
    }
    let child_clip = if layout.overflow {
        clip
    } else {
        let bounds = if node.kind == ItemKind::Rectangle && node.boolean(Prop::CLIP, false) {
            RoundedClip::content_box(node, layout.bounds).bounds
        } else {
            layout.bounds
        };
        clip.intersect(bounds)
    };
    let projection = if node.kind == ItemKind::Camera2D {
        let bounds = layout.bounds;
        let mapping = xrack_runtime::Camera2DMapping::for_view(
            node,
            [bounds.width, bounds.height].map(f64::from),
        )?;
        layout.details_mut().camera2d = Some(mapping);
        camera_transform(mapping, bounds)
    } else {
        None
    };
    let mut place = |index: usize, prior: &Node, child: &Node| {
        let Some(placed) = layout.children.get_mut(index) else {
            return false;
        };
        project(
            prior,
            child,
            placed,
            Projection {
                clip: child_clip,
                space: space.clone(),
                shapes: shapes.clone(),
                camera: projection,
                camera_parent: node.kind == ItemKind::Camera2D,
                moved: !stable,
            },
        )
        .is_some()
    };
    if stable {
        old.changed_children_match(node, place).then_some(())?;
    } else {
        for (index, (prior, child)) in old.children.iter().zip(&node.children).enumerate() {
            if !place(index, prior, child) {
                return None;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use crate::{FrameCache, Interaction, Size, TextMeasurer, layout_with_input};
    use std::rc::Rc;
    use xrack_runtime::{Length, Node};

    struct Metrics;

    impl TextMeasurer for Metrics {
        fn measure(&mut self, text: &str, size: f32, _: f32) -> Size {
            Size::new(text.len() as f32 * size * 0.5, size)
        }
    }

    #[test]
    fn fixed_window_rectangles_can_move_without_measuring_siblings() {
        let size = Size::new(120.0, 96.0);
        let input = Interaction::default();
        let mut cache = FrameCache::default();
        let mut scene = Rc::new(Node::new("Window", None));
        let window = Rc::make_mut(&mut scene);
        crate::set_window_safe_area(window, [8.0, 12.0, 3.0, 4.0]);
        window.write_input("padding", Length(3.0));
        let mut rectangle = Node::new("Rectangle", None);
        for (name, length) in [("x", 2.0), ("width", 18.0), ("height", 12.0)] {
            rectangle.write_input(name, Length(length));
        }
        window.push_child(rectangle);
        let mut caption = Node::new("Label", None);
        caption.write_input("text", "Status".to_owned());
        window.push_child(caption);
        let prepare = |scene: Rc<Node>| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        };
        let (_, first) = cache
            .prepare(scene.clone(), size, &input, prepare)
            .into_parts();
        for (x, y) in [(13.0, 16.0), (-5.0, 74.0), (115.0, 8.0)] {
            let rectangle = &mut Rc::make_mut(&mut scene).children_mut()[0];
            rectangle.write_input("x", Length(x));
            rectangle.write_input("y", Length(y));
            let (_, layout) = cache
                .prepare(scene.clone(), size, &input, |_| {
                    panic!("moving a fixed rectangle should reuse the measured layout")
                })
                .into_parts();
            assert_eq!(*layout, prepare(scene.clone()).1);
            assert_ne!(layout.children[0].bounds, first.children[0].bounds);
            assert_eq!(layout.children[1], first.children[1]);
        }

        Rc::make_mut(&mut scene).children_mut()[0].write_input("width", Length(28.0));
        let mut measured = false;
        let (_, layout) = cache
            .prepare(scene.clone(), size, &input, |scene| {
                measured = true;
                prepare(scene)
            })
            .into_parts();
        assert!(measured);
        assert_eq!(*layout, prepare(scene).1);
    }

    #[test]
    fn scrolling_and_zooming_a_camera_preserve_world_hits_and_unrelated_controls() {
        let input = Interaction::default();
        let size = Size::new(320., 200.);
        let mut cache = FrameCache::default();
        let mut root = Node::new("Window", None);
        let mut camera = Node::new("Camera2D", Some("world"));
        let mut sprite = Node::new("Sprite2D", None);
        for (name, value) in [("x", 14.), ("y", 16.), ("width", 180.), ("height", 120.)] {
            camera.write_input(name, Length(value));
            sprite.write_input(name, Length(20.));
        }
        camera.push_child(sprite);
        let mut tiles = Node::new("TileMap2D", None);
        tiles.write_input("width", Length(256.));
        tiles.write_input("height", Length(128.));
        camera.push_child(tiles);
        root.extend_children([camera, Node::new("Button", None)]);
        let resolve = |s: Rc<Node>| {
            let l = layout_with_input(&s, size, &mut Metrics, &input);
            (s, l)
        };
        let first = cache.prepare(Rc::new(root.clone()), size, &input, resolve);
        for (x, zoom, angle) in [(20., 1., 0.), (32., 2., 18.), (90., 1., 0.)] {
            let camera = &mut root.children_mut()[0];
            camera.write_input(
                "center",
                xrack_runtime::Point2D::new(Length(x), Length(40.)),
            );
            camera.write_input("zoom", zoom);
            camera.write_input("rotation", angle);
            let f = cache.prepare(Rc::new(root.clone()), size, &input, |_| {
                panic!("camera should only project")
            });
            let fresh = resolve(Rc::new(root.clone())).1;
            assert_eq!(f.preparation(), crate::FramePreparation::Reprojected);
            assert_eq!(**f.layout(), fresh);
            assert_eq!(f.layout().children[1], first.layout().children[1]);
            let world = &f.layout().children[0].children[0];
            let mapped = world.map_to_window(crate::Point { x: 41., y: 43. });
            assert_eq!(
                world.contains_subtree_point(mapped),
                fresh.children[0].children[0].contains_subtree_point(mapped)
            );
        }
    }

    #[test]
    fn moving_sprites_keep_picking_and_clipping_in_sync() {
        let input = Interaction::default();
        let size = Size::new(160., 120.);
        for kind in ["Image", "Sprite2D"] {
            let mut cache = FrameCache::default();
            let mut root = Node::new("Window", None);
            let mut sprite = Node::new(kind, None);
            for name in ["width", "height"] {
                sprite.write_input(name, Length(18.));
            }
            root.push_child(sprite);
            root.push_child(Node::new("Text", None));
            let resolve = |s: Rc<Node>| {
                let placed = layout_with_input(&s, size, &mut Metrics, &input);
                (s, placed)
            };
            let original = cache.prepare(Rc::new(root.clone()), size, &input, resolve);
            for x in [132., -8., 152., 21.] {
                root.children_mut()[0].write_input("x", Length(x));
                let next = cache.prepare(Rc::new(root.clone()), size, &input, |_| {
                    panic!("remeasured {kind}")
                });
                let fresh = resolve(Rc::new(root.clone())).1;
                assert_eq!(next.preparation(), crate::FramePreparation::Reprojected);
                assert_eq!(**next.layout(), fresh);
                for px in [-1., 5., 25., 159., 162.] {
                    let pt = crate::Point { x: px, y: 9. };
                    assert_eq!(
                        next.layout().children[0].contains_subtree_point(pt),
                        fresh.children[0].contains_subtree_point(pt)
                    );
                }
            }
            assert_eq!(original.layout().children[0].bounds.x, 0.);
            root.children_mut()[0].write_input("height", Length(29.));
            let resized = cache.prepare(Rc::new(root), size, &input, resolve);
            assert_eq!(resized.preparation(), crate::FramePreparation::LaidOut);
            assert_eq!(resized.layout().children[0].bounds.height, 29.);
        }
    }

    #[test]
    fn moving_a_rectangle_repositions_its_anchored_sibling() {
        let size = Size::new(120.0, 96.0);
        let input = Interaction::default();
        let mut cache = FrameCache::default();
        let mut tile = Node::new("Rectangle", Some("tile"));
        for (name, length) in [("x", 12.0), ("width", 20.0), ("height", 8.0)] {
            tile.write_input(name, Length(length));
        }
        let mut follower = Node::new("Rectangle", None);
        follower.write_input("anchor-left", "tile.right".to_owned());
        follower.write_input("width", Length(12.0));
        follower.write_input("height", Length(8.0));
        let mut window = Node::new("Window", None);
        window.extend_children([tile, follower]);
        let mut scene = Rc::new(window);
        let resolve = |scene: Rc<Node>| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        };

        let first = cache.prepare(scene.clone(), size, &input, resolve);
        assert_eq!(first.layout().children[1].bounds.x, 32.0);
        Rc::make_mut(&mut scene).children_mut()[0].write_input("x", Length(26.0));
        let current = cache.prepare(scene.clone(), size, &input, resolve);
        assert_eq!(current.layout().children[1].bounds.x, 46.0);
        assert_eq!(*current.layout().as_ref(), resolve(scene).1);
    }

    #[test]
    fn rectangles_inside_clipped_panels_keep_the_fresh_layout_and_hit_bounds() {
        let input = Interaction::default();
        let size = Size::new(196.0, 128.0);
        let place = |mut node: Node, lengths| {
            for (name, value) in ["x", "y", "width", "height"].into_iter().zip(lengths) {
                node.write_input(name, Length(value));
            }
            node
        };
        let mut outer = place(Node::new("Rectangle", None), [12.0, 9.0, 100.0, 72.0]);
        let mut inner = place(Node::new("Rectangle", None), [7.0, 6.0, 60.0, 45.0]);
        inner.write_input("clip", true);
        inner.push_child(place(Node::new("Rectangle", None), [5.0, 4.0, 20.0, 12.0]));
        outer.push_child(inner);
        let mut window = Node::new("Window", None);
        window.push_child(outer);
        let mut scene = Rc::new(window);
        let mut cache = FrameCache::default();
        let (before_scene, before) = cache
            .prepare_reusing(scene.clone(), size, &input, |scene, _| {
                let layout = layout_with_input(&scene, size, &mut Metrics, &input);
                (scene, layout)
            })
            .into_parts();
        Rc::make_mut(&mut scene).children_mut()[0].children_mut()[0].children_mut()[0]
            .write_input("x", Length(49.0));
        let (current_scene, current) = cache
            .prepare_reusing(scene.clone(), size, &input, |_, _| {
                panic!(
                    "a fixed rectangle moving inside an absolute-position panel should reuse layout"
                )
            })
            .into_parts();

        assert_eq!(
            *current,
            layout_with_input(&scene, size, &mut Metrics, &input)
        );
        let path = [0, 0, 0];
        let tile = current.at_path(&path).unwrap();
        assert!(tile.contains_subtree_point(crate::Point { x: 72.0, y: 22.0 }));
        assert!(!tile.contains_subtree_point(crate::Point { x: 83.0, y: 22.0 }));
        assert_eq!(
            current.window_child_changes_from(&before, &before_scene, &current_scene),
            Some(&[(path.to_vec(), tile.bounds)][..]),
        );
        assert_eq!(before.at_path(&path).unwrap().bounds.x, 24.0);
    }

    #[test]
    fn transform_and_fixed_caption_updates_reuse_the_measured_layout() {
        let mut window = Node::new("Window", None);
        let mut group = Node::new("Rectangle", None);
        let mut caption = Node::new("Label", None);
        caption.write_input("width", Length(60.0));
        caption.write_input("height", Length(18.0));
        caption.write_input("text", "Ready".to_owned());
        group.push_child(caption);
        window.push_child(group);
        let mut scene = Rc::new(window);
        let input = Interaction::default();
        let size = Size::new(120.0, 96.0);
        let mut cache = FrameCache::default();
        cache.prepare(scene.clone(), size, &input, |scene| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        });

        let group = &mut Rc::make_mut(&mut scene).children_mut()[0];
        group.write_input("transform-rotation", 18.0);
        group.children_mut()[0].write_input("text", "A new status".to_owned());
        let (prepared, reused) = cache
            .prepare(scene.clone(), size, &input, |_| {
                panic!("a transform and fixed caption change should only project the layout")
            })
            .into_parts();
        assert_eq!(
            prepared.children[0].children[0].text("text"),
            Some("A new status")
        );
        assert_eq!(
            *reused,
            layout_with_input(&scene, size, &mut Metrics, &input)
        );
    }

    #[test]
    fn nested_visual_changes_reuse_layout_and_match_fresh_clipping() {
        let mut window = Node::new("Window", None);
        let mut group = Node::new("Rectangle", Some("group"));
        for (key, value) in [
            ("x", 12.0),
            ("y", 18.0),
            ("width", 50.0),
            ("height", 42.0),
            ("border-radius", 9.0),
        ] {
            group.write_input(key, Length(value));
        }
        group.write_input("clip", true);
        let mut text = Node::new("Text", Some("content"));
        text.write_input("text", "Hello".to_owned());
        text.write_input("transform-scale-x", -1.0);
        group.push_child(text);
        window.push_child(group);
        let mut scene = Rc::new(window);
        let mut cache = FrameCache::default();
        let size = Size::new(110.0, 98.0);
        let input = Interaction::default();
        let prepare = |scene: Rc<Node>| {
            let layout = layout_with_input(&scene, size, &mut Metrics, &input);
            (scene, layout)
        };
        cache.prepare(scene.clone(), size, &input, prepare);
        for (angle, scale) in [(37.0, 0.8), (-22.0, 1.1)] {
            let group = &mut Rc::make_mut(&mut scene).children_mut()[0];
            group.write_input("transform-rotation", angle);
            group.write_input("transform-scale", scale);
            let (_, cached) = cache
                .prepare(scene.clone(), size, &input, |_| {
                    panic!("transform-only changes should reuse measured bounds")
                })
                .into_parts();
            let fresh = layout_with_input(&scene, size, &mut Metrics, &input);
            assert_eq!(*cached, fresh);
        }
        for scale in [0.0_f64, 0.9] {
            Rc::make_mut(&mut scene).children_mut()[0].write_input("transform-scale", scale);
            let mut measured = false;
            let (_, actual) = cache
                .prepare(scene.clone(), size, &input, |scene| {
                    measured = true;
                    prepare(scene)
                })
                .into_parts();
            assert!(measured);
            assert_eq!(
                *actual,
                layout_with_input(&scene, size, &mut Metrics, &input)
            );
        }
    }
}
