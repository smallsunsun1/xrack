//! Built-ins describe local content here. Placement, clipping, and GPU objects
//! stay on the renderer side of the item boundary.
use super::visual::{Content, Drawing, ItemPaintNode};
use super::{ItemPaint, ItemRef, TypedItem, item};
use std::{any::Any, collections::BTreeMap, rc::Rc};
use xrack_runtime::{Color, CustomItemRect, ItemKind, Node, PaintNode};

/// Resolved style for retained controls. Only values read by the control
/// enter its cache key.
#[derive(Clone, Copy)]
pub struct ItemPaintStyle {
    pub border: Color,
    pub disabled: Color,
    pub disabled_text: Color,
    pub accent: Color,
    pub text: Color,
    pub hover: Color,
    pub inset: Color,
    pub focus: Color,
    pub divider: Color,
}

#[derive(Default)]
pub struct ItemPaintCache {
    slots: BTreeMap<Vec<usize>, Slot>,
    // Structural nodes hold only resolved values. Texture handles, text,
    // interaction targets and layout still come from the current frame.
    shared: Vec<Option<Rc<ItemPaintNode>>>,
}

/// A graph-owned descriptor. Dynamic mounts use the path table instead.
#[derive(Default)]
pub struct ItemPaintSlot {
    slot: Option<Slot>,
    clean: bool,
}

impl ItemPaintSlot {
    /// Must be called when any of the mounted node's own paint inputs change,
    /// even if the node is currently culled or handled by a parent batch.
    pub fn invalidate(&mut self) {
        self.clean = false;
    }
}

struct Slot {
    kind: ItemKind,
    inputs: Option<Box<dyn Any>>,
    paint: Rc<PaintNode>,
    visited: bool,
    visual: Option<Rc<ItemPaintNode>>,
}

impl Slot {
    fn new(kind: ItemKind) -> Self {
        Self {
            kind,
            inputs: None,
            paint: Rc::default(),
            visited: true,
            visual: None,
        }
    }
}

impl ItemPaintCache {
    pub fn begin_frame(&mut self) {
        self.slots
            .retain(|_, slot| std::mem::take(&mut slot.visited));
    }

    pub fn update_paint_node(
        &mut self,
        source: ItemRef<'_, '_>,
        path: &[usize],
        style: &dyn Fn() -> ItemPaintStyle,
        input: &crate::Interaction,
        phase: Option<f32>,
    ) -> Rc<ItemPaintNode> {
        self.update_in_slot(source, path, style, input, phase, None)
    }

    pub fn update_in_slot(
        &mut self,
        source: ItemRef<'_, '_>,
        path: &[usize],
        style: &dyn Fn() -> ItemPaintStyle,
        input: &crate::Interaction,
        phase: Option<f32>,
        planned: Option<&mut ItemPaintSlot>,
    ) -> Rc<ItemPaintNode> {
        let kind = source.node.kind;
        let handler = item(kind);
        let mut direct = if let Some(entry) = planned {
            let slot = entry.slot.get_or_insert_with(|| Slot::new(kind));
            if entry.clean
                && slot.kind == kind
                && let Some(descriptor) = &slot.visual
            {
                return descriptor.clone();
            }
            entry.clean = handler.node_only_descriptor() && !source.node.is_item_delegate();
            Some(slot)
        } else {
            None
        };
        let local = source.local_rect();
        let next = handler.paint(PaintUpdate {
            cache: self,
            direct: direct.as_deref_mut(),
            node: source.node,
            style,
            input,
            path,
            phase,
            enabled: source.layout.enabled,
            direction: source.layout.layout_direction,
            bounds: CustomItemRect::new(0., 0., local.width, local.height),
        });
        // A failed part recording replays the previous complete drawing,
        // but the descriptor cannot count as clean on the next visit.
        if let Content::Drawing { commands, .. } = &next.content
            && commands.needs_recording()
        {
            return Rc::new(next);
        }
        // Paths are private per mount. Resource-backed nodes with identical
        // state can share a descriptor even between different virtual rows.
        let entry = if let Some(slot) = direct {
            &mut slot.visual
        } else if matches!(next.content, Content::Drawing { .. }) {
            let Some(slot) = self.slots.get_mut(path) else {
                return Rc::new(next);
            };
            &mut slot.visual
        } else {
            // Slot zero covers internal kinds. Full equality, including
            // content type, is always checked before reusing a descriptor.
            let index = kind.builtin_id().unwrap_or_default() as usize;
            if index >= self.shared.len() {
                self.shared.resize_with(index + 1, Default::default);
            }
            &mut self.shared[index]
        };
        match entry {
            Some(old) if **old == next => old.clone(),
            Some(old) if Rc::strong_count(old) == 1 => {
                if let Some(value) = Rc::get_mut(old) {
                    *value = next;
                } else {
                    *old = Rc::new(next);
                }
                old.clone()
            }
            slot => slot.insert(Rc::new(next)).clone(),
        }
    }
}

