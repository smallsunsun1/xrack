#[test]
fn scalar_property_storage_budget_and_shared_mesh_payload() {
    use super::{MeshNode3D, Value};
    let (value_size, properties_size) = (size_of::<Value>(), size_of::<super::NodeProperties>());
    assert!(value_size <= 96, "Value is {value_size} bytes");
    assert!(
        properties_size <= 48,
        "NodeProperties is {properties_size} bytes"
    );
    let node = MeshNode3D {
        name: "pivot".into(),
        ..Default::default()
    };
    let original = Value::from(node.clone());
    let cloned = original.clone();
    let (Value::MeshNode3D(a), Value::MeshNode3D(b)) = (&original, &cloned) else {
        panic!("wrong mesh payload")
    };
    assert!(std::sync::Arc::ptr_eq(a, b));
    assert_eq!(a.as_ref(), &node);
}

use super::*;

#[test]
fn scene_kinds_preserve_names_and_distinguish_internal_items() {
    let builtin = Node::new("ComboBox", None);
    assert_eq!(builtin.kind, ItemKind::ComboBox);

    let internal = Node::new("ListRow", None);
    assert_eq!(internal.kind, ItemKind::ListRow);
    assert_eq!(ItemKind::from_builtin_name(internal.kind.name()), None);

    let external = Node::new("ExternalSceneNode", None);
    assert_eq!(external.kind, ItemKind::Other("ExternalSceneNode"));
    assert_eq!(external.kind.name(), "ExternalSceneNode");
}

#[test]
fn clipped_group_classification_tracks_snapshot_edits() {
    let original = Node::new("VerticalLayout", None).into_shared();
    assert!(original.can_skip_clipped_layout_group());

    let mut edited = original.clone();
    edited.write_input("cache-rendering-hint", true);
    assert!(!edited.can_skip_clipped_layout_group());
    edited.remove_input("cache-rendering-hint");
    assert!(edited.can_skip_clipped_layout_group());

    edited.write_input(PropertyId::OPACITY, 0.5);
    assert!(!edited.can_skip_clipped_layout_group());
    edited.remove_input(PropertyId::OPACITY);
    assert!(edited.can_skip_clipped_layout_group());
    edited.set_kind(ItemKind::Rectangle);
    assert!(!edited.can_skip_clipped_layout_group());
    assert!(original.can_skip_clipped_layout_group());
}

#[test]
fn cached_visibility_and_opacity_follow_snapshot_edits() {
    let original = Node::new("Rectangle", None).into_shared();
    assert!(original.is_visible());
    assert_eq!(original.opacity(), 1.0);

    let mut edited = original.clone();
    edited.write_input(PropertyId::VISIBLE, false);
    edited.write_input(PropertyId::OPACITY, 0.25);
    assert!(!edited.is_visible());
    assert_eq!(edited.opacity(), 0.25);
    assert!(original.is_visible());
    assert_eq!(original.opacity(), 1.0);

    edited.write_input(PropertyId::VISIBLE, true);
    assert!(edited.is_visible());
    edited.set_kind(ItemKind::PopupWindow);
    assert!(!edited.is_visible());
    edited.write_input(PropertyId::OPEN, true);
    assert!(edited.is_visible());
}

#[test]
fn layout_property_comparison_handles_different_ignored_keys() {
    let mut original = Node::new("Rectangle", None);
    original.write_input(PropertyId::WIDTH, Length(80.0));
    original.write_input(PropertyId::HEIGHT, Length(32.0));
    original.write_input(PropertyId::OPACITY, 0.75);
    let mut changed = original.clone();
    changed.remove_input(PropertyId::OPACITY);
    changed.write_input("drop-shadow-blur", Length(3.0));
    assert!(original.same_frame_inputs(&changed));

    changed.write_input(PropertyId::X, Length(12.0));
    assert!(original.same_local_layout_inputs(&changed));
    assert!(!original.same_frame_inputs(&changed));

    changed.remove_input(PropertyId::WIDTH);
    assert!(!original.same_local_layout_inputs(&changed));
    changed.write_input(PropertyId::WIDTH, Length(80.0));
    changed.write_input(PropertyId::HEIGHT, Length(40.0));
    assert!(!original.same_local_layout_inputs(&changed));
}

#[test]
fn fixed_plain_text_uses_parent_layout_rules_for_invalidation() {
    for kind in ["Text", "Label"] {
        let mut parent = Node::new("Rectangle", None);
        let mut text = Node::new(kind, None);
        text.write_input(PropertyId::TEXT, "Old".to_owned());
        text.write_input(PropertyId::WIDTH, Percent(0.5));
        text.write_input(PropertyId::HEIGHT, Length(24.0));
        parent.push_child(text);

        let mut changed = parent.clone();
        changed.children_mut()[0]
            .write_input(PropertyId::TEXT, "New text needs more room".to_owned());
        assert!(parent.same_frame_inputs(&changed));
        assert!(!parent.children[0].same_paint_inputs(&changed.children[0], PaintComparison::Item));
        assert!(!parent.children[0].same_frame_inputs(&changed.children[0]));
        let mut index = SceneIndex::default();
        index.synchronize(&parent, 0);
        let changes = index.synchronize(&changed, 0);
        assert_eq!(changes.measure, 0);
        assert_eq!(changes.paint, 1);

        let mut resized = changed.clone();
        resized.children_mut()[0].write_input(PropertyId::WIDTH, Length(48.0));
        assert!(!changed.same_frame_inputs(&resized));

        for scene in [&mut parent, &mut changed] {
            scene.set_kind(ItemKind::TabWidget);
        }
        assert!(!parent.same_frame_inputs(&changed));

        for scene in [&mut parent, &mut changed] {
            scene.set_kind(ItemKind::Rectangle);
            scene.children_mut()[0].remove_input(PropertyId::HEIGHT);
        }
        assert!(!parent.same_frame_inputs(&changed));
    }
}

