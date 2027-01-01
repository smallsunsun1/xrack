use crate::*;

#[test]
fn source_selection_maps_the_live_list_and_tree_projections() {
    use list_ui::ListVisibilityDemo;
    use tree_ui::VisibilityTreeDemo;

    let mut list = ListVisibilityDemo::new();
    assert_eq!(list.get_visible_index(), 1);
    assert_eq!(list.get_selected_source(), 0);
    list.invoke_select_source(2);
    assert_eq!(list.get_standard_index(), 1);
    assert_eq!(list.get_selected_source(), 2);
    let scene = list.render_shared();
    for path in [[1], [2], [3]] {
        assert_eq!(scene.at_path(&path).unwrap().int("current-index"), Some(1));
    }
    list.invoke_select_source(1);
    assert_eq!(list.get_standard_index(), 1);
    let model = list.model_records();
    let mut preceding = model.row(0).unwrap();
    preceding.flags.shown = false;
    model.set_row(0, preceding);
    assert_eq!(list.get_visible_index(), 0);
    assert_eq!(list.get_selected_source(), 3);
    list.invoke_select_source(2);
    assert_eq!(list.get_selected_source(), 2);

    let mut tree = VisibilityTreeDemo::new();
    assert_eq!(tree.get_visible_index(), -1);
    assert_eq!(tree.get_source_index(), 4);
    tree.invoke_select_source(2);
    assert_eq!(tree.get_current(), -1);
    tree.invoke_initialize();
    assert_eq!(tree.get_visible_index(), 2);
    assert_eq!(tree.get_source_index(), 1);
    tree.invoke_select_source(2);
    assert_eq!(tree.get_current(), 3);
    let (scene, _) = prepare_scene_with_input(
        &tree,
        tree.render_shared(),
        Size::new(540.0, 312.0),
        &mut FixedText,
        &Interaction::default(),
    );
    let selection = scene
        .at_path(&[1])
        .unwrap()
        .tree_view()
        .selection
        .as_ref()
        .unwrap();
    assert_eq!(selection.keys().copied().collect::<Vec<_>>(), [3]);

    let model = tree.model_records();
    let mut branch = model.row(1).unwrap();
    branch.visibility.shown = false;
    model.set_row(1, branch);
    assert_eq!(tree.get_visible_index(), -1);
    assert_eq!(tree.get_source_index(), 3);
    tree.invoke_select_source(3);
    assert_eq!(tree.get_current(), 4);
    tree.invoke_select_source(2);
    assert_eq!(tree.get_current(), 4);
}

#[test]
fn source_tree_scroll_resolves_a_queued_row_after_expansion_and_insertion() {
    use tree_ui::{BranchVisibility, VisibilityBranch, VisibilityTreeDemo};
    use xrack_runtime::ScrollRequests;

    let mut ui = VisibilityTreeDemo::new();
    let model = ui.model_records();
    for key in 6..40 {
        model.push(VisibilityBranch {
            key,
            parent: -1,
            label: format!("Row {key}"),
            visibility: BranchVisibility { shown: true },
        });
    }
    let key = model.row_key(2).unwrap();
    let requests = ScrollRequests::default();
    {
        let _active = requests.enter();
        ui.invoke_locate_source(2);
    }
    ui.invoke_initialize();
    model.insert(
        0,
        VisibilityBranch {
            key: 100,
            parent: -1,
            label: "Inserted".into(),
            visibility: BranchVisibility { shown: true },
        },
    );
    let viewport = Size::new(540.0, 312.0);
    let mut input = Interaction::default();
    let prepare = |ui: &VisibilityTreeDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, layout) = prepare(&ui, &input);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&[1, 0]).unwrap().row_key, Some(key));
    assert_eq!(layout.at_path(&[1]).unwrap().scroll.unwrap().offset, 84.0);
    {
        let _active = requests.enter();
        ui.invoke_locate_source(3);
    }
    let mut branch = model.row(2).unwrap();
    branch.visibility.shown = false;
    model.set_row(2, branch);
    let (scene, layout) = prepare(&ui, &input);
    assert!(!input.apply_scroll_requests(&scene, &layout, requests.drain()));
}