pub(crate) struct PaintUpdate<'a> {
    pub node: &'a Node,
    pub bounds: CustomItemRect,
    pub phase: Option<f32>,
    pub style: &'a dyn Fn() -> ItemPaintStyle,
    pub input: &'a crate::Interaction,
    pub path: &'a [usize],
    pub enabled: bool,
    pub direction: xrack_runtime::LayoutDirection,
    cache: &'a mut ItemPaintCache,
    direct: Option<&'a mut Slot>,
}

impl PaintUpdate<'_> {
    /// Supply every value used to draw, apart from size which is tracked here.
    pub fn retain<T: PartialEq + 'static>(
        self,
        mut plan: ItemPaintNode,
        inputs: T,
        update: impl FnOnce(&mut PaintNode),
    ) -> ItemPaintNode {
        let kind = self.node.kind;
        let slots = &mut self.cache.slots;
        let mut transient = None;
        let slot = match self.direct.or_else(|| slots.get_mut(self.path)) {
            Some(slot) => slot,
            None => transient.insert(Slot::new(kind)),
        };
        if slot.kind != kind {
            *slot = Slot::new(kind);
        }
        slot.visited = true;
        let reused = slot.record((self.bounds, inputs), update);
        plan.content = Content::Drawing {
            commands: Drawing(slot.paint.clone()),
            reused,
        };
        if let Some(slot) = transient
            && slots.len() < 512
        {
            slots.insert(self.path.to_vec(), slot);
        }
        plan
    }
}
impl Slot {
    fn record<T: PartialEq + 'static>(
        &mut self,
        key: (CustomItemRect, T),
        update: impl FnOnce(&mut PaintNode),
    ) -> bool {
        let slot = self;
        if slot.inputs.as_ref().and_then(|v| v.downcast_ref()) == Some(&key) {
            return true;
        }
        slot.visual.take();
        if let Some(old) = Rc::get_mut(&mut slot.paint) {
            update(old);
        } else {
            // Nested painting may still be replaying the previous snapshot.
            let mut fresh = PaintNode::default();
            update(&mut fresh);
            slot.paint = Rc::new(fresh);
        }
        if slot.paint.needs_recording() {
            slot.inputs = None;
            return false;
        }
        if let Some(previous) = slot
            .inputs
            .as_mut()
            .and_then(|v| v.downcast_mut::<(CustomItemRect, T)>())
        {
            *previous = key;
        } else {
            slot.inputs = Some(Box::new(key));
        }
        false
    }
}

pub(super) struct ColorPreview;
impl TypedItem for ColorPreview {
    type Properties = xrack_runtime::CommonProperties;
    fn paint_role(&self, _: &Node) -> ItemPaint {
        ItemPaint::LocalDrawing
    }

    fn paint(&self, cx: PaintUpdate<'_>) -> super::visual::ItemPaintNode {
        let bounds = cx.bounds;
        let tint = cx
            .node
            .color(xrack_runtime::PropertyId::COLOR)
            .unwrap_or_default();
        let plan = cx.plain();
        cx.retain(plan, tint, |paint| {
            if let Some(xrack_runtime::CustomItemDrawing::Fill { bounds: old, .. }) =
                paint.drawings().first()
                && *old == bounds
            {
                paint.set_color(paint.len() - 1, tint);
                return;
            }
            paint.clear();
            paint.fill(bounds, Color(0xe0e4ecff));
            let w = bounds.width / 8.;
            let h = bounds.height / 2.;
            for row in 0..2 {
                for column in (row..8).step_by(2) {
                    paint.fill(
                        CustomItemRect::new(column as f32 * w, row as f32 * h, w, h),
                        Color(0x8791a3ff),
                    );
                }
            }
            paint.fill(bounds, tint);
        })
    }
}