#[test]
fn image_source_updates_use_sizes_for_layout_and_pixels_for_paint() {
    let image = |bytes: &'static [u8], size| Image::Embedded {
        format: ImageFormat::Png,
        bytes,
        size,
    };
    for kind in ["Image", "AnimatedImage"] {
        let mut previous = Node::new(kind, None);
        previous.write_input(PropertyId::SOURCE, image(b"first", [16, 24]));
        let mut current = previous.clone();
        current.write_input(
            PropertyId::SOURCE,
            ImageAsset::from(image(b"second", [16, 24])),
        );
        assert!(previous.same_frame_inputs(&current));
        assert!(!previous.same_paint_inputs(&current, PaintComparison::Item));

        let mut cropped = current.clone();
        cropped.write_input("source-clip-width", 8_i64);
        assert!(!previous.same_frame_inputs(&cropped));

        current.write_input(PropertyId::SOURCE, image(b"larger", [32, 24]));
        assert!(!previous.same_frame_inputs(&current));
        for node in [&mut previous, &mut current] {
            node.write_input(PropertyId::WIDTH, Length(48.0));
        }
        assert!(!previous.same_frame_inputs(&current));
        for node in [&mut previous, &mut current] {
            node.write_input(PropertyId::HEIGHT, Percent(0.5));
        }
        assert!(previous.same_frame_inputs(&current));
        assert!(!previous.same_paint_inputs(&current, PaintComparison::Item));
    }
}

#[test]
fn stacking_order_follows_edits_to_a_shared_snapshot() {
    let mut node = Node::new("Rectangle", None);
    assert_eq!(node.z(), 0.0);
    node.write_input(PropertyId::Z, 2.0);
    assert_eq!(node.z(), 2.0);

    let original = node.clone();
    node.write_input(PropertyId::Z, -1.0);
    assert_eq!(node.z(), -1.0);
    assert_eq!(original.z(), 2.0);

    for value in [-0.0, f64::NAN, f64::INFINITY] {
        node.write_input(PropertyId::Z, value);
        assert_eq!(node.z().to_bits(), 0.0_f64.to_bits());
    }
    node.remove_input(PropertyId::Z);
    assert_eq!(node.z(), 0.0);
}

#[test]
fn retained_scene_cannot_keep_a_viewport_or_window_registrations_alive() {
    let requests = ScrollRequests::default();
    let (retained, active) = {
        let mounts = ItemMounts::default();
        let viewport = ViewportHandle::default();
        let timer = TimerSlot::default();
        let mut node = Node::new(ItemKind::ScrollView, None);
        node.set_item_mount(&mounts, "viewport");
        node.set_viewport_handle(&viewport);
        node.set_scroll_target(&viewport);
        let registration = timer.register(TimerConfig::new(16, true, false).unwrap(), |_| true);
        node.set_window_registrations(WindowRegistrations {
            timers: vec![registration.clone()],
            ..WindowRegistrations::default()
        });
        let retained = node.clone();
        node.set_window_registrations(WindowRegistrations {
            timers: vec![registration],
            ..WindowRegistrations::default()
        });
        assert!(Rc::ptr_eq(
            &retained.window_registrations().unwrap(),
            &node.window_registrations().unwrap(),
        ));
        {
            let _context = requests.enter();
            viewport.request(ScrollAction::CancelFlick);
        }
        let old_registrations = retained.window_registrations().unwrap();
        node.set_window_registrations(WindowRegistrations::default());
        assert!(retained.window_registrations().is_none());
        assert_eq!(old_registrations.timers.len(), 1);
        node.set_window_registrations(WindowRegistrations {
            timers: vec![timer.register(TimerConfig::frame(), |_| true)],
            ..WindowRegistrations::default()
        });
        assert!(node.window_registrations().is_some());
        (retained, node)
    };

    assert!(active.window_registrations().is_none());
    assert!(retained.viewport_handle().is_none());
    assert!(retained.scroll_target().is_none());
    assert!(requests.drain().is_empty());
}

#[test]
fn inline_layout_delegates_detach_with_the_snapshot_and_mounted_ones_stay_borrowed() {
    let mut node = Node::new(ItemKind::ListView, None);
    let first = ListRowRenderer::new(|_| Vec::new());
    node.set_list_row_renderer(first.clone());
    let saved = node.clone();
    let section = ListSectionRenderer::new(|_| None);
    node.set_list_section_renderer(section.clone());
    assert_eq!(node.list_row_renderer(), Some(first.clone()));
    assert_eq!(node.list_section_renderer(), Some(section));
    assert!(saved.list_section_renderer().is_none());
    assert!(saved.changes_to(&node).measure);
    node.set_list_row_renderer(ListRowRenderer::new(|_| Vec::new()));
    assert_ne!(saved.list_row_renderer(), node.list_row_renderer());

    let mut bound = Node::new(ItemKind::ListView, None);
    let mounts = ItemMounts::default();
    bound.set_item_mount(&mounts, "owned");
    let retained = bound.clone();
    bound.set_list_row_renderer(first.clone());
    assert!(retained.shares_storage_with(&bound));
    assert_eq!(retained.list_row_renderer(), Some(first));
    drop(mounts);
    assert!(retained.list_row_renderer().is_none());
}

#[test]
fn retired_loader_identity_is_stable_even_when_the_owner_is_gone() {
    let mut node = Node::new(ItemKind::Rectangle, None);
    let mount = LoaderMount::default();
    node.set_loader_mount(mount.clone());
    let old = node.clone();
    let key = old.row_key_at(&[]).unwrap();
    assert_eq!((key.model, key.scope), (0, 0));
    assert_eq!(node.row_key_at(&[]), Some(key));
    node.set_loader_mount(mount.clone());
    assert!(node.shares_storage_with(&old));
    drop(mount);
    assert!(old.loader_mount().is_none());
    assert_eq!(old.row_key_at(&[]), Some(key));
    let fresh = LoaderMount::default();
    node.set_loader_mount(fresh.clone());
    assert_ne!(node.row_key_at(&[]), Some(key));
    assert_eq!(node.loader_mount(), Some(fresh));
    assert!(old.changes_to(&node).measure);
}