#[test]
fn hiding_a_tree_branch_keeps_selection_and_expansion_and_cancels_the_draft() {
    use tree_ui::{BranchVisibility, VisibilityBranch, VisibilityTreeDemo};
    use xrack_runtime::{
        ControlAction, Orientation, RowSelection, TreeAction, TreeSelectionAction,
    };

    let mut ui = VisibilityTreeDemo::new();
    ui.invoke_initialize();
    let model = ui.model_records();
    let path = [1];
    let viewport = Size::new(540.0, 312.0);
    let mut input = Interaction::default();
    let prepare = |ui: &VisibilityTreeDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let keys = |scene: &xrack_runtime::Node| {
        scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .rows()
            .iter()
            .map(|item| item.key)
            .collect::<Vec<_>>()
    };
    let leaf = model.row_key(2).unwrap();
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3, 4, 5]);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::Tree(TreeAction::Selection(TreeSelectionAction::Row {
            key: 3,
            row: leaf,
            operation: RowSelection::Replace
        }))
    ));
    let (scene, layout) = prepare(&ui, &input);
    let cell = [1, 2, 0, 0];
    let target = input.accessibility_target(&scene, &layout, &cell).unwrap();
    input.focus_target(&scene, &layout, target);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("未提交"),
        EditSource::Keyboard,
        Instant::now()
    ));
    let mut branch = model.row(1).unwrap();
    branch.visibility.shown = false;
    model.set_row(1, branch.clone());
    assert!(!ui.commit_table_cell(&scene, &cell, "Plan document", "过期提交".into()));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(keys(&scene), [1, 4, 5]);
    assert!(input.editor.is_none());
    assert_eq!(model.row(2).unwrap().label, "Plan document");
    assert_eq!(ui.get_current(), 3);
    assert_eq!(
        scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .selection
            .as_ref()
            .unwrap()
            .get(&3),
        Some(&leaf)
    );

    ui.set_query("Plan".into());
    let (scene, _) = prepare(&ui, &input);
    assert!(keys(&scene).is_empty());
    branch.visibility.shown = true;
    model.set_row(1, branch.clone());
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3]);
    ui.set_query(String::new());
    let (scene, _) = prepare(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3, 4, 5]);

    for key in 6..50 {
        model.push(VisibilityBranch {
            key,
            parent: -1,
            label: format!("Row {key}"),
            visibility: BranchVisibility { shown: true },
        });
    }
    let (_, layout) = prepare(&ui, &input);
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Vertical, 287.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let anchor = scene.at_path(&path).unwrap().children[0].row_key;
    branch.visibility.shown = false;
    model.set_row(1, branch);
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&path).unwrap().children[0].row_key, anchor);
    assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 231.0);
    ui.set_branch_root(2);
    let (scene, _) = prepare(&ui, &input);
    assert!(keys(&scene).is_empty());
}

#[test]
fn tree_anchors_follow_a_visible_record_when_a_preceding_branch_collapses() {
    let mut ui = TreeDemo::new();
    ui.set_preserve_viewport(true);
    ui.set_records(
        (0..48)
            .map(|id| TreeRecord {
                id,
                parent_id: if (1..11).contains(&id) { 0 } else { -1 },
                label: id.to_string(),
                ..TreeRecord::default()
            })
            .collect(),
    );
    let viewport = Size::new(600.0, 370.0);
    let path = [0, 1];
    let prepare = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (scene, _) = prepare(&ui, &input);
    let folder = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[0];
    let expansion = |expanded| {
        ControlAction::Tree(TreeAction::SetExpanded {
            key: folder.key,
            row: folder.row,
            expanded,
        })
    };
    assert!(ui.control_at(&scene, &path, expansion(true)));
    let (_, layout) = prepare(&ui, &input);
    assert!(input.accessibility_scroll_to(&layout, &path, Orientation::Vertical, 481.0));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let row = scene.at_path(&path).unwrap().children[0].row_key;
    assert!(ui.control_at(&scene, &path, expansion(false)));
    let (scene, layout) = prepare(&ui, &input);
    assert_eq!(scene.at_path(&path).unwrap().children[0].row_key, row);
    assert_eq!(layout.at_path(&path).unwrap().scroll.unwrap().offset, 141.0);
}

#[test]
fn tree_keyboard_and_disclosures_preserve_expansion_across_reorder() {
    let mut ui = TreeDemo::new();
    ui.set_multiple(false);
    let viewport = Size::new(600.0, 370.0);
    let path = [0, 1];
    let mut input = Interaction::default();
    let render = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let keys = |scene: &xrack_runtime::Node| {
        scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .rows()
            .iter()
            .map(|row| row.key)
            .collect::<Vec<_>>()
    };
    let (scene, layout) = render(&ui, &input);
    assert_eq!(keys(&scene), [1, 5]);
    assert!(
        scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .selection
            .is_none()
    );
    input.focus_next(&scene, &layout, false);
    let first = input
        .list_key(&scene, &layout, NavigationKey::Home)
        .unwrap();
    assert!(ui.control_at(&scene, &first.path, first.action));
    for expected in [1, 2, 2, 3] {
        let (scene, layout) = render(&ui, &input);
        let action = input
            .tree_key(&scene, &layout, NavigationKey::Right)
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(ui.get_current(), expected);
    }
    assert_eq!(ui.get_expansions(), 2);
    let model = ui.model_records();
    assert!(model.sort_by(|a, b| b.id.cmp(&a.id)));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(keys(&scene), [5, 1, 4, 2, 3]);
    assert_eq!(ui.get_current(), 3);

    let row_path = [0, 1, 1];
    let row = scene.at_path(&row_path).unwrap();
    let item = layout.at_path(&row_path).unwrap();
    let geometry = TreeRowGeometry::new(row, item.bounds).unwrap();
    let disclosure = Point {
        x: geometry.indicator.x + 10.0,
        y: item.bounds.y + 10.0,
    };
    input.pointer_move(&scene, &layout, disclosure);
    input.pointer_press();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: geometry.content.x + 10.0,
            y: disclosure.y,
        },
    );
    assert!(input.pointer_release_target().is_none());
    input.pointer_move(&scene, &layout, disclosure);
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let collapse = input.tree_pointer_action(&scene, &layout, &target).unwrap();
    assert!(ui.control_at(&scene, &collapse.path, collapse.action));
    assert_eq!(ui.get_current(), 1);
    assert_eq!(ui.get_collapses(), 1);
    let (scene, layout) = render(&ui, &input);
    assert_eq!(keys(&scene), [5, 1]);
    let expand = input.tree_toggle(&scene, &layout).unwrap();
    assert!(ui.control_at(&scene, &expand.path, expand.action));
    let (stale, _) = render(&ui, &input);
    assert_eq!(keys(&stale), [5, 1, 4, 2, 3]);
    ui.set_records(model.snapshot());
    assert!(!ui.control_at(&stale, &collapse.path, collapse.action));
    assert_eq!(keys(&render(&ui, &input).0), [5, 1]);
}

