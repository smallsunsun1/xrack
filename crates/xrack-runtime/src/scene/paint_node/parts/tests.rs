use super::*;
use crate::{Color, CustomItem, GeometryHandle, ItemKind, Node};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Grid,
    Cursor,
    Data,
}
fn bounds() -> CustomItemRect {
    CustomItemRect::new(0., 0., 160., 80.)
}
fn fill(node: &mut PaintNode) {
    node.fill(bounds(), Color(0x864f43ff));
}
fn part(node: &PaintNode, i: usize) -> &PaintPart {
    &node.retained_parts().unwrap().parts()[i]
}

#[test]
fn reordering_reuses_records_and_a_complete_update_drops_omitted_keys() {
    let mut node = PaintNode::default();
    let mut recording = node.begin_parts(bounds(), 1., true);
    assert!(recording.retain_part(Key::Grid, (), fill));
    assert!(recording.retain_part(Key::Data, 1u64, fill));
    assert!(recording.retain_part(Key::Cursor, [3, 2], fill));
    assert_eq!(recording.finish().unwrap().recorded, 3);
    let old = node.retained_parts().unwrap().clone();
    let mut recording = node.begin_parts(bounds(), 1., true);
    assert!(!recording.retain_part(Key::Data, 1u64, |_| panic!("warm data")));
    assert!(!recording.retain_part(Key::Grid, (), |_| panic!("warm grid")));
    assert_eq!(
        recording.finish().unwrap(),
        PaintPartStats {
            recorded: 0,
            reused: 2,
            removed: 1
        }
    );
    assert!(!old.same_content(node.retained_parts().unwrap()));
    assert!(part(&node, 0).same_content(&old.parts()[1]));
    assert!(part(&node, 1).same_content(&old.parts()[0]));
    assert_eq!(old.parts().len(), 3);
    let mut recording = node.begin_parts(bounds(), 1., true);
    assert!(recording.retain_part(Key::Data, 2u64, fill));
    assert_eq!(
        recording.finish().unwrap(),
        PaintPartStats {
            recorded: 1,
            reused: 0,
            removed: 1
        }
    );
    assert!(!part(&node, 0).same_content(&old.parts()[1]));
    let empty = node
        .begin_parts::<Key>(bounds(), 1., true)
        .finish()
        .unwrap();
    assert_eq!(empty.removed, 1);
    assert!(node.is_empty());
}

#[test]
fn scale_enabled_state_local_size_and_key_type_are_inputs() {
    let mut node = PaintNode::default();
    for (w, scale, enabled, reused) in [
        (20., 1., true, false),
        (20., 1., true, true),
        (20., 2., true, false),
        (20., 2., false, false),
        (40., 2., false, false),
        (40., 2., false, true),
    ] {
        let mut recording = node.begin_parts(CustomItemRect::new(0., 0., w, 40.), scale, enabled);
        assert_ne!(recording.retain_part(0u32, 7i64, fill), reused);
        assert_eq!(recording.finish().unwrap().reused, usize::from(reused));
    }
    let mut recording = node.begin_parts(CustomItemRect::new(0., 0., 40., 40.), 2., false);
    assert!(recording.retain_part(0usize, 7i64, fill));
    assert_eq!(recording.finish().unwrap().removed, 1);
}

#[test]
fn an_unfinished_or_rejected_recording_keeps_the_previous_sequence() {
    let mut node = PaintNode::default();
    let mut first = node.begin_parts(bounds(), 1., true);
    first.retain_part(Key::Grid, 1, fill);
    first.finish().unwrap();
    let old = node.retained_parts().unwrap().clone();
    {
        let mut draft = node.begin_parts(bounds(), 1., true);
        draft.retain_part(Key::Cursor, 2, fill);
    }
    assert!(node.needs_recording());
    assert!(old.same_content(node.retained_parts().unwrap()));
    let mut draft = node.begin_parts(bounds(), 1., true);
    draft.retain_part(Key::Grid, 1, fill);
    draft.retain_part(Key::Grid, 2u32, |_| panic!("duplicate"));
    assert_eq!(draft.finish(), Err(PaintPartError::Duplicate));
    assert!(old.same_content(node.retained_parts().unwrap()));
    let mut draft = node.begin_parts(bounds(), 1., true);
    draft.retain_part(Key::Data, 1, |nested| {
        let mut inner = nested.begin_parts(bounds(), 1., true);
        inner.retain_part(0, 0, fill);
        inner.finish().unwrap();
    });
    assert_eq!(draft.finish(), Err(PaintPartError::Nested));
    assert!(old.same_content(node.retained_parts().unwrap()));
}