#[test]
fn mounted_virtualization_services_follow_the_instance_lifetime() {
    let item = {
        let owner = ItemMounts::default();
        let mut node = Node::new(ItemKind::ListView, None);
        node.set_item_mount(&owner, "view");
        node.set_list_row_renderer(ListRowRenderer::new(|_| Vec::new()));
        let source = node.list_row_renderer().unwrap().downgrade();
        assert!(source.resolve().is_some());
        (node, source)
    };
    assert!(item.0.list_row_renderer().is_none());
    assert!(item.1.resolve().is_none());
}

#[test]
fn scene_snapshot_does_not_keep_focus_or_geometry_alive() {
    let (snapshot, id) = {
        let focus = FocusHandle::default();
        let geometry = GeometryHandle::default();
        let mut node = Node::new(ItemKind::CustomItem, Some("editor"));
        node.set_focus_handle(&focus);
        node.set_initial_focus(&focus);
        node.set_geometry_handle(&geometry);
        node.set_instance_geometry_handle(&geometry);
        let snapshot = node.into_shared();
        assert_eq!(snapshot.focus_handle(), Some(focus.clone()));
        assert_eq!(snapshot.initial_focus_handle(), Some(focus));
        assert_eq!(snapshot.geometry_handle(), Some(geometry));
        assert_eq!(snapshot.geometry_targets().count(), 2);
        let id = snapshot.custom_item_data().id;
        assert!(id.is_some());
        (snapshot, id)
    };

    assert_eq!(snapshot.custom_item_data().id, id);
    assert!(snapshot.focus_handle().is_none());
    assert!(snapshot.initial_focus_handle().is_none());
    assert!(
        snapshot
            .geometry_targets()
            .all(|target| target.resolve().is_none())
    );
}

#[test]
fn snapshot_identity_tracks_unfrozen_nodes_without_retaining_them() {
    let mut node = Node::new("Flickable", None);
    let identity = node.snapshot_identity();
    assert!(identity.matches(&node));
    assert_eq!(Rc::strong_count(&node.0), 1);
    node.write_input(PropertyId::X, Length(16.0));
    assert!(!identity.matches(&node));
    assert_eq!(node.length(PropertyId::X), Some(16.0));
}

#[test]
fn scene_features_follow_edits_to_unfrozen_snapshots() {
    let mut window = Node::new("Window", None);
    let mut panel = Node::new("Rectangle", None);
    panel.extend_children([
        Node::new("ListView", None),
        Node::new("ComboBox", None),
        Node::new("Rectangle", None),
        Node::new("ScrollBar", None),
    ]);
    window.extend_children([panel, Node::new("Text", None)]);
    let features = [
        SceneFeature::VirtualList,
        SceneFeature::FontFamilyChoice,
        SceneFeature::WindowOverlay,
        SceneFeature::AttachedScrollBar,
        SceneFeature::WindowEffects,
        SceneFeature::GeometryObservation,
        SceneFeature::PageTransition,
    ];
    for feature in features {
        assert!(!window.contains_scene_feature(feature));
    }
    assert!(!window.has_shared_storage());
    assert_eq!(
        window.children[1].0.snapshot.cache.scene_features.get(),
        Some(&0)
    );

    let mut edited = window.clone();
    let panel = &mut edited.children_mut()[0];
    panel.children_mut()[0].list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    panel.children_mut()[1].write_input("__font-picker-field", "family");
    panel.children_mut()[2].set_kind(ItemKind::Drawer);
    let linked_viewport = ViewportHandle::for_flickable(false);
    panel.children_mut()[3].set_scroll_target(&linked_viewport);
    panel.children_mut()[0].set_button_press_handle(Some(ButtonPressHandle::animated()));
    let panel_viewport = ViewportHandle::default();
    panel.children_mut()[3].set_viewport_handle(&panel_viewport);
    panel.push_child(Node::new("SwipeView", None));
    for feature in features {
        assert!(edited.contains_scene_feature(feature));
        assert!(!window.contains_scene_feature(feature));
    }
    assert!(edited.children[1].shares_storage_with(&window.children[1]));

    edited.remove_child(0);
    for feature in features {
        assert!(!edited.contains_scene_feature(feature));
    }
}

#[test]
fn canvas_feature_follows_registrations_across_scene_snapshots() {
    let mounts = ItemMounts::default();
    let mut window = Node::new("Window", None);
    let mut button = Node::new("Button", None);
    button.set_button_press_handle(Some(ButtonPressHandle::animated()));
    let mut canvas = Node::new("Rectangle", None);
    canvas.set_item_mount(&mounts, "canvas");
    window.extend_children([button, canvas]);
    assert!(window.contains_scene_feature(SceneFeature::WindowEffects));
    assert!(!window.contains_scene_feature(SceneFeature::CanvasFrame));

    let mut registered = window.clone();
    let canvas = &mut registered.children_mut()[1];
    canvas.set_window_registrations(WindowRegistrations {
        canvas: CanvasFrameRegistration::new(canvas, |_| true),
        ..WindowRegistrations::default()
    });
    assert!(registered.contains_scene_feature(SceneFeature::CanvasFrame));
    assert!(!window.contains_scene_feature(SceneFeature::CanvasFrame));

    let old = registered.children[1].clone();
    let change = window.children[1].changes_to(&old);
    assert!(change.paint && change.input && !change.measure);
    registered.children_mut()[1].set_window_registrations(WindowRegistrations::default());
    let cleared = &registered.children[1];
    assert!(old.window_registrations().is_none());
    assert!(old.same_frame_inputs(cleared));
    assert!(old.changes_to(cleared).paint);
    assert!(!old.same_paint_inputs(cleared, PaintComparison::Item));
    assert!(registered.contains_scene_feature(SceneFeature::WindowEffects));
    assert!(!registered.contains_scene_feature(SceneFeature::CanvasFrame));
}