#[test]
fn tree_multi_selection_tracks_folded_and_reordered_rows() {
    let mut ui = TreeDemo::new();
    let path = [0, 1];
    let mut input = Interaction::default();
    let render = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(600.0, 370.0),
            &mut FixedText,
            input,
        )
    };
    let keys = |scene: &xrack_runtime::Node| {
        scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>()
    };
    let expand = |ui: &mut TreeDemo, input: &Interaction, key, expanded| {
        let (scene, _) = render(ui, input);
        let tree = scene
            .at_path(&path)
            .unwrap()
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap();
        let item = tree.rows()[tree.visible_index(key).unwrap()];
        assert!(ui.control_at(
            &scene,
            &path,
            ControlAction::Tree(TreeAction::SetExpanded {
                key,
                row: item.row,
                expanded,
            })
        ));
    };
    expand(&mut ui, &input, 1, true);
    expand(&mut ui, &input, 2, true);
    let (scene, layout) = render(&ui, &input);
    input.focus_next(&scene, &layout, false);
    for (key, operation) in [
        (NavigationKey::Home, RowSelection::Replace),
        (NavigationKey::Down, RowSelection::Extend),
        (NavigationKey::Down, RowSelection::Extend),
        (NavigationKey::End, RowSelection::Move),
    ] {
        let (scene, layout) = render(&ui, &input);
        let action = input
            .list_key_with_selection(&scene, &layout, key, operation)
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    assert_eq!(ui.get_current(), 5);
    assert_eq!(ui.get_selected_count(), 3);
    let (scene, layout) = render(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3]);
    let cell = layout.at_path(&[0, 1, 3, 0, 0, 0]).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: cell.x + 12.0,
            y: cell.y + 12.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    let toggle = input
        .select_group_option_with_selection(&scene, &layout, &target, RowSelection::Toggle)
        .unwrap();
    assert!(ui.control_at(&scene, &toggle.path, toggle.action));
    assert_eq!(ui.get_current(), 4);
    assert_eq!(ui.get_selected_count(), 4);
    let before_fold = render(&ui, &input).0;

    expand(&mut ui, &input, 1, false);
    assert_eq!(ui.get_current(), 1);
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(keys(&scene), [1, 2, 3, 4]);
    let view = scene.at_path(&path).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        before_fold
            .at_path(&path)
            .unwrap()
            .tree_view()
            .selection
            .as_ref()
            .unwrap(),
        view.tree_view().selection.as_ref().unwrap(),
    ));
    assert!(view.children[0].boolean("selected", false));
    assert!(!view.children[1].boolean("selected", false));
    let model = ui.model_records();
    assert!(model.sort_by(|a, b| b.id.cmp(&a.id)));
    expand(&mut ui, &input, 1, true);
    let (scene, layout) = render(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3, 4]);
    let all = input
        .tree_selection_key(&scene, &layout, TableSelectionKey::All)
        .unwrap();
    assert!(ui.control_at(&scene, &all.path, all.action));
    let (scene, layout) = render(&ui, &input);
    assert_eq!(keys(&scene), [1, 2, 3, 4, 5]);
    let clear = input
        .tree_selection_key(&scene, &layout, TableSelectionKey::Clear)
        .unwrap();
    assert!(ui.control_at(&scene, &clear.path, clear.action));
    assert_eq!(ui.get_current(), 1);
    assert_eq!(ui.get_selected_count(), 0);

    let branch = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[1];
    let replace = ControlAction::Tree(TreeAction::Selection(TreeSelectionAction::Row {
        key: branch.key,
        row: branch.row,
        operation: RowSelection::Replace,
    }));
    assert!(ui.control_at(&scene, &path, replace));
    assert_eq!(keys(&render(&ui, &input).0), [1]);
    let removed = model.remove(branch.model_index).unwrap();
    assert!(keys(&render(&ui, &input).0).is_empty());
    let mut replacement = model.snapshot();
    replacement.push(removed);
    ui.set_records(replacement);
    assert!(!ui.control_at(&scene, &path, replace));
    assert!(!ui.control_at(&scene, &all.path, all.action));
    assert!(keys(&render(&ui, &input).0).is_empty());
}