#[test]
fn aborted_updates_retry_on_the_same_revision_and_mount_lifetimes_are_independent() {
    struct Probe(Rc<Cell<u32>>);
    impl CustomItem for Probe {
        fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
            let pass = self.0.get() + 1;
            self.0.set(pass);
            let mut parts = cx.parts(node);
            parts.retain_part(Key::Grid, (), fill);
            if pass == 2 {
                return;
            }
            parts.retain_part(Key::Data, cx.revision, fill);
            parts.finish().unwrap();
        }
    }
    let count = Rc::new(Cell::new(0));
    let def: Rc<dyn CustomItem> = Rc::new(Probe(count.clone()));
    let render = |node: &Node| {
        node.with_custom_item_paint(&def, [100., 80.], true, 1., |paint, _| {
            paint.retained_parts().unwrap().clone()
        })
    };
    let mut n = Node::new(ItemKind::CustomItem, None);
    let handle = GeometryHandle::default();
    n.set_geometry_handle(&handle);
    let first = render(&n);
    assert!(first.same_content(&render(&n)));
    n.write_input("revision", 1i64);
    assert!(first.same_content(&render(&n)));
    let third = render(&n);
    assert_eq!(count.get(), 3);
    assert!(third.parts()[0].same_content(&first.parts()[0]));
    assert!(!third.parts()[1].same_content(&first.parts()[1]));
    assert!(third.same_content(&render(&n)));
    let next = GeometryHandle::default();
    n.set_geometry_handle(&next);
    assert!(!third.same_content(&render(&n)));
}

#[test]
fn a_request_during_recording_is_consumed_only_by_the_following_snapshot() {
    struct Probe(Rc<Cell<i32>>);
    impl CustomItem for Probe {
        fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
            let next = self.0.get() + 1;
            self.0.set(next);
            let mut p = cx.parts(node);
            p.retain_part(Key::Grid, (), fill);
            p.retain_part(Key::Cursor, next, |out| {
                if next == 1 {
                    cx.request_update(crate::CustomItemUpdate::Paint);
                }
                out.fill(
                    CustomItemRect::new(next as f32, 0., 1., 80.),
                    Color(0x001122ff),
                );
            });
            p.finish().unwrap();
        }
    }
    let calls = Rc::new(Cell::new(0));
    let def: Rc<dyn CustomItem> = Rc::new(Probe(calls.clone()));
    let mount = GeometryHandle::default();
    mount.publish_custom_item_placement(crate::CustomItemPlacement::default());
    let mut scene = Node::new(ItemKind::CustomItem, None);
    scene.set_geometry_handle(&mount);
    scene.observe_custom_item_updates();
    let draw = |n: &Node| {
        n.with_custom_item_paint(&def, [160., 80.], true, 1., |p, _| {
            p.retained_parts().unwrap().clone()
        })
    };
    let first = draw(&scene);
    assert!(first.same_content(&draw(&scene)));
    let prior = scene.clone();
    scene.observe_custom_item_updates();
    assert!(!scene.shares_storage_with(&prior));
    let second = draw(&scene);
    assert_eq!(
        second.stats(),
        PaintPartStats {
            recorded: 1,
            reused: 1,
            removed: 0
        }
    );
    assert!(second.parts()[0].same_content(&first.parts()[0]));
    assert!(!second.parts()[1].same_content(&first.parts()[1]));
    scene.observe_custom_item_updates();
    assert!(second.same_content(&draw(&scene)));
    assert_eq!(calls.get(), 2);
}