#[test]
fn scene_metadata_detaches_only_when_edited() {
    let mut original = Node::new("Rectangle", None);
    original.set_key_handlers(1);
    let mut moved = original.clone();
    moved.write_input(PropertyId::X, Length(12.0));
    assert!(original.metadata.input.shared_with(&moved.metadata.input));
    assert!(original.same_local_layout_inputs(&moved));

    moved.set_key_handlers(2);
    assert!(!original.metadata.input.shared_with(&moved.metadata.input));
    assert_eq!(original.key_handlers(), 1);
    assert_eq!(moved.key_handlers(), 2);
    assert!(original.same_local_layout_inputs(&moved));
    assert!(original.changes_to(&moved).input);
}

#[test]
fn frame_layout_comparison_detects_an_edited_window_layer() {
    let mut window = Node::new("Window", None);
    let mut scene = Node::new("SceneView3D", None);
    scene.write_input("render-mode", "underlay".to_owned());
    window.push_child(scene);
    let window = window.into_shared();
    let mut edited = window.clone();
    assert!(window.same_frame_inputs(&edited));

    edited.children_mut()[0].write_input("render-mode", "overlay".to_owned());
    assert!(!window.same_frame_inputs(&edited));
}

#[test]
fn scene_snapshot_clones_detach_only_the_edited_path() {
    assert_eq!(std::mem::size_of::<Node>(), std::mem::size_of::<Rc<()>>());

    let mut root = Node::new("Window", None);
    let mut label = Node::new("Text", None);
    label.write_input(PropertyId::TEXT, "original");
    root.extend_children([label, Node::new("Rectangle", None)]);
    let mut snapshot = root.clone();
    assert!(root.shares_storage_with(&snapshot));
    assert!(!snapshot.has_shared_storage());

    snapshot.children_mut()[0].write_input(PropertyId::TEXT, "edited");
    assert!(!root.shares_storage_with(&snapshot));
    assert_eq!(root.children[0].text(PropertyId::TEXT), Some("original"));
    assert_eq!(snapshot.children[0].text(PropertyId::TEXT), Some("edited"));
    assert!(root.children[1].shares_storage_with(&snapshot.children[1]));

    let mut frozen = root.clone().into_shared();
    assert!(!root.children[0].has_shared_storage());
    assert!(frozen.children[0].has_shared_storage());
    assert!(!frozen.contains_scene_feature(SceneFeature::VirtualList));
    let identity = frozen.shared_identity().unwrap();
    frozen.children_mut()[0].list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    assert!(!identity.matches(&frozen));
    assert!(frozen.contains_scene_feature(SceneFeature::VirtualList));
    assert!(!root.contains_scene_feature(SceneFeature::VirtualList));
}

#[test]
fn metadata_groups_detach_independently_of_cached_values() {
    let mut node = Node::new(ItemKind::Button, None);
    node.set_layout_dependencies(LayoutDependencies::new(0, 0));
    node.set_natural_paint_order();
    node.set_static_grid(&[]);
    assert!(!node.contains_scene_feature(SceneFeature::WindowEffects));
    let old = node.clone();
    node.set_button_press_handle(Some(ButtonPressHandle::animated()));
    assert!(node.contains_scene_feature(SceneFeature::WindowEffects));
    assert!(!old.contains_scene_feature(SceneFeature::WindowEffects));
    assert!(node.common.shared_with(&old.common));
    assert!(node.metadata.services.shared_with(&old.metadata.services));
    assert!(node.metadata.spatial.shared_with(&old.metadata.spatial));
    assert!(!node.metadata.input.shared_with(&old.metadata.input));
    let changes = old.changes_to(&node);
    assert!(changes.input && changes.paint && !changes.measure);
    assert!(!old.same_paint_inputs(&node, PaintComparison::Item));
    assert_eq!(node.layout_dependencies(), old.layout_dependencies());
    assert!(node.has_natural_paint_order() && node.static_grid().is_some());

    let active = node.clone();
    node.set_button_press_handle(None);
    assert!(!node.contains_scene_feature(SceneFeature::WindowEffects));
    assert!(active.contains_scene_feature(SceneFeature::WindowEffects));
    let before_geometry = node.clone();
    let geometry = GeometryHandle::default();
    node.set_geometry_handle(&geometry);
    assert!(node.contains_scene_feature(SceneFeature::GeometryObservation));
    assert!(!before_geometry.contains_scene_feature(SceneFeature::GeometryObservation));
    assert!(before_geometry.changes_to(&node).measure);
    assert!(
        node.metadata
            .input
            .shared_with(&before_geometry.metadata.input)
    );
    assert!(
        !node
            .metadata
            .services
            .shared_with(&before_geometry.metadata.services)
    );
    let id = node.snapshot_identity();
    node.set_geometry_handle(&geometry);
    assert!(id.matches(&node));
}

#[test]
fn repeated_input_edits_report_accessibility_and_input_without_layout() {
    let mut node = Node::new("TextInput", None);
    let focus = FocusHandle::default();
    let mut index = SceneIndex::default();
    index.synchronize(&node, 1);
    let before = node.clone();
    node.set_focus_handle(&focus);
    let diff = index.synchronize(&node, 1);
    assert_eq!((diff.inserted, diff.removed), (0, 0));
    assert_eq!(
        (diff.input, diff.accessibility, diff.measure, diff.paint),
        (1, 1, 0, 0)
    );
    assert!(before.same_paint_inputs(&node, PaintComparison::Item));
    let snapshot = node.clone();
    node.set_focus_handle(&focus);
    node.set_key_handlers(0);
    node.set_scroll_event_handler(false);
    node.set_press_and_hold_handler(false);
    assert!(node.shares_storage_with(&snapshot));
    let remount = index.synchronize(&node, 2);
    assert_eq!((remount.inserted, remount.removed), (1, 1));
}

