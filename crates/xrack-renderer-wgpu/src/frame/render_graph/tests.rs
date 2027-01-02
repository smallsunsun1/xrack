use super::*;

#[test]
fn large_windows_keep_sparse_changes_relative_to_the_mount() {
    let mut root = Node::new("Window", None);
    root.set_render_plan(RenderPlan::new(40, 4141, 0, RenderPlan::PAINT));
    for i in 41..4141 {
        let mut node = Node::new("Rectangle", None);
        node.set_render_plan(RenderPlan::new(
            i,
            i + 1,
            RenderPlan::PAINT,
            RenderPlan::PAINT,
        ));
        root.push_child(node);
    }
    let mut graph = RenderGraph::default();
    graph.synchronize(&root);
    assert_eq!(graph.stats().slots, 4100);
    root.children_mut()[4097].write_input("opacity", 0.5);
    graph.synchronize(&root);
    assert_eq!(graph.stats().dirty_regions, 1);
    assert_eq!(graph.dirty(), &[4098..4099]);
    assert!(graph.visual(&root.children[4097]).is_some());
    assert!(graph.visual(&root).is_none());
    root.children_mut().swap(0, 1);
    graph.synchronize(&root);
    assert_eq!(graph.stats().slots, 0);
}

#[test]
fn world_and_hud_keep_independent_paint_regions() {
    let mut scene = Node::new("Window", None);
    scene.set_render_plan(RenderPlan::new(11, 45, 0, RenderPlan::PAINT));
    let mut hud = Node::new("Rectangle", Some("hud"));
    hud.set_render_plan(RenderPlan::new(12, 44, 0, RenderPlan::PAINT));
    for i in 13..44 {
        let mut digit = Node::new("Rectangle", None);
        digit.set_render_plan(RenderPlan::new(
            i,
            i + 1,
            RenderPlan::PAINT,
            RenderPlan::PAINT,
        ));
        hud.push_child(digit);
    }
    let mut world = Node::new("SceneView3D", Some("world"));
    world.set_render_plan(RenderPlan::new(
        44,
        45,
        RenderPlan::PAINT,
        RenderPlan::PAINT,
    ));
    scene.extend_children([hud, world]);
    let mut g = RenderGraph::default();
    g.synchronize(&scene);
    assert_eq!((g.stats().regions, g.stats().dirty_regions), (2, 2));
    assert!(g.requires_scope(&scene.children[0]));
    assert!(g.boundary(&scene.children[0]));
    scene.children_mut()[1].write_input("camera-yaw", 13.);
    g.synchronize(&scene);
    assert_eq!(g.stats().dirty_regions, 1);
    assert_eq!(g.stats().skipped, 32);
    scene.children_mut()[0].children_mut()[6].write_input("opacity", 0.7);
    g.synchronize(&scene);
    assert_eq!(g.stats().dirty_regions, 1);
    assert_eq!(g.dirty(), &[8..9]);
    g.synchronize(&scene);
    assert_eq!(g.stats().dirty_regions, 0);
}

#[test]
fn coalesces_out_of_order_ranges_and_bounds_fragmentation() {
    let mut dirty = DirtyRanges::default();
    for span in [6..8, 4..5, 1..3, 2..4, 6..7, 9..9] {
        dirty.mark(span);
    }
    assert_eq!(dirty.intervals(), &[1..5, 6..8]);
    dirty.mark(5..6);
    assert_eq!(dirty.intervals(), std::slice::from_ref(&(1..8)));
    for i in (10..210).step_by(2) {
        dirty.mark(i..i + 1);
    }
    assert!(dirty.intervals().len() <= 32);
    for i in (10..210).step_by(2) {
        assert!(dirty.intervals().iter().any(|span| span.contains(&i)));
    }
}

