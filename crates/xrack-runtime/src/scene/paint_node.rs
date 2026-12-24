//! Retained logical drawings. The mount owns the node, never a renderer or a
//! window. Only device-independent CPU path data may be attached to a drawing.
use super::custom_item::{CustomItem, CustomItemDrawing, CustomItemId, CustomItemRect};
use crate::{Color, CustomItemUpdate, Node};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};

/// Paint inputs in local logical pixels. The renderer handles translation,
/// transforms, opacity and clipping separately on every replay.
#[derive(Clone, Copy)]
pub struct PaintNodeContext<'a> {
    pub bounds: CustomItemRect,
    pub enabled: bool,
    pub data: &'a str,
    pub inputs: Option<&'a crate::RecordValue>,
    pub revision: i64,
    pub scale: f32,
    pub id: Option<CustomItemId>,
    target: Option<&'a crate::GeometryTarget>,
}

impl PaintNodeContext<'_> {
    pub fn updater(self) -> Option<crate::CustomItemUpdater> {
        self.target.map(crate::GeometryTarget::custom_item_updater)
    }

    pub fn request_update(self, update: CustomItemUpdate) {
        if let Some(updater) = self.updater() {
            updater.request(update);
        }
    }
}

/// An ordered, reusable list of drawing commands. Initially empty. Change
/// individual commands in place, or clear and repopulate it on each update.
#[derive(Default)]
pub struct PaintNode {
    drawings: Vec<CustomItemDrawing>,
    pub(super) retry: bool,
    paths: RefCell<BTreeMap<usize, Rc<dyn Any>>>,
}

impl PaintNode {
    pub fn is_empty(&self) -> bool {
        self.drawings.is_empty()
    }

    pub fn len(&self) -> usize {
        self.drawings.len()
    }

    pub fn clear(&mut self) {
        self.drawings.clear();
        self.paths.get_mut().clear();
    }

    pub fn push(&mut self, drawing: CustomItemDrawing) {
        self.drawings.push(drawing);
    }

    pub fn fill(&mut self, bounds: CustomItemRect, color: Color) {
        self.push(CustomItemDrawing::Fill { bounds, color });
    }

    /// Append indexed geometry. The returned slot is valid until clear().
    pub fn mesh(
        &mut self,
        geometry: crate::PaintGeometry,
        material: impl Into<crate::PaintMaterial>,
    ) -> usize {
        let slot = self.len();
        self.push(CustomItemDrawing::Mesh {
            geometry,
            material: material.into(),
        });
        slot
    }

    /// Keep the vertex and index buffers and replace only the material.
    pub fn set_material(&mut self, slot: usize, next: impl Into<crate::PaintMaterial>) -> bool {
        let Some(CustomItemDrawing::Mesh { material, .. }) = self.drawings.get_mut(slot) else {
            return false;
        };
        *material = next.into();
        true
    }

    /// Replace the immutable geometry without disturbing other commands.
    pub fn set_geometry(&mut self, slot: usize, next: crate::PaintGeometry) -> bool {
        let Some(CustomItemDrawing::Mesh { geometry, .. }) = self.drawings.get_mut(slot) else {
            return false;
        };
        *geometry = next;
        true
    }

    pub fn drawings(&self) -> &[CustomItemDrawing] {
        &self.drawings
    }

    /// Editing a command invalidates just its prepared path.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut CustomItemDrawing> {
        self.paths.get_mut().remove(&index);
        self.drawings.get_mut(index)
    }

    /// Change the tint without discarding a cached polygon or stroke.
    pub fn set_color(&mut self, index: usize, tint: Color) -> bool {
        match self.drawings.get_mut(index) {
            Some(
                CustomItemDrawing::Mesh {
                    material:
                        crate::PaintMaterial::Solid(color)
                        | crate::PaintMaterial::Image { tint: color, .. },
                    ..
                }
                | CustomItemDrawing::Fill { color, .. }
                | CustomItemDrawing::Circles { color, .. }
                | CustomItemDrawing::Polyline { color, .. }
                | CustomItemDrawing::Polygon { color, .. }
                | CustomItemDrawing::MonospaceText { color, .. }
                | CustomItemDrawing::Text { color, .. },
            ) => {
                *color = tint;
                true
            }
            _ => false,
        }
    }

    /// Internal renderer hook. The path type lives in the drawing backend.
    #[doc(hidden)]
    pub fn prepared_path<T: 'static>(&self, index: usize, build: impl FnOnce() -> T) -> Rc<T> {
        if let Some(path) = self
            .paths
            .borrow()
            .get(&index)
            .and_then(|p| p.clone().downcast().ok())
        {
            return path;
        }
        let path = Rc::new(build());
        self.paths.borrow_mut().insert(index, path.clone());
        path
    }
}