#[test]
fn projected_rows_preserve_their_logical_addresses_on_structural_edits() {
    let model = Rc::new(VecModel::from(vec!["A".to_owned()]));
    let rows = TableRowOrder::default().rows(model);
    let columns = TableColumnWindow::new([true, false, true, false]);
    let projected = project_standard_table_rows(
        &rows,
        0..1,
        &columns,
        4,
        |_| None,
        |item, col| format!("{item}{col}"),
        |_| None,
    );
    let original = &projected[0];
    let mut row = original.clone();
    let mut index = SceneIndex::default();
    index.synchronize(&row, 1);
    let right = index.node_at(&[2]);
    assert!(right.is_some());
    let cell = || Node::new(ItemKind::TableCell, None);
    assert!(row.push_child(cell()).is_none());
    assert!(row.extend_children([cell(), cell()]).is_none());
    assert!(row.remove_child(0).is_none());
    assert!(!row.insert_child(0, cell()));
    assert!(row.pop_child().is_none());
    assert!(row.take_children().is_none());
    assert!(!row.set_children(vec![cell()]));
    assert!(!row.truncate_children(0));
    assert!(!row.retain_children(|_| panic!("must reject before calling the predicate")));
    assert!(row.edit(|e| e.push_child(cell())).is_none());
    assert_eq!(index.synchronize(&row, 1), SceneChanges::default());
    assert!(row.shares_storage_with(original));
    assert_eq!(
        row.materialized_children()
            .map(|(i, _)| i)
            .collect::<Vec<_>>(),
        [0, 2]
    );
    row.edit(|e| e.child(2, |c| c.write_input("text", String::from("changed"))))
        .unwrap();
    assert_eq!(row.child_at(2).unwrap().text("text"), Some("changed"));
    assert_eq!(original.child_at(2).unwrap().text("text"), Some("A2"));
    index.synchronize(&row, 1);
    assert_eq!(index.node_at(&[2]), right);
    assert!(index.node_at(&[1]).is_none());
}

#[test]
fn late_model_bounds_on_a_hidden_model_survive_warmed_features() {
    for instance in [false, true] {
        for rebind in [false, true] {
            let attach = |model: &mut Node, handle: &GeometryHandle| {
                if instance {
                    model.set_instance_geometry_handle(handle)
                } else {
                    model.set_geometry_handle(handle)
                }
            };
            let geom = GeometryHandle::default();
            let mut hidden = Node::builder(ItemKind::Model3D, Some("hidden"))
                .input("mesh", String::from("primitive:box"))
                .input("visible", false)
                .build();
            attach(&mut hidden, &geom);
            let mut view = Node::builder(ItemKind::SceneView3D, None)
                .child(hidden)
                .child(
                    Node::builder(ItemKind::Model3D, Some("other"))
                        .input("mesh", String::from("primitive:box"))
                        .build(),
                )
                .build();
            let _ = view.contains_scene_feature(SceneFeature::ModelBoundsObservation);
            let geom = geom.with_spatial_bounds(true, false);
            if rebind {
                attach(&mut view.children_mut()[0], &geom);
            }
            view.prepare_spatial_view(false, |_| None, (|_| None, |_| None));
            let mut publications = 0;
            view.publish_model_bounds(|_, _| publications += 1);
            assert_eq!(publications, 1, "instance={instance} rebind={rebind}");
            assert_ne!(geom.spatial_bounds(false), Bounds3D::default());
        }
    }
}

#[test]
fn layer_reuse_distinguishes_descendant_bindings_from_visual_and_structural_changes() {
    let a = FocusHandle::default();
    let b = FocusHandle::default();
    let mut button = Node::new(ItemKind::Button, Some("action"));
    button.set_focus_handle(&a);
    let original = Node::builder(ItemKind::Rectangle, None)
        .child(
            Node::builder(ItemKind::Rectangle, None)
                .child(button)
                .build(),
        )
        .build();
    let mut new = original.clone();
    new.edit(|e| {
        e.child(0, |group| {
            group.child(0, |child| {
                child.set_focus_handle(&b);
                child.set_key_handlers(1);
            })
        })
    });
    assert!(original.same_paint_inputs(&new, PaintComparison::CompositedLayer));
    assert!(original.same_paint_inputs(&new, PaintComparison::OpacityLayer));
    for key in ["opacity", "x", "y", "z", "__canvas-version"] {
        let mut changed = new.clone();
        let input = match key {
            "x" | "y" => crate::PropertyValue::Length(Length(0.5)),
            _ => crate::PropertyValue::Float(0.5),
        };
        changed.children_mut()[0].children_mut()[0].write_input(key, input);
        assert!(
            !original.same_paint_inputs(&changed, PaintComparison::CompositedLayer),
            "{key}"
        );
    }
    let mut changed = new.clone();
    changed.children_mut()[0].children_mut()[0]
        .set_button_press_handle(Some(ButtonPressHandle::animated()));
    assert!(!original.same_paint_inputs(&changed, PaintComparison::CompositedLayer));
    let mut changed = new;
    changed.children_mut()[0].truncate_children(0);
    assert!(!original.same_paint_inputs(&changed, PaintComparison::CompositedLayer));
}

#[test]
fn frozen_parents_adopt_new_subtrees_and_refreeze_after_slice_edits() {
    let branch = || {
        Node::builder(ItemKind::Rectangle, None)
            .child(Node::new("Text", None))
            .build()
    };
    let mut scene = Node::new(ItemKind::Window, None).into_shared();
    let old = scene.clone();
    let _ = scene.push_child(branch());
    let _ = scene.extend_children([branch()]);
    scene.edit(|e| {
        let _ = e.push_child(branch());
    });
    assert!(
        scene
            .children
            .iter()
            .all(|c| c.has_shared_storage() && c.children[0].has_shared_storage())
    );
    assert!(old.children.is_empty());
    scene.push_child(branch());
    let scene = scene.into_shared();
    assert!(
        scene
            .children
            .iter()
            .all(|c| c.has_shared_storage() && c.children[0].has_shared_storage())
    );
}