#[test]
fn tree_rename_follows_identity_and_checks_the_original_field() {
    let mut ui = TreeDemo::new();
    let path = [0, 1];
    let mut input = Interaction::default();
    let render = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(600.0, 370.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, _) = render(&ui, &input);
    let root = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[0];
    let expansion = |expanded| {
        ControlAction::Tree(TreeAction::SetExpanded {
            key: root.key,
            row: root.row,
            expanded,
        })
    };
    assert!(ui.control_at(&scene, &path, expansion(true)));
    let (scene, layout) = render(&ui, &input);
    let cell_path = [0, 1, 1, 0, 0, 0];
    let cell = layout.at_path(&cell_path).unwrap().bounds;
    let now = Instant::now();
    for elapsed in [0, 100] {
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: cell.x + 12.0,
                y: cell.y + 12.0,
            },
        );
        input.pointer_press();
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.path, cell_path);
        assert_eq!(
            input.table_cell_click(
                &scene,
                &layout,
                Some(&target),
                now + Duration::from_millis(elapsed)
            ),
            elapsed != 0
        );
    }
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("新名称"),
        EditSource::Atomic,
        now
    ));
    let model = ui.model_records();
    let identity = model.row_key(1);
    let mut external = model.row(1).unwrap();
    assert_eq!(external.label, "Source");
    external.detail = "保留外部修改".into();
    assert!(model.set_row(1, external));
    assert!(model.sort_by(|a, b| b.id.cmp(&a.id)));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let moved = input.focused.as_ref().unwrap();
    assert_ne!(moved.path, cell_path);
    assert_eq!(moved.row_key, identity);
    assert!(input.table_cell_editing(&moved.path));
    assert!(input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(4).unwrap().label, "新名称");
    assert_eq!(model.row(4).unwrap().detail, "保留外部修改");
    assert_eq!(model.row(3).unwrap().label, "main.rs");

    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(input.edit_text(
        &mut ui,
        &scene,
        EditAction::Insert("过期草稿"),
        EditSource::Atomic,
        now
    ));
    let mut external = model.row(4).unwrap();
    external.label = "外部重命名".into();
    assert!(model.set_row(4, external));
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(model.row(4).unwrap().label, "外部重命名");

    let (scene, layout) = render(&ui, &input);
    assert!(input.begin_table_edit(&scene, &layout));
    assert!(ui.control_at(&scene, &path, expansion(false)));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    assert!(input.editor.is_none());
    assert!(!input.commit_table_edit(&mut ui, &scene));
    assert_eq!(input.focused.as_ref().unwrap().path, path);
}