#[test]
fn observed_properties_schedule_only_the_active_branches() {
    use xrack_runtime::{Property, RenderReadScope};
    let a = Property::<i64>::default();
    let b = Property::<i64>::default();
    let choose = Property::<bool>::default();
    let doubled = Property::<i64>::default();
    let render = || {
        let mut root = Node::new("Window", None);
        root.set_render_plan(RenderPlan::new(11, 14, 0, RenderPlan::TEXT));
        for i in 0..2 {
            let mut label = Node::new("Text", None);
            label.set_render_plan(RenderPlan::new(
                12 + i,
                13 + i,
                RenderPlan::TEXT,
                RenderPlan::TEXT,
            ));
            let reads = RenderReadScope::begin();
            let value = if i == 0 && choose.get(|| true) {
                doubled.get(|| a.get(|| 1) * 2)
            } else {
                b.get(|| 0)
            };
            label.write_input("text", value.to_string());
            reads.finish(&mut label);
            root.push_child(label);
        }
        root
    };
    let mut graph = RenderGraph::default();
    let old = render();
    graph.synchronize(&old);
    a.set_if_changed(2);
    a.set_if_changed(3);
    assert_eq!(graph.pending_ranges(), vec![1..2]);
    // An old snapshot can be submitted before the new scene is evaluated.
    graph.synchronize(&old);
    assert_eq!(graph.pending_ranges(), vec![1..2]);
    graph.synchronize(&render());
    assert_eq!(graph.dirty(), &[1..2]);
    assert!(graph.pending_ranges().is_empty());
    choose.set(false);
    graph.synchronize(&render());
    a.set(9);
    assert!(graph.pending_ranges().is_empty());
    b.set(11);
    assert_eq!(graph.pending_ranges(), vec![1..3]);
    graph.synchronize(&render());
    assert_eq!(graph.stats().dependency_invalidations, 2);
    assert_eq!(graph.dirty(), &[1..3]);
    graph.synchronize(&Node::new("Window", None));
    b.set(15);
    assert!(graph.pending_ranges().is_empty());
}

#[test]
fn merged_upload_gaps_do_not_invalidate_clean_visuals() {
    let mut root = Node::new("Window", None);
    root.set_render_plan(RenderPlan::new(0, 129, 0, 0));
    for i in 1..129 {
        let mut child = Node::new("Rectangle", None);
        child.set_render_plan(RenderPlan::new(i, i + 1, 0, 0));
        root.push_child(child);
    }
    let mut graph = RenderGraph::default();
    graph.synchronize(&root);
    assert_eq!(graph.stats().dirty, 129);
    for child in root.children_mut().iter_mut().step_by(2) {
        child.write_input("background", xrack_runtime::Color(0xdeadbeff));
    }
    graph.synchronize(&root);
    assert_eq!(graph.stats().dirty, 64);
    assert_eq!(graph.invalid.len(), 64);
    assert!(graph.dirty().len() <= 32);
    assert!(graph.dirty().iter().map(|span| span.len()).sum::<usize>() > 64);
    graph.synchronize(&root);
    assert_eq!(graph.stats().dirty, 0);
    assert_eq!(graph.stats().skipped, 129);
}

#[test]
fn dynamic_mount_keeps_its_own_identity_and_fixed_siblings_stay_indexed() {
    let mut root = Node::new("Window", None);
    root.set_render_plan(RenderPlan::new(10, 14, 0, RenderPlan::STRUCTURE));
    let mut loader = Node::new("Loader", None);
    loader.set_render_plan(RenderPlan::new(
        11,
        13,
        RenderPlan::STRUCTURE,
        RenderPlan::STRUCTURE,
    ));
    let mut fixed = Node::new("Rectangle", None);
    fixed.set_render_plan(RenderPlan::new(13, 14, 0, 0));
    root.extend_children([loader, fixed]);
    let mut graph = RenderGraph::default();
    graph.synchronize(&root);
    let mut mounted = Node::new("Rectangle", None);
    mounted.set_render_plan(RenderPlan::new(13, 14, 0, 0));
    root.children_mut()[0].push_child(mounted);
    graph.synchronize(&root);
    assert!(graph.visual(&root.children[0].children[0]).is_none());
    assert!(graph.visual(&root.children[1]).is_some());
    assert_eq!(graph.stats().skipped, 1);
    assert_eq!(graph.stats().slots, 4);
}