#[test]
fn child_callbacks_discard_incomplete_edits_even_on_exclusive_paths() {
    for owner in 0..3 {
        let mut scene = Node::builder(ItemKind::Window, None)
            .child(
                Node::builder(ItemKind::Rectangle, None)
                    .child(Node::new("StyledText", None))
                    .build(),
            )
            .build();
        scene.set_natural_paint_order();
        let snapshot = (owner == 1).then(|| scene.clone());
        let weak = (owner == 2).then(|| scene.snapshot_identity());
        assert!(!scene.contains_scene_feature(SceneFeature::TextLinks));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scene.edit(|e| {
                e.child(0, |row| {
                    row.child(0, |n| {
                        n.write_input(
                            "text",
                            StyledText::from_markdown("[test](https://example.org)").unwrap(),
                        );
                    });
                    row.write_input("z", 3.0);
                    panic!("interrupt the child edit")
                })
            });
        }));
        assert!(result.is_err());
        assert!(scene.has_natural_paint_order());
        assert_eq!(scene.children[0].z(), 0.);
        assert!(!scene.contains_scene_feature(SceneFeature::TextLinks));
        assert!(scene.children[0].children[0].link_document().is_none());
        assert!(snapshot.is_none_or(|s| s.shares_storage_with(&scene)));
        assert!(weak.is_none_or(|id| id.matches(&scene)));
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn snapshot_storage_budget() {
    assert!(
        size_of::<metadata::NodeServices>() <= 176,
        "NodeServices: {}",
        size_of::<metadata::NodeServices>()
    );
    assert!(
        size_of::<NodeData>() <= 256,
        "NodeData: {}",
        size_of::<NodeData>()
    );
    assert!(
        size_of::<NodeStorage>() <= 360,
        "NodeStorage: {}",
        size_of::<NodeStorage>()
    );
}

#[test]
fn projected_rows_publish_complete_sets_and_keep_the_old_row_on_error() {
    let columns = TableColumnWindow::new([false, true, false, true]);
    let mut row = Node::new(ItemKind::TableRow, None);
    row.project_table_cells(columns.clone(), 4, |column| {
        Node::builder(ItemKind::TableCell, None)
            .input("text", column.to_string())
            .build()
    });
    let old = row.clone();
    let mut visits = Vec::new();
    let failed = row.try_project_table_cells(
        TableColumnWindow::new([true, false, true, true]),
        4,
        |column| {
            visits.push(column);
            if column == 2 {
                return Err("cell failed");
            }
            Ok(Node::hidden())
        },
    );
    assert_eq!(failed, Err("cell failed"));
    assert_eq!(visits, [0, 2]);
    assert!(old.shares_storage_with(&row));
    assert_eq!(row.child_at(3).unwrap().text("text"), Some("3"));
    assert!(row.child_at_mut(2).is_none());
    assert!(old.shares_storage_with(&row));
    // Externally assembled rows can have surplus children. They have no
    // logical address and must not shadow a different column or panic.
    row.push_child(Node::new(ItemKind::TableCell, Some("extra")));
    assert_eq!(row.materialized_children().len(), 2);
    assert_eq!(
        row.materialized_children()
            .rev()
            .map(|(i, _)| i)
            .collect::<Vec<_>>(),
        [3, 1]
    );
    assert_eq!(row.table_columns().window.logical_index(2), None);
    assert_eq!(SceneIndex::default().synchronize(&row, 0).inserted, 3);
    row.project_table_cells(columns, 2, |_| Node::new(ItemKind::TableCell, None));
    assert_eq!(row.children.len(), 1);
    assert!(row.child_at(3).is_none());
    row.project_table_cells(TableColumnWindow::default(), 3, |_| {
        Node::new(ItemKind::TableCell, None)
    });
    assert_eq!(row.push_child(Node::hidden()), Some(3));
    assert_eq!(
        row.extend_children([Node::hidden(), Node::hidden()]),
        Some(4..6)
    );
    assert_eq!(row.remove_child(4).unwrap().kind, ItemKind::Empty);
}

#[test]
fn edits_reuse_exclusive_wide_child_buffers_and_preserve_observed_snapshots() {
    let leaves = (0..10_000).map(|_| Node::new(ItemKind::Rectangle, None));
    let mut root = Node::builder(ItemKind::Window, None)
        .child(
            Node::builder(ItemKind::Rectangle, None)
                .children(leaves)
                .build(),
        )
        .build();
    let writes = |root: &mut Node, range: std::ops::Range<usize>| {
        root.edit(|editor| {
            for i in range {
                editor
                    .child(0, |group| {
                        group.child(i, |leaf| {
                            leaf.write_input(PropertyId::OPACITY, 0.4);
                        })
                    })
                    .flatten()
                    .unwrap();
            }
        });
    };
    let ptr = std::ptr::from_ref(&root.children[0].children[0]);
    writes(&mut root, 0..32);
    assert_eq!(std::ptr::from_ref(&root.children[0].children[0]), ptr);
    let old = root.clone();
    let old_id = old.children[0].snapshot_identity();
    let old_edited = std::ptr::from_ref(&old.children[0].children[32]);
    writes(&mut root, 32..33);
    assert!(!old_id.matches(&root.children[0]));
    assert!(old_id.matches(&old.children[0]));
    let first = std::ptr::from_ref(&root.children[0].children[0]);
    // Slots 0 and 32 are now on separate immutable pages. Only the edited
    // page needs to detach, and subsequent edits can reuse that new page.
    assert_eq!(first, ptr);
    let detached = std::ptr::from_ref(&root.children[0].children[32]);
    assert_ne!(old_edited, detached);
    writes(&mut root, 33..64);
    assert_eq!(detached, std::ptr::from_ref(&root.children[0].children[32]));
    assert_eq!(first, std::ptr::from_ref(&root.children[0].children[0]));
    assert_eq!(old.children[0].children[44].opacity(), 1.);
    assert_eq!(root.children[0].children[44].opacity(), 0.4);
    assert!(root.children[0].children[65].shares_storage_with(&old.children[0].children[65]));
    let weak = root.snapshot_identity();
    writes(&mut root, 0..64);
    assert!(weak.matches(&root));
}