struct Cached {
    inputs: Option<crate::RecordValue>,
    item: Weak<dyn CustomItem>,
    data: String,
    revision: i64,
    updates: [i64; 2],
    bounds: CustomItemRect,
    enabled: bool,
    scale: f32,
    node: PaintNode,
}

#[derive(Default)]
pub(super) struct PaintSlot {
    cached: Cell<Option<Box<Cached>>>,
    generation: Cell<u64>,
    lifetime: RefCell<Option<Rc<()>>>,
}

impl PaintSlot {
    pub(super) fn lifetime(&self) -> Weak<()> {
        Rc::downgrade(
            self.lifetime
                .borrow_mut()
                .get_or_insert_with(|| Rc::new(())),
        )
    }

    pub(super) fn release(&self) {
        self.lifetime.take();
        self.generation.set(self.generation.get().wrapping_add(1));
        self.cached.take();
    }
}

impl Node {
    /// With the same prepared layout, a native leaf's local commands can
    /// change without moving its clip, replacing its mount or changing order.
    #[doc(hidden)]
    pub fn same_custom_paint_geometry(&self, other: &Self) -> bool {
        self.kind == crate::ItemKind::CustomItem
            && self.children.is_empty()
            && other.children.is_empty()
            && self.same_own_paint_where(other, |key| {
                !matches!(
                    key.name(),
                    "data" | "revision" | "__custom-paint-revision" | super::widget::INPUTS
                )
            })
    }