#[test]
fn nested_tree_editors_follow_the_current_row_and_commit_independent_fields() {
    let mut ui = TreeDemo::new();
    let mut input = Interaction::default();
    let path = [0, 1];
    let render = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(600.0, 370.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, _) = render(&ui, &input);
    let root = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[0];
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::Tree(TreeAction::SetExpanded {
            key: root.key,
            row: root.row,
            expanded: true,
        })
    ));
    let (scene, _) = render(&ui, &input);
    assert!(ui.control_at(&scene, &path, ControlAction::Select(1)));
    assert_eq!(ui.get_current(), 2);
    let (old_scene, layout) = render(&ui, &input);
    let old_spin = [0, 1, 1, 0, 0, 3];
    input.focus_next(&old_scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, path);
    input.focus_next(&old_scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, [0, 1, 1, 0, 0, 2]);
    assert!(input.tree_toggle(&old_scene, &layout).is_none());
    input.focus_next(&old_scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, old_spin);
    let node = old_scene.at_path(&old_spin).unwrap();
    input.edit_spin(node, EditAction::SelectAll);
    input.edit_spin(node, EditAction::Insert("17"));

    let model = ui.model_records();
    let key = model.row_key(1);
    assert!(model.set_row(
        1,
        TreeRecord {
            detail: String::new(),
            ..model.row(1).unwrap()
        }
    ));
    assert!(model.sort_by(|left, right| right.id.cmp(&left.id)));
    assert!(!ui.control_at(
        &old_scene,
        &old_spin,
        ControlAction::Spin(SpinAction::Increase)
    ));
    let (scene, layout) = render(&ui, &input);
    input.reconcile(&scene, &layout);
    let spin = [0, 1, 3, 0, 0, 3];
    assert!(!scene.at_path(&[0, 1, 3, 0, 0, 1]).unwrap().is_visible());
    assert_eq!(input.focused.as_ref().unwrap().path, spin);
    assert_eq!(input.focused.as_ref().unwrap().row_key, key);
    assert_eq!(input.editor_value(scene.at_path(&spin).unwrap()), "17");
    let draft = input.commit_spin_draft().unwrap();
    assert!(ui.control_at(&scene, &draft.path, draft.action));
    assert_eq!(model.row(4).unwrap().quota, 17);
    assert!(model.row(4).unwrap().detail.is_empty());

    let (scene, layout) = render(&ui, &input);
    input.focus_next(&scene, &layout, false);
    let slider = [0, 1, 3, 0, 0, 4];
    assert_eq!(input.focused.as_ref().unwrap().path, slider);
    let step = input
        .slider_key(&scene, &layout, SliderKey::Right, true)
        .unwrap();
    assert!(ui.adjust_range_at(&scene, &step.path, step.action));
    assert!((model.row(4).unwrap().load - 0.75).abs() < 1e-9);
    input.focus_next(&scene, &layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, [0, 2]);

    let (scene, layout) = render(&ui, &input);
    let checkbox = [0, 1, 3, 0, 0, 2];
    let bounds = layout.at_path(&checkbox).unwrap().bounds;
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bounds.x + 12.0,
            y: bounds.y + 12.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, checkbox);
    assert!(
        input
            .select_group_option(&scene, &layout, &target)
            .is_none()
    );
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(!ui.dispatch_at(&scene, &target.path, "clicked"));
    assert!(!model.row(4).unwrap().active);
    assert_eq!(ui.get_current(), 2);
    let (scene, _) = render(&ui, &input);
    assert!(!ui.adjust_range_at(&scene, &slider, RangeAction::SetFraction(1.0)));
    ui.set_records(model.snapshot());
    assert!(!ui.control_at(&scene, &spin, ControlAction::Spin(SpinAction::Increase)));
    assert_eq!(ui.model_records().row(4).unwrap().quota, 17);
}

#[test]
fn tree_commands_reveal_ancestors_and_restore_current_to_a_visible_parent() {
    use xrack_runtime::TreeCommand;

    let mut ui = UiDriver::new(TreeCommandsDemo::new(), FixedText, Size::new(610.0, 440.0));
    assert_eq!(
        ui.component()
            .tree_snapshot("directory")
            .unwrap()
            .visible_index(103),
        None
    );
    ui.click("reveal-node");
    assert_eq!(ui.component().get_current(), 103);
    assert_eq!(ui.component().get_expansions(), 1);
    assert_eq!(ui.component().get_last_event_key(), 103);
    assert!(
        ui.component()
            .tree_snapshot("directory")
            .unwrap()
            .is_expanded(100)
    );
    assert_eq!(
        ui.node("node-status").text("text"),
        Some("Node 103 · Depth 3 · Visible rows 3 · Selected 0")
    );
    ui.click("collapse-all");
    assert_eq!(ui.component().get_current(), 1);
    assert_eq!(ui.component().get_collapses(), 1);
    assert_eq!(ui.component().get_last_event_key(), -1);
    ui.click("expand-all");
    assert_eq!(ui.component().get_expansions(), 2);
    assert_eq!(
        ui.component()
            .tree_snapshot("directory")
            .unwrap()
            .rows()
            .len(),
        8
    );
    ui.update(|view| {
        assert!(view.model_records().sort_by(|a, b| b.key.cmp(&a.key)));
        assert!(view.command_tree("directory", TreeCommand::Collapse(1)));
    });
    let collapsed = ui.component().tree_snapshot("directory").unwrap();
    assert!(collapsed.is_expanded(100));
    assert_eq!(collapsed.visible_index(103), None);
    ui.update(|view| {
        assert!(view.command_tree("directory", TreeCommand::Expand(1)));
    });
    assert!(
        ui.component()
            .tree_snapshot("directory")
            .unwrap()
            .visible_index(103)
            .is_some()
    );
}

#[test]
fn tree_reveal_scrolls_to_the_requested_key_and_keeps_row_virtualization() {
    let mut component = TreeCommandsDemo::new();
    component.set_records(
        (0..10_001)
            .map(|key| SizedBranch {
                key,
                parent: if key == 0 { -1 } else { 0 },
                label: format!("Folder {key}"),
                height: xrack_runtime::Length(34.0),
            })
            .collect(),
    );
    let mut ui = UiDriver::new(component, FixedText, Size::new(610.0, 440.0));
    ui.update(|view| view.invoke_reveal(9000));
    let directory = ui.node("directory");
    assert_eq!(ui.component().get_current(), 9000);
    assert_eq!(
        directory
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .rows()
            .len(),
        10_001
    );
    assert!(directory.list_view().metrics.unwrap().first_row > 8980);
    assert!(directory.children.len() < 16);
    assert_eq!(ui.component().get_expansions(), 1);
}