#[test]
fn nested_edits_keep_source_order_and_only_commit_finished_callbacks() {
    let mut root = Node::builder(ItemKind::Window, None)
        .child(Node::new(ItemKind::Rectangle, None))
        .build();
    let old = root.clone();
    root.edit(|editor| {
        editor
            .child(0, |group| {
                assert_eq!(group.push_child(Node::new(ItemKind::Label, None)), Some(0));
                group
                    .child(0, |leaf| {
                        assert!(leaf.replace_input("text", "a").is_none());
                        assert_eq!(
                            leaf.replace_input("text", "b"),
                            Some(String::from("a").into())
                        );
                        assert_eq!(leaf.remove_input("text"), Some(String::from("b").into()));
                        assert_eq!(leaf.remove_input("text"), None);
                        leaf.set_key_handlers(1);
                    })
                    .unwrap();
                let aborted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    group.child(0, |leaf| {
                        leaf.set_key_handlers(2);
                        leaf.write_input("text", String::from("bad"));
                        panic!("abort inner child")
                    });
                }));
                assert!(aborted.is_err());
                group
                    .child(0, |leaf| assert!(leaf.replace_input("text", "c").is_none()))
                    .unwrap();
            })
            .unwrap();
    });
    assert!(old.children[0].children.is_empty());
    let label = root.at_path(&[0, 0]).unwrap();
    assert_eq!(label.key_handlers(), 1);
    assert_eq!(label.text("text"), Some("c"));
}

#[test]
fn deep_edits_invalidate_all_ancestors_and_protect_the_previous_frame() {
    fn deep(e: &mut NodeEdit<'_>, remaining: usize) {
        if remaining == 0 {
            e.write_input(
                "text",
                StyledText::from_markdown("[xr](https://example.org)").unwrap(),
            );
        } else {
            e.child(1, |child| deep(child, remaining - 1)).unwrap();
        }
    }
    let mut root = Node::new(ItemKind::StyledText, None);
    for _ in 0..32 {
        root = Node::builder(ItemKind::VerticalLayout, None)
            .child(Node::hidden())
            .child(root)
            .build();
        root.set_natural_paint_order();
    }
    assert!(!root.contains_scene_feature(SceneFeature::TextLinks));
    let old = root.clone();
    root.edit(|editor| deep(editor, 32));
    for n in 0..32 {
        let path = vec![1; n];
        let (a, b) = (root.at_path(&path).unwrap(), old.at_path(&path).unwrap());
        assert!(a.contains_scene_feature(SceneFeature::TextLinks));
        assert!(!b.contains_scene_feature(SceneFeature::TextLinks));
        assert!(a.children[0].shares_storage_with(&b.children[0]));
        assert!(!a.has_natural_paint_order() && b.has_natural_paint_order());
    }
}

#[test]
fn grid_paint_and_path_plans_remain_independent_across_edits() {
    static PATH: StaticVectorPath = StaticVectorPath {
        commands: "M 0 0",
        bounds: [0.; 4],
        segments: &[],
    };
    let mut grid = Node::new(ItemKind::GridLayout, None);
    grid.set_precompiled_path(&PATH);
    grid.set_static_grid(&[]);
    grid.set_static_paint_order(&[1, 0]);
    let initial = grid.clone();
    grid.set_natural_paint_order();
    assert!(grid.has_natural_paint_order() && grid.static_paint_order().is_none());
    assert!(grid.static_grid().is_some());
    assert_eq!(initial.static_paint_order(), Some(&[1usize, 0][..]));
    grid.set_shared_paint_order(Arc::from([0usize, 1]));
    grid.set_shared_grid(Arc::from([]));
    assert!(!grid.has_natural_paint_order());
    assert_eq!(grid.static_paint_order(), Some(&[0usize, 1][..]));
    grid.set_shared_paint_order(Arc::from([]));
    assert!(grid.has_natural_paint_order());
    grid.push_child(Node::hidden());
    assert!(!grid.has_natural_paint_order() && grid.static_grid().is_none());
    assert!(grid.precompiled_path(PATH.commands).is_some());
    assert!(initial.static_grid().is_some());
}

#[test]
fn editing_an_input_only_child_keeps_warmed_parent_caches_and_plans() {
    let mut root = Node::builder(ItemKind::VerticalLayout, None)
        .child(Node::new(ItemKind::Label, None))
        .build();
    root.set_natural_paint_order();
    root.set_layout_dependencies(LayoutDependencies::new(0, 0));
    let before = root.clone();
    assert!(root.intrinsic_height_independent());
    assert!(!root.contains_scene_feature(SceneFeature::TextLinks));
    let summary = root.0.snapshot.cache.summary();
    root.edit(|e| e.child(0, |l| l.set_key_handlers(3)))
        .unwrap();
    assert_eq!(root.0.snapshot.cache.summary(), summary);
    assert_eq!(root.layout_dependencies(), before.layout_dependencies());
    assert!(root.has_natural_paint_order());
    assert_eq!(root.children[0].key_handlers(), 3);
    assert_eq!(before.children[0].key_handlers(), 0);
    root.edit(|e| e.child(0, |l| l.write_input("height", Percent(50.))))
        .unwrap();
    assert!(!root.intrinsic_height_independent());
    assert!(before.intrinsic_height_independent());
    assert!(root.layout_dependencies().is_none());
}