    /// Lend the mount's drawing to a renderer without holding a borrow across
    /// custom code. A nested draw or unmount supersedes the outer cache entry.
    #[doc(hidden)]
    pub fn with_custom_item_paint<R>(
        &self,
        definition: &Rc<dyn CustomItem>,
        size: [f32; 2],
        enabled: bool,
        scale: f32,
        draw: impl FnOnce(&PaintNode, bool) -> R,
    ) -> R {
        let handle = self.geometry_handle();
        self.polish_custom_item(definition);
        let slot = handle.as_ref().map(|h| &h.custom_item_instances().paint);
        let generation = slot.map(|slot| {
            let next = slot.generation.get().wrapping_add(1);
            slot.generation.set(next);
            next
        });
        // Resolve private keys once across all mounts. A retained draw still
        // checks both revisions on every visit, including after reentrancy.
        static REVISIONS: std::sync::LazyLock<[crate::PropertyKey<'static>; 2]> =
            std::sync::LazyLock::new(|| {
                ["__custom-paint-revision", "__custom-layout-revision"]
                    .map(crate::PropertyKey::from)
            });
        let updates = REVISIONS.map(|key| self.int(key).unwrap_or_default());
        let owner = Rc::downgrade(definition);
        let cached = slot
            .and_then(|s| s.cached.take())
            .filter(|c| c.item.ptr_eq(&owner));
        let state = self.custom_item_data();
        let ctx = PaintNodeContext {
            bounds: CustomItemRect::new(0., 0., size[0], size[1]),
            enabled,
            data: state.data,
            inputs: state.inputs,
            revision: state.revision,
            scale,
            id: state.id,
            target: self.geometry_target(),
        };
        let reused = cached.as_ref().is_some_and(|c| {
            c.data == ctx.data
                && c.inputs.as_ref() == ctx.inputs
                && c.revision == ctx.revision
                && c.updates == updates
                && c.bounds == ctx.bounds
                && c.enabled == ctx.enabled
                && c.scale == scale
        });
        let mut entry = cached.unwrap_or_else(|| {
            Box::new(Cached {
                inputs: None,
                item: owner,
                data: String::new(),
                revision: ctx.revision,
                updates,
                bounds: ctx.bounds,
                enabled: ctx.enabled,
                scale,
                node: PaintNode::default(),
            })
        });
        if !reused {
            definition.update_paint_node(ctx, &mut entry.node);
        }
        let result = draw(&entry.node, reused);
        if let Some(slot) = slot
            && !entry.node.retry
            && Some(slot.generation.get()) == generation
        {
            if !reused {
                if entry.data != ctx.data {
                    entry.data.clear();
                    entry.data.push_str(ctx.data);
                }
                entry.inputs = ctx.inputs.cloned();
                entry.revision = ctx.revision;
                entry.updates = updates;
                entry.bounds = ctx.bounds;
                entry.enabled = ctx.enabled;
                entry.scale = scale;
            }
            slot.cached.set(Some(entry));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CustomItemPlacement, GeometryHandle, ItemKind, Value, register_custom_item};

    struct Probe(Rc<Cell<usize>>);
    impl CustomItem for Probe {
        fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
            self.0.set(self.0.get() + 1);
            if node.is_empty() {
                node.fill(ctx.bounds, Color(0x123456ff));
            } else if let Some(CustomItemDrawing::Fill { bounds, .. }) = node.get_mut(0) {
                *bounds = ctx.bounds;
            }
        }
    }

    fn mounted() -> (Node, GeometryHandle) {
        let handle = GeometryHandle::default();
        handle.publish_custom_item_placement(CustomItemPlacement::default());
        let mut node = Node::new(ItemKind::CustomItem, None);
        node.set_geometry_handle(&handle);
        node.properties
            .insert("implementation", "paint-probe".to_owned().into());
        node.observe_custom_item_updates();
        (node, handle)
    }

    #[test]
    fn local_inputs_and_explicit_requests_invalidate_independently() {
        let count = Rc::new(Cell::new(0));
        let _registration = register_custom_item("paint-probe", Probe(count.clone())).unwrap();
        let (mut node, handle) = mounted();
        let item = node.custom_item().unwrap();
        let paint = |node: &Node, width, enabled, scale| {
            node.with_custom_item_paint(&item, [width, 20.], enabled, scale, |paint, hit| {
                assert_eq!(paint.len(), 1);
                let CustomItemDrawing::Fill { bounds, .. } = paint.drawings()[0] else {
                    panic!("expected a fill")
                };
                assert_eq!(bounds.width, width);
                hit
            })
        };
        assert!(!paint(&node, 40., true, 1.));
        assert!(paint(&node, 40., true, 1.));
        node.properties.insert("x", crate::Length(10.).into());
        assert!(paint(&node, 40., true, 1.));
        node.properties.insert("data", "next".to_owned().into());
        assert!(!paint(&node, 40., true, 1.));
        node.properties.insert("revision", Value::Int(1));
        assert!(!paint(&node, 40., true, 1.));
        assert!(!paint(&node, 41., true, 1.));
        assert!(!paint(&node, 41., false, 1.));
        assert!(!paint(&node, 41., false, 2.));
        for update in [CustomItemUpdate::Paint, CustomItemUpdate::Layout] {
            assert!(handle.request_custom_item_update(update));
            node.observe_custom_item_updates();
            assert!(!paint(&node, 41., false, 2.));
            assert!(paint(&node, 41., false, 2.));
        }
        assert_eq!(count.get(), 8);
    }

    #[test]
    fn node_identity_expires_on_unmount_or_replacement() {
        let count = Rc::new(Cell::new(0));
        let registration = register_custom_item("paint-probe", Probe(count.clone())).unwrap();
        let (a, handle) = mounted();
        let (b, _other) = mounted();
        let paint = |node: &Node| {
            node.with_custom_item_paint(
                &node.custom_item().unwrap(),
                [10.; 2],
                true,
                1.,
                |_, hit| hit,
            )
        };
        let token = a.custom_paint_lifetime().unwrap();
        assert!(!paint(&a));
        assert!(!paint(&b));
        assert!(paint(&a));
        handle.release_custom_item();
        assert!(!token.alive());
        handle.publish_custom_item_placement(CustomItemPlacement::default());
        assert!(!paint(&a));
        let token = a.custom_paint_lifetime().unwrap();
        drop(registration);
        assert!(!token.alive());
        let _replacement = register_custom_item("paint-probe", Probe(count.clone())).unwrap();
        assert!(!paint(&a));
        assert_eq!(count.get(), 4);
    }

    #[test]
    fn release_during_replay_cannot_restore_discarded_resources() {
        let _registration = register_custom_item("paint-probe", Probe(Default::default())).unwrap();
        let (node, handle) = mounted();
        let resource = Rc::new(());
        node.with_custom_item_paint(
            &node.custom_item().unwrap(),
            [12.; 2],
            true,
            1.,
            |paint, _| {
                let _cached = paint.prepared_path(0, || resource.clone());
                handle.release_custom_item();
            },
        );
        assert_eq!(Rc::strong_count(&resource), 1);
    }
}
