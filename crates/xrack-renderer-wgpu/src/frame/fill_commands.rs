//! Keep small, repeated fill stacks as executable painter commands. Their
//! parent scene is usually dynamic even when most HUD rows are unchanged.
//! Keep the clips live: the same row can be scrolled between submissions.
use crate::{Brush, ItemKind, Paint, Prop, Rect, Renderer, Value, brush_paint, rectangle};
use std::{collections::HashMap, rc::Rc};
use xrack_layout::LayoutNode;
use xrack_runtime::{Node, SharedNodeIdentity};

const LIMIT: usize = 1024;

#[derive(Default)]
pub(crate) struct Cache {
    rows: HashMap<SharedNodeIdentity, (u64, Rc<Stack>)>,
    epoch: u64,
}

impl Cache {
    pub fn begin_frame(&mut self) {
        self.rows.retain(|_, (last, _)| *last == self.epoch);
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn resolve(&mut self, node: &Node, layout: &LayoutNode) -> Option<(Rc<Stack>, bool)> {
        let key = node.snapshot_identity();
        if let Some((last, stack)) = self.rows.get_mut(&key)
            && stack.matches(layout)
        {
            *last = self.epoch;
            return Some((stack.clone(), true));
        }
        let stack = Rc::new(Stack::record(node, layout)?);
        if self.rows.len() < LIMIT {
            self.rows.insert(key, (self.epoch, stack.clone()));
        }
        Some((stack, false))
    }
}

struct Fill {
    bounds: Rect,
    radii: [f32; 4],
    paint: Paint,
}

fn place(layout: &LayoutNode) -> bool {
    layout.local_transform().is_identity()
        && !layout.allows_overflow()
        && layout.table_pane_clip().is_none()
        && layout.table.is_none()
        && layout.scroll.is_none()
}

impl Fill {
    fn record(node: &Node, layout: &LayoutNode) -> Option<Self> {
        if node.kind != ItemKind::Rectangle
            || !place(layout)
            || !rectangle::plain_surface(node, layout)
            || node.opacity() != 1.
            || node.scene_texture_only()
            || node.is_item_delegate()
            || node.boolean("__canvas-device-coverage", false)
            || node.table_view().header.is_some()
        {
            return None;
        }
        let bounds = layout.bounds;
        Some(Self {
            bounds,
            radii: xrack_layout::corner_radii(node, bounds),
            paint: brush_paint(node, "background", bounds, 0.)?,
        })
    }
    fn draw(&self, gpu: &mut Renderer) {
        if self.radii == [0.; 4] {
            rectangle::fill_surface(&mut gpu.canvas, self.bounds, self.radii, self.paint.clone());
        } else {
            let path = gpu.surface_paths.get(self.bounds, self.radii, 0.);
            gpu.canvas.fill_path(path, &self.paint);
        }
    }
}

struct Stack {
    base: Fill,
    layers: Vec<Option<Fill>>,
}

impl Stack {
    fn ordered(layout: &LayoutNode, n: usize) -> bool {
        layout.children.len() == n
            && layout.paint_entry_count() == n
            && layout
                .paint_paths()
                .enumerate()
                .all(|(i, p)| p.as_slice() == [i])
    }

    fn record(node: &Node, layout: &LayoutNode) -> Option<Self> {
        if !Self::ordered(layout, node.children.len()) {
            return None;
        }
        let base = Fill::record(node, layout)?;
        let mut layers = Vec::with_capacity(node.children.len());
        for (child, placed) in node.children.iter().zip(&layout.children) {
            if !placed.visible {
                layers.push(None);
                continue;
            }
            // Solids and images have their own batching and coverage rules.
            if !child.children.is_empty()
                || !matches!(child.properties.get(Prop::BACKGROUND), Some(Value::Brush(brush)) if !matches!(brush, Brush::Solid(_)))
            {
                return None;
            }
            layers.push(Some(Fill::record(child, placed)?));
        }
        Some(Self { base, layers })
    }

    // The weak identity covers all paint inputs and descendants, not the
    // independently prepared geometry or the layout's current visibility.
    fn matches(&self, layout: &LayoutNode) -> bool {
        self.base.bounds == layout.bounds
            && place(layout)
            && Self::ordered(layout, self.layers.len())
            && self
                .layers
                .iter()
                .zip(&layout.children)
                .all(|(layer, l)| match layer {
                    Some(fill) => l.visible && fill.bounds == l.bounds && place(l),
                    None => !l.visible,
                })
    }

    fn replay(&self, gpu: &mut Renderer, layout: &LayoutNode) -> Result<(), String> {
        gpu.paint_group(layout.clip.intersect(layout.bounds), 1., |gpu| {
            self.base.draw(gpu);
            let draw = |gpu: &mut Renderer| {
                for (layer, l) in self.layers.iter().zip(&layout.children) {
                    if let Some(fill) = layer {
                        gpu.paint_group(l.clip.intersect(l.bounds), 1., |gpu| {
                            fill.draw(gpu);
                            Ok(())
                        })?;
                    }
                }
                Ok(())
            };
            match layout.child_clip_shape() {
                Some(clip) => gpu.with_child_clip(clip, draw),
                None => draw(gpu),
            }
        })
    }
}

impl Renderer {
    pub(crate) fn paint_fill_stack(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
    ) -> Option<Result<(), String>> {
        let (stack, hit) = self.fill_commands.resolve(node, layout)?;
        if hit {
            self.display_batch_stats.replayed_fill_stacks += 1;
        } else {
            self.display_batch_stats.recorded_fill_stacks += 1;
        }
        Some(stack.replay(self, layout))
    }
}