#[test]
fn tree_branch_views_share_records_and_keep_independent_navigation_state() {
    use xrack_runtime::TreeCommand;

    let mut ui = UiDriver::new(TreeBranchesDemo::new(), FixedText, Size::new(760.0, 430.0));
    ui.update(|view| {
        view.invoke_initialize();
        assert!(view.command_tree("branch", TreeCommand::ExpandTo(103)));
    });
    assert_eq!(
        ui.component().tree_snapshot("branch").unwrap().depth(10),
        Some(0)
    );
    ui.click("source-branch");
    let source = ui.component().tree_snapshot("branch").unwrap();
    assert_eq!(
        source.rows().iter().map(|row| row.key).collect::<Vec<_>>(),
        [100, 103, 104]
    );
    assert_eq!(source.depth(100), Some(0));
    assert_eq!(source.rows()[0].parent, None);
    let old = ui.scene().clone();
    let branch_path = [0, 2, 1, 1];
    ui.update(|view| {
        let model = view.model_records();
        let mut row = model.row(3).unwrap();
        row.label = "updated-window.rs".into();
        assert!(model.set_row(3, row));
    });
    let label = |node: &xrack_runtime::Node, row: usize| {
        node.children[row].children[0].children[0]
            .text("text")
            .unwrap()
            .to_owned()
    };
    assert_eq!(label(ui.node("branch"), 1), "updated-window.rs");
    assert_eq!(label(ui.node("overview"), 3), "updated-window.rs");

    ui.click("docs-branch");
    assert_eq!(
        ui.component().tree_snapshot("branch").unwrap().rows()[0].key,
        20
    );
    ui.update(|view| {
        assert!(!view.control_at(&old, &branch_path, ControlAction::Select(1)));
        assert!(!view.command_tree("branch", TreeCommand::ExpandTo(103)));
    });
    ui.click("source-branch");
    ui.update(|view| {
        assert!(view.command_tree("branch", TreeCommand::CollapseRecursively(-1)));
    });
    assert!(
        !ui.component()
            .tree_snapshot("branch")
            .unwrap()
            .is_expanded(100)
    );
    assert!(
        ui.component()
            .tree_snapshot("overview")
            .unwrap()
            .is_expanded(100)
    );

    ui.update(|view| view.set_current(100));
    let scene = ui.scene();
    let layout = xrack_layout::layout(scene, Size::new(760.0, 430.0), &mut FixedText);
    let mut input = Interaction::default();
    input.accessibility_focus(
        input
            .accessibility_target(scene, &layout, &branch_path)
            .unwrap(),
    );
    assert!(
        input
            .tree_key(scene, &layout, NavigationKey::Left)
            .is_none()
    );
}

#[test]
fn searching_a_tree_branch_reveals_matches_and_restores_the_saved_disclosure() {
    let mut ui = UiDriver::new(TreeBranchesDemo::new(), FixedText, Size::new(760.0, 430.0));
    ui.click("source-branch");
    assert_eq!(ui.node("branch").children.len(), 1);
    ui.click("branch-filter");
    ui.fill_focused("WINDOW");
    let tree = ui.node("branch").tree_view().snapshot.as_ref().unwrap();
    assert_eq!(
        tree.rows().iter().map(|row| row.key).collect::<Vec<_>>(),
        [100, 103]
    );
    assert!(tree.is_expanded(100));
    assert_eq!(ui.node("overview").children.len(), 2);

    ui.update(|view| {
        let model = view.model_records();
        let mut row = model.row(4).unwrap();
        row.label = "window-accessibility.rs".into();
        assert!(model.set_row(4, row));
    });
    assert_eq!(ui.node("branch").children.len(), 3);
    ui.update(|view| view.set_query(String::new()));
    assert_eq!(ui.node("branch").children.len(), 1);
    assert!(
        !ui.node("branch")
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .is_expanded(100)
    );
}

#[test]
fn changing_tree_branch_returns_an_unbound_scroll_view_to_the_top() {
    let mut component = TreeBranchesDemo::new();
    let mut records = vec![
        SizedBranch {
            key: 1,
            parent: -1,
            label: "Project".into(),
            height: xrack_runtime::Length(34.0),
        },
        SizedBranch {
            key: 2,
            parent: -1,
            label: "Documents".into(),
            height: xrack_runtime::Length(34.0),
        },
    ];
    records.extend((0..1000).map(|index| SizedBranch {
        key: 1000 + index,
        parent: if index < 500 { 1 } else { 2 },
        label: format!("History {index}"),
        height: xrack_runtime::Length(34.0),
    }));
    component.set_records(records);
    let mut ui = UiDriver::new(component, FixedText, Size::new(760.0, 430.0));
    assert!(ui.scroll("branch", Point { x: 0.0, y: 3000.0 }));
    assert!(ui.node("branch").list_view().metrics.unwrap().first_row > 50);
    ui.click("docs-branch");
    assert_eq!(ui.node("branch").list_view().metrics.unwrap().first_row, 0);
    assert_eq!(
        ui.node("branch")
            .tree_view()
            .snapshot
            .as_ref()
            .unwrap()
            .rows()[0]
            .key,
        1500
    );
    assert!(ui.node("branch").children.len() < 16);
}