#[test]
fn a_sparse_schedule_validates_the_old_slot_and_the_consumed_frame() {
    use xrack_runtime::{Color, SceneDelta};
    for count in [128usize, 5200] {
        let mut first = Node::builder(xrack_runtime::ItemKind::Window, None)
            .children((0..count).map(|i| {
                let mut leaf = Node::new("Rectangle", None);
                let id = 30 + i as u32;
                leaf.set_render_plan(RenderPlan::new(
                    id,
                    id + 1,
                    RenderPlan::PAINT,
                    RenderPlan::PAINT,
                ));
                leaf
            }))
            .build()
            .into_shared();
        first.set_render_plan(RenderPlan::new(29, 30 + count as u32, 0, RenderPlan::PAINT));
        let mut graph = RenderGraph::default();
        graph.synchronize(&first);
        let mut next = first.clone();
        let edit = |tree: &mut Node, i: usize| {
            tree.children_mut()[i].write_input("background", Color(0xff88aaff));
        };
        edit(&mut next, count - 1);
        let delta = SceneDelta::between(&first, &next);
        graph.synchronize_delta(&next, &delta);
        let stats = graph.stats();
        assert_eq!(stats.scheduled_frames, 1);
        assert_eq!(stats.scheduled, if count > MAX_SLOTS { 1 } else { 2 });
        assert_eq!(stats.dirty, 1);
        assert_eq!(graph.dirty(), &[count..count + 1]);
        assert!(graph.visual(&next.children[count - 1]).is_some());

        let mut skipped = next.clone();
        edit(&mut skipped, 1);
        let mut latest = skipped.clone();
        edit(&mut latest, 10);
        graph.synchronize_delta(&latest, &SceneDelta::between(&skipped, &latest));
        assert_eq!(graph.stats().scheduled_frames, 0);
        assert_eq!(graph.dirty(), &[2..3, 11..12]);
        // Swapping two unnamed leaves changes only their declaration slots.
        let mut swapped = latest.clone();
        swapped.children_mut().swap(1, 2);
        graph.synchronize_delta(&swapped, &SceneDelta::between(&latest, &swapped));
        assert_eq!(graph.stats().scheduled_frames, 0);
        assert!(graph.visual(&swapped.children[1]).is_none());
    }
}

#[test]
fn a_dependency_notification_is_consumed_only_by_its_replacement() {
    use xrack_runtime::{Property, RenderReadScope, SceneDelta};
    let signal = Property::<i64>::default();
    let render = || {
        let mut label = Node::new("Text", Some("caption"));
        label.set_render_plan(RenderPlan::new(10, 11, RenderPlan::TEXT, RenderPlan::TEXT));
        let reads = RenderReadScope::begin();
        label.write_input("text", signal.get(|| 1).to_string());
        reads.finish(&mut label);
        label
    };
    let mut graph = RenderGraph::default();
    let before = render();
    graph.synchronize(&before);
    signal.set(2);
    graph.synchronize_delta(&before, &SceneDelta::between(&before, &before));
    assert_eq!(graph.pending_ranges(), vec![0..1]);
    let after = render();
    graph.synchronize_delta(&after, &SceneDelta::between(&before, &after));
    assert_eq!(graph.stats().scheduled, 1);
    assert_eq!(graph.dirty(), &[0..1]);
    assert!(graph.pending_ranges().is_empty());
}

#[test]
fn equal_formula_wakes_retire_only_after_the_owner_has_rechecked_the_value() {
    use xrack_runtime::{Property, RenderReadScope, SceneDelta};
    struct Host {
        value: Property<i64>,
        ok: Property<bool>,
    }
    impl Host {
        fn ok(&self) -> bool {
            self.ok.get(|| self.value.get(|| 0) > 10)
        }
    }
    let host = Rc::new_cyclic(|owner: &std::rc::Weak<Host>| {
        let weak = owner.clone();
        Host {
            value: Property::default(),
            ok: Property::formula(bool::eq, move || {
                if let Some(host) = weak.upgrade() {
                    host.ok();
                }
            }),
        }
    });
    let render = || {
        let mut node = Node::new("Window", None);
        node.set_render_plan(RenderPlan::new(0, 1, RenderPlan::TEXT, RenderPlan::TEXT));
        let reads = RenderReadScope::begin();
        node.write_input("title", host.ok().to_string());
        reads.finish(&mut node);
        node
    };
    let mut graph = RenderGraph::default();
    let old = render();
    graph.synchronize(&old);
    host.value.set(3);
    graph.synchronize_delta(&old, &SceneDelta::between(&old, &old));
    assert_eq!(graph.pending_ranges(), vec![0..1]);
    assert!(!host.ok());
    assert!(graph.pending_ranges().is_empty());
    host.value.set(13);
    assert_eq!(graph.pending_ranges(), vec![0..1]);
    let next = render();
    graph.synchronize_delta(&next, &SceneDelta::between(&old, &next));
    assert!(graph.pending_ranges().is_empty());
    assert_eq!(graph.stats().scheduled, 1);
    assert_eq!(graph.stats().dependency_invalidations, 1);
}