#[test]
fn canvas_coordinate_mode_invalidates_cached_dimension_availability() {
    let mut node = Node::builder(ItemKind::GridLayout, None)
        .input("width", Length(32.))
        .input("height", Length(f64::MAX))
        .build();
    assert!(node.intrinsic_height_independent());
    node.write_input("__canvas-layout", true);
    assert_eq!(node.length(PropertyId::HEIGHT), None);
    assert!(!node.intrinsic_height_independent());
    node.remove_input("__canvas-layout");
    assert!(node.intrinsic_height_independent());
}

#[test]
fn interrupted_single_write_cannot_leak_a_path_into_the_next_child() {
    fn deep(e: &mut NodeEdit<'_>, depth: usize) {
        if depth == 0 {
            e.set_key_handlers(3);
        } else {
            e.child(0, |next| deep(next, depth - 1)).unwrap();
        }
    }
    let mut branch = Node::new(ItemKind::Label, None);
    for _ in 0..12 {
        branch = Node::builder(ItemKind::Rectangle, None)
            .child(branch)
            .build();
    }
    let mut root = Node::builder(ItemKind::Window, None)
        .child(branch)
        .child(Node::new(ItemKind::Button, None))
        .build();
    root.edit(|e| {
        let aborted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            e.child(0, |branch| {
                deep(branch, 12);
                panic!("abort a deferred write");
            });
        }));
        assert!(aborted.is_err());
        e.child(1, |target| target.set_key_handlers(1)).unwrap();
    });
    assert_eq!(root.at_path(&[0; 13]).unwrap().key_handlers(), 0);
    assert_eq!(root.child_at(1).unwrap().key_handlers(), 1);
}

#[test]
fn dense_child_operations_check_indices_and_freeze_replacements() {
    let mut parent = Node::new("Window", None).into_shared();
    let branch = || Node::builder("Row", None).child(Node::hidden()).build();
    let old = parent.clone();
    assert!(!parent.insert_child(1, branch()));
    assert!(parent.take_children().unwrap().is_empty());
    assert!(parent.truncate_children(5));
    assert!(parent.shares_storage_with(&old));
    assert!(parent.insert_child(0, branch()));
    assert!(parent.children[0].children[0].has_shared_storage());
    let first = parent.clone();
    assert!(parent.set_children(vec![branch(), branch()]));
    assert!(
        parent
            .children
            .iter()
            .all(|n| n.children[0].has_shared_storage())
    );
    assert_eq!(parent.take_children().unwrap().len(), 2);
    assert!(parent.children.is_empty());
    assert_eq!(first.children.len(), 1);
}

#[test]
fn derived_property_operations_preserve_or_clear_the_right_caches() {
    let mut n = Node::new("Rectangle", None).into_shared();
    assert!(n.is_visible() && n.intrinsic_height_independent());
    let literals = Node::builder(ItemKind::Rectangle, None)
        .input("visible", false)
        .input("height", Percent(0.5))
        .into_inputs();
    n.apply_literals(&literals).unwrap();
    assert!(!n.is_visible() && !n.intrinsic_height_independent());
    let saved = n.clone();
    n.write_default_input("visible", || -> bool {
        panic!("must not compute an existing default")
    });
    n.apply_literals(&literals).unwrap();
    assert!(saved.shares_storage_with(&n));
    n.retain_properties(|name, _| name == "height");
    assert!(n.is_visible() && !n.intrinsic_height_independent());
    n.write_default_input("visible", || false);
    assert!(!n.is_visible());
    n.retain_properties(|_, _| false);
    assert!(n.intrinsic_height_independent() && n.is_visible());
    assert!(!saved.is_visible());
}

#[test]
fn paint_exceptions_are_symmetric_and_stop_at_the_layer_root() {
    let mut layer = Node::new("Rectangle", None);
    let plain = layer.clone();
    layer.write_input("__canvas-version", 1_i64);
    assert!(!plain.same_paint_inputs(&layer, PaintComparison::Item));
    assert!(!layer.same_paint_inputs(&plain, PaintComparison::Item));
    let mut updated = layer.clone();
    updated.write_input("__canvas-version", 2_i64);
    assert!(layer.same_paint_inputs(&updated, PaintComparison::Item));
    assert!(!layer.same_paint_inputs(&updated, PaintComparison::CompositedLayer));
    let mut group = Node::builder("Rectangle", None).child(layer).build();
    let old = group.clone();
    group.write_input("x", Length(2.));
    assert!(!old.same_paint_inputs(&group, PaintComparison::OpacityLayer));
    assert!(old.same_paint_inputs(&group, PaintComparison::CompositedLayer));
    group.edit(|e| e.child(0, |c| c.write_input("x", Length(2.))));
    assert!(!old.same_paint_inputs(&group, PaintComparison::CompositedLayer));
}

#[test]
fn loader_gates_and_media_keys_have_distinct_effects() {
    let mut node = Node::new("Loader", None);
    let old = node.clone();
    let gate = Rc::new(Property::default());
    let pending = LoaderFrame::pending(&gate);
    node.set_loader_frame(pending.clone());
    assert_eq!(
        old.changes_to(&node),
        NodeChanges {
            input: true,
            ..Default::default()
        }
    );
    assert!(old.same_paint_inputs(&node, PaintComparison::CompositedLayer));
    let retained = node.clone();
    node.set_loader_frame(pending);
    assert!(retained.shares_storage_with(&node));
    assert!(!finish_loader_frame(&old));
    assert!(finish_loader_frame(&node));
    let mut video = Node::new(ItemKind::Rectangle, None);
    let old = video.clone();
    video.set_media_key(9);
    assert_eq!(
        old.changes_to(&video),
        NodeChanges {
            paint: true,
            ..Default::default()
        }
    );
    assert!(!old.same_paint_inputs(&video, PaintComparison::Item));
    assert!(old.same_frame_inputs(&video));
    let retained = video.clone();
    video.set_media_key(9);
    assert!(retained.shares_storage_with(&video));
}