#[test]
fn tree_materializes_only_rows_in_the_viewport_after_expansion() {
    let mut ui = TreeDemo::new();
    let records = (0..=10_000)
        .map(|id| TreeRecord {
            id,
            parent_id: if id == 0 { -1 } else { 0 },
            label: format!("Row {id}"),
            detail: String::new(),
            active: true,
            quota: 0,
            load: 0.0,
        })
        .collect();
    ui.set_records(records);
    let path = [0, 1];
    let viewport = Size::new(600.0, 370.0);
    let mut input = Interaction::default();
    let render = |ui: &TreeDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let (scene, _) = render(&ui, &input);
    let tree = scene.at_path(&path).unwrap();
    let root = tree.tree_view().snapshot.as_ref().unwrap().rows()[0];
    assert_eq!(tree.children.len(), 1);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::Tree(TreeAction::SetExpanded {
            key: root.key,
            row: root.row,
            expanded: true
        })
    ));
    let cache = Property::default();
    let prepared = || cache.get(|| render(&ui, &input));
    let (before, _) = prepared();
    let tree = before.at_path(&path).unwrap();
    assert_eq!(
        tree.tree_view().snapshot.as_ref().unwrap().rows().len(),
        10_001
    );
    assert!(tree.children.len() < 12);

    let base = ui.render_shared();
    let model = ui.model_records();
    let mut offscreen = model.row(9_999).unwrap();
    offscreen.label = "视口外的更新".into();
    assert!(model.set_row(9_999, offscreen.clone()));
    assert!(std::rc::Rc::ptr_eq(&base, &ui.render_shared()));
    assert!(std::rc::Rc::ptr_eq(&before, &prepared().0));

    let mut visible = model.row(1).unwrap();
    visible.label = "视口内的更新".into();
    assert!(model.set_row(1, visible));
    let (updated, _) = prepared();
    assert!(std::rc::Rc::ptr_eq(&base, &ui.render_shared()));
    assert!(!std::rc::Rc::ptr_eq(&before, &updated));
    assert_eq!(
        updated.at_path(&[0, 1, 1, 0, 0, 0]).unwrap().text("text"),
        Some("视口内的更新"),
    );

    offscreen.parent_id = 10_000;
    assert!(model.set_row(9_999, offscreen));
    assert!(!std::rc::Rc::ptr_eq(&base, &ui.render_shared()));
    let (scene, layout) = prepared();
    let tree = scene
        .at_path(&path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap();
    assert!(tree.is_descendant(9_999, 10_000));
    assert_eq!(tree.visible_index(9_999), None);
    input.focus_next(&scene, &layout, false);
    let bar = layout
        .at_path(&path)
        .unwrap()
        .scroll_bars(scene.at_path(&path).unwrap())
        .next()
        .unwrap();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bar.thumb.x + 4.0,
            y: bar.thumb.y + 6.0,
        },
    );
    assert_eq!(
        input.scroll_bar_press(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::Unchanged)
    );
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: bar.track.x + 40.0,
            y: bar.track.y + bar.track.height + 20.0,
        },
    );
    assert_eq!(
        input.scroll_bar_drag(&scene, &layout),
        Some(xrack_layout::ScrollBarUpdate::ViewportMoved)
    );
    assert!(input.finish_scroll_bar());
    let (scene, layout) = render(&ui, &input);
    let tree = scene.at_path(&path).unwrap();
    assert!(tree.list_view().metrics.unwrap().first_row > 9_980);
    assert!(tree.children.len() < 12);
    assert_eq!(ui.get_current(), -1);
    let end = input.list_key(&scene, &layout, NavigationKey::End).unwrap();
    assert!(ui.control_at(&scene, &end.path, end.action));
    let (scene, _) = render(&ui, &input);
    let tree = scene.at_path(&path).unwrap();
    assert_eq!(ui.get_current(), 10_000);
    assert!(tree.children.len() < 12);
    assert!(tree.children.last().unwrap().boolean("selected", false));
}

#[test]
fn nested_roles_project_shared_model_values_and_tree_edit_updates_other_views() {
    let mut ui = NestedRecordsDemo::new();
    let list = [0, 1, 0];
    let tree = [0, 1, 1];
    let table = [0, 3];
    let model = ui.model_records();
    let prepare = |ui: &NestedRecordsDemo| {
        prepare_scene(
            ui,
            ui.render_shared(),
            Size::new(840.0, 580.0),
            &mut FixedText,
            &Default::default(),
        )
        .0
    };
    let scene = prepare(&ui);
    assert_eq!(
        xrack_runtime::combo_text(scene.at_path(&[0, 0]).unwrap()),
        "Repository A"
    );
    assert_eq!(
        scene
            .at_path(&list)
            .unwrap()
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(1),
        42.0
    );
    assert!(ui.control_at(
        &scene,
        &tree,
        ControlAction::Tree(TreeAction::SetExpanded {
            key: 1,
            row: model.row_key(0).unwrap(),
            expanded: true,
        })
    ));
    let scene = prepare(&ui);
    let child = [0, 1, 1, 1, 0, 0];
    assert_eq!(scene.at_path(&child).unwrap().text("text"), Some("Bin B"));
    assert_eq!(
        scene
            .at_path(&tree)
            .unwrap()
            .list_view()
            .row_heights
            .as_ref()
            .unwrap()
            .height(1),
        42.0
    );
    assert!(ui.commit_table_cell(&scene, &child, "Bin B", "Moved shelf".into()));
    assert!(ui.control_at(&scene, &table, ControlAction::Select(1)));
    ui.set_selected_location(2);
    let scene = prepare(&ui);
    assert_eq!(
        xrack_runtime::combo_text(scene.at_path(&[0, 0]).unwrap()),
        "Moved shelf"
    );
    assert_eq!(
        ui.list_rows(&list, 1..2)[0].text("text"),
        Some("Moved shelf")
    );
    assert_eq!(
        ui.list_rows(&table, 1..2)[0].children[1].text("text"),
        Some("5")
    );
    assert_eq!(
        ui.copy_table_at(&scene, &table, &[0, 1, 2]).as_deref(),
        Some("Moved shelf\t5\tAwaiting inspection")
    );
    assert_eq!(model.row(1).unwrap().location.key, 2);
}

#[test]
fn tree_component_editors_resolve_the_model_index_below_an_expanded_branch() {
    let mut ui = DelegateTreeDemo::new();
    let model = ui.model_records();
    let root = model.row_key(1).unwrap();
    let mut input = Interaction::default();
    let path = [0];
    let prepare = |ui: &DelegateTreeDemo, input: &Interaction| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(360.0, 250.0),
            &mut FixedText,
            input,
        )
    };
    let (scene, _) = prepare(&ui, &input);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::Tree(TreeAction::SetExpanded {
            key: 1,
            row: root,
            expanded: true,
        })
    ));
    let (scene, layout) = prepare(&ui, &input);
    input.reconcile(&scene, &layout);
    let child = [0, 1, 0, 0, 0, 0];
    assert_eq!(
        scene.at_path(&child).unwrap().text("text"),
        Some("Child record")
    );
    assert!(ui.edit_at(&scene, &child, "已编辑".into()));
    assert!(ui.dispatch_at(&scene, &child, "accepted"));
    assert_eq!(ui.get_committed_index(), 0);
    assert_eq!(model.row(0).unwrap().label, "已编辑");
    assert_eq!(model.row(1).unwrap().label, "Folder");
}

#[test]
fn tree_row_height_fields_follow_visible_order_without_rebuilding_topology() {
    use tree_ui::SizedTreeDemo;
    use xrack_runtime::Length;

    let mut ui = SizedTreeDemo::new();
    let viewport = Size::new(320.0, 240.0);
    let input = Interaction::default();
    let prepare = |ui: &SizedTreeDemo| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, &input)
    };
    let (scene, layout) = prepare(&ui);
    let first = scene.children[0]
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()[0];
    assert_eq!(layout.at_path(&[0, 1]).unwrap().bounds.height, 44.0);
    assert!(ui.control_at(
        &scene,
        &[0],
        ControlAction::Tree(TreeAction::SetExpanded {
            key: first.key,
            row: first.row,
            expanded: true,
        })
    ));
    let (scene, layout) = prepare(&ui);
    assert_eq!(layout.at_path(&[0, 1]).unwrap().bounds.height, 76.0);
    assert_eq!(layout.at_path(&[0, 2]).unwrap().bounds.height, 44.0);
    let tree = scene.children[0]
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .clone();
    let model = ui.model_records();
    let mut branch = model.row(1).unwrap();
    branch.height = Length(88.0);
    assert!(model.set_row(1, branch));
    let (scene, layout) = prepare(&ui);
    assert!(std::sync::Arc::ptr_eq(
        &tree,
        scene.children[0].tree_view().snapshot.as_ref().unwrap()
    ));
    assert_eq!(layout.at_path(&[0, 1]).unwrap().bounds.height, 88.0);
    assert!(ui.control_at(
        &scene,
        &[0],
        ControlAction::Tree(TreeAction::SetExpanded {
            key: first.key,
            row: first.row,
            expanded: false,
        })
    ));
    let (_, layout) = prepare(&ui);
    assert_eq!(layout.at_path(&[0, 1]).unwrap().bounds.height, 44.0);
}
